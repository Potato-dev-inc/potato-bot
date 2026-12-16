# Phone API v1

One versioned JSON API (and one WebSocket) that the phone web app uses today and that a later Capacitor, React
Native or native app can use unchanged. All logic lives in the PC app (`packages/app/src-tauri/src/potato/phone/`);
a page only draws what this API returns. Types: `packages/shared/src/phone-api.ts`.

- Base: the phone server's origin, `/api/v1/...`. `/api/...` is the same route (v1 is the only version).
- Bodies are JSON (`Content-Type: application/json`), keys are camelCase, times are epoch milliseconds.
- Errors: `{ "error": "code", "message": "plain sentence" }`. 400 bad input, 401 `unpaired`, 403 `not_allowed` /
  `bad_origin` / `bad_request` / `pc_only`, 404, 409 `login_expired`, 421 `bad_host`, 429 `rate_limited` (with `Retry-After` seconds; the page waits that long), 503 `not_ready`.
- Every request that changes something carries the header `X-Potato-Phone: 1`.
- Auth: `Authorization: Bearer <device token>` on every route except `health`, `hello`, `pair` and the app files.
  There is no cookie and no password. A 401 means the phone is signed out: forget the token and pair again.

## Finding the PC

The PC can be reachable at several origins (a LAN address, the person's own domain, a tunnel). A client keeps a list and
races them with `hello`. `hello` is open but proves nothing unless the PC knows a secret:

`POST /hello { kind: "pair"|"device", nonce, deviceId? }` returns `{ proof, pcName }` where
`proof = hex(HMAC-SHA256(key, "potato-phone-hello|" + nonce))`. The nonce is 16 to 64 letters or digits, fresh each time.
`key` is `SHA-256(pairing code, uppercase UTF-8)` for `pair`, and `SHA-256(the token's raw bytes)` for `device` (the token
is base64; the bytes are what you get after decoding it). A machine that answers but cannot produce the proof is not the
PC. An unknown code or phone still gets a 64-character answer (under a throwaway key), so the answer tells nothing.

Cross-origin calls (the app on one address talking to another) work only between the server's own addresses: the server
answers CORS for exactly those origins, never `*`.

## Pairing

The PC shows a QR (Settings > Phone). Its address is `<origin>/#/pair/<CODE>?a=<origin>&a=<origin>...&k=<sign-in key fingerprint>`. The code and the
other addresses are in the fragment, so no server or proxy log ever sees them. A code works once and for 10 minutes;
five wrong guesses burn it. `POST /pair` is limited to 10 tries a minute (4 through a tunnel).

`POST /pair { code, deviceName }` returns `{ deviceId, token, pcName, candidates }`. The token is 32 random bytes; the PC
keeps only its SHA-256. A code made with "Re-link" gives an existing phone a new token and keeps its id, name and abilities,
so a changed address never loses a pairing. Nothing in pairing knows an address, so a later stable address needs no change.

Abilities (shown on the PC, per phone): `watch` (read), `type` (send messages), `answer` (cards), `control` (stop,
pause). A phone without one gets 403 `not_allowed`.

## Routes (token required)

| Route | Ability | Answer |
|---|---|---|
| `GET /me` | any | `{ deviceId, name, pcName, caps, groups, paused, canControl, candidates }` (`canControl`: the PC allows this phone to control the bot's computer; new phones start with it on and the PC can turn it off any time; use `candidates` to refresh your address list) |
| `DELETE /me` | any | `{ ok }` this phone signs itself out |
| `GET /bots` | watch | `{ rev, paused, bots: [{ id, name, state, stateText, lastLine, lastAt, unread, openCards, typing, quiet? }], rooms }`. `state`: `working`, `needs_you`, `idle`, `offline`, `problem`. `quiet: true` when the bot's "Notify me" is not "When it replies" (the page then shows no reply notification for it) |
| `GET /bots/:id?limit=200` | watch | `{ rev, bot, messages, cards, job, work, typing }` |
| `POST /bots/:id/read` | watch | `{ ok }` clears the unread count |
| `GET /bots/:id/persona` | watch | `{ current, packs: [{ id, name, line, moods, plain }], mood: { mood, intensity } \| null }`. Packs come from the PC's own list |
| `POST /bots/:id/persona { pack }` | control | `{ current, mood }`; an unknown pack is 400 `unknown_persona` |
| `POST /bots/:id/mood/reset` | control | `{ ok, mood }` writes the neutral mood to the bot's own `vault/state/mood.json` (refused when a folder on the way is a link) |
| `GET /bots/:id/attachment/:file`, `GET /bots/:id/artifact/:id` | watch | the bytes of one picture in a chat (a photo the person sent, or an image the bot made). png, jpg, gif or webp only, judged by the first bytes; at most 6 MB; 404 for anything else. The page sends the sign-in header and shows it from a blob URL (no token in a URL) |
| `POST /bots/:id/send { text, files? }` | type | `{ id, delivered, state }`. `files`: up to 4 `{ name, kind: "image", data: base64 }` |
| `POST /bots/:id/cards/:card/answer { answer }` | answer | `{ ok, answer }` |
| `POST /bots/:id/cards/:card/login/start`, `POST /bots/:id/cards/:card/login` | answer | a sign-in typed in the Android app, see below |
| `POST /bots/:id/stop` | control | `{ ok }` ends the bot's job |
| `POST /pause-all`, `POST /resume-all` | control | `{ paused }` |
| `GET /rooms/:id`, `POST /rooms/:id/send { text }` | watch / type | group chat (only when Bot groups is on at the PC). `cards: [{ bot, card }]` are the open cards of the group; answer one at `/bots/:bot/cards/:card/answer` |
| `GET /changes?since=N&wait_ms=20000` | any | `{ rev }` LONG POLL: answers at once when `rev > since`, else when something changes or after `wait_ms` (at most 25 s) |
| `GET /push/key`, `POST /push/subscribe`, `DELETE /push/subscribe`, `POST /push/presence` | watch / any | Web Push, below |

Card answers: an approval takes `allow_once`, `allow_job` or `deny`; a question takes the choice number as a string.
"Always allow" does not exist on the phone. A sign-in card (`login` set) can only be dismissed with its last choice
("Not now"); the first two get 403 `pc_only` (the Android app signs in through the two `login` routes below). On a connector card (`connector` set) choice 0 opens PC settings, so it is
`pc_only`. No route takes a readable password, key or token for a bot.

## Signing in from the Android app

A quick tunnel ends HTTPS, so it can read and change every request, and the phone page itself. A password is therefore typed
only in the app's own window (never in the page, which hears one word back: `ok`, `cancel` or `failed`) and sealed to a key
only this PC has. A browser or an older app signs in on the PC; there is no unsealed way. Code: `sign_in.rs`,
`LoginSeal.java`, `LoginDialog.java`.

1. `POST .../login/start` returns `{ key, site, once }`: the PC's P-256 public key (65 raw bytes), the card's site, and a
   one-time value for this phone and card (one minute, one use, a newer one replaces it).
2. The app compares `SHA-256(key)` with the fingerprint it remembers. It got that from `&k=` in the QR it scanned,
   or its owner compared the 80-bit code with Settings > Phone once. A pasted link is not enough: the phone page can write the
   clipboard, so a pasted link with another key only makes the app ask for the compare again. Another key stops the sign-in.
3. `POST .../login { once, enc, ct }` returns `{ ok }`. `enc` and `ct` are HPKE (RFC 9180) base mode, DHKEM(P-256,
   HKDF-SHA256), HKDF-SHA256, AES-128-GCM, no associated data. All binary values are base64url without padding.
   - `info` is `potato-phone-login/1`, then bot id, card id, site, once and key fingerprint, each with a two-byte length.
   - The text is user name and password, each with a two-byte length, then zeros up to 3072 bytes.

The PC builds `info` from its own records, then calls the same sign-in as the desktop card. Five tries in ten minutes per
phone. Errors: 409 `login_expired`, 400 `login_sealed` (does not open), 404 `card_not_open`, 503 `no_key`, or the desktop's
`login_*` code; the card stays open.

What the seal does not stop: a tunnel that turns hostile also sees the phone's token, so it can do what that phone may do: tell
a bot to run a program on its computer, and answer its cards. Such a program runs as Chrome's own user and can read a password
while it is in the page (`login_calls.rs`; sign-ins do not use `quiet_for_fill`). The seal keeps the password from being read
on the way or from the PC's records; it does not make the bot's computer private.

## Life notebooks (Labs `potato_life_enabled`)

<!-- life-base: block owned by session `life-core`. Types: `packages/shared/src/phone-api.ts` (Life*, PhoneLifeList). -->
Behind the PC's Labs switch: off, every route below answers 404 `not_found` and `GET /me` has no `life`. `GET /me` adds
`life: true` while the switch is on. Shapes: `packages/shared/src/phone-api.ts` (`LifeSummary`, `LifeNotebook`, `LifeOp`).
Lines written from the phone carry the source `phone YYYY-MM-DD`.

| Route | Ability | Answer |
|---|---|---|
| `GET /bots/:id/life` | watch | `{ notebooks: [LifeSummary] }` (by title, archived last; a damaged file is skipped) |
| `GET /bots/:id/life/:nb` | watch | `{ notebook: LifeNotebook }` |
| `POST /bots/:id/life/:nb/ops` body `LifeOp` = `{ op, section?, id?, fields? }` | type | `{ notebook }` after the change |
| `POST /bots/:id/life/:nb/undo` | type | `{ notebook }` after taking back the last change (up to 20 steps) |

`op` is `set_summary`, `set_title`, `add`, `edit`, `remove`, `set_done`, `archive` or `restore`; `section` is `todos`,
`people`, `dates`, `notes`, `sources` or `rules`; `id` is the line's id for `edit`, `remove` and `set_done`. Dates are
real `YYYY-MM-DD` days. A write bumps `GET /changes`.

Errors: 404 `not_found` (no such bot or notebook, or the switch is off), 400 `bad_request` (unknown op, section or field,
a bad date, empty text), 409 `archived` (write to an archived notebook; only `restore` works) or `exists` (same title),
422 `damaged` (the file cannot be read; it is never changed), 413 `too_large` (too many notebooks, lines, or file size).

## Phone wake-ups (Labs `potato_watch_enabled`)

<!-- life-base: block owned by session `wake-core`. Types: `packages/shared/src/phone-api.ts` (PhoneEvent, Watch, PhoneWatchList). -->
A watch says: when this app on the phone notifies the owner, this bot (or group) takes a look. Without `orders` it dismisses
the boring ones and asks about the rest; with `orders` it starts on them by itself when the notification fits. Behind the PC's Labs switch:
off, every route below answers 404 `not_found` and `GET /me` has no `watch`.

| Route | Ability | Answer |
|---|---|---|
| `GET /watches` | watch | `{ watches: [Watch], packages: [string] }`. `packages`: the only apps the phone may read (enabled watches of bots that are in use) |
| `POST /watches { bot or room, appName, package, ... }` | control | the saved `Watch`. The rest has defaults (`orders` empty, `maxPerDay` 20, `enabled` true). The same app and the same bot or group again changes the watch that exists |
| `POST /watches/:id { ... }` | control | the saved `Watch`. Only the fields that are sent change; `null` clears `notebook`, `quietFrom`, `quietTo`. `bot` and `room` cannot change |
| `DELETE /watches/:id` | control | `{ ok }` |
| `POST /events { events: [PhoneEvent] }` | type | `{ accepted: [ids] }`. At most 20 events; title cut to 200 characters, text to 1000 |

- `wokeToday`, `dismissedToday`, `askedToday`, `workedToday`, `nobody`, `botLimit`, `lastWokeAt` and `lastSeenAt` belong to the PC
  and are ignored when sent.
- `job` is from older watches: it guides the look and the bot still asks first. To let it run by itself, send the text as
  `orders` and an empty `job`.
- Limits: 20 watches per bot, 10 keywords of 60 characters, `orders` 500 characters, `maxPerDay` 1 to 50 (one bot looks at most 60 times a day in all), `quietFrom` and `quietTo` both or none
  (`HH:MM`, the PC's clock, may cross midnight). The Potato app itself cannot be watched.
- A watch set up in chat has an empty `package`: the bot knows only the app's name. The phone finds the app and saves the
  package with `POST /watches/:id`. Until then the watch never fires.
- `accepted` lists the events the PC is done with, also the ones it dropped. Keep an event that is not listed and send it
  again later: the PC answers that way while the bots are paused.
- The filter runs without AI, in this order: an enabled watch for the package, the keywords, not seen before (by phone and
  event id, and by content), the daily limit. An event older than 24 hours is dropped. `hidden: true` (or no title and no
  text) passes the keywords, and the bot then learns only which app rang.
- Events of one watch within 20 seconds are one look. In a storm the looks come 1, 2, 5, 10, then 15 minutes apart, until 30
  calm minutes; the newest 20 notifications are kept. Quiet hours hold them; the bot looks once when they end.
- A look may only read memory and notebooks, add to-dos, dates and notes, and end in one way: dismiss, ask one question, or
  (with `orders`) say that the orders are about this. Then the PC itself starts the work with the saved words of `orders`. The question is a
  normal card with `card.wake = { app, todo, notebook? }` (`notebook` is its title) and the choices `Yes`, `No`, `Other`, `Dismiss`; answer it by number like any
  card. Yes starts the bot with its normal tools, No keeps the to-do, after Other the owner's next message goes with the
  notification, Dismiss drops it.
- The notification's text is kept only in the chat line that shows it, and is never logged.

## Today (shown when `GET /me` has `today: true`, i.e. Labs Life or Wake-ups is on)

`GET /today` (ability `watch`, read only; 404 when Life and Wake-ups are both off): `{ day, rev, topics, done, close }`.

- `topics`: one per helper that is not archived (`bot`), then one per team (`team`): `name`, `area` (first notebook title, else first watched app, else ""), `line` (the newest live card's headline, else null), `need` (live cards with rows + open asks; a team: unread), `live`, `quiet` (`need == 0`), `at`. Those that need you first, newest first.
- `done`: today's finished jobs (every one, noted when it finishes) and routine runs: `{ bot, name, text, at }`.
- `close`: `{ day, lines, summary }` or null. Each line is `{ k, a }`: a key (`looked`, `job`, `ran`, `spent`, `wait0` ...) and its numbers and owner-chosen names, which the phone words in its own language (`today.l.<k>`). After 19:00 local it is today's note, before that yesterday's. The PC freezes it (`<root>/today/<day>.json`, rewritten at most every 10 minutes after 19:00, newest 30 kept); the request never writes it.

Owner words only: the close `lines` are built from counts and names the owner chose (helper, app, notebook and routine names). Never a job goal, a card headline or row, or chat text.

## Live updates

Server-Sent Events do not work through Cloudflare quick tunnels, so the web app uses the long poll (`/changes`):
one request waits, then the app re-reads the screen it is showing. A client that prefers a socket can open

`GET /ws` with `Upgrade: websocket` and `Sec-WebSocket-Protocol: pm.v1, pm-bearer.<token>`.

The server answers `pm.v1` (the token is never echoed) and sends text frames: `{"type":"changed","rev":N}` once at once,
then on every change; `{"type":"signed_out"}` and a close when the phone is revoked; a ping every 10 s when quiet.
After `changed`, call the read routes. The socket carries no data of its own.

## Push

The PC sends Web Push itself, with its own VAPID key (no hosted service). `GET /push/key` gives `{ publicKey }`
(base64url, for `applicationServerKey`). `POST /push/subscribe { endpoint, keys: { p256dh, auth } }` stores the
phone's subscription (only known push services are accepted: FCM, Apple, Mozilla, Windows). `POST /push/presence
{ visible }` says whether the app is open (an open app gets no push). A push says "Nimbus needs you" when a card waits
and "Nimbus finished" when a job ends; the body is blank if the phone hides details. Android Chrome and iOS 16.4+ (app on
the Home Screen) both receive it through their own push service.

## Native wrappers

A Capacitor or React Native app keeps the same token (in the secure store), the same list of origins, and the same
calls. Differences: a native app has no Origin and no mixed-content rule, so it can reach `http://` LAN addresses and the
`https://` tunnel without CORS; use `pm-bearer` on the socket. Push there would use the platform's own service (FCM/APNs)
instead of Web Push, which needs a server-side key and is not built.

## Safety rules the server enforces (and tests)

Public peers (not this PC, not a private network) are dropped unread. `Host` must be an IP, `localhost`, `*.local`, this
computer, the person's own address, or the running tunnel. `Origin` must be the server's own or one of its addresses.
Forwarder headers (`Cf-Connecting-Ip`, `X-Forwarded-For`, ...) never earn trust: loopback is not trust, only a valid token is.
They only put a request on a tighter rate limit.
Token rate limits: wrong or expired tokens 20 a minute per caller through a tunnel (60 direct), counted before the token
is checked; a valid token 600 requests a minute per phone, 120 of them changing something, and `GET /bots/:id/file/:file`
60 a minute per phone. A 429 for the whole phone carries `X-Potato-Rate: phone`; only that one pauses the page.
