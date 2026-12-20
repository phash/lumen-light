-- Migration 4 (N11): Urteil des Schaerfe-Checks je Bild (Spec N11 „Schärfe prüfen“). Gueltig ist ein
-- Urteil nur mit sharp_version = SHARPNESS_VERDICT_VERSION fuer dieselbe Datei: haben Urteil und Bild
-- einen Inhalts-Hash, zaehlt nur dessen Gleichheit, sonst sharp_size/sharp_mtime_ns = size/mtime_ns
-- (Regel in lumen-catalog query.rs `sharp_valid_sql`, gleich `lumen_core::library::sharpness::sharpness_state`).
ALTER TABLE images ADD COLUMN sharp_verdict TEXT
  CHECK (sharp_verdict IS NULL OR sharp_verdict IN ('sharp','unsharp','unknown'));  -- NULL = nie gemessen
ALTER TABLE images ADD COLUMN sharp_version INTEGER;   -- Messversion der Urteilsregel
ALTER TABLE images ADD COLUMN sharp_size INTEGER;      -- images.size zur Messzeit
ALTER TABLE images ADD COLUMN sharp_mtime_ns INTEGER;  -- images.mtime_ns zur Messzeit
ALTER TABLE images ADD COLUMN sharp_sha256 BLOB
  CHECK (sharp_sha256 IS NULL OR length(sharp_sha256) = 32);                        -- content_sha256 zur Messzeit
ALTER TABLE images ADD COLUMN sharp_at INTEGER;        -- ms UTC, Zeitpunkt des Urteils
