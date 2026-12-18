-- Migration 3 (N9): Herkunft heruntergeladener bzw. veroeffentlichter Presets (Spec N9 „Katalog“).
-- remote_id/genre/description stammen aus 002. remote_id = Server-ID: bei origin = 'marketplace' das
-- heruntergeladene Preset (hoechstens eines je Server-ID, M7.4), bei 'own'/'yaml' die eigene
-- veroeffentlichte Fassung.
ALTER TABLE presets ADD COLUMN author TEXT;                  -- Anzeigename des Autors (nur marketplace)
ALTER TABLE presets ADD COLUMN remote_published_at INTEGER;  -- ms UTC, Veroeffentlichung auf dem Server
ALTER TABLE presets ADD COLUMN downloaded_at INTEGER;        -- ms UTC, Anlage aus dem Marketplace
ALTER TABLE presets ADD COLUMN remote_account TEXT;          -- nur own/yaml: Konto-Merkmal des Veroeffentlichers
                                                             -- (hex SHA-256 aus Server-Ursprung und Konto, Ruling R15)
CREATE UNIQUE INDEX presets_remote_marketplace ON presets (remote_id) WHERE origin = 'marketplace';
