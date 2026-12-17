-- Migration 2 (N7): Spec N7 "Datenmodell", Abweichung (Plan Task 10): batch_undo_items.prev_hash und
-- new_sidecar_sha256 als BLOB(32) wie edits.edit_hash; presets.id mit AUTOINCREMENT wie N6 A66 (nie
-- wiederverwendet, Fix-Runde Task 10); pending_deletes (Fix-Runde Task 11) und provisional_sidecars
-- (Abschluss-Review R2 catalog 2) zusaetzlich.
CREATE TABLE presets (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  name         TEXT    NOT NULL UNIQUE,          -- getrimmt, 1..80 Zeichen, exakter Vergleich (BINARY)
  body         TEXT    NOT NULL,                 -- JSON {adjustments, masks, geometry}, camelCase
  body_version INTEGER NOT NULL DEFAULT 1,       -- Format des body; 1 = lumenProfile 1 ohne name
  origin       TEXT    NOT NULL CHECK (origin IN ('own','default','yaml','marketplace')),
  builtin_key  TEXT    UNIQUE,                   -- nur origin='default', z. B. 'portrait'
  remote_id    TEXT,                             -- N9 (Marketplace), N7 schreibt NULL
  genre        TEXT,                             -- N9, NULL
  description  TEXT,                             -- N9, NULL
  created_at   INTEGER NOT NULL,                 -- ms seit Epoche, UTC
  updated_at   INTEGER NOT NULL
);
CREATE TABLE preset_builtin_tombstones (builtin_key TEXT PRIMARY KEY, deleted_at INTEGER NOT NULL);
-- catalog_meta (N6): 'presets.defaults_version' = hoechste angelegte Default-Version

CREATE TABLE batch_undo (                      -- hoechstens eine Zeile: letzte Preset-Anwendung (O3 = b)
  id           INTEGER PRIMARY KEY CHECK (id = 1),
  preset_name  TEXT    NOT NULL,
  image_count  INTEGER NOT NULL,
  created_at   INTEGER NOT NULL
);
CREATE TABLE batch_undo_items (
  image_id      INTEGER PRIMARY KEY REFERENCES images(id) ON DELETE CASCADE,
  prev_state    TEXT,                          -- state_json vor dem Batch, NULL = kein Edit
  prev_hash     BLOB CHECK (prev_hash IS NULL OR length(prev_hash) = 32), -- edit_hash vor dem Batch
  prev_prov     INTEGER,                       -- provisional vor dem Batch
  new_revision  INTEGER NOT NULL,              -- Revision nach dem Batch (Gueltigkeitspruefung)
  new_sidecar_sha256 BLOB CHECK (new_sidecar_sha256 IS NULL OR length(new_sidecar_sha256) = 32)
                                               -- vom Batch geschriebene .lumen (nach dem Schreiben)
);
CREATE TABLE pending_deletes (                 -- N7 Task 11: vom Batch geschriebene .lumen nach Rueckgaengig loeschen
  image_id   INTEGER PRIMARY KEY REFERENCES images(id) ON DELETE CASCADE,
  sha256     BLOB NOT NULL CHECK (length(sha256) = 32), -- nur loeschen (und nie uebernehmen), solange die Datei diese SHA-256 hat
  created_at INTEGER NOT NULL
);
CREATE TABLE provisional_sidecars (            -- Abschluss-Review R2 catalog 2: Fingerabdruck der zuletzt vorlaeufig uebernommenen .lumen
  image_id       INTEGER PRIMARY KEY REFERENCES images(id) ON DELETE CASCADE,
  sidecar_sha256 BLOB NOT NULL CHECK (length(sidecar_sha256) = 32), -- SHA-256 der uebernommenen Datei
  fingerprint    BLOB NOT NULL CHECK (length(fingerprint) = 32)     -- ihr image.fingerprint (Urteil nach dem Hash, auch nach Batch + Rueckgaengig)
);
