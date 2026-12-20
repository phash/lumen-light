# releases.json-Vertrag (N10)

Vektoren fuer `/downloads/releases.json`. Der TS-Parser (`frontend/src/download/releases.ts`, Test
`frontend/tests/releases-fixtures.test.ts`) und der Rust-Parser (`lumen_net::parse_releases`, Test
`desktop/crates/lumen-net/tests/releases_fixtures.rs`) pruefen dieselben Dateien: `valid/*` muss eine Version
ergeben, `invalid/*` muss abgelehnt werden. Aenderungen nur gemeinsam auf beiden Seiten (Anzahl-Konstanten in
beiden Tests mitziehen).
Der Rust-Parser verlangt zusaetzlich, dass `version` gueltiges SemVer ist (z. B. keine fuehrenden Nullen) und ist damit
etwas strenger als der TS-Regex; das Release-Skript schreibt immer gueltiges SemVer.
