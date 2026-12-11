# N5 Detail: Lichterrettung, lokaler Kontrast, Schaerfen, Entrauschen (Entwurf)

Stand 2026-12-04, Entwurf nach Gegenpruefung (Mammouth gpt-6.1-sol; agy-Kontingent leer). Nachtrag 2026-12-05 nach dem Spike (Plan Task 1d, Manuel a). Nachtrag N5-Plan 2026-12-05 (Plan Task 12, Abschnitt am Ende). Vorgaenger: N4 (`2026-12-01-n4-geometry-masks-design.md`).
Rahmen: Desktop-Spec `2026-11-27-desktop-native-rust-design.md`, Roadmap-Zeile N5.

## Absicht

Die letzten vier Stufen des Web-Shaders kommen in die Desktop-App. Drei davon (Lichterrettung,
lokaler Kontrast, Schaerfen) bleiben 1:1 wie im Web und treffen die Goldens. Das Entrauschen wird
ersetzt: gutes Entrauschen ist laut Recherche (`docs/research/2026-11-30-amateur-pain-points.md`)
eine der zwei groessten Luecken gegenueber Lightroom/DxO. N5 liefert ein klassisches, lokales,
GPU-Entrauschen ohne KI; KI-Entrauschen bleibt ein eigener spaeterer Meilenstein (wie KI-Masken).

## Entscheidungen von Manuel (2026-12-04)

1. **Entrauschen neu (1b)**, nicht der Web-3x3-Bilateral.
2. **Gate (2a)**: neues Frame-Set `detail` (alle vier Stufen an), `detail_p95` < 9,6 ms auf
   testbox (UHD 630), +20 % wie `heavy`. `core_p95` < 8 ms bleibt hart (Regler 0 = Stufe aus).
3. **Cache-Format (3b)**: `Rgba32Float`, eigene bilineare Interpolation im Shader (4 Loads),
   keine Abhaengigkeit von `FLOAT32_FILTERABLE`. **Geaendert durch Manuel 1 (2026-12-05, Plan
   Task 8b):** Rand ueber einen um 2 Texel erweiterten Cache statt direkt aus der Quelle;
   Hardware-Bilinear per `FLOAT32_FILTERABLE`, wo der Adapter es anbietet, 4 Loads als Rueckfall;
   Praezision bleibt 32 bit (siehe „Detail-Cache“).
4. **Ersetzt ueberall (4b)**: keine Prozessversion 3. Das neue Entrauschen gilt fuer PV1 und PV2;
   alte Web-Bearbeitungen mit `noiseReduction > 0` sehen nach dem Import (N9) anders aus.
5. **Drei Regler (5a)**: Luminanz, Farbe, Detail (wie Lightroom/Capture One).
6. **Verfahren**: Vorschlag unten angenommen.

## Entscheidungen von Manuel nach dem Spike (2026-12-04/05)

Plan Task 1 (Spike) hielt dreimal an; Zahlen im Ledger `docs/superpowers/plans/2026-12-04-n5-ledger.md`.
- **Runde 1 → A:** Zielwerte unveraendert; Garrote statt Soft-Threshold, Kantenfuehrung nur falls
  der Farbsaum weiter reisst (er riss: Punkt 5 jetzt Teil des Verfahrens), sigma nur aus schwach
  texturierten Bereichen, Entrauschen-Ziehbild lange Kante 960, Proxy-Schaetzung billiger.
- **Runde 2 → 1b/2a:** Stufenmodell (sigma je Wavelet-Stufe) und sigma-Karte versuchen.
- **Runde 3 → a (2026-12-05, gilt):** Runde-2-Modell bleibt (ein Bildrauschen-sigma je Klasse,
  Stufe i = `sigma · k_i`), **kein** Stufenmodell (auf echten Bildern Wachs-/Aquarell-Look), keine
  Schaetzung nach `Editable` auf dem Proxy, keine sigma-Karte (+26 MB entfallen; Klassierung ueber
  `Y(c_1)` mit Stufentabelle im Uniform). Kriterium „korreliertes Rauschen“ gelockert auf
  ≥ `X_Y`/3 = 1,84 dB (gemessen 1,99 CPU / 1,97 GPU). Grenzen: `denoise_drag_ms` 16,0 ms,
  `denoise_proxy_ms` 114 ms. Das Problem korreliertes Rauschen in voller Aufloesung wandert nach N8
  (siehe „Offene Punkte fuer N8“).

## Ziele

- Lichterrettung, Schaerfen, lokaler Kontrast: Golden-Sets `highlight-recovery-max`, `sharpness-max`,
  `local-contrast-max` gruen mit Toleranz 2/255 auf beiden Golden-Fixtures.
- Entrauschen: sichtbar besser als 3x3-Bilateral bei High-ISO, Farbrauschen fast vollstaendig weg
  ohne Farbsaum an Kanten, Luminanzrauschen regelbar ohne Wachs-Look bei Detail > 0.
- Ziehen an jedem Nicht-Entrauschen-Regler kostet mit aktivem Entrauschen nichts extra (Cache).
- Vorschau-Proxy, Ziehbild und Export sehen beim Entrauschen **wahrnehmbar gleich** aus (keine
  mathematische Gleichheit: nichtlineares Schrumpfen kommutiert nicht mit Verkleinern). Toleranz
  mittel und p95, siehe Tests.
- Gates: `core_p95` < 8, `edit_p95` < 8,8, `heavy_p95` < 9,6, `heavy_drag_p95` < 8, neu
  `detail_p95` < 9,6 ms (Develop mit warmem Cache). Zusaetzlich harte Grenzen fuer das
  Neuberechnen beim Ziehen und Loslassen eines Entrauschen-Reglers (`denoise_drag_ms`,
  `denoise_proxy_ms`); die Werte legt der Spike (Plan Task 1) auf der UHD 630 fest, danach nicht
  mehr lockern. Grenzen nicht lockern.

## Nicht-Ziele

- KI-Entrauschen, Demosaic-nahes Entrauschen auf Bayer-Daten (LibRaw liefert schon RGB).
- Aufloesungsunabhaengiges Schaerfen/lokaler Kontrast (Look-Aenderung, spaeteres PV3 laut Spec).
- Schaerfen-Radius/-Maskierung als eigene Regler, Masken-lokale Detail-Regler.
- Web-Frontend anpassen (Web rendert die neuen Felder nicht; es wird in N9 abgeschaltet).

## Anti-Ziele

- Ein Regler, der beim Ziehen ruckelt oder die anderen Regler bremst.
- Entrauschen, das auf Proxy und Export verschieden stark wirkt.
- Gespeicherte Werte, die das Web-Backend beim Lesen ablehnt (`extra="forbid"`).

## Datenmodell

`Adjustments` (lumen-core, TS, Backend-Schema) bekommt zwei Felder; `noiseReduction` bleibt
und bedeutet jetzt Luminanz-Entrauschen:

| Feld | Bereich | Default | Bedeutung |
|---|---|---|---|
| `noiseReduction` | 0..1 | 0 | Luminanz-Entrauschen (Staerke) |
| `noiseReductionColor` | 0..1 | 0 | Farb-Entrauschen (Staerke) |
| `noiseReductionDetail` | 0..1 | 0.5 | Detailschutz Luminanz (hoeher = mehr feine Struktur bleibt) |

Die Felder sind optional mit Default (alte Edit-States/Presets bleiben gueltig). Das Backend-Schema
`backend/schemas/adjustments.schema.json` und Pydantic nehmen sie auf, damit eine Rueckgabe an das
Web (falls je) nicht an `extra="forbid"` scheitert; das Web rendert sie nicht. Gruppe in
`edit-groups.json`: `detail` (dort liegen `sharpness`/`noiseReduction` heute). Der Schema-Sync-Test
und die N1-Vektoren werden nachgezogen. `.lumen`-Schema: `editState` folgt automatisch.

Hinweis: Web-Edits mit `noiseReduction = x` wirken im Desktop als Luminanz-Entrauschen `x`,
Farbe 0, Detail 0,5 (Folge von 4b).

## Pipeline (lumen-gpu)

### 1:1-Stufen (Goldens)

Wie GLSL (`frontend/src/editor/shaders.ts`), Reihenfolge unveraendert:
- 7c2 Lichterrettung nach der Tonkurve: reine Pixelrechnung im Develop-Pass.
- 7d Schaerfen: `hf = src - avg4(nachbarn)`; `c += hf * sharpness * 1.5`, clamp.
- 7e Lokaler Kontrast: `deltaY = Y(src) - gauss5x5(Y)`, Verhaeltnis auf `c`.
- `src` ist dabei das Quellpixel **nach** dem Entrauschen (wie im GLSL: `src.rgb` wird dort
  ueberschrieben), die Nachbarn kommen aus `denoised` (siehe „Abweichung vom GLSL“ unter
  „Entrauschen“; Korrektur Plan Task 12, vorher stand hier „aus der unbearbeiteten Quelle“).

### Detail-Cache (Pass-Cache, im Inneren mathematisch identisch)

`avg4` und `gauss5x5(Y)` sind lineare Filter mit Offsets in ganzen Texeln. Bilineares Sampling ist
linear, darum gilt im Bildinneren `filter(bilinear(quelle))(p) == bilinear(filter_an_texelmitten)(p)`,
auch unter Verzeichnung, TCA, Crop und Rotation (sie bestimmen nur den Abfragepunkt `src_uv`).
**Am Rand gilt das nicht** (Gegenpruefung, nachgerechnet): Liegt der Abfragepunkt im halben Texel
vor dem Rand (`x = uv*W - 0.5 < 0` bzw. `> W-1`, analog y), klemmt der direkte Pfad jeden Tap
einzeln, der Cache dagegen den schon gefilterten Wert; Abweichung bis ~32/255 an harten Kanten.
Darum:
- Ein Pass schreibt einmal `detail_cache: Rgba32Float` in Quellgroesse **plus 2 Texel je Seite**
  (`DETAIL_BORDER`, Manuel 1, 2026-12-05): Cache-Texel `j + 2` = `rgb = avg4`, `a = gauss5x5(Y)`
  am Quelltexel `j` fuer `j = -2 … size+1`, Taps per `textureLoad` mit auf `[0, size-1]`
  geklemmten Indizes (CLAMP_TO_EDGE an Texelmitten).
- **Rand ueber den erweiterten Cache (statt Randband):** Der direkte GLSL-Pfad rechnet
  `Σ w·bilinear(quelle, x + off)` mit geklemmten Indizes je Tap; ausgeschrieben ist das
  `(1-f)·C(j) + f·C(j+1)` mit `C(j) = Σ w·quelle[clamp(j + off)]` fuer **jedes** ganze `j`. Weil die
  Taps hoechstens 2 Texel reichen, ist `C(j)` fuer `j <= -2` gleich `C(-2)` und fuer `j >= size+1`
  gleich `C(size+1)`. Bilineares Lesen des erweiterten Caches mit geklemmten Cache-Indizes ist
  darum **ueberall** (Inneres, halber Randtexel, ausserhalb des Bildes unter Verzeichnung/Rotation)
  mathematisch gleich dem direkten Pfad; es bleibt nur die f32-Rundung (gemessen: 4 Loads gegen
  direkten Pfad mit exakter Interpolation max 0/255 am Rand, CPU-Referenz ≤ 1/255). Der
  25-Tap-Randcode ist aus `develop.wgsl` entfernt (kostete ~1,7 ms Registerdruck, Plan Task 8).
- **Lesen in Develop (`detail_at`, per Codegen angehaengt):** mit `FLOAT32_FILTERABLE` ein
  `textureSampleLevel` mit dem Develop-Sampler (LINEAR, CLAMP_TO_EDGE) an
  `(uv*size + 2) / (size + 4)` (Bindung 9 filterbar, `DetailFilter::Hardware`); ohne das Feature
  4 `textureLoad` an `x + 2`, `x = uv*size - 0.5`, Indizes auf den Cache geklemmt
  (`DetailFilter::Load4`). Beide Wege sind getrennte WGSL-Quellen (wgpu prueft Textur-Sampler-Paare
  auch in abgeschalteten `override`-Zweigen). Das Geraet fordert `FLOAT32_FILTERABLE` optional an
  (`OPTIONAL_FEATURES`); UHD 630 (anv), Radeon 680M (radv), llvmpipe und DX12 (auch WARP) bieten es,
  nur GL nicht. **Abweichung (Ruling Task 8b):** die Hardware-Gewichte haben 8 Bit
  Subtexel-Genauigkeit wie der WebGL-Sampler; an harten Kanten mit Schaerfen + lokalem Kontrast
  bis 3/255 gegen die exakte Interpolation, aber ≤ 1/255 gegen den direkten Pfad mit
  Hardware-Sampling (= GLSL). Goldens unveraendert gruen (76, max 1/255). Keine Mipmaps, kein
  Anisotropie-Sampler (Quelle hat eine Stufe; Test sichert das).
- TCA: Nachbarn wie im GLSL am gemeinsamen `src_uv` (G-Kanal-Position), nicht an den R/B-Positionen.
- Quelle des Caches ist die Textur, die Develop als Quelle liest: bei aktivem Entrauschen
  `denoised`, sonst `src_tex` (siehe unten, Abweichung vom GLSL bewusst). Neu gebaut bei neuer
  Quelle oder geaendertem Entrauschen, nie bei anderen Reglern.
- Aktiv nur, wenn `sharpness > 0.001` oder `|localContrast| > 0.001` (Schwellen wie GLSL; gilt fuer
  alle Stufen, auch Entrauschen und Lichterrettung). Flag in `Params` (160 B bleibt), sonst 1x1-
  Platzhalter.

### Entrauschen (neu)

Ort: wie heute vor dem Ton, beim Lesen der Quelle. Umsetzung als **Vorpass mit Cache**:
`denoised: Rgba16Float` (Quellgroesse) ersetzt im Develop die Quelltextur (Zentrum und TCA-Samples)
und ist Quelle des Detail-Caches.

**Abweichung vom GLSL (bewusst, Folge von 4b):** Im GLSL schaerft `entrauschtes Zentrum minus
unbearbeitete Nachbarn` — das bringt Rauschen zurueck. N5 nimmt die Nachbarn aus `denoised`. Kein
Golden kombiniert Entrauschen mit Schaerfen/lokalem Kontrast (`sets.json` geprueft: nur Einzel-Sets
`*-max`), die Goldens bleiben gueltig.

Verfahren (Gegenpruefung: eines genau festlegen, nicht zwei Qualitaetsversprechen addieren):
**lineares, unverkleinertes A-trous-Wavelet (B3-Spline, „Starlet") mit kalibrierter
nicht-negativer Garrote** (Spike Runde 2; anfangs Soft-Threshold), ohne Kantengewichte in der
Zerlegung. Begruendung: die Zerlegung bleibt linear,
damit ist die Rauschfortpflanzung pro Stufe exakt bekannt (Faktor je Stufe aus dem Kernel,
einmal numerisch bestimmt und als Konstante per Codegen); Kanten bleiben, weil ihre Koeffizienten
ueber der Schwelle liegen; keine Farbsaeume, weil Farbe getrennt geschrumpft wird.
1. Farbraum: lineares RGB → `Y, Cb, Cr` (BT.709-Gewichte, linear). Rueckweg exakt invers.
2. 5 Stufen, Kernel `[1,4,6,4,1]/16` separiert, Schrittweite `2^i`; Detail `d_i = c_{i-1} - c_i`.
   Je Stufe ein Fragment-Pass (Ping-Pong) plus Akkumulator fuer `sum(d_i')`.
3. Rauschmodell **signalabhaengig**: `sigma(Y)` in 8 Helligkeitsklassen (Klasse ueber das
   sRGB-kodierte Y), getrennt fuer Y, Cb, Cr; geschaetzt **nur aus schwach texturierten Bloecken**
   (Spike Runde 2): je Probe vier gerichtete 1D-Residuen der feinsten Stufe (waagerecht, senkrecht,
   zwei Diagonalen), je 8×8-Probenblock die Richtung mit dem kleinsten mittleren |Residuum|
   (Textur liegt meist in einer Richtung, Rauschen in allen), je Klasse der Median des
   texturaermsten Viertels der Bloecke mal numerischer Korrektur der Auswahl. Dazu eine
   **Rauschhuelle**: Sensorrauschen `var = a·x + b` waechst hoechstens mit der Wurzel der Helligkeit,
   also `sigma_k ≤ sigma_j · sqrt(x_k/x_j)` fuer jede dunklere gueltige Klasse j ≥ 1; sie kappt
   Klassen ohne flache Bloecke (sonnige Wiese: MAD der Runde 1 zaehlte dort Textur als Rauschen,
   20–30× zu hoch). Klasse mit weniger als 8000 Proben (`MIN_CLASS_SAMPLES`, ±15 % je Klasse)
   uebernimmt den Nachbarn. Stufe i nutzt `sigma_i(Y) = sigma(Y) · k_i` (Fortpflanzungsfaktor fuer
   weisses Rauschen); ein Modell je Stufe wurde gemessen und verworfen (Manuel a).
4. Schwellen (nicht-negative Garrote `d − t²/d` fuer |d| > t, sonst 0): Luminanz
   `t_i = noiseReduction · 3 · sigma_i`; `noiseReductionDetail` skaliert die Schwelle der Stufen 1–2
   mit `(1 − 0,8·detail)`. Farbe `t_i = noiseReductionColor · 3 · sigma_i · m` auf allen Stufen.
   Faktoren LG 3 / CG 3 / DG 0,8 vom Spike kalibriert (Startwerte waren 3/4/0,8). Monoton in jedem
   Regler; `noiseReduction = 0` → Luminanz unveraendert, Detail ohne Wirkung.
5. **Kantengefuehrte Chroma-Schwelle** (Spike: Farbsaum ohne sie 6–9/255 gegen Ziel 2/255): je Stufe
   und Pixel Fuehrungsdifferenz von `c_{i−1}` im Abstand ±2·Schrittweite waagerecht und senkrecht, je
   Kanal normiert mit ihrer Rauschstd (`g_i · sigma`, `g_i` numerisch wie `k_i`), `E` = Maximum ueber
   Y, Cb, Cr; `m = 1 − smoothstep(3, 6, E)`. Nur die Schwelle wird gefuehrt, die Zerlegung bleibt
   linear (Rauschfortpflanzung weiter exakt).
6. Aufloesung: Vorschau und Ziehbild rechnen auf ihrer Groesse. Die Schaetzung laeuft mit
   Schrittweite 2 (jede zweite Probe je Achse): vor `Editable` auf dem Proxy (~17 ms auf testbox),
   nach dem `Full`-Ereignis einmal auf dem vollen Decode (~100 ms, ersetzt das Proxy-Modell, das auf
   texturreichen Bildern hoeher liegt); umgerechnet auf die Zielgroesse (`sigma / f` fuer Box-Faktor
   f, Annahme unabhaengiges Rauschen; Abweichung misst der Test). Stufenzahl bleibt 5 auf jeder
   Groesse. Zusage nur „wahrnehmbar gleich"; fuer 100 %-Beurteilung rendert die Lupe (N7) den
   Ausschnitt nativ.
7. Interaktion: Ziehen an einem Entrauschen-Regler rechnet auf dem **Entrauschen-Ziehbild** (lange
   Kante `min(960, Ziehbild)`, das 1280er-Ziehbild kostet ~26 ms statt ~13 ms); Ziehen an jedem
   anderen Regler bleibt beim N4-Ziehbild. Veraltete Werte werden nie gerechnet (nur der neueste Wert
   zaehlt, wie der Mask-Effect-Cache). Loslassen rechnet auf dem Proxy. `Editable → Full` wechselt
   sigma ohne Flackern (alter Cache bleibt bis der neue fertig ist).
8. Kosten: 5 Stufen × 5+5 Taps (separiert) statt 25 → ~10 Loads/Stufe/Pixel; Speicher siehe unten.

### Speicher (Proxy 2560x1707, 4,37 MP)

| Puffer | Format | MB |
|---|---|---|
| Quelle (vorhanden) | Rgba16Float | 35 |
| `denoised` | Rgba16Float | 35 |
| Ping-Pong Glaettung ×2 | Rgba16Float | 70 |
| Detail-Akkumulator | Rgba16Float | 35 |
| `detail_cache` | Rgba32Float | 70 |
| Masken-Wirkung (N4) | Rgba16Float | 35 |

Spitze ~280 MB fuer den Proxy, Ziehbild klein. Ping-Pong und Akkumulator werden nach dem Vorpass
freigegeben oder aus einem Pool wiederverwendet. Export (N8): Kachelrand ≥ 62 Texel (kumulative
Reichweite 2·(1+2+4+8+16)), plus 2 Texel Detail-Cache; sigma global, nie pro Kachel.

### Develop-Pass

Develop liest bei aktivem Entrauschen `denoised` statt `src_tex` fuer das Zentrumspixel und
TCA-Samples; Nachbarn fuer Schaerfen/lokalen Kontrast kommen aus `detail_cache`.
Bypass („Vorher"): zeigt die Quelle **ohne** Entrauschen (Geometrie bleibt wie heute). Im GLSL lag
Bypass hinter dem Entrauschen; mit dem neuen Verfahren ist „Vorher/Nachher" beim Entrauschen der
wichtigste Vergleich. Entscheidung Claude, Kosten falls falsch: eine Zeile.
Lichterrettung bleibt eine heuristische Farbkorrektur nach der Tonkurve (kein Rueckholen
verlorener RAW-Information); Name in der UI bleibt „Lichter retten" wie im Web.

## UI (app/lumen)

- Panel „Detail" (neu, `PanelDesc`, nach „Farbe"/HSL): Schaerfen, Lokaler Kontrast,
  Entrauschen: Luminanz, Detail, Farbe.
- Lichterrettung ins Panel „Licht" (nach Weiss/Schwarz).
- Test `builtin_panels` verbietet die N5-Regler heute ausdruecklich; wird umgedreht.
- Alle Texte in `strings.rs` mit Umlauten; Test-IDs wie Web-`data-testid` wo vorhanden, sonst
  neue IDs in `ui/ids.rs`.
- Bypass/Vergleich: unveraendert.
- Autosave/Undo: die drei neuen Felder wie jeder Regler.

## Tests

- Goldens: 3 bisher geskippte Sets werden geprueft (`GEPRUEFT_N5`); das Set fuer Entrauschen
  (Web-Bilateral) bleibt dauerhaft gezaehlter SKIP mit Begruendung „Verfahren ersetzt (N5, 4b)".
- Detail-Cache-Paritaet: Cache-Pfad vs. direkter Pfad mit derselben Interpolation ≤ 1/255
  (eigener Test, auch unter Verzeichnung + Rotation), fuer beide Lesewege (Hardware, 4 Loads).
- Detail-Cache-Rand: alle vier Raender und Ecken, UV ausserhalb des Bildes, Subtexel-Positionen,
  1xN- und Nx1-Bilder, TCA an, Rotation 45°: Cache-Pfad vs. direkter Pfad ≤ 1/255 ueberall;
  `detail_at` beider Lesewege gegen eine CPU-Referenz des direkten Filters ≤ 1/255; Rueckfall per
  Test erzwungen.
- Entrauschen, synthetisch (Werte X/Y/Z legt der Spike fest, **vor** dem Tuning, und sie stehen im
  Plan): signalabhaengiges Rauschen (Poisson+Gauss) und raeumlich korreliertes Rauschen auf
  Flaechen, Stufenkanten, gleichhellen Farbkanten (Rot/Gruen gleiches Y), feinem Streifenmuster
  (Haar/Stoff-Ersatz), dunklen Schatten und gesaettigten Farben. Pruefen: PSNR-Gewinn ≥ X dB,
  Kantenbreite (10–90 %) waechst ≤ Y %, Halo-Ueberschwinger ≤ Z, Streifen-Kontrast bleibt ≥ W %,
  Farbsaum an gleichhellen Farbkanten ≤ V. Rauschfreies Bild: Abweichung ≤ 1/255 bei allen Reglern.
  Gesetzt (Plan Task 1): X 5,52 dB, Y 20 %, Z 2/255, W 70 %, V 2/255, Chroma-Rest ≤ 20 %;
  korreliertes Rauschen ≥ X/3 = 1,84 dB (gelockert, Manuel a), Schatten/gesaettigt ≥ X − 1 dB.
- Monotonie: jeder Regler aendert den Rauschrest monoton; Luminanz 0 → Detail ohne Wirkung.
- Vorschau/Export: Vollbild entrauschen + box_downscale vs. Proxy entrauschen, fuer Faktoren 2, 3,
  und nichtganzzahlig (Z6III 6048→2560); Mittel ≤ 2/255 **und** p95 ≤ 6/255.
- Interaktion (UHD 630, nicht WARP): kalter Cache, schnelle Reglerfolge (nur letzter Wert
  gerendert), `Editable → Full` ohne Flackern; `denoise_drag_ms`/`denoise_proxy_ms` im Bench.
- Echte Bilder: High-ISO-Fixture aus dem Korpus (falls keine da: eines ergaenzen) als Sicht-Golden
  der Desktop-Ausgabe (eigene Referenz, nicht Web).
- Regler 0: Bit-identisch zu N4 (kein Pass, kein Look-Drift).
- Bench: Frame-Set `detail` (alle vier Stufen an, Entrauschen-Cache warm), `detail_p95` < 9,6 ms;
  Diagnose (kein Gate): `denoise_pass_ms` auf Proxy und Ziehbild.
- Windows-VM: neue Tests laufen auf WARP (Funktion), Rechte-SKIPs unveraendert.

## Offene Punkte fuer den Builder (vom Spike entschieden)

- Schaetzung auf der CPU (4 Threads), keine GPU-Reduktion.
- Fragment-Vorpass; Compute war 2,2× langsamer.
- Faktoren LG 3 / CG 3 / DG 0,8; `k_i` = 0,890796 / 0,200664 / 0,085508 / 0,041217 / 0,020425.

## Offene Punkte fuer N8 (Export)

- **Korreliertes Rauschen in voller Aufloesung**: Demosaik korreliert das Rauschen ueber wenige
  Pixel; mit `sigma · k_i` sind die Schwellen der Stufen 2–3 dort zu klein (synthetisch 3×3-Box:
  Gewinn ~2 dB statt der zuerst geforderten 2,76 dB). Auf dem Proxy ist das Rauschen nach der
  Verkleinerung fast weiss. Im Export mit echten Bildern pruefen: (b) Stufenmodell mit
  Stufen-Huelle (`s_i/k_i` ab Stufe 3 nicht weiter wachsen lassen bzw. auf ein Vielfaches von
  Stufe 1 deckeln), (c) Stufenmodell nur fuer den Export in voller Aufloesung (dann
  „Proxy und Export gleich stark“ und der Paritaetstest neu definieren). Das ungedeckelte
  Stufenmodell (Spike Runde 3) ist auf echten Bildern verworfen.
- **Kacheln und Rauschmodell im Export**: Kachelrand ≥ 62 Texel (Starlet-Reichweite
  2·(1+2+4+8+16)) plus 2 Texel Detail-Cache (`DETAIL_BORDER`), also ≥ 64 Texel Ueberlappung; sigma
  global aus dem vollen Decode (`estimate_noise(voll, 2)`, wie die App nach `Full`), nie pro Kachel
  schaetzen (sonst Helligkeits-/Rauschspruenge an Kachelgrenzen).

## Reihenfolge (fuer den Plan)

1. **Spike** (Wegwerf, nur Messung): Starlet-Entrauschen auf Proxy und Ziehbild auf der UHD 630,
   Qualitaet an den synthetischen Faellen und einem High-ISO-RAW. Ergebnis: Grenzen
   `denoise_drag_ms`/`denoise_proxy_ms`, Testwerte X/Y/Z/W/V, Startfaktoren. Faellt der Spike
   bei Leistung oder Qualitaet durch, kommt Manuel vor dem Weiterbauen dran.
2. Lichterrettung, Detail-Cache, Schaerfen, lokaler Kontrast (Goldens).
3. Datenmodell + Schema + Vektoren.
4. Entrauschen-Vorpass, Cache, Interaktion.
5. UI-Panels, Bench-Gate, Windows-Check.

## Nachtrag N5-Plan (2026-12-05, Plan Task 12)

Wie gebaut (Plan `docs/superpowers/plans/2026-12-04-n5-detail.md`, Ledger `...-n5-ledger.md`). Der
Spike-Teil (Garrote, kantengefuehrte Chroma-Schwelle, Schwachtextur-Schaetzung, 960er-Ziehbild,
gelockertes Kriterium „korreliertes Rauschen“) steht seit Plan Task 1d oben im Text.

- **`Params` bleibt 160 B, dafuer ein Bitfeld** (Plan-Ruling 1): Offsets 0–36 Regler, 40
  `process_version`, 44 `flags`, 48 `highlight_recovery`, 52 `sharpness`, 56 `local_contrast`, 60
  Reserve, 64–159 HSL. `flags`: `TONE_CURVE = 1`, `BYPASS = 2`, `MASK_EFFECT = 4`, `DETAIL = 8`
  (WGSL `FLAG_*` per Codegen); `tone_curve_active`, `bypass`, `mask_effect_on`, `target_size` entfallen.
- **Vorpaesse synchron im Render-Encoder** (Ruling 2), nur bei Cache-Fehlschlag, Reihenfolge
  `denoise-*` (11 Paesse) → `detail-cache` → `mask-effect` → `develop`. „Nur der neueste Wert
  zaehlt“ folgt aus „hoechstens ein Render je `logic()`“; kein Frame ohne Entrauschen zwischen altem
  und neuem Cache. Caches: je LRU mit 2 Eintraegen (`lru.rs`, gemeinsam mit der Masken-Wirkung);
  Entrauschen-Schluessel = Quell-ID (`SourceTexture::id`, eindeutig je Upload) + Groesse + Regler
  (unter der Stufenschwelle = 0, Detail = 0 bei Luminanz aus) + `sigma` nach `scaled(lange Kante)`;
  Detail-Schluessel = Eingang (Quelle oder Entrauschen-Schluessel) + Groesse. Bindung 1 ist bei
  aktivem Entrauschen `denoised`, sonst die Quelle (Bypass immer die Quelle).
- **Fragment-Paesse** (Ruling 4): Compute im Spike 2,2× langsamer (Ziehbild 49,0 gegen 22,2 ms
  Mittel). Schreibweise: Stufe i = 1..5 mit Schrittweite `2^(i-1)` = Spec „`2^i`, i = 0..4“, gleiche
  Reichweite 62 Texel. Je Stufe `denoise-h{i}` und `denoise-v{i}` (MRT: `c_i` + `d_i'` additiv in den
  Akkumulator), dann `denoise-compose`.
- **Klassierung ueber `Y(c_1)` in allen Stufen** (Ruling 5): `denoise-v1` schreibt `Y(c_1)` linear
  in `class_y` (`R16Float`, Quellgroesse); die Stufen 2–5 lesen es und rechnen selbst nach sRGB. Die
  Stufentabelle `s_i[k] = sigma[k] · k_i` liegt als `array<vec4<f32>, 8>` im Stufen-Uniform
  (`DenoiseLevel`, 160 B); der Shader interpoliert linear zwischen den Klassenmitten.
- **Zwei neue Felder ohne Vektordrift** (Ruling 6): `AdjustmentKey::ALL`/`ADJUSTMENTS` bleiben die 14
  Web-Regler, neu `AdjustmentKey::DESKTOP` (2) und `EVERY` (16), `DESKTOP_ADJUSTMENTS`; TS
  `DesktopAdjustmentKey`/`DESKTOP_ADJUSTMENTS`, `webgl.ts` und `EditorSidebar.tsx` iterieren weiter nur
  `ADJUSTMENTS` (sonst wirft `webgl.ts` „Uniform … nicht gefunden“). Fehlende Felder = Standard (0 /
  0,5) in `apply_adjustments`, TS `mergeGroups`, Python `merge_edit_state`; Vektor-Fall in
  `editor_store`.
- **Panel-Reihenfolge** (Ruling 8): Licht, Farbe, Lokal, HSL, Tonkurve, **Detail**, Geometrie,
  Objektiv; Detail zugeklappt, Kopf `editor-section-detail-toggle`; Detail-Regler deaktiviert,
  solange `noiseReduction` ≤ 0,001.
- **Banner „ausstehende Stufen“ entfernt** (Ruling 9): `PendingStage`/`pending_stages` und der Banner
  sind weg (Plan Task 9); die Goldens SKIPpen `noise-max` ueber die explizite Liste `ERSETZT_N5`.
- **Detail-Variante** (Ruling 10 griff): `override DETAIL_STAGE` ist das vierte Varianten-Bit,
  `Variant::COUNT` 16 (Labels `…-d1`), Uber = `develop-m1-t1-l1-d1`.
- **Spike-Stop-Grenzen** (Ruling 13, Builder-Vorschlag, alle eingehalten): Ziehbild ≤ 16 ms (13,33),
  Proxy ≤ 100 ms (89,74), Schaetzung voll ≤ 800 ms (97,7), Proxy-Schaetzung ≤ 40 ms (17,3), Zusatz-
  speicher ≤ 350 MB (253,3).
- **Paritaet Cache ↔ direkt** (Ruling 14, durch Manuel 1 / Plan Task 8b geaendert): der Override
  `DETAIL_DIRECT` und der Randband-Code sind entfernt; der direkte Pfad existiert nur noch als
  Test-Shader (`__develop_wgsl_mit_detail_at`). `Load4` wird gegen den direkten Pfad mit exakter
  Interpolation geprueft (≤ 1/255, am Rand gemessen 0), `Hardware` gegen den direkten Pfad mit
  Hardware-Sampling (≤ 1/255; auf DX12-WARP rundet dessen Sampler anders, dort `Hardware` gegen exakt
  ≤ 3/255, Ruling Task 11); `detail_at` beider Wege ≤ 1/255 gegen eine CPU-Referenz.
- **Entrauschen-Ziehbild** (Ruling 15) `min(960, drag_proxy_long_edge(proxy))`, eigene Textur nur bei
  Kante < Ziehbild-Kante (Z6III: 960x640), sonst Rueckfall `DenoiseDrag` → `Drag` → `Full`.
- **Garrote mit kantengefuehrter Chroma-Schwelle** (Ruling 16): Faktoren `gains` je Stufe rechnet die
  CPU (`level_uniforms`); der Shader kennt nur `NOISE_CLASSES` und `DENOISE_LEVELS` per Codegen.
- **Korreliertes Rauschen** (Ruling 17): Testgrenze ≥ `X_Y`/3 = 1,84 dB, Ziel fuer N8 offen (oben).
- **Speicherspitze**: geplant ~315 MB (ein Puffer T mehr fuer die Trennung h/v); gemessen
  zusaetzlich zur Quelle beim Proxy 253,3 MB (T, A, B, Akkumulator, `class_y`, `denoised`,
  Detail-Cache), plus Masken-Wirkung aus N4. Der erweiterte Detail-Cache waechst um 2 Texel je Seite
  (vernachlaessigbar).
- **Rauschmodell-Lebenszyklus** (Plan Task 9): Proxy-Schaetzung `estimate_noise(proxy, 2)` auf
  `lumen-prepare` vor dem Upload (zaehlt in `editable_ms`, +11–13 ms), nach `Full` ein eigener
  `PrepareJob::Noise` auf dem vollen Decode; ein volles Modell ersetzt das Proxy-Modell, nie
  umgekehrt; Modelle einer alten Generation werden verworfen.
- **Gates (gemessen, testbox UHD 630, schlechtester von 5 nach Plan Task 8b)**: `detail_p95` 9,15 ms
  (< 9,6), `denoise_drag_ms` 11,88 (≤ 16), `denoise_proxy_ms` 84,03 (≤ 114); N4-Gates gruen
  (`core_p95` 7,70, `edit_p95` 8,65, `heavy_p95` 9,12, `heavy_drag_p95` 4,80), bearbeitbar
  1 670 ms. Software-Adapter: alle sieben Frame-Gates SKIP, die Entrauschen-Serien werden dort nicht
  gemessen (Ruling Task 11).
- **Export-Hinweise fuer N8**: siehe „Offene Punkte fuer N8“ (Kachelrand ≥ 62 + 2 Texel, sigma global
  aus dem vollen Decode).
