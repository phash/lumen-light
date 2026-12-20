/**
 * Prueft eine releases.json gegen ihren Ordner (N10 Task 11):
 *   node frontend/scripts/check-releases.mjs <releases.json> <ordner>
 * Exit 0 nur, wenn (1) parseReleases die Datei annimmt, (2) jede genannte Datei im Ordner liegt
 * und (3) size und sha256 stimmen. Die Regeln stehen nur in src/download/releases.ts; der Import
 * laeuft ueber Node-Type-Stripping (Node >= 24, keine Abhaengigkeit).
 */
import { createHash } from "node:crypto";
import { readFileSync, statSync } from "node:fs";
import { join } from "node:path";

import { parseReleases } from "../src/download/releases.ts";

function fehler(text) {
  console.error(`check-releases: ${text}`);
  process.exit(1);
}

const [jsonPfad, ordner] = process.argv.slice(2);
if (!jsonPfad || !ordner) fehler("Aufruf: check-releases.mjs <releases.json> <ordner>");

let roh;
try {
  roh = JSON.parse(readFileSync(jsonPfad, "utf8"));
} catch (e) {
  fehler(`${jsonPfad} nicht lesbar oder kein JSON: ${e instanceof Error ? e.message : String(e)}`);
}

const releases = parseReleases(roh);
if (releases === null) fehler("parseReleases lehnt die Datei ab");

// Der Parser ueberspringt unbekannte Plattformen; hier zaehlt jede Datei der Rohdaten.
if (releases.files.length !== roh.files.length) fehler("Eintrag mit unbekannter Plattform");

for (const f of releases.files) {
  const pfad = join(ordner, f.name);
  let st;
  try {
    st = statSync(pfad);
  } catch {
    fehler(`${f.name} fehlt in ${ordner}`);
  }
  if (!st.isFile()) fehler(`${f.name} ist keine Datei`);
  if (st.size !== f.size) fehler(`${f.name}: size ${f.size} gemeldet, ${st.size} gefunden`);
  const sha = createHash("sha256").update(readFileSync(pfad)).digest("hex");
  if (sha !== f.sha256) fehler(`${f.name}: sha256 ${f.sha256} gemeldet, ${sha} gefunden`);
}
console.log(`check-releases: ok (${releases.version}, ${releases.files.length} Dateien)`);
