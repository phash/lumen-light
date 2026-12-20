import { useEffect, useState } from "react";
import { Link } from "react-router-dom";

import {
  formatDate,
  formatSize,
  loadReleases,
  PLATFORMS,
  type Platform,
  type ReleaseFile,
  type ReleasesState,
} from "../download/releases";
import { TITLE_SUFFIX, usePageMeta } from "../hooks/usePageMeta";

/**
 * Download-Seite der Desktop-App (N9). Quelle ist allein
 * /downloads/releases.json (Format in download/releases.ts); fehlt sie oder
 * ist sie kaputt, sagt die Seite das, statt eine Version zu raten.
 */

const PLATFORM_NAME: Record<Platform, string> = {
  linux: "Linux",
  windows: "Windows",
};

/** Kurzbeschreibung je Paketart; unbekannte Arten bekommen keine. */
const KIND_NOTE: Record<string, string> = {
  appimage: "AppImage für x86-64, läuft ohne Installation.",
  deb: "Paket für Debian/Ubuntu (amd64).",
  nsis: "Installer für Windows (64 Bit).",
};

/** Befehl, der die Pruefsumme selbst vergleicht (Ausgabe OK bzw. True). */
function verifyCommand(file: ReleaseFile): string {
  if (file.platform === "windows") {
    return `(Get-FileHash .\\${file.name} -Algorithm SHA256).Hash -eq "${file.sha256.toUpperCase()}"`;
  }
  return `echo "${file.sha256}  ${file.name}" | sha256sum -c`;
}

type PageState = { readonly kind: "loading" } | ReleasesState;

export default function Download() {
  usePageMeta(`Download${TITLE_SUFFIX}`);
  const [state, setState] = useState<PageState>({ kind: "loading" });

  useEffect(() => {
    const ctrl = new AbortController();
    void loadReleases(ctrl.signal).then((next) => {
      if (!ctrl.signal.aborted) setState(next);
    });
    return () => {
      ctrl.abort();
    };
  }, []);

  return (
    <section data-testid="page-download" className="px-8 py-12 max-w-5xl mx-auto">
      <h1 className="text-4xl text-stone-100 leading-tight">Lumen für deinen Rechner</h1>
      <p className="mt-4 text-lg text-stone-400 max-w-2xl">
        Der RAW-Entwickler für Linux und Windows. Kostenlos, ohne Konto, deine Fotos bleiben auf
        deiner Platte.
      </p>

      <div className="mt-10" aria-live="polite">
        {state.kind === "loading" && (
          <p data-testid="download-loading" role="status" className="text-stone-400">
            Versionen werden geladen …
          </p>
        )}

        {state.kind === "none" && (
          <div data-testid="download-none" className="border-l-2 border-stone-700 pl-5 py-2">
            <p className="text-xl text-stone-200">Noch keine Version verfügbar.</p>
            <p className="mt-2 text-stone-400 max-w-xl">
              Die erste Ausgabe für Linux und Windows erscheint hier, sobald sie fertig ist.
              Presets kannst du schon jetzt im{" "}
              <Link to="/marketplace" className="text-amber-200 hover:underline">
                Marketplace
              </Link>{" "}
              ansehen.
            </p>
          </div>
        )}

        {state.kind === "error" && (
          <div
            data-testid="download-error"
            role="alert"
            className="border-l-2 border-red-800 pl-5 py-2"
          >
            <p className="text-xl text-stone-200">Die Versionsliste ließ sich nicht laden.</p>
            <p className="mt-2 text-stone-400">
              Prüfe deine Verbindung und lade die Seite neu.
            </p>
          </div>
        )}

        {state.kind === "ready" && <ReleaseView state={state} />}
      </div>

      <div className="mt-16 grid gap-8 sm:grid-cols-2 border-t border-stone-800/60 pt-8 text-sm text-stone-400">
        <div>
          <h2 className="text-stone-200 italic">Ohne Konto</h2>
          <p className="mt-2">
            Die App braucht kein Konto und meldet sich nicht beim Server. Ins Netz geht sie nur,
            wenn du den Marketplace öffnest, dich anmeldest oder ein Preset lädst, veröffentlichst
            oder meldest, oder wenn du den Update-Check einschaltest oder anstößt (dann ruft sie
            nur <code className="text-stone-300">/downloads/releases.json</code> ab).
          </p>
        </div>
        <div>
          <h2 className="text-stone-200 italic">Updates</h2>
          <p className="mt-2">
            Lumen sucht nur nach neuen Versionen, wenn du es in der App einschaltest (Abruf von{" "}
            <code className="text-stone-300">/downloads/releases.json</code>) oder wenn du unter{" "}
            <span className="text-stone-300">Hilfe › Nach Updates suchen …</span> selbst
            nachsehen lässt. Neue Ausgaben erscheinen auf dieser Seite.
          </p>
        </div>
      </div>
    </section>
  );
}

function ReleaseView({ state }: { state: Extract<ReleasesState, { kind: "ready" }> }) {
  const { releases } = state;
  return (
    <>
      <p data-testid="download-version" className="text-stone-300">
        Version <span className="text-amber-200 text-lg">{releases.version}</span> vom{" "}
        {formatDate(releases.date)}
      </p>
      <div className="mt-6 grid gap-6 md:grid-cols-2">
        {PLATFORMS.map((p) => {
          const files = releases.files.filter((f) => f.platform === p);
          return files.length > 0 ? <PlatformBlock key={p} platform={p} files={files} /> : null;
        })}
      </div>
    </>
  );
}

function PlatformBlock({ platform, files }: { platform: Platform; files: readonly ReleaseFile[] }) {
  return (
    <article
      data-testid={`download-platform-${platform}`}
      className="flex flex-col border border-stone-800 bg-stone-900/50 p-6"
    >
      <h2 className="text-2xl text-stone-100">{PLATFORM_NAME[platform]}</h2>
      {files.map((f, i) => (
        <FileEntry key={f.name} file={f} suffix={i === 0 ? platform : `${platform}-${i}`} />
      ))}
      {platform === "windows" && (
        <p
          data-testid="download-smartscreen"
          className="mt-5 border-l-2 border-amber-300/60 pl-3 text-sm text-stone-300"
        >
          Der Installer ist noch nicht signiert. Windows SmartScreen meldet deshalb beim ersten
          Start „Der Computer wurde durch Windows geschützt“. Stimmt die Prüfsumme, wähle „Weitere
          Informationen“ und dann „Trotzdem ausführen“.
        </p>
      )}
    </article>
  );
}

/** Eine Datei; `suffix` haelt die Test-IDs der ersten Datei je Plattform kurz. */
function FileEntry({ file, suffix }: { file: ReleaseFile; suffix: string }) {
  const note = KIND_NOTE[file.kind];
  return (
    <div className="mt-4 first-of-type:mt-1">
      {note !== undefined && <p className="text-sm text-stone-400">{note}</p>}

      {/* matomo_ignore: Matomo-Link-Tracking zaehlt diese Downloads nicht. */}
      <a
        href={`/downloads/${encodeURIComponent(file.name)}`}
        download
        data-testid={`download-file-${suffix}`}
        className="matomo_ignore mt-4 inline-block px-5 py-3 bg-amber-200/15 border border-amber-300 text-amber-200 hover:bg-amber-200/25 focus-visible:outline focus-visible:outline-2 focus-visible:outline-amber-200 break-all"
      >
        {file.name}
      </a>
      <p className="mt-2 text-sm text-stone-400">
        Größe <span data-testid={`download-size-${suffix}`}>{formatSize(file.size)}</span>
      </p>

      <h3 className="mt-6 text-sm text-stone-300">SHA-256</h3>
      <code
        data-testid={`download-sha256-${suffix}`}
        className="mt-1 block font-mono text-xs text-stone-300 break-all select-all"
      >
        {file.sha256}
      </code>
      <p className="mt-3 text-xs text-stone-400">
        {file.platform === "windows"
          ? "Prüfen in PowerShell (Ausgabe True):"
          : "Prüfen im Terminal (Ausgabe OK):"}
      </p>
      <pre className="mt-1 overflow-x-auto bg-stone-950 border border-stone-800 px-3 py-2 text-xs text-stone-300">
        <code>{verifyCommand(file)}</code>
      </pre>

      {file.kind === "deb" && (
        <p className="mt-4 text-sm text-stone-400">
          Installieren mit:{" "}
          <code className="text-stone-300">sudo apt install ./{file.name}</code>
        </p>
      )}

      {file.kind === "appimage" && (
        <p className="mt-4 text-sm text-stone-400">
          Danach ausführbar machen und starten:{" "}
          <code className="text-stone-300">chmod +x {file.name}</code>
        </p>
      )}
    </div>
  );
}
