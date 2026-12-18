/**
 * YAML-Download eines Marketplace-Presets: Inhalt aus GET .../download als
 * `lumenProfile: 1`-Datei, die die Desktop-App importiert.
 */
import type { MarketplaceDownload } from "../api/client";
import { serializeProfileYaml } from "./profileYaml";

export interface YamlFile {
  readonly fileName: string;
  readonly text: string;
}

/** Zeichen, die in Dateinamen unter Windows/Linux stoeren, durch "_" ersetzen. */
function safeFileStem(name: string): string {
  // eslint-disable-next-line no-control-regex
  const stem = name.replace(/[\u0000-\u001f<>:"/\\|?*]/g, "_").trim();
  return stem === "" || /^\.+$/.test(stem) ? "preset" : stem;
}

export function presetYamlFile(dl: MarketplaceDownload): YamlFile {
  return {
    fileName: `${safeFileStem(dl.name)}.yaml`,
    text: serializeProfileYaml({
      name: dl.name,
      adjustments: dl.body.adjustments,
      masks: dl.body.masks,
      geometry: dl.body.geometry,
    }),
  };
}

/** Datei im Browser speichern (Blob-URL, danach sofort freigegeben). */
export function saveYamlFile(file: YamlFile): void {
  const blob = new Blob([file.text], { type: "application/yaml" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = file.fileName;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  URL.revokeObjectURL(url);
}
