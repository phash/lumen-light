import { useCallback, useEffect, useRef, useState } from "react";

import type { Preset } from "../api/client";
import { useApi } from "../api/use-api";
import Modal from "../components/Modal";
import StepCheckboxes from "../editor/StepCheckboxes";
import { defaultEnabledGroups } from "../editor/profileGroups";
import { PRESET_APPLY_BATCH_MAX, chunked } from "../library/meta";

interface Props {
  readonly imageIds: ReadonlyArray<string>;
  readonly onClose: () => void;
  /** `appliedIds` = Bilder, deren Bearbeitungsstand jetzt das Preset traegt
   *  (bei Teilerfolg nur die erfolgreichen Teile); `remainingIds` = Bilder
   *  der fehlgeschlagenen Teile (leer bei vollem Erfolg). Bei Teilerfolg
   *  bleibt der Dialog offen — der Aufrufer soll den Rest als neue Auswahl
   *  hereingeben, damit „Anwenden" genau ihn erneut versucht. */
  readonly onApplied: (
    applied: number,
    total: number,
    appliedIds: string[],
    remainingIds: string[],
  ) => void;
}

export default function BatchApplyModal({ imageIds, onClose, onApplied }: Props) {
  const api = useApi();
  const [presets, setPresets] = useState<Preset[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [enabled, setEnabled] = useState<Set<string>>(() => defaultEnabledGroups());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const load = useCallback(async () => {
    try {
      const list = await api.listPresets();
      if (mountedRef.current) setPresets(list);
    } catch (err) {
      if (mountedRef.current) {
        setError(err instanceof Error ? err.message : "Presets laden fehlgeschlagen");
      }
    }
  }, [api]);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void load();
  }, [load]);

  const toggleGroup = (key: string) =>
    setEnabled((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });

  const onApply = async () => {
    if (!selectedId) return;
    setBusy(true);
    setError(null);
    // Backend nimmt max. 200 Bilder pro Aufruf (all-or-nothing je Teil).
    let applied = 0;
    const appliedIds: string[] = [];
    try {
      for (const part of chunked(imageIds, PRESET_APPLY_BATCH_MAX)) {
        const res = await api.applyPresetBatch(selectedId, {
          imageIds: part,
          groups: [...enabled],
        });
        applied += res.applied;
        appliedIds.push(...part);
      }
      if (!mountedRef.current) return;
      onApplied(applied, imageIds.length, appliedIds, []);
      onClose();
    } catch (err) {
      if (!mountedRef.current) return;
      const reason = err instanceof Error ? err.message : "Anwenden fehlgeschlagen";
      if (appliedIds.length > 0) {
        const done = new Set(appliedIds);
        onApplied(
          applied,
          imageIds.length,
          appliedIds,
          imageIds.filter((id) => !done.has(id)),
        );
        setError(`${applied} von ${imageIds.length} angewendet – Rest fehlgeschlagen: ${reason}`);
      } else {
        setError(reason);
      }
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  };

  return (
    <Modal
      onClose={onClose}
      testId="batch-apply-modal"
      labelledBy="batch-apply-title"
      backdropClassName="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
      cardClassName="w-full max-w-[380px] max-h-[80vh] flex flex-col bg-stone-900 border border-stone-700 text-sm"
    >
        <div id="batch-apply-title" className="px-4 py-3 border-b border-stone-800 text-stone-200">
          Preset auf {imageIds.length}{" "}
          {imageIds.length === 1 ? "Bild" : "Bilder"} anwenden
        </div>
        <div className="flex-1 overflow-y-auto px-4 py-3 space-y-3">
          {error && (
            <p data-testid="batch-error" role="alert" className="text-red-400 text-xs">
              {error}
            </p>
          )}
          <label htmlFor="batch-preset-select" className="sr-only">
            Preset
          </label>
          <select
            id="batch-preset-select"
            data-testid="batch-preset-select"
            value={selectedId ?? ""}
            onChange={(e) => setSelectedId(e.target.value || null)}
            className="w-full bg-stone-950 border border-stone-700 px-2 py-1 text-stone-200"
          >
            <option value="">Preset wählen …</option>
            {presets.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
          {selectedId && <StepCheckboxes enabled={enabled} onToggle={toggleGroup} />}
        </div>
        <div className="px-4 py-3 border-t border-stone-800 flex justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            className="text-xs text-stone-400 hover:text-stone-200"
          >
            Abbrechen
          </button>
          <button
            type="button"
            data-testid="batch-apply-confirm"
            onClick={() => void onApply()}
            disabled={busy || !selectedId || enabled.size === 0 || imageIds.length === 0}
            className="px-3 py-1 text-[10px] uppercase tracking-[0.2em] bg-amber-200/20 border border-amber-300 text-amber-200 hover:bg-amber-200/30 disabled:opacity-40"
          >
            Anwenden
          </button>
        </div>
    </Modal>
  );
}
