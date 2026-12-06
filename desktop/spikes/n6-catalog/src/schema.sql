-- Entwurf 001_init.sql aus der N6-Spec (Abschnitt „Schema“), unveraendert kopiert.
CREATE TABLE catalog_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- Schluessel: catalog_uuid (zufaellig, 32 hex), created_at, created_by (writer), clean_shutdown
-- Name catalog_meta wie in der N7-Spec (A71)

-- Alle Ids mit AUTOINCREMENT: nie wiederverwendet (folder:<id> in settings, Ereignisse,
-- Plugins; A66)
CREATE TABLE volumes (
  id              INTEGER PRIMARY KEY AUTOINCREMENT,
  kind            TEXT NOT NULL CHECK (kind IN ('fixed','removable','network')),
  identity        TEXT NOT NULL UNIQUE,  -- 'uuid:<fs-uuid>:<mount-root>' | 'win:<volume-guid>' | 'net:<quelle>' | 'path:<einhaengepunkt>' (A41)
  is_card         INTEGER NOT NULL DEFAULT 0, -- DCIM/ in der Wurzel: nie schreiben (A47)
  case_insensitive INTEGER NOT NULL DEFAULT 0, -- Windows, vfat/exfat/ntfs-Mounts unter Linux (A58)
  label           TEXT,
  last_mount_path TEXT NOT NULL,          -- zuletzt gesehener Einhaengepunkt bzw. Laufwerkswurzel
  last_seen_at    INTEGER NOT NULL        -- ms UTC
);

CREATE TABLE folders (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  volume_id    INTEGER NOT NULL REFERENCES volumes(id),
  rel_path     TEXT NOT NULL,             -- '/'-getrennt relativ zur Volume-Wurzel, '' = Wurzel
  parent_id    INTEGER REFERENCES folders(id) ON DELETE CASCADE,
  is_root      INTEGER NOT NULL DEFAULT 0,-- vom Nutzer hinzugefuegt (Import-Wurzel)
  last_scan_at INTEGER,
  UNIQUE (volume_id, rel_path)
);

CREATE TABLE imports (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  kind        TEXT NOT NULL CHECK (kind IN ('reference','card')),
  source      TEXT NOT NULL,              -- Ordnerpfad bzw. Kartenlabel + Wurzel
  started_at  INTEGER NOT NULL,
  finished_at INTEGER,
  added       INTEGER NOT NULL DEFAULT 0,
  skipped     INTEGER NOT NULL DEFAULT 0,
  failed      INTEGER NOT NULL DEFAULT 0,
  cancelled   INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE images (
  id             INTEGER PRIMARY KEY AUTOINCREMENT,
  folder_id      INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
  file_name      TEXT NOT NULL,
  name_key       BLOB NOT NULL,           -- natural_key(file_name), A49
  source_name    TEXT,                    -- Name auf der Karte (nur Kamera-Import), A46
  size           INTEGER NOT NULL,
  mtime_ns       INTEGER NOT NULL,
  content_sha256 BLOB CHECK (content_sha256 IS NULL OR length(content_sha256) = 32),
  hash_state     TEXT NOT NULL DEFAULT 'pending' CHECK (hash_state IN ('pending','done','failed')),
  format         TEXT,                    -- 'raw:nef' … | 'jpeg' | 'png' | 'tiff' | 'unknown'
  compression    TEXT,                    -- RawCompression-Wire-Name oder NULL (Plugin-Spec Anhang)
  width          INTEGER, height INTEGER, -- nach Orientierung
  orientation    INTEGER,
  captured_at    INTEGER,                 -- Kamerazeit ohne Zone, Sekunden (wie RawMeta.captured_at)
  sort_time      INTEGER NOT NULL,        -- captured_at, sonst mtime in Ortszeit (A8)
  make TEXT, model TEXT, lens TEXT,
  focal_len      REAL, iso INTEGER, f_number REAL,
  exposure_time  TEXT,                    -- '1/250', '2.5'
  meta_state     TEXT NOT NULL DEFAULT 'pending' CHECK (meta_state IN ('pending','done','failed')),
  rating         INTEGER NOT NULL DEFAULT 0 CHECK (rating BETWEEN 0 AND 5),
  color_label    TEXT CHECK (color_label IN ('red','yellow','green','blue','purple')),
  flag           TEXT NOT NULL DEFAULT 'none' CHECK (flag IN ('none','pick','reject')),
  missing        INTEGER NOT NULL DEFAULT 0,
  imported_at    INTEGER NOT NULL,
  import_id      INTEGER REFERENCES imports(id) ON DELETE SET NULL,
  meta_changed_at INTEGER,                -- letzte Bewertungs-/Label-/Markierungsaenderung, ms UTC
  xmp_name       TEXT,                    -- gefundene XMP-Datei ('DSC_0001.xmp' bzw. '.NEF.xmp')
  xmp_mtime_ns   INTEGER,
  sidecar_state  TEXT NOT NULL DEFAULT 'none'
                 CHECK (sidecar_state IN ('none','ok','newer','corrupt','unreadable','mismatch')),
  UNIQUE (folder_id, file_name)
);
CREATE INDEX ix_images_sort        ON images (sort_time, id);
CREATE INDEX ix_images_rating      ON images (rating, sort_time);
CREATE INDEX ix_images_folder_rat  ON images (folder_id, rating);
CREATE INDEX ix_images_label       ON images (color_label);
CREATE INDEX ix_images_flag        ON images (flag);
CREATE INDEX ix_images_hash        ON images (content_sha256);
CREATE INDEX ix_images_name       ON images (name_key, id);
CREATE INDEX ix_images_size        ON images (size);   -- Duplikat-Kandidaten, Namensvergleich in Rust (A46, A58)
CREATE INDEX ix_images_import      ON images (import_id);

CREATE TABLE edits (
  image_id         INTEGER PRIMARY KEY REFERENCES images(id) ON DELETE CASCADE,
  state_json       TEXT NOT NULL,         -- ImageEditState, camelCase, = .lumen editState
  edit_hash        BLOB NOT NULL,         -- SHA-256 des kanonischen JSON (A13)
  revision         INTEGER NOT NULL,      -- ohne Default; erste Zeile = 1, „0“ = keine Zeile (Web-Semantik, A71)
  updated_at       INTEGER NOT NULL,      -- ms UTC
  provisional      INTEGER NOT NULL DEFAULT 0, -- aus .lumen, Fingerabdruck noch nicht geprueft
  sidecar_saved_at TEXT,                  -- savedAt der zuletzt gelesenen/geschriebenen .lumen
  sidecar_len      INTEGER,
  sidecar_mtime_ns INTEGER,
  sidecar_sha256   BLOB
);

CREATE TABLE pending_writes (
  image_id   INTEGER NOT NULL REFERENCES images(id) ON DELETE CASCADE,
  kind       TEXT NOT NULL CHECK (kind IN ('sidecar','xmp')),
  created_at INTEGER NOT NULL,
  attempts   INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (image_id, kind)
);

CREATE TABLE plugin_meta (               -- Plugin-Spec §10; N6 legt nur an
  image_id  INTEGER NOT NULL REFERENCES images(id) ON DELETE CASCADE,
  plugin_id TEXT NOT NULL,
  key       TEXT NOT NULL,
  value     TEXT NOT NULL CHECK (length(value) <= 4096),
  PRIMARY KEY (image_id, plugin_id, key)
);
