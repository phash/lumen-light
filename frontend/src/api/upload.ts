import type { ApiClient, Image } from "./client";
import { stripExifIfJpeg } from "./exifStrip";

/** Endung -> Content-Type, wie ihn das Backend erlaubt
 *  (`ALLOWED_IMAGE_CONTENT_TYPES` in backend/app/schemas.py, Sync-Test in
 *  tests/upload.test.ts). Browser melden fuer RAW oft `File.type === ""`
 *  (Windows/macOS) oder Typen, die das Backend nicht kennt. */
const UPLOAD_TYPES_BY_EXTENSION: Readonly<Record<string, string>> = {
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".png": "image/png",
  ".tif": "image/tiff",
  ".tiff": "image/tiff",
  ".cr2": "image/x-canon-cr2",
  ".cr3": "image/x-canon-cr3",
  ".nef": "image/x-nikon-nef",
  ".arw": "image/x-sony-arw",
  ".raf": "image/x-fuji-raf",
  ".dng": "image/x-adobe-dng",
};

/** Alle Content-Types, die der Cloud-Speicher annimmt. */
export const UPLOAD_ALLOWED_TYPES: readonly string[] = [
  ...new Set(Object.values(UPLOAD_TYPES_BY_EXTENSION)),
];

/** Accept-Liste fuer die Datei-Auswahl der Bibliothek: nur, was das Backend
 *  annimmt (kein `image/*`, kein ORF/RW2 — die kann nur der lokale Editor). */
export const UPLOAD_PICKER_ACCEPT = [
  ...UPLOAD_ALLOWED_TYPES,
  ...Object.keys(UPLOAD_TYPES_BY_EXTENSION),
].join(",");

/** Content-Type fuer den Upload: der Browser-Typ, wenn das Backend ihn
 *  kennt, sonst aus der Endung; null = Format nicht unterstuetzt. */
export function uploadContentType(file: File): string | null {
  if (UPLOAD_ALLOWED_TYPES.includes(file.type)) return file.type;
  const dot = file.name.lastIndexOf(".");
  if (dot < 0) return null;
  return UPLOAD_TYPES_BY_EXTENSION[file.name.slice(dot).toLowerCase()] ?? null;
}

export interface UploadOptions {
  /** Fuer Tests injizierbar. */
  fetch?: typeof fetch;
  /** Wenn true (default), werden APP1/APP2 (EXIF/ICC/XMP) aus JPEGs
   *  vor dem Upload entfernt. Auf false setzen, wenn der User die
   *  Metadaten bewusst behalten will. */
  stripExif?: boolean;
}

/**
 * End-to-end Image-Upload-Flow:
 * 1. (optional) EXIF aus JPEG-Datei entfernen — DSGVO-Datenminimierung
 * 2. Backend POST /images (init) — bekommt Pre-Signed POST (URL + Policy-Felder)
 * 3. Browser POST direkt an S3 (Pixel laufen NICHT durch FastAPI); die Policy
 *    begrenzt die Groesse auf die angekuendigte Dateigroesse
 * 4. Backend POST /images/:id/confirm — markiert ready, liefert Metadata
 *
 * Wirft bei jedem Schritt — Caller entscheidet, wie das im UI gezeigt wird.
 */
export async function uploadImage(
  api: ApiClient,
  file: File,
  options: UploadOptions = {},
): Promise<Image> {
  const fetchImpl = options.fetch ?? fetch;
  const stripExif = options.stripExif ?? true;

  const contentType = uploadContentType(file);
  if (contentType === null) {
    throw new Error(
      `„${file.name}“: Dateityp wird im Cloud-Speicher nicht unterstützt (JPEG, PNG, TIFF, CR2, CR3, NEF, ARW, RAF, DNG).`,
    );
  }
  const toUpload = stripExif ? await stripExifIfJpeg(file) : file;

  const init = await api.initUpload(toUpload.name, contentType, toUpload.size);

  // Policy-Felder zuerst, "file" muss das letzte Feld sein (S3-POST-Regel).
  // Kein Content-Type-Header setzen: der Browser erzeugt die Multipart-Boundary.
  const form = new FormData();
  for (const [name, value] of Object.entries(init.uploadFields)) {
    form.append(name, value);
  }
  form.append("file", toUpload);
  const postRes = await fetchImpl(init.uploadUrl, { method: "POST", body: form });
  if (!postRes.ok) {
    throw new Error(
      `Upload nach S3 fehlgeschlagen (${postRes.status} ${postRes.statusText})`,
    );
  }

  return api.confirmUpload(init.id);
}
