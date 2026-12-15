// Palm Web PWA v2 Service Worker
// - Cache version: palm-v2 (purges legacy palm-v1 caches on activate)
// - Never intercepts /api/*, /ws, or /health
// - Network-first for HTML navigations (fallback to cached shell)
// - Stale-while-revalidate for /assets/*, /icons/*, /manifest.webmanifest
// - Safe offline fallback: never resolves undefined

const CACHE = "palm-v2";

self.addEventListener("install", () => {
  self.skipWaiting();
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))),
      )
      .then(() => self.clients.claim()),
  );
});

function isNavigationRequest(req, url) {
  if (req.mode === "navigate") return true;
  if (url.pathname === "/" || url.pathname === "/index.html") return true;
  const accept = req.headers.get("accept") || "";
  return accept.includes("text/html");
}

function isStaticAsset(pathname) {
  return (
    pathname.startsWith("/assets/") ||
    pathname.startsWith("/icons/") ||
    pathname === "/manifest.webmanifest"
  );
}

self.addEventListener("fetch", (event) => {
  const req = event.request;
  if (req.method !== "GET") return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  if (
    url.pathname === "/ws" ||
    url.pathname === "/health" ||
    url.pathname === "/api" ||
    url.pathname.startsWith("/api/")
  ) {
    return;
  }

  if (isNavigationRequest(req, url)) {
    event.respondWith(
      caches.open(CACHE).then(async (cache) => {
        try {
          const res = await fetch(req);
          if (res && res.ok) {
            cache.put(req, res.clone()).catch(() => {});
            cache.put("/", res.clone()).catch(() => {});
          }
          return res;
        } catch {
          const cached = (await cache.match(req)) || (await cache.match("/"));
          return cached || Response.error();
        }
      }),
    );
    return;
  }

  if (isStaticAsset(url.pathname)) {
    event.respondWith(
      caches.open(CACHE).then(async (cache) => {
        const cached = await cache.match(req);
        const networkPromise = fetch(req)
          .then((res) => {
            if (res && res.ok) {
              cache.put(req, res.clone()).catch(() => {});
            }
            return res;
          })
          .catch(() => null);

        if (cached) {
          event.waitUntil(networkPromise);
          return cached;
        }
        const fresh = await networkPromise;
        return fresh || Response.error();
      }),
    );
  }
});
