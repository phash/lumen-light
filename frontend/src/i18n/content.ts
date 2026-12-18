// frontend/src/i18n/content.ts
// Single Source fuer alle sichtbaren Landing-/Header-Strings + Meta, getrennt
// nach Locale. Wird ausserdem von structuredData.ts gelesen, damit JSON-LD und
// sichtbare Seite per Konstruktion deckungsgleich sind.

export type Locale = "de" | "en";
export const LOCALES: readonly Locale[] = ["de", "en"];

export interface Feature {
  readonly title: string;
  readonly body: string;
}
export interface FaqEntry {
  readonly q: string;
  readonly a: string;
}
export interface LandingContent {
  readonly meta: { readonly title: string; readonly description: string; readonly ogTitle: string };
  readonly hero: {
    readonly h1: string;
    readonly tagline: string;
    readonly ctaDownload: string;
    readonly ctaMarketplace: string;
  };
  readonly featuresHeading: string;
  readonly features: readonly Feature[];
  readonly local: { readonly heading: string; readonly body: string };
  readonly compare: {
    readonly heading: string;
    readonly intro: string;
    readonly colLightroom: string;
    readonly rows: readonly (readonly [string, string, string])[];
  };
  readonly faqHeading: string;
  readonly faq: readonly FaqEntry[];
  readonly footer: { readonly privacy: string; readonly imprint: string };
  readonly marketplace: { readonly title: string; readonly description: string; readonly heading: string; readonly body: string };
  readonly howto: { readonly name: string; readonly heading: string; readonly steps: readonly string[] };
  readonly langSwitch: { readonly de: string; readonly en: string };
  readonly header: HeaderContent;
}

export interface HeaderContent {
  readonly nav: {
    readonly start: string;
    readonly marketplace: string;
    readonly download: string;
    readonly account: string;
    readonly admin: string;
  };
  readonly mainNavLabel: string;
  readonly menuOpen: string;
  readonly menuClose: string;
  readonly login: string;
  readonly logout: string;
  readonly langSwitchLabel: string;
  readonly langNameDe: string;
  readonly langNameEn: string;
}

const de: LandingContent = {
  meta: {
    title: "Kostenlose Lightroom-Alternative für Linux und Windows — Lumen · light",
    description:
      "Lumen · light ist ein kostenloser RAW-Entwickler für Linux und Windows: Katalog, Kamera-Import, lokale Masken, HSL, Tonkurve, Entrauschen und Export. Ohne Abo, ohne Konto, Open Source.",
    ogTitle: "Lumen · light — kostenlose Lightroom-Alternative für Linux und Windows",
  },
  hero: {
    h1: "Die kostenlose Lightroom-Alternative für Linux und Windows",
    tagline:
      "Lumen entwickelt deine RAW-Fotos auf deinem eigenen Rechner. Ohne Abo, ohne Konto, ohne Cloud: Fotos und Bearbeitungen bleiben auf deiner Platte.",
    ctaDownload: "Desktop-App laden",
    ctaMarketplace: "Presets ansehen",
  },
  featuresHeading: "Was Lumen kann",
  features: [
    {
      title: "Echte RAW-Entwicklung",
      body: "CR2, CR3, NEF, ARW, RAF, DNG, RW2, ORF und mehr, entwickelt mit 16 Bit auf der Grafikkarte. Belichtung, Weißabgleich, HSL und Tonkurve mit den Reglern, die du von Lightroom kennst.",
    },
    {
      title: "Katalog und Kamera-Import",
      body: "Ordner einlesen oder direkt von der Speicherkarte importieren. Sterne, Farblabels und Markierungen, Filter und Sortierung; Bewertungen und Farblabels landen auch in XMP-Dateien (abschaltbar).",
    },
    {
      title: "Lupe und Vergleich",
      body: "Bilder in voller Größe durchblättern, zwei nebeneinander vergleichen, auf 1:1 zoomen. Ein Schärfe-Overlay zeigt, welche Aufnahme wirklich sitzt.",
    },
    {
      title: "Masken und Geometrie",
      body: "Bis zu vier Verlaufs- und vier Radialmasken je Bild, Zuschneiden, Begradigen und Objektivkorrektur für Verzeichnung, Vignette und Farbsäume.",
    },
    {
      title: "Detail",
      body: "Schärfen, Klarheit, Lichter retten und Entrauschen für Helligkeit und Farbe, abgestimmt auf das gemessene Rauschen jedes Bildes.",
    },
    {
      title: "Presets und Export",
      body: "20 mitgelieferte Presets, eigene Presets auf viele Bilder zugleich anwenden, Presets aus dem Marketplace laden. Export als JPEG, PNG oder 16-Bit-TIFF.",
    },
  ],
  local: {
    heading: "Deine Fotos bleiben bei dir",
    body: "Lumen arbeitet nicht-destruktiv: Das Original bleibt unverändert, deine Bearbeitung liegt als kleine .lumen-Datei daneben. Die App braucht kein Konto und geht nur ins Netz, wenn du den Marketplace öffnest.",
  },
  compare: {
    heading: "Lumen oder Lightroom?",
    intro:
      "Lumen ersetzt nicht jeden Profi-Workflow. Für RAW-Entwicklung ohne Abo und ohne Cloud deckt es die wichtigsten Schritte ab.",
    colLightroom: "Adobe Lightroom",
    rows: [
      ["Preis", "Kostenlos", "Abo ab ~12 €/Monat"],
      ["Plattform", "Linux und Windows", "Windows, macOS, Cloud-App"],
      ["Deine Fotos", "Bleiben auf deinem Rechner", "Optional in der Adobe Cloud"],
      ["Konto nötig", "Nein", "Ja (Adobe ID)"],
      ["Lokale Masken", "Linear + Radial", "Umfangreich (inkl. KI)"],
      ["Open Source", "Ja (AGPL-3.0)", "Nein"],
      ["Offline nutzbar", "Ja", "Mit Einschränkungen"],
    ],
  },
  faqHeading: "Häufige Fragen",
  faq: [
    {
      q: "Was ist Lumen · light?",
      a: "Lumen ist ein kostenloser RAW-Entwickler für Linux und Windows, eine schlanke Lightroom-Alternative. Die App läuft auf deinem Rechner, entwickelt auf der Grafikkarte und verwaltet deine Fotos in einem lokalen Katalog.",
    },
    {
      q: "Welche RAW-Formate unterstützt Lumen?",
      a: "Lumen öffnet RAW-Dateien über LibRaw, darunter CR2, CR3, NEF, ARW, RAF, DNG, RW2 und ORF, dazu JPEG, PNG und TIFF. Nikon High Efficiency (HE/HE★) wird noch nicht unterstützt.",
    },
    {
      q: "Ist Lumen eine Lightroom-Alternative?",
      a: "Ja. Lumen bietet die klassischen Regler (Belichtung, Kontrast, Lichter, Tiefen, HSL, Tonkurve), lokale Masken, Entrauschen, einen Katalog mit Bewertungen und Presets, ohne Abo.",
    },
    {
      q: "Brauche ich ein Konto?",
      a: "Nein. Die App funktioniert ohne Konto. Ein Konto brauchst du nur, um eigene Presets im Marketplace zu veröffentlichen oder ein Preset zu melden.",
    },
    {
      q: "Kostet Lumen etwas?",
      a: "Nein. Lumen ist kostenlos, ohne Abo und ohne Werbung.",
    },
    {
      q: "Bleiben meine Fotos privat?",
      a: "Ja. Fotos und Bearbeitungen bleiben auf deinem Rechner. Der Lumen-Server speichert keine Fotos; nur wenn du ein Preset veröffentlichst, lädst du dafür ein Vorschaubild hoch.",
    },
    {
      q: "Ist Lumen Open Source?",
      a: "Ja. Lumen steht unter der AGPL-3.0 und ist auf GitHub einsehbar. Du kannst es anpassen und weitergeben.",
    },
    {
      q: "Auf welchen Systemen läuft Lumen?",
      a: "Auf Linux (AppImage für x86-64) und Windows (64 Bit). Lumen entwickelt auf der Grafikkarte und braucht einen Treiber mit Vulkan (Linux) bzw. DirectX 12 (Windows).",
    },
    {
      q: "Welche Kameras werden unterstützt?",
      a: "RAW von Canon, Nikon, Sony, Fujifilm, Panasonic, Olympus/OM System und vielen weiteren Herstellern, soweit LibRaw sie lesen kann.",
    },
  ],
  footer: { privacy: "Datenschutz", imprint: "Impressum" },
  marketplace: {
    title: "Kostenlose Presets — Lumen · light Marketplace",
    description:
      "Kostenlose Foto-Presets für Lumen · light, den RAW-Entwickler für Linux und Windows. Ohne Konto stöbern und als Datei herunterladen.",
    heading: "Kostenlose Presets",
    body: "Stöbere ohne Konto durch von der Community geteilte Presets für Lumen · light und lade sie als YAML-Datei herunter. Importiert und angewendet werden sie in der Lumen-Desktop-App.",
  },
  howto: {
    name: "RAW-Fotos mit Lumen entwickeln",
    heading: "Von der Karte zum fertigen Bild",
    steps: [
      "Lumen für Linux oder Windows herunterladen und starten.",
      "Einen Fotoordner einlesen oder Bilder von der Speicherkarte importieren.",
      "Aussortieren mit Lupe, Vergleich und Sternen, dann mit Reglern, Masken und Presets entwickeln.",
      "Das Ergebnis als JPEG, PNG oder TIFF exportieren.",
    ],
  },
  langSwitch: { de: "DE", en: "EN" },
  header: {
    nav: {
      start: "Start",
      marketplace: "Marketplace",
      download: "Download",
      account: "Konto",
      admin: "Admin",
    },
    mainNavLabel: "Hauptnavigation",
    menuOpen: "Menü öffnen",
    menuClose: "Menü schließen",
    login: "Login",
    logout: "Logout",
    langSwitchLabel: "Sprache",
    langNameDe: "Deutsch",
    langNameEn: "English",
  },
};

const en: LandingContent = {
  meta: {
    title: "Free Lightroom Alternative for Linux and Windows — Lumen",
    description:
      "Lumen is a free RAW developer for Linux and Windows: catalog, card import, local masks, HSL, tone curve, noise reduction and export. No subscription, no account, open source.",
    ogTitle: "Lumen — free Lightroom alternative for Linux and Windows",
  },
  hero: {
    h1: "The free Lightroom alternative for Linux and Windows",
    tagline:
      "Lumen develops your RAW photos on your own computer. No subscription, no account, no cloud: photos and edits stay on your disk.",
    ctaDownload: "Get the desktop app",
    ctaMarketplace: "Browse presets",
  },
  featuresHeading: "What Lumen does",
  features: [
    {
      title: "Real RAW development",
      body: "CR2, CR3, NEF, ARW, RAF, DNG, RW2, ORF and more, developed at 16 bit on the GPU. Exposure, white balance, HSL and tone curve with the sliders you know from Lightroom.",
    },
    {
      title: "Catalog and card import",
      body: "Add folders or import straight from a memory card. Stars, colour labels and flags, filters and sorting; ratings and colour labels also go to XMP files (can be turned off).",
    },
    {
      title: "Loupe and compare",
      body: "Flip through images at full size, compare two side by side, zoom to 1:1. A sharpness overlay shows which shot is really in focus.",
    },
    {
      title: "Masks and geometry",
      body: "Up to four gradient and four radial masks per image, crop, straighten and lens correction for distortion, vignetting and colour fringes.",
    },
    {
      title: "Detail",
      body: "Sharpening, clarity, highlight recovery and luminance and colour noise reduction, tuned to the measured noise of each image.",
    },
    {
      title: "Presets and export",
      body: "20 built-in presets, apply your own presets to many images at once, get presets from the marketplace. Export to JPEG, PNG or 16-bit TIFF.",
    },
  ],
  local: {
    heading: "Your photos stay with you",
    body: "Lumen is non-destructive: the original stays untouched, your edit sits next to it as a small .lumen file. The app needs no account and only goes online when you open the marketplace.",
  },
  compare: {
    heading: "Lumen or Lightroom?",
    intro:
      "Lumen does not replace every pro workflow. For RAW development without a subscription or cloud it covers the most important steps.",
    colLightroom: "Adobe Lightroom",
    rows: [
      ["Price", "Free", "Subscription from ~$10/month"],
      ["Platform", "Linux and Windows", "Windows, macOS, cloud app"],
      ["Your photos", "Stay on your computer", "Optionally in Adobe's cloud"],
      ["Account required", "No", "Yes (Adobe ID)"],
      ["Local masks", "Linear + radial", "Extensive (incl. AI)"],
      ["Open source", "Yes (AGPL-3.0)", "No"],
      ["Works offline", "Yes", "With limitations"],
    ],
  },
  faqHeading: "Frequently asked questions",
  faq: [
    {
      q: "What is Lumen?",
      a: "Lumen is a free RAW developer for Linux and Windows, a lightweight Lightroom alternative. The app runs on your computer, develops on the GPU and keeps your photos in a local catalog.",
    },
    {
      q: "Which RAW formats does Lumen support?",
      a: "Lumen opens RAW files via LibRaw, including CR2, CR3, NEF, ARW, RAF, DNG, RW2 and ORF, plus JPEG, PNG and TIFF. Nikon High Efficiency (HE/HE★) is not supported yet.",
    },
    {
      q: "Is Lumen a Lightroom alternative?",
      a: "Yes. Lumen offers the classic sliders (exposure, contrast, highlights, shadows, HSL, tone curve), local masks, noise reduction, a catalog with ratings and presets, without a subscription.",
    },
    {
      q: "Do I need an account?",
      a: "No. The app works without an account. You only need one to publish your own presets on the marketplace or to report a preset.",
    },
    {
      q: "Does Lumen cost anything?",
      a: "No. Lumen is free, with no subscription and no ads.",
    },
    {
      q: "Do my photos stay private?",
      a: "Yes. Photos and edits stay on your computer. The Lumen server stores no photos; only when you publish a preset do you upload a preview image for it.",
    },
    {
      q: "Is Lumen open source?",
      a: "Yes. Lumen is licensed under AGPL-3.0 and available on GitHub. You can modify and redistribute it.",
    },
    {
      q: "Which systems does Lumen run on?",
      a: "Linux (AppImage for x86-64) and Windows (64 bit). Lumen develops on the GPU and needs a Vulkan (Linux) or DirectX 12 (Windows) driver.",
    },
    {
      q: "Which cameras are supported?",
      a: "RAW from Canon, Nikon, Sony, Fujifilm, Panasonic, Olympus/OM System and many other makers, as far as LibRaw can read them.",
    },
  ],
  footer: { privacy: "Privacy", imprint: "Imprint" },
  marketplace: {
    title: "Free presets — Lumen Marketplace",
    description:
      "Free photo presets for Lumen, the RAW developer for Linux and Windows. Browse without an account and download them as a file.",
    heading: "Free presets",
    body: "Browse community-shared presets for Lumen without an account and download them as a YAML file. You import and apply them in the Lumen desktop app.",
  },
  howto: {
    name: "Develop RAW photos with Lumen",
    heading: "From memory card to finished image",
    steps: [
      "Download Lumen for Linux or Windows and start it.",
      "Add a photo folder or import images from your memory card.",
      "Cull with loupe, compare and stars, then develop with sliders, masks and presets.",
      "Export the result as JPEG, PNG or TIFF.",
    ],
  },
  langSwitch: { de: "DE", en: "EN" },
  header: {
    nav: {
      start: "Home",
      marketplace: "Marketplace",
      download: "Download",
      account: "Account",
      admin: "Admin",
    },
    mainNavLabel: "Main navigation",
    menuOpen: "Open menu",
    menuClose: "Close menu",
    login: "Login",
    logout: "Logout",
    langSwitchLabel: "Language",
    langNameDe: "Deutsch",
    langNameEn: "English",
  },
};

export const CONTENT: Record<Locale, LandingContent> = { de, en };
