# Was Hobbyfotografen an RAW-Editoren und Bildverwaltung stört – und was sie sich wünschen

Stand: 2026-11-30 · Recherche: Websuche (Abrufdatum aller Quellen 2026-11-30)
Kontext: Lumen · light, native Desktop-App (egui + wgpu, LibRaw) für Linux und Windows, Hauptnutzer: Amateur mit Nikon Z6III.

## Methode und Grenzen

- Durchsucht wurden Adobe-Community, DPReview/Fred Miranda, pixls.us (darktable), Capture-One- und DxO-Foren,
  Trustpilot, KDE-Mailinglisten, Fachpresse (PetaPixel, Fstoppers, Digital Camera World, TechRadar, SLR Lounge,
  Amateur Photographer, DOCMA, Linux Magazine) sowie deutsche Foren (DSLR-Forum, Systemkamera-Forum).
- **Reddit war für das Recherchewerkzeug gesperrt** (Crawler-Block). Reddit-Stimmen fehlen daher direkt; Foren,
  Trustpilot und Presseberichte decken dieselben Themen ab, aber die Häufigkeitsangaben sind qualitativ.
- Häufigkeit: **viele** = in vielen unabhängigen Quellen und Jahren, **einige** = mehrere Quellen, **wenige** =
  vereinzelt. Forenbeiträge sind Anekdoten, keine repräsentative Umfrage. Ältere Quellen sind markiert.
- Zitate sind kurz und wörtlich (englische im Original), Paraphrasen sind als solche gekennzeichnet. Keine
  personenbezogenen Daten übernommen (Foren-Nicknames weggelassen).

## Kurzfassung

1. **Abo und Preis** ist das lauteste Thema überhaupt – Adobe (Preiserhöhungen 2025/2026, 20-GB-Plan für
   Neukunden weg), Capture One (Perpetual-Lizenz entwertet, +6 % 2026), Skylum (Auto-Verlängerung). Hobbyisten
   wollen Einmalkauf oder gar nichts zahlen.
2. **Geschwindigkeit und Stabilität** kommt direkt danach – Lightroom Classic nach Updates (14.4, 15.0) teils
   unbenutzbar langsam, große Kataloge träge, AI-Denoise bricht ein. Gewünscht: „Geschwindigkeit, Stabilität,
   ein reibungsloser Workflow“ statt neuer KI-Gimmicks.
3. **KI ja, aber mit Kontrolle und ohne Cloud-Zwang** – KI-Masken und KI-Entrauschen sind die Features, die
   niemand mehr hergeben will; generative KI und Online-Pflicht für KI-Assistenten stoßen auf Ablehnung.
4. **Lock-in und Migration** – Bearbeitungen stecken im Katalog bzw. proprietären Sidecars; Wechsel verliert
   Entwicklungen, oft auch Sterne/Labels. Sidecar-Chaos (LrC 15: XMP + ACR getrennt) nervt.
5. **Lernkurve/UI** – darktable gilt als mächtig, aber überfordernd („6 bis 9 Monate“); digiKam überladen.
6. **Linux** – keine kommerzielle Lösung (Adobe, Capture One, DxO, Luminar fehlen), nur FOSS.
7. **Nikon HE/HE\*** – kommerzielle Tools können es, FOSS (LibRaw/rawspeed) nicht; Ausweg nur DNG-Konvertierung.

---

## Themen-Cluster

### 1. Abo-Zwang, Preiserhöhungen, Lizenzänderungen — Häufigkeit: **viele**

**Betrifft:** Lightroom/Lightroom Classic (Adobe Photography Plan), Capture One, Luminar Neo, teils DxO (teure
Jahres-Upgrades), Topaz (nur noch Abo).

- Adobe hob die monatlich gezahlten Fotopläne ab Januar 2025 an und nahm den 20-GB-Fotoplan für Neukunden aus dem
  Programm; Fstoppers titelte „Adobe's 50% Kick in the Teeth“. Seit März 2026 steigt auch der Lightroom-1-TB-Plan
  (monatlich 17,99 → 22,49 USD). [Fstoppers](https://fstoppers.com/software/unhappy-about-adobes-50-kick-teeth-heres-what-can-687956),
  [Digital Camera World](https://www.digitalcameraworld.com/tech/software/adobe-lightroom-and-photoshop-cost-increasing-for-2025),
  [Adobe Help FAQ](https://helpx.adobe.com/ca/lightroom/desktop/kb/lightroom-1tb-plan-faq.html)
- DOCMA (Juni 2026): Fotoplan von 9,99 auf 23,79 €/Monat für Neukunden; „Die Preispolitik wirkt wie ein Relikt
  aus Zeiten, in denen Alternativen fehlten.“ [DOCMA](https://www.docma.info/blog/adobe-am-scheideweg-warum-viele-profis-jetzt-das-abo-kundigen-und-was-das-fur-die-zukunft-der-bildbearbeitung-bedeutet)
- Systemkamera-Forum-Umfrage (Juli 2025, 141 Stimmen): Mehrheit nutzt noch den alten 20-GB-Plan und kauft
  rabattierte Prepaid-Abos; ein Teilnehmer nennt die Preise „radikal unverschämt“. Gegenstimme: Umlernen kostet
  mehr als ein paar Euro im Monat. [Systemkamera-Forum](https://www.systemkamera-forum.de/topic/139197-umfrage-adobe-lightroom-abo-eure-fragen/)
- Hobbyisten in der Adobe-Community: „Please offer a budget friendly subscription that contains only Lightroom
  Classic. Lots of hobby photographers do not want Lightroom mobile, cloud storage or websites.“
  [Adobe Community](https://community.adobe.com/t5/lightroom-classic-discussions/lrc-and-lr-and-use-of-1tb-of-cloud-storage/td-p/12800550);
  ein anderer kündigte nach zehn Jahren (Okt. 2025). [Adobe Community](https://community.adobe.com/questions-675/lrc-subscription-alternative-968950)
- Capture One (2022/2023, älter, aber nachwirkend): Perpetual-Käufe ohne Feature-Updates; Kunden empfanden das
  als verkapptes Abo. 2024 +344 % bei Mehrplatz-Plänen, 2026 +6 % auf alle Produkte.
  [PetaPixel 2022](https://petapixel.com/2022/12/07/capture-ones-actions-say-perpetual-software-just-isnt-profitable-enough),
  [PetaPixel 2026](https://petapixel.com/2026/05/27/capture-one-to-increase-all-product-prices-by-6/),
  [Newsshooter 2026](https://www.newsshooter.com/2026/06/01/capture-one-raises-prices-again-is-it-still-worth-it-or-time-to-jump-ship/)
- Skylum/Luminar: Trustpilot-Bewertungen (Anfang 2026) loben Support, beklagen aber Auto-Verlängerung „without
  any notice“ und nicht mehr startende Lifetime-Produkte. Ältere Kritik: bei jeder Umbenennung (Luminar → AI →
  Neo) erneut zahlen. [Trustpilot Skylum](https://ca.trustpilot.com/review/skylum.com?page=2),
  [bythom 2022](https://www.bythom.com/newsviews/2022-newsviews/how-to-annoy-users.html)
- Affinity (Canva) ist seit Okt. 2025 kostenlos; Kritik dort: Pflicht-Canva-Konto zur Aktivierung statt
  versprochener Dauerlizenz. [Digital Camera World](https://www.digitalcameraworld.com/tech/software/theres-no-catch-canva-founder-tells-photographers-shouldnt-worry-about-affinity-going-free),
  [Creative Bloq](https://www.creativebloq.com/design/design-software/free-affinity-app-sparks-huge-debate-among-artists-and-designers)

**Was Nutzer wollen:** Einmalkauf (genannt: bis ca. 150–200 USD) mit langer Update-Zeit, kein Konto, kein
erzwungener Cloud-Speicher, keine „Rename = neu kaufen“-Tricks, transparente Verlängerung.

### 2. Geschwindigkeit, große Kataloge, Regressionen nach Updates — Häufigkeit: **viele**

**Betrifft:** Lightroom Classic (Hauptkritik), Lightroom cloud, Luminar, digiKam, Excire-Import, ON1.

- Adobe-Community 2025: „LR Classic has become monstrously slow“; 30–45 s beim Wechsel eines Bildes im Filmstreifen
  (4.000-Bilder-Katalog, M1 Max). Ein Adobe-Mitarbeiter bestätigt: „LRC used to operate smoothly, but recent updates
  seem to be problematic.“ Ähnliche Threads zu 14.4 und 15.0/15.0.1.
  [Thread 1](https://community.adobe.com/t5/lightroom-classic-discussions/lr-classic-has-become-monstrously-slow/m-p/15421496),
  [Thread 2](https://community.adobe.com/t5/lightroom-classic-discussions/select-any-image-in-the-filmstrip-and-it-takes-30-45-seconds/m-p/15383975/highlight/true),
  [Thread 15.0](https://community.adobe.com/t5/lightroom-classic-discussions/extremely-slow-lr-classic-since-upgrading-to-15-0-and-now-15-0-1/td-p/15628633)
- Große Kataloge: 500.000-Bilder-Katalog auf 16-Kern-Ryzen: „Importing is painfully slow and only seems to use 1-2
  cores.“ [Adobe Community](https://community.adobe.com/t5/lightroom-classic-discussions/performance-slow-on-large-catalog-540k-images/td-p/14868732)
- AI-Denoise: auf NEF „unusable“ auf M1-iMac (Aug. 2025); wird nach mehreren Bildern langsamer (Dez. 2025); Batch
  fünfmal langsamer als Einzelbild. [Adobe Community](https://community.adobe.com/t5/lightroom-classic-discussions/performance-issue-on-silicon-imac-since-lrc-14-4-update/m-p/15486174),
  [Adobe Community](https://community.adobe.com/questions-675/ai-denoise-performance-degrades-dramatically-after-repeated-use-and-only-recovers-after-os-restart-1617594)
- Adobe selbst 2024: Performance sei „long been a sticking point“. [PetaPixel](https://petapixel.com/2024/10/14/adobe-lightroom-promises-much-needed-performance-gains/)
- Culling: „Lightroom is notoriously slow at loading raw files and therefore, culling thousands of images can take
  hours.“ (älter) [Fstoppers](https://fstoppers.com/education/faster-way-sort-through-large-batches-raw-images-297182)
- digiKam: langsamer Start/Anzeige bei ~30.000 Bildern (Bugreport Mai 2025), langsame Vorschau (Okt. 2025).
  [KDE Bug 503898](https://bugs.kde.org/show_bug.cgi?id=503898), [digikam-users](https://mail.kde.org/pipermail/digikam-users/2025-October/037719.html)
- Excire: Import ca. 30 min für 1.900 Bilder (Review Feb. 2025, laut Suchauszug).
  [Hutchinson](https://ahutchinson.substack.com/p/excire-2025-indepth-review-a-lightning)
- ON1 2026: „It has been problematic from day one.“ (Forum); Kritik an fehlerhafter Lichter-/Tiefen-Wiederherstellung.
  [Fred Miranda](https://www.fredmiranda.com/forum/topic/1938209/), [PetaPixel](https://petapixel.com/2026/09/10/on1-photo-raw-2027-promises-much-better-image-quality/)

**Was Nutzer wollen:** DOCMA fasst es zusammen: „Die eigentlichen Wünsche: Geschwindigkeit, Stabilität, ein
reibungsloser Workflow“. Konkret: sofortiges Blättern, Nutzung aller Kerne, keine Verschlechterung durch Updates,
Stabilität mit 100k+ Bildern. Schnelle Viewer (FastRawViewer, Photo Mechanic) werden genau dafür geliebt.

### 3. KI: geliebt für Masken/Entrauschen, abgelehnt als Gimmick, Cloud-Zwang, Kontrollverlust — Häufigkeit: **einige bis viele**

**Betrifft:** Lightroom (Generative Remove, Credits), Luminar Neo (KI-Assistent online), ON1 (unzuverlässige
KI-Masken), DxO (KI-Masken unter Windows holprig).

- „Adobe's obsession with shoving Generative AI into every corner of the interface“ (Digital Camera World, Nov. 2026).
  [Digital Camera World](https://www.digitalcameraworld.com/tech/software/lightroom-is-brutal-but-what-are-your-options-if-you-want-to-use-something-else-for-your-photos-these-are-the-ones-id-consider)
- Systemkamera-Forum (2025): „dann wünsche ich mir eine KI-freie Variante“ (würde dafür sogar mehr zahlen).
  [Systemkamera-Forum](https://www.systemkamera-forum.de/topic/139197-umfrage-adobe-lightroom-abo-eure-fragen/)
- TechRadar LrC-2026-Review: KI spart Zeit, Qualität schwankt, „next to no control over the output of AI“;
  Generative Credits teuer. [TechRadar](https://www.techradar.com/pro/software-services/adobe-lightroom-classic-2026-review)
- Luminar Neo 2026: KI-Assistent braucht Internet, Reviewer wünscht „easier access to privacy information“.
  [SLR Lounge](https://www.slrlounge.com/luminar-neo-2026-review/)
- Gegenpol: KI-Masken haben „drastically sped up our editing workflow“; Masken-Verfeinerung (Feather/Edge) sei
  „perhaps the best addition for most photographers“ (Aug. 2026). [PetaPixel](https://petapixel.com/2026/08/06/lightroom-classics-masking-just-got-much-better/)
- ON1 2026: KI-Motivmaske unzuverlässig, Maskenoptionen verwirrend. [Digital Camera World](https://www.digitalcameraworld.com/cameras/on1-photo-raw-2026-review-its-hard-not-to-like-this-affordable-do-it-all-photo-editing-program)

**Was Nutzer wollen:** KI als Werkzeug (Motiv/Himmel/Person maskieren, Entrauschen, Culling-Hilfe) – lokal,
nachvollziehbar, korrigierbar, abschaltbar. Keine generative Bildveränderung im Kern, keine Credits.

### 4. Lock-in: Katalog, Sidecars, Migration — Häufigkeit: **einige bis viele**

**Betrifft:** Lightroom Classic (Katalog), Lightroom cloud (Originale in der Cloud), Capture One, DxO (.dop),
Luminar (Katalog ohne Sidecar), alle beim Wechsel.

- DSLR-Forum (mehrere, teils ältere Threads): Katalog-Migration „immer gescheitert“; beim Wechsel DxO/Exposure →
  Lightroom gehen Bewertungen und Zuschnitte verloren; Presets nicht übertragbar.
  [DSLR-Forum](https://www.dslr-forum.de/threads/kaufberatung-alternative-zu-lightroom-kein-abo-modell.2116043/),
  [DSLR-Forum](https://www.dslr-forum.de/threads/lightroom-ersatz-gesucht.2065860/)
- XMP standardisiert Speicherung, nicht Interpretation; darktable-Import von LR-Edits „will never give identical
  results“. [darktable-Handbuch](https://docs.darktable.org/usermanual/stable/en/overview/sidecar-files/sidecar-import/)
- Migrations-Ratgeber: virtuelle Kopien, Sammlungen und KI-Edits übertragen sich nirgendwohin; vor dem Wechsel
  fertige JPEG/TIFF exportieren. [shutterdev](https://shutterdev.com/blog/free-lightroom-alternatives)
- LrC 15 (Nov. 2025): Aufspaltung in XMP- und ACR-Sidecars „creates an extreme mess for people that have to rename
  files after the fact“; Wunsch: „a toggle to force Lightroom to go back to JUST XMP files“.
  [Adobe Community](https://community.adobe.com/t5/lightroom-classic-discussions/p-a-toggle-to-force-lightroom-to-go-back-to-just-xmp/td-p/15583302)
- Lightroom cloud: Originale nur in der Cloud, ein Katalog, keine Ordner – „one of my biggest complaints“.
  [Photofocus](https://photofocus.com/opinion/adobes-recent-gaffe-with-lightroom-shows-why-cloud-storage-cant-be-the-only-storage/)
- Gegenmodell: Excire wird gelobt, weil Trennung von Verwaltung und Entwicklung „offers greater flexibility,
  allowing you to switch editing tools“. [Hutchinson](https://ahutchinson.substack.com/p/excire-2025-indepth-review-a-lightning)

**Was Nutzer wollen:** Ordner bleiben Ordner, Sterne/Labels/Stichwörter in Standard-XMP, ein Sidecar pro Bild,
umbenennungsfest; Import aus Lightroom (mindestens Metadaten); Export-Ausweg (TIFF/DNG mit Entwicklung).

### 5. Lernkurve, UI-Komplexität, verwirrende Werkzeugvielfalt — Häufigkeit: **einige**

**Betrifft:** darktable (Haupt), digiKam, Capture One, DxO, ON1-Masken.

- darktable-FAQ selbst: „the initial learning curve can be steep“. Review zu darktable 5.0: Meisterschaft „will
  easily take the best part of 6 to 9 months“. [darktable FAQ](https://www.darktable.org/about/faq/),
  [digitec](https://www.digitec.ch/en/page/raw-developer-darktable-leaves-me-completely-in-the-dark-43115)
- pixls.us (Sept. 2026): „the overabundance of modules which I see as an unnecessary … source of confusion“;
  Wunsch: „Ideally there should be one tone mapper“. Doku verweist Schatten/Lichter-Nutzer auf den Tone Equalizer –
  „a bit confusing to say the least“. [pixls.us](https://discuss.pixls.us/t/whats-so-hard-about-darktable/60697?page=6)
- PC-Welt: darktable ist das „anspruchsvollste“ Linux-RAW-Programm. [PC-Welt](https://www.pcwelt.de/a/linux-tipps-und-tools-fuer-fotografen,3451782)
- digiKam: überladenes Dashboard, schwer zu findende Grundfunktionen (Reviews, gemischtes Alter; 9.0 von März 2026
  modernisiert die UI). [heise](https://heise.de/-11205886), [AlternativeTo](https://alternativeto.net/software/digikam/about/)
- DxO PhotoLab 9: „quite technical and complicated in parts“, Bibliothek „functional but underpowered“.
  [lifeafterphotoshop](https://lifeafterphotoshop.com/dxo-photolab-9-review/), [Amateur Photographer](https://amateurphotographer.com/review/dxo-photolab-9-review/)
- Gegenbeispiel RapidRAW (2025): Nutzer freuen sich über „a Lightroom alternative that does look like Lightroom“ und
  einen „simple, no nonsense workflow without all the bloat“. [Linux Mint Community](https://community.linuxmint.com/software/view/io.github.CyberTimon.RapidRAW)

**Was Nutzer wollen:** vertraute Lightroom-Grundlogik (Grundeinstellungen oben, Slider statt Pipeline-Theorie),
ein Werkzeug pro Aufgabe, gute Standard-Darstellung ohne Einarbeitung, Fortgeschrittenes verborgen.

### 6. Linux-Unterstützung — Häufigkeit: **einige** (in Linux-Kreisen durchgehend)

- Keiner der kommerziellen Anbieter (Adobe, Capture One, DxO, Skylum, ON1) bietet Linux an; Lightroom unter Wine
  „unusable“, Capture One installiert nicht. Empfehlungen laufen immer auf darktable/RawTherapee/digiKam/RapidRAW
  hinaus, oft als Kombination Entwickler + separate Verwaltung.
  [Zorin Forum](https://forum.zorin.com/t/adobe-lightoom-or-capture-one/61333),
  [Framework Community](https://community.frame.work/t/photo-editing-raw-photo-processing-options-on-linux/37524),
  [tutsplus](https://photography.tutsplus.com/tutorials/how-to-get-started-with-darktable-lightroom-alternative--cms-27702)

**Was Nutzer wollen:** ein „Lightroom-artiges“ All-in-one mit gutem Katalog nativ unter Linux – die Lücke ist real.

### 7. Kamera-Unterstützung, insbesondere Nikon HE/HE\* — Häufigkeit: **einige** (für Nikon-Z-Nutzer zentral)

- Adobe, Capture One (seit 15.4.x, 2022) und DxO PhotoLab (seit 6.4, 2023) lesen HE/HE\*.
  [Capture One Forum](https://support.captureone.com/hc/en-us/community/posts/4415914839441/comments/4416247226897),
  [Z System User](https://www.zsystemuser.com/nikon-z-system-news-and/2023-newsviews/dxo-adds-high-efficiency.html)
- FOSS (LibRaw, rawspeed → darktable, RawTherapee, digiKam) liest HE/HE\* nicht; darktable zeigt nur die
  eingebettete Vorschau. pixls.us (2025): „I wouldn't hold my breath waiting for open source support“; Ausweg
  Adobe DNG Converter; „I personally would not want to buy a camera that could not be decoded“. FastRawViewer und
  RawDigger (LibRaw-Team) können es seit 2025 – ob das in LibRaw landet, ist offen.
  [pixls.us](https://discuss.pixls.us/t/nikon-z-series-high-efficiency-raw-support/50428),
  [FastRawViewer](https://fastrawviewer.com/node/1111)
- Apple Fotos/Photomator: ebenfalls Lücken bei Z6III-RAW bzw. HE. [Apple Discussions](https://discussions.apple.com/thread/255662240)
- Lightroom und Z6III: Thread zu Farbstich über das Bildfeld; Adobe will Reproduzierbarkeit. [Adobe Community](https://community.adobe.com/t5/lightroom-classic-discussions/quality-of-raw-file-support-for-nikon-z-6-iii-variable-tint-across-the-frame/m-p/15158958)

**Was Nutzer wollen:** neue Kameras ab Tag 1, auch komprimierte Formate; wenn nicht, klare Fehlermeldung und Ausweg.

### 8. Bugs, Stabilität, Update-Politik — Häufigkeit: **einige**

- LrC-Regressions-Threads (s. Thema 2); ON1 2026 „problematic from day one“, CEO-Versprechen „not being kept“
  (Forum); ON1 reagiert mit 2027 auf „the loudest complaints“. Capture-One-Forum: „not quite finished state of new
  features“ (undatiert). DxO-KI-Masken „not plain sailing for some Windows users“.
  [PetaPixel ON1](https://petapixel.com/2026/09/10/on1-photo-raw-2027-promises-much-better-image-quality/),
  [Digital Camera World DxO](https://www.digitalcameraworld.com/tech/software/dxo-photolab-9-review-squeeze-every-last-drop-of-image-quality-from-your-raw-files)
- Jahres-Upgrade-Zyklen (ON1, DxO, Luminar) werden als Druck empfunden, halbfertige Features auszuliefern
  (Paraphrase aus mehreren Reviews/Foren).

**Was Nutzer wollen:** Grundfunktionen (Lichter/Tiefen, Import, Bewertung) zuerst solide; lieber weniger Features.

### 9. Datenschutz, Vertrauen, Online-Zwang — Häufigkeit: **einige**

- Adobe-Nutzungsbedingungen Juni 2024: Boykottaufrufe, Angst vor KI-Training auf Kundendaten; Adobe stellte klar,
  Vertrauensschaden blieb („the damage was done“ – DOCMA paraphrasiert). [PetaPixel](https://petapixel.com/2024/06/07/adobe-responds-to-terms-of-use-controversy-says-it-isnt-spying-on-users/),
  [ITPro](https://www.itpro.com/technology/artificial-intelligence/adobe-clarifies-new-terms-of-service-after-ai-model-training-concerns-but-it-still-might-not-cut-it-with-users)
- Affinity: Online-Aktivierung mit Canva-Konto kritisiert; Luminar-KI-Assistent online und intransparent (s. o.).

**Was Nutzer wollen:** offline nutzbar, keine Kontenpflicht, keine Analyse der eigenen Bilder in der Cloud.

### 10. Import, Culling, Bibliotheksfunktionen — Häufigkeit: **einige**

- Bibliothek ist bei DxO, Luminar und Affinity das Schwachstück („feels like an afterthought“ bei Luminar), daher
  Kombi-Workflows (Photo Mechanic/FastRawViewer/Excire + Entwickler). [Digital Camera World](https://www.digitalcameraworld.com/tech/software/lightroom-is-brutal-but-what-are-your-options-if-you-want-to-use-something-else-for-your-photos-these-are-the-ones-id-consider),
  [shutterdev](https://shutterdev.com/blog/free-lightroom-alternatives)
- darktable kann Bilder nicht in der App umbenennen/umorganisieren (älterer Tutorial-Hinweis). [tutsplus](https://photography.tutsplus.com/tutorials/how-to-get-started-with-darktable-lightroom-alternative--cms-27702)
- Ein Hobbyist (Adobe-Forum) formuliert die Wunschliste: Einmalzahlung bis ~150–200 USD und 300.000 Fotos.
  [Adobe Community](https://community.adobe.com/t5/lightroom-classic-discussions/lightroom-alternatives-without-subscription/m-p/11371672)

### 11. Presets — Häufigkeit: **wenige bis einige**

- Gekaufte Presets enthalten oft kameraspezifische Profile → „partially incompatible“ nach Kamerawechsel, bei JPEG
  oder neueren Nikons; gleicher Profilname sieht pro Kamera anders aus.
  [Adobe Community](https://community.adobe.com/t5/lightroom-classic-bugs/p-presets-containing-camera-standard-are-incorrectly-marked-partially-incompatible-for-newer-nikons/m-p/15548728),
  [Adobe Community](https://community.adobe.com/t5/lightroom-classic-discussions/lightroom-presets-for-camera-profiles/td-p/10287406)
- Presets sind nicht zwischen Programmen übertragbar (DSLR-Forum, s. Thema 4).

---

## Was Amateure lieben und nicht hergeben wollen

| Feature | Beleg | Wo gelobt |
|---|---|---|
| KI-Masken (Motiv, Himmel, Person) + Verfeinerung | „drastically sped up our editing workflow“ | Lightroom, DxO 9, Luminar |
| KI-Entrauschen | Hauptgrund für DxO-Wechsel (DSLR-Forum), Lightroom Denoise | DxO, Lightroom |
| Lightroom-artige Bibliothek: Sterne, Farblabels, Flaggen, Filter, Sammlungen | Bibliothek ist der Grund, bei LR zu bleiben bzw. Hauptlücke der Alternativen | Lightroom, Capture One |
| Schnelles Culling auf eingebetteten Vorschauen | „amazingly fast and truly inexpensive“ | FastRawViewer, Photo Mechanic |
| Nicht-destruktiv + virtuelle Kopien + Einstellungen synchronisieren | gilt als selbstverständlich; virtuelle Kopien gehen bei Migration verloren | Lightroom |
| Objektivkorrekturen automatisch | Kernlob für DxO | DxO |
| Presets/Looks als Startpunkt | Film-Looks, Profile | Exposure, Lightroom |
| Ordnerbasiert ohne Import-Zwang | DxO/ACDSee/Zoner gelobt, „kann katalogisieren, muss aber nicht“ | DxO, Zoner, ACDSee |
| Lightroom-Grundpanel-Logik | RapidRAW-Lob „does look like Lightroom“ | RapidRAW |

Quellen siehe oben bzw. [photographylife FastRawViewer](https://photographylife.com/reviews/fastrawviewer),
[Luminous Landscape DxO vs LR](https://luminous-landscape.com/dxo-photolab-9-vs-lightroom-part-1-interface-and-library/).

---

## Implications for Lumen – priorisierte Empfehlungen

**1. Geschwindigkeit als Produktversprechen behandeln (passt, weiter so).**
Thema 2 ist neben dem Preis die größte Beschwerde, und die Konkurrenz verliert gerade dort Vertrauen (LrC 14.4/15).
Das N2-Staging (eingebettete Vorschau → Proxy → voll) und das Benchmark-Gate zielen genau darauf. Empfehlung:
Gate-Werte nicht lockern (F8/F10), zusätzlich ein Katalog-Gate (z. B. 100k Bilder in SQLite: Raster scrollen,
Filtern, Sterne setzen < 50 ms) und Regressionstest „Update macht nichts langsamer“. Alle Kerne beim Import nutzen
(500k-Beschwerde: nur 1–2 Kerne).

**2. Einmalkauf/kein Abo, kein Konto, kein Online-Zwang (passt).**
Offline-native App ohne Abo trifft Thema 1 und 9 direkt. Vermeiden: Aktivierung über Konto (Affinity-Kritik),
stille Auto-Verlängerung (Skylum), „neuer Name = neu kaufen“ (Luminar), Perpetual ohne Updates (Capture One).
Der Preset-Marketplace darf kein Konto für die Kernfunktion erzwingen – strikt optional.

**3. Lock-in aktiv vermeiden – das ist ein Verkaufsargument (teilweise Konflikt).**
XMP für Sterne/Labels/Flaggen/Stichwörter passt. Das eigene `.lumen`-Sidecar ist für Edits unvermeidbar, aber:
Format offen dokumentieren und versionieren; **genau ein** Sidecar pro Bild (LrC-15-Aufspaltung wird gehasst);
Umbenennen/Verschieben in Lumen muss Sidecars mitnehmen; Katalog muss aus Sidecars vollständig wiederherstellbar
sein. Import von Lightroom-XMP-Metadaten (Sterne, Labels, Stichwörter, ggf. Zuschnitt) senkt die Wechselhürde
(Thema 4: Migration ist „der zentrale Knackpunkt“).

**4. Lightroom-vertraute, schlanke Bedienung statt darktable-Modulvielfalt (passt zur Web-Version).**
Thema 5: ein Werkzeug pro Aufgabe, Grundpanel wie Lightroom, gute Standarddarstellung beim Öffnen. Nicht mehrere
konkurrierende Tonemapper/Schatten-Werkzeuge anbieten. Die Web-Version mit Prozessversion, Gruppen und Onboarding-Tour
ist hier ein guter Startpunkt – Onboarding in die Desktop-App mitnehmen.

**5. KI-Masken und gutes Entrauschen einplanen – lokal, transparent, ohne generative KI (Lücke).**
Das sind die Features, die Amateure „nicht hergeben“ (Tabelle oben). Lumen hat lineare/radiale Masken und klassisches
Entrauschen; für Wechsler von Lightroom wird eine Motiv-/Himmel-Maske und ein gutes Low-ISO-/High-ISO-Entrauschen
(Z6III, Konzerte/Innenräume) früher oder später erwartet. Lokal rechnen (wgpu/ONNX), abschaltbar, keine Credits,
keine Cloud. Generative Bildveränderung bewusst nicht in den Kern („KI-freie Variante“-Wunsch).

**6. Nikon HE/HE\* ehrlich behandeln (bewusster Konflikt).**
Für den Hauptnutzer (Z6III lossless) kein Problem, aber jeder Z-Nutzer mit HE\* sieht bei FOSS-Decodern nur Vorschauen.
Empfehlung: beim Import HE-Dateien erkennen, eingebettete Vorschau für Culling/Bewertung trotzdem nutzen, klare
deutsche Meldung mit Ausweg (in der Kamera auf verlustfrei komprimiert stellen bzw. DNG-Konverter), auf der
Website offen nennen. LibRaw-Entwicklung beobachten (FastRawViewer/RawDigger desselben Teams können HE seit 2025).
Nicht verschweigen – Nutzer hassen es, erst nach dem Wechsel festzustellen, dass Dateien nicht gehen.

**7. Schnelles Import- und Culling-Erlebnis (passt zu N6/N7, hoch priorisieren).**
Amateure kombinieren heute FastRawViewer/Photo Mechanic mit einem Entwickler, weil der Entwickler zu langsam ist.
Kopier-Import von der Karte (N6) plus Lupe/Vergleich/Einzeltasten wie in H2c auf eingebetteten JPEGs sofort, voller
Decode nur bei Bedarf. Ziel: 1.000 Z6III-NEFs bewerten, ohne auf Vorschauen zu warten.

**8. Stabilität vor Features, kein Jahres-Release-Druck (passt).**
Thema 8: Regressionen nach Updates und halbfertige Features kosten am meisten Vertrauen. Goldens, Referenzvektoren
und tb-ci sind die richtige Basis. Zusätzlich: automatisches Katalog-Backup vor Schema-Migration, Downgrade-Pfad
bzw. Lesbarkeit alter Kataloge, kleine Releases.

**9. Linux als echtes Erstklass-Ziel vermarkten (passt, Differenzierung).**
Kommerziell gibt es unter Linux nichts Lightroom-Artiges; FOSS-Alternativen gelten als schwer (darktable) oder
verwaltungsschwach (RapidRAW ohne Katalog). Ein schnelles, verständliches All-in-one mit gutem Katalog unter Linux
füllt eine echte Lücke. Paketierung (Flatpak/AppImage) und Wayland/KDE-Eigenheiten ernst nehmen.

**10. Presets kamera-unabhängig gestalten (Marketplace-Risiko).**
Thema 11: gekaufte Presets brechen an Kameraprofilen. Lumen-Presets sollten keine kameraspezifischen Profile
einbetten (Lumen hat ohnehin eigene Tonstufe statt DCP-Profilen), Vorschau am eigenen Bild vor dem Anwenden
anbieten und Schrittauswahl (wie StepCheckboxes) behalten. Presets per YAML-Export frei austauschbar halten –
Marketplace als Bonus, nicht als Lock-in oder Einnahmedruck.

### Abgleich mit dem aktuellen Plan

| Plan-Element | Bewertung | Begründung |
|---|---|---|
| Offline-native App | passt | Themen 1, 2, 9 |
| Kein Abo | passt | Thema 1 (lautestes Thema) |
| Zentraler SQLite-Katalog | passt mit Auflage | Katalog wird geschätzt, aber muss skalieren (Thema 2) und darf nicht alleinige Wahrheit sein (Thema 4) |
| `.lumen`-Sidecar für Edits | Konfliktpotenzial | proprietär → offen dokumentieren, ein Sidecar pro Bild, umbenennungsfest |
| XMP für Bewertungen | passt | Interoperabilität mit Lightroom/digiKam/Excire |
| Linux + Windows | passt, Differenzierung | Thema 6 |
| LibRaw, kein HE/HE\* | Konflikt für Teil der Zielgruppe | Thema 7, offen kommunizieren |
| Preset-Marketplace | neutral bis Risiko | optional, ohne Kontozwang, kamera-unabhängige Presets |
| KI-Masken/KI-Entrauschen | Lücke | meistgeliebte Features (Tabelle) |

---

## Quellenliste (alle abgerufen am 2026-11-30)

Preis/Abo/Lizenz
- https://fstoppers.com/software/unhappy-about-adobes-50-kick-teeth-heres-what-can-687956
- https://www.digitalcameraworld.com/tech/software/adobe-lightroom-and-photoshop-cost-increasing-for-2025
- https://petapixel.com/2024/12/18/adobe-is-ditching-their-cheapest-photography-plan-for-new-customers-now-what
- https://helpx.adobe.com/ca/lightroom/desktop/kb/lightroom-1tb-plan-faq.html
- https://fstoppers.com/news/theres-never-been-better-time-dump-adobe-701907
- https://www.docma.info/blog/adobe-am-scheideweg-warum-viele-profis-jetzt-das-abo-kundigen-und-was-das-fur-die-zukunft-der-bildbearbeitung-bedeutet
- https://www.systemkamera-forum.de/topic/139197-umfrage-adobe-lightroom-abo-eure-fragen/
- https://community.adobe.com/t5/lightroom-classic-discussions/lrc-and-lr-and-use-of-1tb-of-cloud-storage/td-p/12800550
- https://community.adobe.com/questions-675/lrc-subscription-alternative-968950
- https://community.adobe.com/t5/lightroom-classic-discussions/lightroom-alternatives-without-subscription/m-p/11371672
- https://petapixel.com/2022/12/07/capture-ones-actions-say-perpetual-software-just-isnt-profitable-enough
- https://support.captureone.com/hc/en-us/articles/7998068628637/comments/14118906477213
- https://petapixel.com/2024/05/15/capture-one-increased-the-price-of-multi-user-plans-by-344
- https://petapixel.com/2026/05/27/capture-one-to-increase-all-product-prices-by-6/
- https://www.newsshooter.com/2026/06/01/capture-one-raises-prices-again-is-it-still-worth-it-or-time-to-jump-ship/
- https://ca.trustpilot.com/review/skylum.com?page=2
- https://www.bythom.com/newsviews/2022-newsviews/how-to-annoy-users.html (2022)
- https://petapixel.com/2021/09/16/launch-of-skylum-luminar-neo-confuses-and-frustrates-customers (2021)
- https://www.digitalcameraworld.com/tech/software/theres-no-catch-canva-founder-tells-photographers-shouldnt-worry-about-affinity-going-free
- https://www.creativebloq.com/design/design-software/free-affinity-app-sparks-huge-debate-among-artists-and-designers
- https://petapixel.com/2025/10/30/affinity-going-the-davinci-resolve-route-is-brilliant-and-a-proven-success

Performance/Stabilität
- https://community.adobe.com/t5/lightroom-classic-discussions/lr-classic-has-become-monstrously-slow/m-p/15421496
- https://community.adobe.com/t5/lightroom-classic-discussions/select-any-image-in-the-filmstrip-and-it-takes-30-45-seconds/m-p/15383975/highlight/true
- https://community.adobe.com/t5/lightroom-classic-discussions/extremely-slow-lr-classic-since-upgrading-to-15-0-and-now-15-0-1/td-p/15628633
- https://community.adobe.com/t5/lightroom-classic-discussions/lr-classic-14-4-extremly-slow-since-last-update/m-p/15503127
- https://community.adobe.com/t5/lightroom-classic-discussions/performance-slow-on-large-catalog-540k-images/td-p/14868732
- https://community.adobe.com/t5/lightroom-classic-discussions/performance-issue-on-silicon-imac-since-lrc-14-4-update/m-p/15486174
- https://community.adobe.com/questions-675/ai-denoise-performance-degrades-dramatically-after-repeated-use-and-only-recovers-after-os-restart-1617594
- https://community.adobe.com/questions-675/denoise-takes-five-times-longer-in-batch-mode-than-single-image-1551176
- https://petapixel.com/2024/10/14/adobe-lightroom-promises-much-needed-performance-gains/
- https://fstoppers.com/education/faster-way-sort-through-large-batches-raw-images-297182 (älter)
- https://bugs.kde.org/show_bug.cgi?id=503898
- https://mail.kde.org/pipermail/digikam-users/2025-October/037719.html
- https://www.fredmiranda.com/forum/topic/1938209/
- https://petapixel.com/2026/09/10/on1-photo-raw-2027-promises-much-better-image-quality/
- https://www.digitalcameraworld.com/cameras/on1-photo-raw-2026-review-its-hard-not-to-like-this-affordable-do-it-all-photo-editing-program
- https://ahutchinson.substack.com/p/the-on1-problem

KI
- https://www.digitalcameraworld.com/tech/software/lightroom-is-brutal-but-what-are-your-options-if-you-want-to-use-something-else-for-your-photos-these-are-the-ones-id-consider
- https://www.techradar.com/pro/software-services/adobe-lightroom-classic-2026-review
- https://petapixel.com/2025/11/03/adobes-lightroom-updates-are-what-good-ai-implementation-looks-like/
- https://petapixel.com/2026/08/06/lightroom-classics-masking-just-got-much-better/
- https://www.slrlounge.com/luminar-neo-2026-review/
- https://www.digitalcameraworld.com/tech/software/dxo-photolab-9-review-squeeze-every-last-drop-of-image-quality-from-your-raw-files

Lock-in/Sidecars/Migration
- https://community.adobe.com/t5/lightroom-classic-discussions/p-a-toggle-to-force-lightroom-to-go-back-to-just-xmp/td-p/15583302
- https://docs.darktable.org/usermanual/stable/en/overview/sidecar-files/sidecar-import/
- https://photography.tutsplus.com/tutorials/how-to-use-lightroom-edits-outside-of-lightroom--cms-21776
- https://shutterdev.com/blog/free-lightroom-alternatives
- https://www.dpreview.com/forums/threads/alternative-to-lightroom-catalogue.4745183/ (ca. 2023)
- https://www.dslr-forum.de/threads/kaufberatung-alternative-zu-lightroom-kein-abo-modell.2116043/
- https://www.dslr-forum.de/threads/lightroom-ersatz-gesucht.2065860/
- https://www.dslr-forum.de/threads/umstieg-co-lightroom.2172622/page-3
- https://photofocus.com/opinion/adobes-recent-gaffe-with-lightroom-shows-why-cloud-storage-cant-be-the-only-storage/
- https://www.adobe.com/products/photoshop-lightroom-classic/lightroom-cc-vs-lightroom-classic
- https://ahutchinson.substack.com/p/excire-2025-indepth-review-a-lightning

Lernkurve/UI
- https://www.darktable.org/about/faq/
- https://www.digitec.ch/en/page/raw-developer-darktable-leaves-me-completely-in-the-dark-43115
- https://discuss.pixls.us/t/whats-so-hard-about-darktable/60697?page=6
- https://www.linux-magazine.com/Issues/2026/306/filmic-rgb
- https://www.pcwelt.de/a/linux-tipps-und-tools-fuer-fotografen,3451782
- https://heise.de/-11205886
- https://alternativeto.net/software/digikam/about/
- https://lifeafterphotoshop.com/dxo-photolab-9-review/
- https://amateurphotographer.com/review/dxo-photolab-9-review/
- https://luminous-landscape.com/dxo-photolab-9-vs-lightroom-part-1-interface-and-library/
- https://community.linuxmint.com/software/view/io.github.CyberTimon.RapidRAW
- https://thephoblographer.com/2025/07/09/rapidraw-an-open-source-alternative-to-adobe-lightroom

Linux
- https://forum.zorin.com/t/adobe-lightoom-or-capture-one/61333
- https://community.frame.work/t/photo-editing-raw-photo-processing-options-on-linux/37524
- https://photography.tutsplus.com/tutorials/how-to-get-started-with-darktable-lightroom-alternative--cms-27702
- https://fossforce.com/2025/07/darktable-the-open-source-lightroom-alternative-every-shooter-needs/

Kamera-Unterstützung/Nikon HE
- https://discuss.pixls.us/t/nikon-z-series-high-efficiency-raw-support/50428
- https://fastrawviewer.com/node/1111
- https://support.captureone.com/hc/en-us/community/posts/4415914839441/comments/4416247226897
- https://www.zsystemuser.com/nikon-z-system-news-and/2023-newsviews/dxo-adds-high-efficiency.html
- https://photographylife.com/nikon-he-versus-lossless-compressed-nef-files
- https://discussions.apple.com/thread/255662240
- https://community.adobe.com/t5/lightroom-classic-discussions/quality-of-raw-file-support-for-nikon-z-6-iii-variable-tint-across-the-frame/m-p/15158958

Datenschutz/Vertrauen
- https://petapixel.com/2024/06/07/adobe-responds-to-terms-of-use-controversy-says-it-isnt-spying-on-users/
- https://www.itpro.com/technology/artificial-intelligence/adobe-clarifies-new-terms-of-service-after-ai-model-training-concerns-but-it-still-might-not-cut-it-with-users
- https://www.axios.com/2024/06/18/adobe-ai-customer-data-training

Culling/Bibliothek/Presets
- https://photographylife.com/reviews/fastrawviewer
- https://aftershoot.com/blog/best-culling-software/ (Herstellerblog, voreingenommen)
- https://community.adobe.com/t5/lightroom-classic-bugs/p-presets-containing-camera-standard-are-incorrectly-marked-partially-incompatible-for-newer-nikons/m-p/15548728
- https://community.adobe.com/t5/lightroom-classic-discussions/lightroom-presets-for-camera-profiles/td-p/10287406
