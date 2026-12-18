# Marketplace-Vertrag (N9)

Wire-Format-Fixtures fuer den Marketplace-Server und die Desktop-App. `../../preset-wire.json` haelt die
Versionskonstanten (`presetSchemaVersion`, `apiVersion`, `minClientVersion`).

Beide Seiten pruefen gegen genau diese Dateien: der Server per pytest (Task 2/3), die App per Rust-Test (Task 9).
`download.json` und `publish-request.json` tragen einen gueltigen `PresetBody` (16 Regler, eine Linear-Maske,
`geometry: null`). Aenderungen nur gemeinsam auf beiden Seiten.
