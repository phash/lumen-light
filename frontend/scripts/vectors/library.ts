// Referenzvektoren fuer frontend/src/library/{libraryKeys,meta,zoom,filterUrl}.ts
// (plus isFilterActive aus FilterBar.tsx).
// Rust-Gegenstueck: desktop/crates/lumen-core/src/library/{keys,meta,zoom,filter}.rs.
//
// Kompakt gehalten (Fixture-Budget, Ruling 13b): ein Fall je Tabelle, Eingabe-
// und Ergebnisliste nebeneinander. Rust-Indizes sind usize, daher keine
// negativen Indizes/Bewertungen als Eingabe.
import type { ColorLabel, Image, ImageFlag, ImageMetaPatch } from "../../src/api/client";
import { isFilterActive, type LibraryFilter } from "../../src/library/FilterBar";
import { filterFromParams, filterToParams } from "../../src/library/filterUrl";
import { type KeyLike, libraryKeyAction } from "../../src/library/libraryKeys";
import {
  announcePatch,
  COLOR_LABELS,
  FLAG_NAMES,
  type GridKey,
  imageAriaLabel,
  isGridKey,
  MAX_RATING,
  nextGridIndex,
  ratingText,
} from "../../src/library/meta";
import {
  anchorForScroll,
  anchorFromPoint,
  CENTER_ANCHOR,
  type ScrollBox,
  scrollForAnchor,
  zoomSourceKind,
} from "../../src/library/zoom";
import type { Case } from "./encode";

// --- Tasten ---------------------------------------------------------------

// Alle druckbaren ASCII-Zeichen plus benannte Tasten und Grossschreibungen.
const PRINTABLE = Array.from({ length: 95 }, (_, i) => String.fromCharCode(32 + i));
const NAMED = [
  "Enter",
  "enter",
  "ENTER",
  "eNtEr",
  "Tab",
  "Escape",
  "ArrowLeft",
  "Shift",
  "F1",
  "10",
  "55",
  "",
  "ä",
  "Ⅰ",
  "K",
  "Unidentified",
];
const KEYS = [...PRINTABLE, ...NAMED];

// Plan-Liste mit Modifikator (alle muessen null ergeben).
const MOD_KEYS = ["0", "5", "6", "9", "p", "P", "x", "u", "e", "c", "z", "?", "Enter", " ", "F1", "10", "q"];
const MODS: readonly (readonly [string, Omit<KeyLike, "key">])[] = [
  ["alt", { altKey: true }],
  ["ctrl", { ctrlKey: true }],
  ["meta", { metaKey: true }],
  ["alt_ctrl", { altKey: true, ctrlKey: true }],
  ["alle_false", { altKey: false, ctrlKey: false, metaKey: false }],
];

// Aktion flach als String (Fixture-Budget): "loupe", "help", ... bzw.
// "meta " + JSON.stringify(patch); null bleibt null.
function actionText(key: KeyLike): string | null {
  const a = libraryKeyAction(key);
  if (a === null) return null;
  return a.kind === "meta" ? `meta ${JSON.stringify(a.patch)}` : a.kind;
}

function keyCases(): Case[] {
  return [
    {
      fn: "libraryKeyAction",
      name: "ohne_modifikator",
      input: { mods: {}, keys: KEYS },
      output: KEYS.map((key) => actionText({ key })),
    },
    ...MODS.map(([name, mods]) => ({
      fn: "libraryKeyAction",
      name,
      input: { mods, keys: MOD_KEYS },
      output: MOD_KEYS.map((key) => actionText({ key, ...mods })),
    })),
  ];
}

// --- Raster ---------------------------------------------------------------

const GRID_KEYS: readonly GridKey[] = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"];
const GRID_KEY_PROBES = [...GRID_KEYS, "arrowleft", "Arrowleft", "Left", "PageUp", "End ", ""];

function gridCases(): Case[] {
  const out: Case[] = [
    {
      fn: "isGridKey",
      name: "tasten",
      input: GRID_KEY_PROBES,
      output: GRID_KEY_PROBES.map((k) => isGridKey(k)),
    },
  ];
  for (const count of [0, 1, 7, 12]) {
    for (const columns of [0, 1, 3, 5]) {
      // current 0..count+1 (auch ausserhalb); Ausgabe flach, Taste aussen,
      // current innen; -1 = TS -1.
      // currents nicht in der Fixture: Rust zaehlt 0..count+2 selbst.
      const currents = Array.from({ length: count + 2 }, (_, i) => i);
      out.push({
        fn: "nextGridIndex",
        name: `n${count}_c${columns}`,
        input: { count, columns },
        output: GRID_KEYS.flatMap((key) => currents.map((c) => nextGridIndex(c, key, count, columns))),
      });
    }
  }
  return out;
}

// --- Texte ----------------------------------------------------------------

const LABELS: readonly (ColorLabel | null)[] = [null, "red", "yellow", "green", "blue", "purple"];
const FLAGS: readonly ImageFlag[] = ["none", "pick", "reject"];
const COUNTS = [0, 2, 5];

function image(file: string, rating: number, colorLabel: ColorLabel | null, flag: ImageFlag): Image {
  return { originalFilename: file, rating, colorLabel, flag } as unknown as Image;
}

const PATCHES: readonly (readonly [string, ImageMetaPatch])[] = [
  ...[0, 1, 5, 7].map((r) => [`sterne_${r}`, { rating: r }] as const),
  ...LABELS.map((l) => [`label_${l ?? "null"}`, { colorLabel: l }] as const),
  ...FLAGS.map((f) => [`flag_${f}`, { flag: f }] as const),
  ["kombi", { rating: 4, colorLabel: null, flag: "pick" }],
  ["kombi_umgekehrt", { flag: "reject", colorLabel: "green", rating: 1 }],
  ["sterne_und_flag", { rating: 0, flag: "none" }],
  ["leer", {}],
];

function textCases(): Case[] {
  const ratings = [0, 1, 2, 3, 4, 5, 6, 7];
  return [
    {
      fn: "ratingText",
      name: "0_bis_7",
      input: ratings,
      output: ratings.map((r) => ratingText(r)),
    },
    {
      fn: "metaTable",
      name: "MAX_RATING, COLOR_LABELS, FLAG_NAMES",
      input: null,
      output: {
        maxRating: MAX_RATING,
        colorLabels: COLOR_LABELS.map((l) => [l.key, l.name]),
        flagNames: FLAGS.map((f) => [f, FLAG_NAMES[f]]),
      },
    },
    ...(
      [
        ["IMG_0001.NEF", [0, 1, 2, 5], LABELS, FLAGS],
        ["Grüße, Köln.jpg", [3], ["green"], ["pick"]],
      ] as const
    ).map(([file, ratings, labels, flags]) => {
      // Reihenfolge: rating aussen, dann label, dann flag.
      const out: string[] = [];
      for (const r of ratings)
        for (const l of labels) for (const f of flags) out.push(imageAriaLabel(image(file, r, l, f)));
      return { fn: "imageAriaLabel", name: file, input: { file, ratings, labels, flags }, output: out };
    }),
    ...PATCHES.map(([name, patch]) => ({
      fn: "announcePatch",
      name,
      input: { patch, counts: COUNTS },
      output: [announcePatch(patch), ...COUNTS.map((c) => announcePatch(patch, c))],
    })),
  ];
}

// --- Zoom -----------------------------------------------------------------

const CONTENT_TYPES = [
  "image/jpeg",
  "image/png",
  "image/JPEG",
  "image/jpg",
  "image/tiff",
  "image/x-nikon-nef",
  "application/octet-stream",
  "",
  " image/png",
];

const RECTS = [
  { left: 100, top: 50, width: 200, height: 100 },
  { left: 0, top: 0, width: 0, height: 100 },
  { left: 0, top: 0, width: 100, height: 0 },
  { left: -10, top: -10, width: 3, height: 7 },
  { left: 0, top: 0, width: -5, height: 10 },
  { left: 0, top: 0, width: NaN, height: 10 },
];

const POINTS: readonly (readonly [number, number])[] = [
  [150, 75],
  [0, 500],
  [100, 50],
  [300, 150],
  [-9, -4],
  [-8.5, -6.5],
  [-10, -10],
  [NaN, 75],
  [150, Infinity],
  [-Infinity, -0],
];

const BOXES: readonly ScrollBox[] = [
  { scrollWidth: 4000, scrollHeight: 3000, clientWidth: 1000, clientHeight: 800 },
  { scrollWidth: 500, scrollHeight: 500, clientWidth: 1000, clientHeight: 800 },
  { scrollWidth: 1001, scrollHeight: 999, clientWidth: 1000, clientHeight: 800 },
  { scrollWidth: 0, scrollHeight: 0, clientWidth: 1000, clientHeight: 800 },
  { scrollWidth: 2001, scrollHeight: 1601, clientWidth: 1, clientHeight: 1 },
];

const ANCHORS: readonly (readonly [number, number])[] = [
  [0, 0],
  [0.5, 0.5],
  [1, 1],
  [0.3333, 0.6667],
  [1.5, -0.5],
  [0.25, 0.75],
  [NaN, 0.5],
];

const SCROLLS: readonly (readonly [number, number])[] = [
  [0, 0],
  [1500, 1100],
  [3000, 2200],
  [-600, -500],
  [5000, 4000],
  [0.5, 0.25],
  [NaN, 1],
];

const pair = (a: { x: number; y: number }) => [a.x, a.y];

function zoomCases(): Case[] {
  return [
    {
      fn: "zoomSourceKind",
      name: "typen",
      input: CONTENT_TYPES,
      output: CONTENT_TYPES.map((contentType) => zoomSourceKind({ contentType } as unknown as Image)),
    },
    { fn: "zoomTable", name: "CENTER_ANCHOR", input: null, output: pair(CENTER_ANCHOR) },
    // Punkte/Anker/Scrollwerte einmal flach (wie toneStageColours in Task 7);
    // die Faelle darunter tragen nur rect bzw. box.
    {
      fn: "zoomInputs",
      name: "points, anchors, scrolls",
      input: null,
      output: { points: POINTS.flat(), anchors: ANCHORS.flat(), scrolls: SCROLLS.flat() },
    },
    ...RECTS.map((rect, i) => ({
      fn: "anchorFromPoint",
      name: `rect_${i}`,
      input: { rect },
      output: POINTS.flatMap(([x, y]) => pair(anchorFromPoint(rect, x, y))),
    })),
    ...BOXES.map((box, i) => ({
      fn: "scrollForAnchor",
      name: `box_${i}`,
      input: { box },
      output: ANCHORS.flatMap(([x, y]) => {
        const s = scrollForAnchor({ x, y }, box);
        return [s.left, s.top];
      }),
    })),
    ...BOXES.map((box, i) => ({
      fn: "anchorForScroll",
      name: `box_${i}`,
      input: { box },
      output: SCROLLS.flatMap(([left, top]) => pair(anchorForScroll({ left, top }, box))),
    })),
  ];
}

// --- Filter ---------------------------------------------------------------

const QUERIES = [
  "",
  "minRating=3&colorLabel=blue&colorLabel=red&colorLabel=none&flag=pick&sort=rating_desc",
  "minRating=9&flag=bogus&sort=bogus&colorLabel=pink",
  "minRating=-1",
  "minRating=2.5",
  "minRating=x",
  "minRating=",
  "minRating=05",
  "minRating=%EF%BC%93",
  "minRating=5%0A",
  "minRating=5&minRating=1",
  "minRating=0&flag=all&sort=created_desc",
  "flag=PICK",
  "flag=reject&flag=pick",
  "sort=name_asc&sort=bogus",
  "colorLabel=none&colorLabel=purple&colorLabel=red&colorLabel=red",
  "a=b+c&minRating=3",
  "colorLabel=red&foo=1&colorLabel=blue",
  "foo=1&minRating=5&flag=pick&bar=%C3%A4&foo=2",
  "minRating=1&colorLabel=yellow&flag=none&sort=created_asc",
  "x&minRating&=y&sort=created_asc",
];

// filterToParams mit eigenem Filter (Reihenfolge der Labels bleibt wie gegeben).
const EXPLICIT: readonly (readonly [string, LibraryFilter, string])[] = [
  [
    "plan_beispiel",
    { minRating: 2, colorLabels: ["green", "none"], flag: "reject", sort: "rating_desc" },
    "foo=1&minRating=5&flag=pick",
  ],
  [
    "labels_wie_gegeben",
    { minRating: 0, colorLabels: ["none", "red", "red"], flag: "all", sort: "created_desc" },
    "sort=name_asc&q=1",
  ],
  ["default_leert", { minRating: 0, colorLabels: [], flag: "all", sort: "created_desc" }, "minRating=4&z=9&colorLabel=red"],
  ["nur_sortierung", { minRating: 0, colorLabels: [], flag: "all", sort: "name_asc" }, ""],
];

// Paare flach [k1, v1, k2, v2, ...] (Fixture-Budget).
const pairsOf = (p: URLSearchParams) => [...p].flat();

function filterCases(): Case[] {
  const active: readonly LibraryFilter[] = [
    { minRating: 0, colorLabels: [], flag: "all", sort: "created_desc" },
    { minRating: 0, colorLabels: [], flag: "all", sort: "name_asc" },
    { minRating: 1, colorLabels: [], flag: "all", sort: "created_desc" },
    { minRating: 0, colorLabels: ["none"], flag: "all", sort: "created_desc" },
    { minRating: 0, colorLabels: [], flag: "none", sort: "created_desc" },
  ];
  return [
    // Name = Index (Fixture-Budget); die Eingabe-Paare zeigen die Abfrage.
    ...QUERIES.map((q, i) => {
      const params = new URLSearchParams(q);
      const filter = filterFromParams(params);
      return {
        fn: "filterFromParams",
        name: `q${i}`,
        input: pairsOf(params),
        output: { filter, toParams: pairsOf(filterToParams(filter, params)), active: isFilterActive(filter) },
      };
    }),
    ...EXPLICIT.map(([name, filter, q]) => ({
      fn: "filterToParams",
      name,
      input: { filter, current: pairsOf(new URLSearchParams(q)) },
      output: pairsOf(filterToParams(filter, new URLSearchParams(q))),
    })),
    {
      fn: "isFilterActive",
      name: "faelle",
      input: active,
      output: active.map((f) => isFilterActive(f)),
    },
  ];
}

export function cases(): Case[] {
  return [...keyCases(), ...gridCases(), ...textCases(), ...zoomCases(), ...filterCases()];
}
