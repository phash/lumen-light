/**
 * H2b/Review 2026-11: optimistische Meta-Aenderungen (Sterne, Label,
 * Markierung) ohne Drift zwischen Anzeige und Server.
 *
 * - Pro Bild laufen PATCHes nacheinander (Kette wie bei putImageEdit): der
 *   Server sieht die Aenderungen in Eingabe-Reihenfolge, die Antwort der
 *   juengsten abgeschlossenen ist damit der echte Server-Stand.
 * - Pro Bild UND Feld zaehlt nur die juengste Eingabe: eine Antwort
 *   uebernimmt nur Felder, fuer die keine neuere Eingabe aussteht; ein Fehler
 *   setzt nur die Felder des fehlgeschlagenen Patches zurueck.
 * - Neu geladene Listen: laufende Eingaben bleiben sichtbar; eine Liste, die
 *   vor dem Abschluss eines PATCH angefragt wurde, ueberschreibt dessen
 *   Ergebnis nicht.
 *
 * Kein React: `update` ist der setState-Updater der Bibliothek.
 */
import type { Image, ImageMetaPatch } from "../api/client";
import { metaOf, type ImageMeta } from "./meta";

type Field = keyof ImageMeta;
const FIELDS: readonly Field[] = ["rating", "colorLabel", "flag"];

interface PendingEntry {
  readonly seq: number;
  readonly value: ImageMeta[Field];
}

export type MetaSender = (ids: readonly string[], patch: ImageMetaPatch) => Promise<Image[]>;

export interface MetaSync {
  /** Optimistisch anwenden, eingereiht senden; loest nie ab (Fehler gehen
   *  an `onError`). */
  change(
    ids: readonly string[],
    patch: ImageMetaPatch,
    send: MetaSender,
    onError: (err: unknown) => void,
  ): Promise<void>;
  /** Marke vor dem Anfragen einer Liste (fuer `reconcile`). */
  listToken(): number;
  /** Frisch geladene Liste mit bestaetigtem und laufendem Stand abgleichen. */
  reconcile(list: readonly Image[], token: number): Image[];
}

function patchFields(patch: ImageMetaPatch): Field[] {
  return FIELDS.filter((f) => f in patch);
}

function pick(meta: ImageMeta, fields: readonly Field[]): Partial<ImageMeta> {
  return Object.fromEntries(fields.map((f) => [f, meta[f]]));
}

export function createMetaSync(update: (fn: (prev: Image[]) => Image[]) => void): MetaSync {
  /** Letzter vom Server bestaetigter Stand pro Bild. */
  const confirmed = new Map<string, ImageMeta>();
  /** Juengste ausstehende Eingabe pro Bild und Feld. */
  const pending = new Map<string, Map<Field, PendingEntry>>();
  /** Ende der PATCH-Kette pro Bild. */
  const tails = new Map<string, Promise<void>>();
  /** Zeitpunkt (Zaehler) des letzten bestaetigten PATCH pro Bild. */
  const settledAt = new Map<string, number>();
  let seqCounter = 0;
  let settleCounter = 0;

  const patchImages = (values: ReadonlyMap<string, Partial<ImageMeta>>) => {
    if (values.size === 0) return;
    update((prev) =>
      prev.map((img) => {
        const v = values.get(img.id);
        return v ? { ...img, ...v } : img;
      }),
    );
  };

  const onSuccess = (seq: number, ids: readonly string[], updated: readonly Image[]) => {
    const byId = new Map(updated.map((u) => [u.id, metaOf(u)]));
    const values = new Map<string, Partial<ImageMeta>>();
    for (const id of ids) {
      const meta = byId.get(id);
      const p = pending.get(id);
      const take: Field[] = [];
      for (const f of FIELDS) {
        const entry = p?.get(f);
        // Neuere Eingabe fuer dieses Feld steht aus -> deren Wert bleibt.
        if (entry && entry.seq !== seq) continue;
        if (entry) p?.delete(f);
        take.push(f);
      }
      if (p && p.size === 0) pending.delete(id);
      if (!meta) continue;
      confirmed.set(id, meta);
      settledAt.set(id, ++settleCounter);
      values.set(id, pick(meta, take));
    }
    patchImages(values);
  };

  const onFailure = (seq: number, ids: readonly string[], fields: readonly Field[]) => {
    const values = new Map<string, Partial<ImageMeta>>();
    for (const id of ids) {
      const p = pending.get(id);
      const old = confirmed.get(id);
      const revert: Field[] = [];
      for (const f of fields) {
        if (p?.get(f)?.seq !== seq) continue;
        p.delete(f);
        revert.push(f);
      }
      if (p && p.size === 0) pending.delete(id);
      if (old && revert.length > 0) values.set(id, pick(old, revert));
    }
    patchImages(values);
  };

  return {
    change(ids, patch, send, onError) {
      const seq = ++seqCounter;
      const fields = patchFields(patch);
      const idSet = new Set(ids);
      for (const id of ids) {
        const p = pending.get(id) ?? new Map<Field, PendingEntry>();
        for (const f of fields) {
          const value = patch[f];
          if (value !== undefined) p.set(f, { seq, value });
        }
        pending.set(id, p);
      }
      update((prev) => prev.map((img) => (idSet.has(img.id) ? { ...img, ...patch } : img)));

      const prior = Promise.all(ids.map((id) => tails.get(id) ?? Promise.resolve()));
      const run = prior
        .then(() => send(ids, patch))
        .then(
          (updated) => onSuccess(seq, ids, updated),
          (err: unknown) => {
            onFailure(seq, ids, fields);
            onError(err);
          },
        );
      for (const id of ids) tails.set(id, run);
      return run.then(() => {
        for (const id of ids) if (tails.get(id) === run) tails.delete(id);
      });
    },

    listToken: () => settleCounter,

    reconcile(list, token) {
      return list.map((img) => {
        let meta = metaOf(img);
        const known = confirmed.get(img.id);
        // Liste wurde vor dem letzten bestaetigten PATCH angefragt -> alt.
        if (known && (settledAt.get(img.id) ?? 0) > token) meta = known;
        else confirmed.set(img.id, meta);
        const p = pending.get(img.id);
        const running = p
          ? (Object.fromEntries([...p].map(([f, e]) => [f, e.value])) as Partial<ImageMeta>)
          : {};
        return { ...img, ...meta, ...running };
      });
    },
  };
}
