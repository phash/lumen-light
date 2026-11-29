// Matomo (self-hosted auf musikersuche.org/matomo, Site 8).
// Datenschutzfreundlich wie auf phash.de: COOKIELESS (kein Consent-Banner
// noetig) + Do-Not-Track respektiert. IP-Anonymisierung passiert serverseitig
// in der Matomo-Instanz. Als eigene Datei (statt Inline-Script), damit die
// strikte CSP ohne 'unsafe-inline' auskommt (script-src 'self').
//
// Security-Audit 2026-11 (B-2): der Tracker-Code kommt als gepinnte Kopie von
// der EIGENEN Origin (public/vendor/, mit SRI) — ein kompromittiertes Matomo
// kann so kein JS mehr in Lumen ausfuehren. Nur der Tracking-Endpunkt
// matomo.php liegt noch bei Matomo (CSP connect-src/img-src). Auf angemeldeten
// App-Routen wird der Tracker gar nicht geladen; nach einem SPA-Wechsel
// dorthin schaltet ihn src/analytics/MatomoRouteTracker.tsx stumm (kein
// Pageview, kein Link-Tracking).
(function () {
  // Synchron halten mit src/analytics/trackedPaths.ts (Sync-Test).
  var UNTRACKED = ["/editor", "/library", "/account", "/admin", "/callback"];
  var path = window.location.pathname;
  // Prozent-Kodierung aufloesen (/%6Cibrary = /library, der Router dekodiert
  // ebenfalls); kaputte Kodierung (/%E0%A4%A) -> Rohpfad statt Exception.
  var decoded = path;
  try {
    decoded = decodeURIComponent(path);
  } catch (e) {
    // URIError: Rohpfad vergleichen
  }
  // Vergleich ohne Gross-/Kleinschreibung: /Library oder /EDITOR sind
  // dieselben App-Routen (der Router matcht case-insensitiv).
  var lower = decoded.toLowerCase();
  for (var i = 0; i < UNTRACKED.length; i++) {
    if (lower === UNTRACKED[i] || lower.indexOf(UNTRACKED[i] + "/") === 0) return;
  }

  var _paq = (window._paq = window._paq || []);
  _paq.push(["disableCookies"]); // keine Cookies -> kein Consent erforderlich
  // Keine Browser-Feature-Erkennung (Plugins, Bildschirmaufloesung, ...):
  // diese Merkmale dienen sonst dem Config-Hash/Fingerprinting (Review L10).
  _paq.push(["disableBrowserFeatureDetection"]);
  _paq.push(["setDoNotTrack", true]); // DNT-Header respektieren
  _paq.push(["enableLinkTracking"]);
  // Nur Pfad melden: Query (z.B. ?image=<id>) traegt private IDs.
  _paq.push(["setCustomUrl", window.location.origin + path]);
  _paq.push(["trackPageView"]);
  _paq.push(["setTrackerUrl", "https://musikersuche.org/matomo/matomo.php"]);
  _paq.push(["setSiteId", "8"]);
  var d = document,
    g = d.createElement("script"),
    s = d.getElementsByTagName("script")[0];
  g.async = true;
  g.src = "/vendor/matomo-20260602-643dc951.js";
  g.setAttribute(
    "integrity",
    "sha384-gTM28LMdm2A0MFaxt7grqpYb6PBAYm/2ZEBBgl3Ygy732XCvoOoJkd/AJCZI5cPa",
  );
  s.parentNode.insertBefore(g, s);
})();
