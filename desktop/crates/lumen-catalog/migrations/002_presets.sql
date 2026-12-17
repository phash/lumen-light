-- Migration 2 (N7): Spec N7 "Datenmodell", Abweichung (Plan Task 10): batch_undo_items.prev_hash und
-- new_sidecar_sha256 als BLOB(32) wie edits.edit_hash; presets.id mit AUTOINCREMENT wie N6 A66 (nie
-- wiederverwendet, Fix-Runde Task 10); pending_deletes (Fix-Runde Task 11), provisional_sidecars
-- (Abschluss-Review R2 catalog 2), removed_pending_deletes mit zwei Triggern (Abschluss-Review
-- Nachlauf catalog 3) sowie edit_revision_floor mit Trigger (Abschluss-Review Nachlauf app-data 1)
-- zusaetzlich. Abschluss-Review Nachlauf 2 catalog: pending_deletes je (Bild, SHA-256) statt je Bild,
-- removed_pending_deletes mit SHA-256 im Schluessel und removed_at (Verfall).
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
  image_id   INTEGER NOT NULL REFERENCES images(id) ON DELETE CASCADE,
  sha256     BLOB NOT NULL CHECK (length(sha256) = 32), -- nur loeschen (und nie uebernehmen), solange die Datei diese SHA-256 hat
  created_at INTEGER NOT NULL,
  PRIMARY KEY (image_id, sha256)               -- je Datei eine Vormerkung: eine neue verdraengt keine aeltere (Nachlauf 2 catalog 3)
);
CREATE TABLE provisional_sidecars (            -- Abschluss-Review R2 catalog 2: Fingerabdruck der zuletzt vorlaeufig uebernommenen .lumen
  image_id       INTEGER PRIMARY KEY REFERENCES images(id) ON DELETE CASCADE,
  sidecar_sha256 BLOB NOT NULL CHECK (length(sidecar_sha256) = 32), -- SHA-256 der uebernommenen Datei
  fingerprint    BLOB NOT NULL CHECK (length(fingerprint) = 32)     -- ihr image.fingerprint (Urteil nach dem Hash, auch nach Batch + Rueckgaengig)
);
CREATE TABLE removed_pending_deletes (         -- Abschluss-Review Nachlauf catalog 3: pending_deletes entfernter Bilder, nach Ort statt Bild-ID
  volume_id  INTEGER NOT NULL REFERENCES volumes(id) ON DELETE CASCADE,
  rel_path   TEXT    NOT NULL,                 -- Ordner wie folders.rel_path
  file_name  TEXT    NOT NULL,                 -- Foto wie images.file_name
  sha256     BLOB    NOT NULL CHECK (length(sha256) = 32),
  created_at INTEGER NOT NULL,
  removed_at INTEGER NOT NULL,                 -- ms UTC beim Entfernen; verfaellt nach pending::REMOVED_DELETE_TTL_MS
  PRIMARY KEY (volume_id, rel_path, file_name, sha256)
);
-- "Entfernen" (O2 = a, auch Ordner) nimmt eine offene Loeschvormerkung mit, statt sie per Kaskade zu verlieren:
-- sonst uebernaehme ein neuer Import des Fotos die rueckgaengig gemachte Batch-Datei.
CREATE TRIGGER images_keep_pending_delete BEFORE DELETE ON images
WHEN EXISTS (SELECT 1 FROM pending_deletes WHERE image_id = OLD.id)
BEGIN
  INSERT OR REPLACE INTO removed_pending_deletes (volume_id, rel_path, file_name, sha256, created_at,
      removed_at)
    SELECT f.volume_id, f.rel_path, OLD.file_name, d.sha256, d.created_at,
      CAST((julianday('now') - 2440587.5) * 86400000.0 AS INTEGER)
    FROM pending_deletes d JOIN folders f ON f.id = OLD.folder_id WHERE d.image_id = OLD.id;
END;
-- Neues Bild an demselben Ort: die Vormerkung gehoert wieder einem Bild (Neuversuch, Sperre im Abgleich).
-- Anderer Ort (Ordner verschoben/umbenannt, Datei wanderte mit): pending::delete_pending_or_adopt findet sie
-- ueber die SHA-256 der Datei (Nachlauf 2 catalog 1).
CREATE TRIGGER images_adopt_pending_delete AFTER INSERT ON images
WHEN EXISTS (SELECT 1 FROM removed_pending_deletes)
BEGIN
  INSERT OR REPLACE INTO pending_deletes (image_id, sha256, created_at)
    SELECT NEW.id, r.sha256, r.created_at
    FROM removed_pending_deletes r JOIN folders f ON f.id = NEW.folder_id
    WHERE r.volume_id = f.volume_id AND r.rel_path = f.rel_path AND r.file_name = NEW.file_name;
  DELETE FROM removed_pending_deletes
    WHERE file_name = NEW.file_name
      AND (volume_id, rel_path) = (SELECT volume_id, rel_path FROM folders WHERE id = NEW.folder_id);
END;
-- Abschluss-Review Nachlauf app-data 1: Revisionen je Bild monoton, auch ueber eine geloeschte edits-Zeile
-- hinweg (Rueckgaengig auf "kein Edit", verworfener vorlaeufiger Stand). Eine neue Zeile beginnt bei
-- revision + 1 statt wieder bei 1; sonst hielte eine ruhende Editor-Sitzung den neuen Stand fuer ihren
-- alten (ABA) und ueberschriebe ihn mit derselben erwarteten Revision. "0" = keine Zeile bleibt.
CREATE TABLE edit_revision_floor (
  image_id INTEGER PRIMARY KEY REFERENCES images(id) ON DELETE CASCADE,
  revision INTEGER NOT NULL                    -- hoechste Revision einer geloeschten edits-Zeile
);
-- Beim Entfernen des Bildes (Kaskade) ist die images-Zeile schon weg: dann keine Untergrenze.
CREATE TRIGGER edits_keep_revision AFTER DELETE ON edits
WHEN EXISTS (SELECT 1 FROM images WHERE id = OLD.image_id)
BEGIN
  INSERT INTO edit_revision_floor (image_id, revision) VALUES (OLD.image_id, OLD.revision)
    ON CONFLICT (image_id) DO UPDATE SET revision = max(revision, excluded.revision);
END;
