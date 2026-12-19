/**
 * Format von /downloads/releases.json (N9, bindend fuer N10):
 *
 *   { "version": "0.1.0", "date": "2026-12-18", "files": [
 *     { "platform": "linux", "kind": "appimage",
 *       "name": "Lumen-0.1.0-x86_64.AppImage", "size": 0, "sha256": "hex" },
 *     { "platform": "windows", "kind": "nsis",
 *       "name": "Lumen-0.1.0-setup.exe", "size": 0, "sha256": "hex" } ] }
 *
 * Ablage (bindend fuer N10): `releases.json` und alle Installer liegen flach
 * in `/srv/lumen/releases/` auf dem VPS, ohne Versionsordner; nginx liefert
 * den Ordner unter `/downloads/` aus, der Link ist `/downloads/<name>`.
 *
 * Regeln je Eintrag (sonst gilt die ganze Datei als ungueltig):
 * - `version`: `X.Y.Z` mit optionalem `-<pre>`; `date`: `JJJJ-MM-TT`.
 * - `name`: nur ein Dateiname, `[A-Za-z0-9][A-Za-z0-9._+-]{0,199}`, kein `/`,
 *   kein `..`; enthaelt die Version als eigenes Segment (davor `-` oder `_`
 *   oder Namensanfang, danach `-`, `_`, `.Endung` oder Ende), z. B.
 *   `Lumen-0.1.0-x86_64.AppImage`, nicht `Lumen-v0.1.0.AppImage`.
 * - `kind`: `[a-z0-9-]{1,32}`; `size`: ganze Zahl >= 0 (Bytes).
 * - `sha256`: genau 64 Hex-Zeichen, **kleingeschrieben** (`sha256sum`;
 *   PowerShell `Get-FileHash`/`certutil` schreiben gross, also umwandeln).
 *
 * Die Seite zeigt nur, was diese Datei sagt — nie eine erfundene Version.
 * Alles, was nicht passt, ergibt `null` (= „Noch keine Version verfuegbar.“),
 * auch wenn nur ein einziger Eintrag gegen eine Regel verstoesst.
 * Eintraege mit unbekannter Plattform werden uebersprungen (spaetere
 * Plattformen brechen die Seite nicht), muessen aber trotzdem wohlgeformt
 * sein.
 */

export type Platform = "linux" | "windows";
export const PLATFORMS: readonly Platform[] = ["linux", "windows"];

export interface ReleaseFile {
  readonly platform: Platform;
  readonly kind: string;
  readonly name: string;
  readonly size: number;
  readonly sha256: string;
}

export interface Releases {
  readonly version: string;
  readonly date: string;
  readonly files: readonly ReleaseFile[];
}

export const RELEASES_URL = "/downloads/releases.json";

const VERSION_RE = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;
const DATE_RE = /^\d{4}-\d{2}-\d{2}$/;
const SHA256_RE = /^[0-9a-f]{64}$/;
const KIND_RE = /^[a-z0-9-]{1,32}$/;
// Nur ein Dateiname im Ablageordner: keine Pfadteile, kein fuehrender Punkt.
const NAME_RE = /^[A-Za-z0-9][A-Za-z0-9._+-]{0,199}$/;

function versionSegment(version: string): RegExp {
  const v = version.replace(/[.+-]/g, (c) => `\\${c}`);
  return new RegExp(`(?:^|[-_])${v}(?=[-_]|\\.[A-Za-z]|$)`);
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function isPlatform(v: string): v is Platform {
  return (PLATFORMS as readonly string[]).includes(v);
}

function validDate(s: string): boolean {
  if (!DATE_RE.test(s)) return false;
  const d = new Date(`${s}T00:00:00Z`);
  return !Number.isNaN(d.getTime()) && d.toISOString().startsWith(s);
}

/** Ein Eintrag: `undefined` = wohlgeformt, aber unbekannte Plattform. */
function parseFile(v: unknown, version: string): ReleaseFile | null | undefined {
  if (!isRecord(v)) return null;
  const { platform, kind, name, size, sha256 } = v;
  if (
    typeof platform !== "string" ||
    typeof kind !== "string" ||
    typeof name !== "string" ||
    typeof size !== "number" ||
    typeof sha256 !== "string"
  ) {
    return null;
  }
  if (!KIND_RE.test(kind) || !NAME_RE.test(name) || name.includes("..")) return null;
  // Dateinamen tragen die Version als eigenes Segment (langer Cache auf
  // /downloads/): davor - oder _, danach - , _ oder .Endung.
  if (!versionSegment(version).test(name)) return null;
  if (!Number.isSafeInteger(size) || size < 0) return null;
  if (!SHA256_RE.test(sha256)) return null;
  if (!isPlatform(platform)) return undefined;
  return { platform, kind, name, size, sha256 };
}

export function parseReleases(json: unknown): Releases | null {
  if (!isRecord(json)) return null;
  const { version, date, files } = json;
  if (typeof version !== "string" || !VERSION_RE.test(version)) return null;
  if (typeof date !== "string" || !validDate(date)) return null;
  if (!Array.isArray(files)) return null;
  const out: ReleaseFile[] = [];
  for (const f of files) {
    const parsed = parseFile(f, version);
    if (parsed === null) return null;
    if (parsed !== undefined) out.push(parsed);
  }
  if (out.length === 0) return null;
  return { version, date, files: out };
}

/** Bytes als „84,2 MB“ (Dezimal-Megabyte, deutsche Schreibweise). */
export function formatSize(bytes: number): string {
  if (bytes < 1_000_000) {
    const kb = bytes / 1000;
    return `${kb.toLocaleString("de-DE", { maximumFractionDigits: 1 })} kB`;
  }
  const mb = bytes / 1_000_000;
  return `${mb.toLocaleString("de-DE", { minimumFractionDigits: 1, maximumFractionDigits: 1 })} MB`;
}

/** „2026-12-18“ -> „18. Dezember 2026“. */
export function formatDate(iso: string): string {
  const d = new Date(`${iso}T00:00:00Z`);
  return d.toLocaleDateString("de-DE", {
    day: "numeric",
    month: "long",
    year: "numeric",
    timeZone: "UTC",
  });
}

export type ReleasesState =
  | { readonly kind: "none" }
  | { readonly kind: "error" }
  | { readonly kind: "ready"; readonly releases: Releases };

/**
 * Laedt und prueft releases.json. 404, leere oder ungueltige Datei = "none";
 * Netzfehler und 5xx = "error" (Seite sagt dann, dass es spaeter klappt).
 */
export async function loadReleases(signal?: AbortSignal): Promise<ReleasesState> {
  let res: Response;
  try {
    res = await fetch(RELEASES_URL, { cache: "no-cache", signal });
  } catch {
    return { kind: "error" };
  }
  if (res.status >= 500) return { kind: "error" };
  if (!res.ok) return { kind: "none" };
  let json: unknown;
  try {
    json = JSON.parse(await res.text());
  } catch {
    return { kind: "none" };
  }
  const releases = parseReleases(json);
  return releases ? { kind: "ready", releases } : { kind: "none" };
}
