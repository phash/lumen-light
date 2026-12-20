import type { ReactNode } from "react";

import { TITLE_SUFFIX, usePageMeta } from "../hooks/usePageMeta";

/**
 * Datenschutzerklaerung — DSGVO Art. 13. Statisch und konservativ
 * formuliert; beschreibt den Betrieb seit N9 (Server nur noch Marketplace
 * und Download, keine Fotos). Jede Aussage muss zum Code passen:
 * - Download-Zaehlung: backend/app/downloads.py (Tagessalz in Redis bzw.
 *   Prozessspeicher, IPv6 auf /64), Loeschung in backend/app/janitor.py
 *   (prune_retention: Zeilen aelter als 2 Tage).
 * - Server-Logs: nginx-Access-Log ohne Query (log_format lumen), uvicorn ohne
 *   Access-Log; das nginx-Fehlerprotokoll kann bei Upstream-Fehlern die volle
 *   Anfragezeile enthalten (steht so im Text).
 * - Vorschaubilder: backend/app/previews.py (Neu-Kodierung, 1600 px, ohne
 *   Metadaten), oeffentliche URL mit langem Cache (routers/marketplace.py).
 * - App-Login: Keycloak-Client lumen-desktop, offline_access, Realm
 *   offlineSessionIdleTimeout 30 Tage / MaxLifespan 90 Tage.
 *
 * Bei einem oeffentlichen Launch-Pfad muessten Verantwortlicher,
 * Auftragsverarbeiter, Rechtsgrundlagen und Beschwerderecht nochmal
 * anwaltlich gegengelesen werden — dieser Text ist ein Geruest, kein
 * anwaltlich geprueftes Endprodukt.
 */

function Item({ title, children }: { title: string; children: ReactNode }) {
  return (
    <li>
      <span className="text-stone-200">{title}:</span> {children}
    </li>
  );
}

export default function Datenschutz() {
  usePageMeta(`Datenschutz${TITLE_SUFFIX}`, "de");
  return (
    <section data-testid="page-datenschutz" className="px-8 py-12 max-w-3xl mx-auto text-stone-300">
      <h1 className="text-3xl text-stone-100">Datenschutz</h1>
      <p className="mt-2 text-stone-400 text-sm">Stand: 2026-12-20</p>

      <h2 className="mt-8 text-xl text-stone-200 italic">1. Verantwortlicher</h2>
      <p className="mt-3">
        Manuel Rödig, Tannenweg 6, 85405 Nandlstadt, Deutschland. E-Mail:{" "}
        <a href="mailto:phash@phash.de" className="text-amber-200 hover:underline">
          phash@phash.de
        </a>{" "}
        (siehe Impressum). Diese Lumen-Instanz wird privat betrieben — kein
        kommerzielles Angebot.
      </p>

      <h2 className="mt-8 text-xl text-stone-200 italic">2. Was diese Website macht</h2>
      <p className="mt-3">
        Lumen · light ist ein RAW-Entwickler, der als Desktop-App auf deinem
        eigenen Rechner läuft. Diese Website bietet nur noch zweierlei: den
        Download der App und einen Marketplace für Presets. Der Server
        speichert <span className="text-stone-200">keine Fotos und keine
        Bearbeitungen</span>; die App verarbeitet deine Bilder ausschließlich
        lokal. Für die Nutzung der App, das Lesen des Marketplace und das
        Herunterladen von App und Presets brauchst du kein Konto.
      </p>

      <h2 className="mt-8 text-xl text-stone-200 italic">3. Welche Daten werden verarbeitet?</h2>
      <ul className="mt-3 list-disc pl-6 space-y-2">
        <Item title="Server-Logs">
          IP-Adresse, Zeitstempel, HTTP-Methode und Pfad (ohne Suchparameter),
          Statuscode, Antwortgröße und Browser-Kennung (User-Agent) pro
          Anfrage. Logs rotieren automatisch (10 MB pro Datei, max. 3
          Generationen). Bei Serverfehlern (z.&nbsp;B. wenn ein interner
          Dienst nicht antwortet) kann im Fehlerprotokoll die vollständige
          Anfrage samt Suchparametern stehen; Aufbewahrung wie oben. Zweck:
          technischer Betrieb und Fehlerbehebung.
        </Item>
        <Item title="Missbrauchsschutz">
          Damit niemand den Server überlastet, zählt er Anfragen je
          IP-Adresse bzw. je Konto in festen Zeitfenstern (z.&nbsp;B. 60
          Preset-Downloads pro Minute). Diese Zähler liegen nur im
          Zwischenspeicher des Servers (Redis, ohne Persistenz) und verfallen mit ihrem
          Zeitfenster, spätestens nach einer Stunde.
        </Item>
        <Item title="Preset-Downloads (anonym gezählt)">
          Lädst du ein Preset herunter — im Web als YAML-Datei oder in der
          App —, zählt der Server das, aber höchstens einmal pro Preset,
          Anschluss und Tag. Dazu bildet er einen SHA-256-Hash aus deiner
          IP-Adresse (bei IPv6 nur das /64-Präfix) und einem Tageswert aus
          32 Zufallsbytes. Gespeichert werden nur dieser Hash, das Preset
          und das Datum (UTC). Der Tageswert entsteht jeden Tag neu, liegt
          nur im Arbeitsspeicher des Servers bzw. in dessen Zwischenspeicher
          (Redis, ohne Persistenz), verfällt nach 26 Stunden und wird{" "}
          <span className="text-stone-200">nie in der Datenbank oder auf der
          Platte</span>{" "}
          abgelegt. Danach lässt sich der Hash keiner IP-Adresse mehr
          zuordnen. Einträge, die älter als zwei Tage sind, löscht der Server
          automatisch, also spätestens nach drei Tagen; übrig bleibt nur die
          Gesamtzahl der Downloads am Preset. Rechtsgrundlage: Art. 6 Abs. 1 lit. f DSGVO (berechtigtes
          Interesse an einer fairen Download-Zahl ohne Personenbezug).
        </Item>
        <Item title="App-Download">
          Die Download-Seite liest eine Versionsliste vom selben Server; die
          Installationsdateien liefert ebenfalls dieser Server aus. Dabei
          entstehen nur die oben genannten Server-Logs; Downloads der App
          werden nicht gezählt.
        </Item>
        <Item title="Konto">
          E-Mail-Adresse und Keycloak-Benutzer-ID (sub). Quelle: deine
          Registrierung im Keycloak-Realm. Ein Konto brauchst du nur, um
          Presets zu veröffentlichen, eigene Presets zurückzuziehen oder ein
          Preset zu melden. Zweck: Zuordnung deiner Presets und Meldungen zu
          deinem Konto.
        </Item>
        <Item title="Anmeldung aus der Desktop-App">
          In der App kannst du dich optional für den Marketplace anmelden.
          Die App öffnet dafür die Keycloak-Anmeldeseite in deinem Browser
          und erhält danach ein Zugangs-Token. Dieses Token bewahrt die App im
          Schlüsselbund deines Betriebssystems auf, nie im Klartext auf der
          Platte; gibt es keinen Schlüsselbund, bleibt es nur im Arbeitsspeicher,
          bis du die App schließt. Damit du angemeldet bleibst, hält Keycloak
          eine Offline-Sitzung: Sie endet, wenn du die App 30 Tage nicht mit
          dem Marketplace verbindest, spätestens aber nach 90 Tagen. Der
          Browser-Login auf dieser Website
          bekommt keine Offline-Sitzung.
        </Item>
        <Item title="Profil (optional)">
          Handle und Bio. Der Handle wird ausschließlich angezeigt, wenn du
          ein Preset im Marketplace veröffentlichst. Die Bio wird nur in
          deinem Konto gespeichert und nirgends öffentlich gezeigt; die
          E-Mail-Adresse bleibt immer privat. Rechtsgrundlage: Einwilligung
          (Art. 6 Abs. 1 lit. a).
        </Item>
        <Item title="Veröffentlichte Presets">
          Name, Genre, Beschreibung, die Einstellungen des Presets, das
          Vorschaubild, Veröffentlichungsdatum, Download-Zähler sowie dein
          Handle. Veröffentlichen geht nur aus der Desktop-App.
          Das Vorschaubild rendert die App aus einem Foto deiner Wahl; der
          Server kodiert es neu (höchstens 1600 Pixel lange Kante) und
          entfernt dabei alle Metadaten (EXIF, GPS, Kamera-Daten). Alles davon
          ist{" "}
          <span className="text-stone-200">
            öffentlich sichtbar — auch für nicht angemeldete Besucher und für
            Suchmaschinen/KI-Crawler
          </span>
          . Das Vorschaubild liegt in der Datenbank und ist über eine feste
          öffentliche Adresse abrufbar, die Browser bis zu ein Jahr
          zwischenspeichern dürfen.
        </Item>
        <Item title="Marketplace-Meldungen">
          Wenn du ein Preset meldest, speichern wir deine User-ID, das
          gemeldete Preset, den Grund und den Zeitpunkt zur
          Moderationsentscheidung.
        </Item>
        <Item title="Anmelde-Ereignisse">
          Keycloak protokolliert Logins, fehlgeschlagene Anmeldeversuche und
          Passwort-Änderungen mit IP-Adresse und Zeitstempel. Zweck: Erkennen
          von Angriffen auf Konten. Rechtsgrundlage: Art. 6 Abs. 1 lit. f
          (berechtigtes Interesse an der Sicherheit des Dienstes). Löschung
          automatisch nach 7 Tagen.
        </Item>
      </ul>

      <h2 className="mt-8 text-xl text-stone-200 italic">4. Rechtsgrundlage</h2>
      <p className="mt-3">
        Soweit nicht oben anders angegeben, erfolgt die Verarbeitung auf
        Grundlage von Art. 6 Abs. 1 lit. b DSGVO (Vertragserfüllung — du
        nutzt den Dienst mit deinem Konto) bzw. lit. f (berechtigtes Interesse
        am stabilen und missbrauchsfreien Betrieb, z.&nbsp;B. Server-Logs).
      </p>

      <h2 className="mt-8 text-xl text-stone-200 italic">5. Speicherort und Empfänger</h2>
      <p className="mt-3">
        Datenbank (Postgres), Zwischenspeicher (Redis) und Keycloak-Realm
        liegen auf einem deutschen IONOS-VPS. Auftragsverarbeiter: IONOS SE
        als Hoster. Zur anonymen Reichweitenmessung nutzen wir Matomo (siehe
        5b) — keine weiteren Tracking-, Werbe- oder Profiling-Dienste.
      </p>
      <p className="mt-3">
        <span className="text-stone-200">Externer Spenden-Link:</span> Im Footer
        verlinken wir freiwillig „Buy me a coffee“
        (<code className="text-stone-400">buymeacoffee.com</code>, USA). Erst
        wenn du diesen Link aktiv anklickst, verlässt du Lumen und gelangst zu
        einem US-Dienst, der eigene Datenschutzbestimmungen hat und dort eigene
        Daten erhebt. Auf der Lumen-Seite selbst ist davon nichts eingebettet.
      </p>

      <h2 className="mt-8 text-xl text-stone-200 italic">5a. Marketplace-Sichtbarkeit</h2>
      <p className="mt-3">
        Ein veröffentlichtes Preset ist mit allen in Abschnitt 3 genannten
        Angaben (ohne Bio){" "}
        <span className="text-stone-200">
          öffentlich sichtbar — auch ohne Anmeldung. Der Marketplace darf von
          Suchmaschinen und KI-Crawlern erfasst und indexiert werden
        </span>
        . Du kannst jedes eigene Preset jederzeit zurückziehen, in der App
        oder hier unter{" "}
        <span className="text-amber-200">Konto › Meine veröffentlichten Presets</span>. Danach
        erscheint es weder in der Liste noch im Detail, und weder Preset noch
        Vorschaubild lassen sich noch abrufen. Das Vorschaubild löscht der
        Server dabei sofort. Name, Genre, Beschreibung und Einstellungen des
        zurückgezogenen Presets bleiben gespeichert, aber nicht öffentlich, damit
        Meldungen und eine Veröffentlichungssperre nachvollziehbar bleiben,
        bis du dein Konto löschst (Abschnitt 6); sie stehen auch in deinem
        Datenexport. Bereits heruntergeladene Kopien
        bei anderen Nutzern bleiben bestehen. Browser, die das Vorschaubild
        schon geladen hatten, dürfen es bis zu ein Jahr aus ihrem eigenen
        Zwischenspeicher weiter anzeigen, und Suchmaschinen können den Eintrag
        noch einige Zeit zeigen; auf Drittkopien haben wir keinen Einfluss.
      </p>

      <h2 className="mt-8 text-xl text-stone-200 italic">5b. Reichweitenmessung (Matomo)</h2>
      <p className="mt-3">
        Wir betreiben eine selbst-gehostete Matomo-Instanz
        (<code className="text-stone-400">musikersuche.org/matomo</code>) zur
        anonymen Reichweitenmessung. Das Mess-Script wird von Lumen selbst
        ausgeliefert; dein Browser sendet nur die Besuchsmeldung an die
        Matomo-Instanz. Gemessen werden nur die öffentlichen Seiten
        (Startseite, Marketplace, Download, Impressum, Datenschutz usw.): dort
        zählt Matomo Seitenaufrufe sowie Klicks auf externe Links und
        Downloads. Auf den Seiten Konto, Admin und Anmelde-Rückleitung werden
        weder Seitenaufrufe noch Link-Klicks erfasst — rufst du diese Bereiche
        direkt auf, wird Matomo gar nicht erst geladen; kommst du von einer
        öffentlichen Seite, bleibt das bereits geladene Mess-Script dort stumm
        und sendet nichts. Matomo läuft{" "}
        <span className="text-stone-200">cookieless</span> (es werden keine
        Cookies gesetzt) und ist so konfiguriert, dass es den{" "}
        <span className="text-stone-200">Do-Not-Track</span>-Header
        berücksichtigt, sofern dein Browser ihn noch sendet (viele moderne
        Browser haben DNT inzwischen entfernt — verlasse dich daher nicht
        allein darauf). Die IP-Adresse wird serverseitig anonymisiert (letzte
        Oktette entfernt). Die Erkennung von Browser-Merkmalen (z.&nbsp;B.
        Plugins, Bildschirmauflösung) ist deaktiviert, damit kein
        Geräte-Fingerabdruck entsteht. Erfasst werden nur aggregierte, nicht
        auf dich rückführbare Besuchsdaten (aufgerufene Seiten, ungefähre
        Region, Browser-/Geräte-Typ), gespeichert für maximal 24 Monate. Die
        Daten bleiben auf dem deutschen IONOS-VPS; keine Weitergabe an Dritte.
        Rechtsgrundlage: Art. 6 Abs. 1 lit. f DSGVO (berechtigtes Interesse an
        der bedarfsgerechten Verbesserung des Dienstes). Da cookieless,
        anonymisiert und DNT-respektierend, ist hierfür keine Einwilligung
        erforderlich. Die Desktop-App enthält keine Reichweitenmessung.
      </p>

      <h2 className="mt-8 text-xl text-stone-200 italic">5c. Update-Hinweis der Desktop-App</h2>
      <p className="mt-3">
        Die Desktop-App kann nach neuen Versionen suchen. Das geschieht nur,
        wenn du es in der App einschaltest, oder wenn du „Nach Updates suchen“
        anklickst. Dabei ruft sie eine öffentliche Datei ab
        (<code className="text-stone-400">/downloads/releases.json</code>). Wie
        bei jedem Seitenaufruf protokolliert der Server dabei deine IP-Adresse
        in den Server-Logs (Rotation siehe Abschnitt 6). Die App sendet keine
        Nutzer- oder Gerätekennung; im User-Agent stehen nur Programmname und
        Version (<code className="text-stone-400">Lumen/&lt;Version&gt;</code>).
        Daten über deine Fotos oder deinen Katalog sendet sie nicht. Ohne
        Einschalten oder Klick baut sie dafür keine Verbindung auf.
      </p>

      <h2 className="mt-8 text-xl text-stone-200 italic">6. Speicherdauer</h2>
      <p className="mt-3">
        Konto, Profil und veröffentlichte Presets bleiben erhalten, bis du
        dein Konto löschst. Ein zurückgezogenes Preset verliert sofort sein
        Vorschaubild; Name, Genre, Beschreibung und Einstellungen bleiben
        gespeichert, aber nicht öffentlich, bis du dein Konto löschst (Abschnitt 5a).
        Über{" "}
        <span className="text-amber-200">Konto › Konto löschen</span>{" "}
        entfernst du alle Daten unwiderruflich — Profil, alle eigenen Presets
        samt Vorschaubildern und deren Download-Einträge. Marketplace-Meldungen,
        die du abgegeben hast, werden dabei anonymisiert (User-ID entfernt),
        damit die Moderationsspur für das gemeldete Preset erhalten bleibt;
        deine Identität ist danach nicht mehr verknüpft. Meldungen werden mit
        dem gemeldeten Preset gelöscht; zu Presets, die nicht mehr öffentlich
        sind und nicht wegen Meldungen ausgeblendet wurden, löscht der Server
        sie ein Jahr nach der Meldung. Download-Einträge löscht der Server
        spätestens nach drei Tagen (Abschnitt 3). Server-Logs werden durch die Rotation
        automatisch nach wenigen Wochen überschrieben.
      </p>
      <p className="mt-3">
        Mit dem Konto wird auch dein Keycloak-Zugang (Login-Daten)
        automatisch gelöscht. Sollte das im Einzelfall technisch fehlschlagen
        (z.&nbsp;B. bei einer kurzen Störung), versucht der Server es
        automatisch erneut; du kannst uns auch bitten, ihn zu entfernen.
      </p>
      <p className="mt-3">
        <span className="text-stone-200">Sicherungskopien:</span> Die
        Lumen-Datenbank und die Keycloak-Datenbank (Konten und Login-Daten)
        werden täglich verschlüsselt (AES-256 bzw. GnuPG) gesichert.
        Die Sicherungen liegen derzeit nur auf dem VPS und werden dort nach 14
        Tagen automatisch gelöscht. Eine zusätzliche verschlüsselte Kopie bei
        einem getrennten Speicheranbieter ist geplant; sobald sie
        eingerichtet ist, ergänzen wir hier Anbieter und Löschfrist.
        Gelöschte Daten können daher noch bis zu 14 Tage in diesen
        Sicherungen enthalten sein; sie werden nur zur Wiederherstellung nach
        einem Ausfall verwendet.
      </p>

      <h2 className="mt-8 text-xl text-stone-200 italic">7. Deine Rechte</h2>
      <ul className="mt-3 list-disc pl-6 space-y-1">
        <li>Auskunft (Art. 15) — siehe „Daten exportieren“ auf der Konto-Seite.</li>
        <li>Berichtigung (Art. 16) — E-Mail im Keycloak-Konto änderbar; Handle und Bio auf der Konto-Seite.</li>
        <li>Löschung (Art. 17) — „Konto löschen“ auf der Konto-Seite.</li>
        <li>Datenübertragbarkeit (Art. 20) — JSON-Export auf der Konto-Seite.</li>
        <li>Widerspruch (Art. 21) gegen Verarbeitungen auf Grundlage berechtigter Interessen.</li>
        <li>Beschwerderecht bei der zuständigen Aufsichtsbehörde.</li>
      </ul>

      <h2 className="mt-8 text-xl text-stone-200 italic">8. Cookies / lokale Speicher</h2>
      <p className="mt-3">
        Lumen selbst setzt keine Cookies. Keycloak setzt für den Login-Flow
        Session-Cookies — technisch erforderlich (Erwägungsgrund 30). Bist du
        auf dieser Website angemeldet, liegt dein Zugangs-Token nur im
        Sitzungsspeicher dieses Browser-Tabs und verschwindet mit ihm. Auch
        die Reichweitenmessung (Matomo, Abschnitt 5b) arbeitet cookieless.
      </p>

      <p className="mt-12 text-xs text-stone-400">
        Dieser Text ist ein Vorlagentext. Vor einem öffentlichen Launch
        sollte er anwaltlich geprüft werden.
      </p>
    </section>
  );
}
