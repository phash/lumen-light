// N9: Lumen hat keinen Service-Worker mehr. Diese Datei loest nur noch alte
// Installationen ab: Browser pruefen /sw.js regelmaessig auf Updates; ohne
// Datei kaeme die SPA-Rueckfallseite (text/html), das Update schluege fehl
// und der alte Worker mit seinem Cache bliebe aktiv. Deshalb: Caches leeren,
// abmelden, offene Seiten einmal neu laden. Wird nirgends registriert.
self.addEventListener("install", () => {
  self.skipWaiting();
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      const keys = await caches.keys();
      await Promise.all(keys.map((k) => caches.delete(k)));
      await self.registration.unregister();
      const clients = await self.clients.matchAll({ type: "window" });
      for (const client of clients) client.navigate(client.url);
    })(),
  );
});
