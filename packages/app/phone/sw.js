/* Potato Bot service worker.
   - Caches the app shell only (network first, so updates land fast).
   - NEVER touches /api/*: those requests go straight to the network, never cached.
   - Handles web push and notification clicks. */
const CACHE = 'potato-phone-shell-v39';
const SHELL = ['./', 'index.html', 'app.js', 'net.js', 'i18n.js', 'md.js', 'life.js', 'workflows.js', 'today.js', 'wakecard.js', 'wakecard.css', 'theme.js', 'characters.js', 'themes.css', 'themes-light.css', 'style.css', 'paper.css', 'manifest.webmanifest', 'icon.svg', 'icon-192.png', 'apple-touch-icon.png'];

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches.open(CACHE).then((c) => c.addAll(SHELL)).catch(() => {}).then(() => self.skipWaiting())
  );
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});

self.addEventListener('fetch', (event) => {
  const req = event.request;
  if (req.method !== 'GET') return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  if (url.pathname.indexOf('/api/') !== -1) return; // never cache the API
  if (url.pathname.indexOf('/screen/') === 0) return; // the screen viewer's path is a credential: never cache or replay it
  event.respondWith(
    fetch(req)
      .then((res) => {
        if (res && res.ok) {
          const copy = res.clone();
          caches.open(CACHE).then((c) => c.put(req, copy)).catch(() => {});
        }
        return res;
      })
      .catch(() => caches.match(req).then((hit) => hit || caches.match('index.html')))
  );
});

self.addEventListener('push', (event) => {
  let data = {};
  try { data = event.data ? event.data.json() : {}; } catch (e) { data = {}; }
  const title = typeof data.title === 'string' && data.title ? data.title : 'Potato Bot';
  const body = typeof data.body === 'string' ? data.body : '';
  // The PC sends `companion_id` (a bot) or `room_id` (a group chat); older builds said `botId`.
  const str = (v) => (typeof v === 'string' && v ? v : null);
  const roomId = str(data.room_id) || str(data.roomId);
  const botId = str(data.companion_id) || str(data.botId);
  const options = {
    body,
    icon: 'icon-192.png',
    badge: 'icon-192.png',
    tag: typeof data.tag === 'string' ? data.tag : (botId ? 'bot-' + botId : 'potato'),
    data: { botId, roomId }
  };
  event.waitUntil(self.registration.showNotification(title, options));
});

self.addEventListener('notificationclick', (event) => {
  event.notification.close();
  const d = event.notification.data || {};
  // A room wins over a bot: the tap opens the chat the message came from.
  const hash = d.roomId ? '#/room/' + encodeURIComponent(d.roomId) : d.botId ? '#/bot/' + encodeURIComponent(d.botId) : '';
  event.waitUntil(
    self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((list) => {
      for (const c of list) {
        if ('focus' in c) {
          if (hash) { try { c.postMessage({ type: 'potato-open', hash }); } catch (e) { /* ignore */ } }
          return c.focus();
        }
      }
      return self.clients.openWindow ? self.clients.openWindow('./' + hash) : undefined;
    })
  );
});
