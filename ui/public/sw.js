// G-RaveON offline support: network first (events stay fresh), cached copy when offline.
// Only this site's own files are cached; maps, flyers and the account backend always go to the network.
const CACHE = "g-raveon-v2";

self.addEventListener("install", () => self.skipWaiting());
// Drop caches from older versions of this worker.
self.addEventListener("activate", (e) =>
  e.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  )
);

self.addEventListener("fetch", (e) => {
  const req = e.request;
  if (req.method !== "GET" || new URL(req.url).origin !== self.location.origin) return;
  e.respondWith(
    // The page itself always asks the server (a cheap 304 when unchanged): GitHub Pages lets
    // browsers keep it 10 minutes, which hid each new deploy for that long.
    (req.mode === "navigate" ? fetch(req.url, { cache: "no-cache", credentials: "same-origin" }) : fetch(req))
      .then((res) => {
        if (res.ok) {
          const copy = res.clone();
          caches.open(CACHE).then((c) => c.put(req, copy));
        }
        return res;
      })
      // Offline: the cached copy; a page load with nothing cached falls back to the start page.
      // (Never answer a script or data request with the page's HTML.)
      .catch(() =>
        caches.match(req, { ignoreSearch: true }).then((hit) => hit || (req.mode === "navigate" ? caches.match("./") : Response.error()))
      )
  );
});
