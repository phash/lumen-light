import { Link } from "react-router-dom";

import { modKeyLabel } from "./platform";

/**
 * Editor-Toolbar: drei Button-Gruppen am unteren Bildrand.
 *
 *   Gruppe 1: View-Aktionen (Bypass, Crop, Auto-Tone, Auto-WB,
 *             Compare, WB-Picker, Reset-View, Undo/Redo)
 *   Gruppe 2: Mask-Aktionen (+Verlauf, +Radial)
 *   Gruppe 3: Hilfe/Presets/Marketplace/Export
 *
 * Stateless: alle Werte und Callbacks kommen vom Editor (Parent).
 */

interface Props {
  // View
  readonly bypass: boolean;
  readonly onBypassDown: () => void;
  readonly onBypassUp: () => void;
  readonly cropMode: boolean;
  readonly onToggleCrop: () => void;
  readonly onAutoTone: () => void;
  readonly onAutoWb: () => void;
  readonly compareActive: boolean;
  readonly onToggleCompare: () => void;
  readonly wbPickerActive: boolean;
  readonly onToggleWbPicker: () => void;
  readonly zoom: number;
  readonly canResetView: boolean;
  readonly onResetView: () => void;
  readonly canUndo: boolean;
  readonly onUndo: () => void;
  readonly canRedo: boolean;
  readonly onRedo: () => void;

  // Masken
  readonly canAddLinear: boolean;
  readonly onAddLinear: () => void;
  readonly canAddRadial: boolean;
  readonly onAddRadial: () => void;

  // Action
  readonly onShowHelp: () => void;
  readonly onShowPresets: () => void;
  readonly onExport: () => void;
  /** Bibliotheksbild, zu dem der Marketplace nach „Anwenden" zurueckkehrt. */
  readonly marketplaceReturnImageId?: string | null;
}

export default function EditorToolbar({
  bypass,
  onBypassDown,
  onBypassUp,
  cropMode,
  onToggleCrop,
  onAutoTone,
  onAutoWb,
  compareActive,
  onToggleCompare,
  wbPickerActive,
  onToggleWbPicker,
  zoom,
  canResetView,
  onResetView,
  canUndo,
  onUndo,
  canRedo,
  onRedo,
  canAddLinear,
  onAddLinear,
  canAddRadial,
  onAddRadial,
  onShowHelp,
  onShowPresets,
  onExport,
  marketplaceReturnImageId = null,
}: Props) {
  const mod = modKeyLabel();
  // Bypass per Tastatur: Space/Enter gedrueckt halten zeigt das Original.
  const onBypassKeyDown = (e: React.KeyboardEvent<HTMLButtonElement>) => {
    if (e.key !== " " && e.key !== "Enter") return;
    e.preventDefault();
    if (!e.repeat) onBypassDown();
  };
  const onBypassKeyUp = (e: React.KeyboardEvent<HTMLButtonElement>) => {
    if (e.key !== " " && e.key !== "Enter") return;
    e.preventDefault();
    onBypassUp();
  };

  return (
    <div className="absolute bottom-2 left-2 right-2 sm:bottom-6 sm:left-6 sm:right-6 flex flex-wrap justify-between items-end gap-2 sm:gap-3 pointer-events-none">
      {/* Gruppe 1: View */}
      <div className="flex flex-wrap gap-1 pointer-events-auto bg-stone-900/80 backdrop-blur border border-stone-700 p-1 rounded">
        <button
          type="button"
          data-testid="editor-bypass"
          onPointerDown={onBypassDown}
          onPointerUp={onBypassUp}
          onPointerLeave={onBypassUp}
          onKeyDown={onBypassKeyDown}
          onKeyUp={onBypassKeyUp}
          onBlur={() => {
            if (bypass) onBypassUp();
          }}
          aria-pressed={bypass}
          className={`px-2.5 py-1 text-[10px] uppercase tracking-[0.18em] ${
            bypass ? "bg-amber-200/20 text-amber-200" : "text-stone-300 hover:text-amber-200"
          }`}
          title={"Drücken & halten zeigt Original (Leertaste halten oder Shortcut: \\)"}
          aria-label="Original anzeigen (halten)"
        >
          <svg className="w-4 h-4 inline-block" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M2 12s3-7 10-7 10 7 10 7-3 7-10 7-10-7-10-7z" />
            <circle cx="12" cy="12" r="3" />
          </svg>
        </button>
        <button
          type="button"
          data-testid="editor-crop-toggle"
          onClick={onToggleCrop}
          aria-pressed={cropMode}
          className={`px-2.5 py-1 text-[10px] uppercase tracking-[0.18em] ${
            cropMode ? "bg-amber-200/20 text-amber-200" : "text-stone-300 hover:text-amber-200"
          }`}
          title="Beschneiden (R)"
        >
          {cropMode ? "Crop fertig" : "Beschneiden"}
        </button>
        <button
          type="button"
          data-testid="editor-auto-tone"
          onClick={onAutoTone}
          className="px-2.5 py-1 text-[10px] uppercase tracking-[0.18em] text-stone-300 hover:text-amber-200"
          title="Automatisch Belichtung+Kontrast aus Histogramm setzen"
        >
          Auto-Ton
        </button>
        <button
          type="button"
          data-testid="editor-auto-wb"
          onClick={onAutoWb}
          className="px-2.5 py-1 text-[10px] uppercase tracking-[0.18em] text-stone-300 hover:text-amber-200"
          title="Auto-Weißabgleich (Gray-World)"
        >
          Auto-WB
        </button>
        <button
          type="button"
          data-testid="editor-compare-toggle"
          onClick={onToggleCompare}
          aria-pressed={compareActive}
          className={`px-2.5 py-1 text-[10px] uppercase tracking-[0.18em] ${
            compareActive ? "bg-amber-200/20 text-amber-200" : "text-stone-300 hover:text-amber-200"
          }`}
          title="Vorher/Nachher-Split-Compare ein/aus"
        >
          Vorher/Nachher
        </button>
        <button
          type="button"
          data-testid="editor-wb-picker"
          onClick={(e) => {
            e.stopPropagation();
            onToggleWbPicker();
          }}
          aria-pressed={wbPickerActive}
          className={`px-2.5 py-1 text-[10px] uppercase tracking-[0.18em] ${
            wbPickerActive ? "bg-amber-200/20 text-amber-200" : "text-stone-300 hover:text-amber-200"
          }`}
          title="Klick auf neutralen Bildbereich setzt Weißabgleich"
        >
          WB-Picker
        </button>
        <button
          type="button"
          data-testid="editor-reset-view"
          onClick={onResetView}
          disabled={!canResetView}
          className="px-2.5 py-1 text-[10px] uppercase tracking-[0.18em] text-stone-300 hover:text-amber-200 disabled:opacity-40 disabled:cursor-not-allowed"
          title="Zoom + Pan zurücksetzen"
        >
          {Math.round(zoom * 100)}%
        </button>
        <button
          type="button"
          data-testid="editor-undo"
          onClick={onUndo}
          disabled={!canUndo}
          className="px-2.5 py-1 text-[10px] uppercase tracking-[0.18em] text-stone-300 hover:text-amber-200 disabled:opacity-40 disabled:cursor-not-allowed"
          title={`Rückgängig (${mod}+Z)`}
          aria-label="Rückgängig"
        >
          ↶
        </button>
        <button
          type="button"
          data-testid="editor-redo"
          onClick={onRedo}
          disabled={!canRedo}
          className="px-2.5 py-1 text-[10px] uppercase tracking-[0.18em] text-stone-300 hover:text-amber-200 disabled:opacity-40 disabled:cursor-not-allowed"
          title={`Wiederherstellen (${mod}+Shift+Z)`}
          aria-label="Wiederherstellen"
        >
          ↷
        </button>
      </div>

      {/* Gruppe 2: Masken */}
      <div className="flex flex-wrap gap-1 pointer-events-auto bg-stone-900/80 backdrop-blur border border-stone-700 p-1 rounded">
        <button
          type="button"
          data-testid="editor-linear-mask-toggle"
          disabled={!canAddLinear}
          onClick={onAddLinear}
          className="px-2.5 py-1 text-[10px] uppercase tracking-[0.18em] text-stone-300 hover:text-amber-200 disabled:opacity-40 disabled:cursor-not-allowed"
          title="Linearen Verlaufsfilter hinzufügen"
        >
          + Verlauf
        </button>
        <button
          type="button"
          data-testid="editor-radial-mask-toggle"
          disabled={!canAddRadial}
          onClick={onAddRadial}
          className="px-2.5 py-1 text-[10px] uppercase tracking-[0.18em] text-stone-300 hover:text-amber-200 disabled:opacity-40 disabled:cursor-not-allowed"
          title="Elliptische Radialmaske hinzufügen"
        >
          + Radial
        </button>
      </div>

      {/* Gruppe 3: Action */}
      <div className="flex flex-wrap gap-1 pointer-events-auto">
        <button
          type="button"
          data-testid="editor-help"
          onClick={onShowHelp}
          className="w-9 h-9 text-base bg-stone-900/80 backdrop-blur border border-stone-700 hover:border-amber-300/40 text-stone-300"
          title="Tastenkürzel anzeigen (?)"
          aria-label="Hilfe / Tastenkürzel"
        >
          ?
        </button>
        <button
          type="button"
          data-testid="editor-presets"
          onClick={onShowPresets}
          className="px-3 py-1.5 text-[10px] uppercase tracking-[0.2em] bg-stone-900/80 backdrop-blur border border-stone-700 hover:border-amber-300/40 text-stone-300"
          title="Presets verwalten (P)"
        >
          Presets
        </button>
        <Link
          to="/marketplace"
          // Marketplace-„Anwenden" kehrt zu diesem Bild zurueck.
          state={marketplaceReturnImageId ? { returnImageId: marketplaceReturnImageId } : undefined}
          data-testid="editor-marketplace-link"
          className="px-3 py-1.5 text-[10px] uppercase tracking-[0.2em] bg-stone-900/80 backdrop-blur border border-stone-700 hover:border-amber-300/40 text-stone-300"
          title="Community-Presets durchstöbern"
        >
          Marketplace
        </Link>
        <button
          type="button"
          data-testid="editor-export"
          onClick={onExport}
          className="px-3 py-1.5 text-[10px] uppercase tracking-[0.2em] bg-amber-200/15 backdrop-blur border border-amber-300/50 hover:border-amber-300 text-amber-200"
          title={`Exportieren (${mod}+E)`}
        >
          Exportieren
        </button>
      </div>
    </div>
  );
}
