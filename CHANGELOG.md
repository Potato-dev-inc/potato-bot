# Changelog

## 1.0.25

This is a beta. Getting started is simpler and leads with the AI plan you already pay for, and a bot that can't get an answer now says why and lets you try again.

**First run**
- The first screen offers your Claude plan and OpenCode Go first. An API key is there if you have no plan, and it gets a tick only after a real check.
- Pick a helper, give it a name, and you are in the chat with ready questions to press.
- You can skip any step. "Finish setting up" stays in the list until you are done or hide it.
- You no longer need a coding agent on your PC to make a helper, and a new helper no longer starts one in the background. If you pick a coding agent for a bot, the app asks before it starts it.
- ChatGPT plans can't be used as a bot's model yet. The screen says so.

**When the AI does not answer**
- A clear card says what happened (plan used up, signed out, missing or refused key, no answer) and what you can do: sign in, fix the key, switch, or try again. The PC app and the phone page both have Try again.
- Try again sends your message again only if nothing was done yet. If the bot had already run steps, it goes on from there and is told what was done.
- The same is now true when a backup AI takes over in your private chat: it no longer gets the whole job again after steps ran.
- If the AI stays silent, the bot gives up sooner: about 7 minutes with DeepSeek or OpenCode Go, 4 with an Anthropic key, and 13 with a Claude plan. Before, it could take almost half an hour.
- Your unanswered message and its card are still there after a restart.

**Agents on this PC**
- A bot's model menu now lists the agents on your PC by name: Claude Code, Codex, OpenCode and Agy. Picking Claude Code, Codex or OpenCode opens a chat with it, after asking you. It uses its own tools on this PC and can change your files; OpenCode makes most edits without asking. A bot's chat does not offer the modes where Claude Code or Codex stop asking you, such as Bypass permissions or Full access.
- The chat no longer needs a Labs switch. If an add-on is missing or you are not signed in, the app offers Install or Sign in.
- "Open in a terminal" is the old "My TUI agent". Bots already on a terminal keep what they have.
- Agy is always listed and says why when it can't be picked. Agy 1.6.5 now works too, next to 1.5.16. Its own tools stay locked, it answers only you, and its "Terminal, browser and screen" switch is still off by default.
- These bots still take no part in routines, groups, Spaces or wake-ups.
- A chat that comes back from the terminal keeps its earlier messages when loading fails part way (signed out, a timeout), and loads them on the next try.

**Good to know**
- In groups, Spaces and workflows, a backup AI is not used once steps have run. You see the error instead.
- A message over 4,000 characters is still cut without a note.

## 1.0.24

This is a beta. It fixes several things that were broken for every bot in 1.0.23, lets Agy work in the bot's own computer, and adds computer setup to the first-run screen.

**Fixed for every bot**
- A bot can read the files in its computer again: reading a file always failed.
- A terminal command with line breaks or tabs runs; before, you approved it and it failed.
- Stop now also ends a command the bot has running in its computer.
- An approval card shows the whole command and the folder it runs in. If a command is too long to show, or a hidden secret could change what it does, it is refused instead of shown in part.
- Only a variable written in capitals (like $GITHUB_TOKEN) is shown; a password that starts with $ is hidden.
- Traditional Chinese: the reasons on approval cards are translated.

**Agy on this PC (Labs, "Agents on this PC", off by default)**
- Agy can now use the bot's own tools in the bot's own computer. It can write and list files there, if that computer is set up.
- One switch in the bot's Settings tab, "Terminal, browser and screen", also lets it run commands, browse, use the screen and read files there. It is off by default: a bad page could try to trick the agent, or make it send your chat or the bot's files out.
- Agy's own tools for your PC stay locked, and approval cards for Agy offer only Allow once.
- Still only in your private chat, and only with Agy 1.5.16.

**First-run screen**
- It now includes setting up the bot's own computer (optional), after your AI key and before making your helper. It shows how setup is going, and you can go on while it runs.

**Good to know**
- A program that starts itself as a separate background session can keep running after Stop.
- A message over 4,000 characters is still cut without a note.
- An approval card that was waiting from before the update can't be approved if its command was cut. Ask the bot again.

## 1.0.23

This is a beta. You can now use Agy on this PC as a bot's model, a bot's Codex asks before it acts, and long answers and code show properly.

**Agy on this PC (Labs, "Agents on this PC", off by default)**
- Turn it on in Settings > Labs, then pick Agy as a bot's model. It runs on your PC with your own Agy sign-in and plan.
- It is chat only: its own tools are locked off and it has none of the bot's tools yet, so it can only talk. It answers only you, in your private chat.
- Only Agy 1.5.16 works for now, until a newer one is checked. If a tool ever gets past the lock, or Agy asks to use one, Agy is stopped and stays off until the app restarts (a tool that just fails ends only that run).
- It is not started if Windows has a Command Processor AutoRun setting.

**A bot's Codex**
- It now asks before it acts on your PC, instead of getting full access while the Sandbox switch is on. So it will ask you more often, even if your Codex is set to "Approve for me". This is true for Codex chats and for a bot's terminal; the bot's chat says when its terminal agent is waiting, with an Open terminal button.
- Potato Bot never types into a Codex window that is asking a question.
- Messages and check-ins reach a bot's Codex 0.174 again: its empty input box was read as holding text, and a numbered message could leave the bot stuck on "waiting for your answer".

**Long answers**
- Code that is longer than one message now stays code in the next ones, with its indentation.
- A long answer can now be about 16,000 characters before it is cut. When it is cut, the last message says so, and you can ask the bot to go on.

**Setting up the bot's computer**
- If virtualization is turned off on your PC, setup now says to turn it on in the BIOS/UEFI settings, instead of asking you to restart.
- After a download fails, the message now names the button you see (Continue setup).

**Good to know**
- We could not try the virtualization message on a PC with virtualization turned off.
- In groups, an answer over about 8,000 characters is still cut without a note.

## 1.0.22

This is a beta. Setting up the bot's computer now works much better on other PCs and on slow or unstable internet, and your bot can use web-based apps you lend it.

**Setting up the bot's computer**
- Fixed "Unable to correct problems, you have held broken packages". It happened when Coding tools was ticked, which is the default, and also when a nearby download server was out of date or did not answer. If your setup stopped with this message, update and press Continue setup.
- Panacea can now be installed on any PC. Setup downloads it (about 1.1 GB).
- Short internet dropouts are waited out, and large downloads carry on where they stopped instead of starting again.
- Try again and Continue setup now carry on from an unfinished setup, also after the app was closed in the middle.
- Every Ubuntu package is checked before it is installed.
- Clearer messages when the network is the problem, in English and Traditional Chinese.
- If Continue setup fails, Settings now says why, and Try again keeps the choices you made.

**Lend web apps (Labs, "Lend an App", off by default, Windows only)**
- Lend a running app that is built on web technology (Electron or WebView2) to your bot. It shows as "Web app" in the lend list.
- Potato Bot restarts the app once so the bot can connect to it. Save your work in that app first.
- The bot reads the app's real page and clicks and types in it directly, instead of guessing from pictures.
- "What the bot did" lists every click and key press. It never shows the text that was typed.
- Take over at any time: the bot stops, and it continues when you hand the app back.
- The bot can't open other websites inside a lent app or type into password boxes.
- When you stop lending, use Restart now to close the connection to the app.

**Good to know**
- Tested with our own Electron test app only. Popular apps such as Discord or Teams have not been tried yet and may not work.
- Lending Chrome or Edge is not supported yet.

## 1.0.21

This is a beta. It collects about a month of work. Things marked (Labs) are off by default: turn them on in Settings > Labs (or Settings > Potato Bot).

**Smarter bots**
- A bot now answers in the language of your last message, even after you switch languages mid-chat.
- After a restart, a bot reads the last 20 turns of the chat again, so it still knows what you were talking about.
- If the main AI fails or stalls, a backup AI answers just that one turn. The reply's details show which model answered.
- Replies can be longer and more complete, and a long reply is split at a paragraph or sentence, not in the middle of a word.
- One-time codes and wallet recovery phrases are hidden in logs and saved text.
- Routines: workflows now have a Delete button (it moves to Recently deleted). A bot can also offer to save a workflow it worked out in chat, and it saves only when you tap Save.
- The bot's answer to a sign-in request reuses the open card for the same site instead of making a second one.
- The model menu in the chat box has a search box, and it also works in the helper chat box.

**Claude as a bot brain**
- Pick Claude for a bot, either with an Anthropic API key or with your own Claude plan through Claude Code on your PC. Choose a size (Small, Medium, Large) in the model menu.

**Steadier chats**
- No more double replies: a reply is saved once, and a streaming reply and its saved copy never show together or flash twice.
- Stop now cancels all of your messages the bot has not answered yet. A short cut-off half answer is dropped, and a longer one is kept once with a note.
- Attached files show as a file chip in the chat, not as a saved path or the file's text. The bot still gets the file.
- The computer panel says which bot is using the shared computer.
- Right-click a group in the list to Open, Rename, Remove or Delete it.
- A bot whose AI is not set up now says "not ready" instead of a confusing message.

**New look for PC and phone (Labs, "New look")**
- A calmer design with face avatars, a new list, a new thread header, a new computer panel and a one-line chat box. On the phone: a menu button with the list, a round computer button, and one button for mic and Send.

**Bot's computer (Labs, Sandbox)**
- Computer mode: the whole app window becomes the bot's computer, with a faster screen, a lease that renews by itself, and Take over when you are not in control.
- Panacea: a second kind of bot computer, which can be set up alone (Labs, Panacea).
- Send files from your PC into the bot's computer. Another AI app on your PC (like Claude Desktop) can use the bot's computer while Computer mode is on.
- Keep the PC and the bot's computer awake while it works (a switch in Settings).
- Phone take-over of the bot's computer: trackpad and direct touch, pinch zoom, and a key bar.
- Bots start their computer when the app opens (can be switched off).

**Sign-in and passwords**
- Vault: saved logins, cards, identities and secure notes that bots use without ever seeing the secret. Paying with a saved card and signing in without asking are switched off for now.
- Sign in a bot from the Android phone app; the login is sealed for your PC.
- Sign-in cards treat a site and its "www" twin as the same site.

**Phone and Android**
- A new phone layout: home tiles, a floating search bar, a chat menu, a profile sheet and grouped Settings, with a System, Light or Dark switch.
- Colour themes, a Paper theme, and potato characters for bots.
- Files a bot sent show as a file card with Download (and Play for video and audio).
- The Android app can show notifications for bot replies (switch on in the phone's Settings).
- Safer phone access: wrong-code attempts are counted per phone, and each phone has a request limit.

**Themes, models and settings**
- Colour themes: Midnight Blue, Forest, Sakura, Ember, Paper, Pastel and Ocean, plus Default and Light.
- A new model menu in the chat box, with the model list of OpenCode Go cleaned up.
- Settings has a Connect Cloudflare button for using your bot away from home.
- Bots can be deleted forever from the menu or from Recently deleted; their keys and sign-ins are removed too.
- Fewer words in the app: "helper", "team", "its computer" and shorter labels. Traditional Chinese texts follow.

**New things you can switch on (Labs, all off by default)**
- Workflows: a plain-text flowchart a bot follows, with a practice run, a drawing canvas and run screens on the phone.
- Templates: share a bot as a template (secrets removed, you read every file), import with a preview, link and QR sharing, and "adapt to me". Locked templates and template keys are in Labs too, and the key server is not online yet.
- Notes (life notebooks), Watches ("Wake me when": a bot looks when a phone app notifies you) and a Today desk on the phone home.
- Job handoff: another AI app on your PC can hand a job to a bot, and you accept, change or refuse it.

## 1.0.20

- A chat turn that runs out of steps in the middle of work now keeps going on its own as a job, instead of asking you to say continue. You get one note, "Still working on this as a job", and the normal job limits and the Stop button apply. If a job is already running, it asks you to say continue like before.

## 1.0.19

- Long jobs hold up much better. A job waiting for something (like a video render) is no longer stopped for "no progress", and the bot's computer stays on while a job runs, so background work isn't cut off after 15 quiet minutes.
- New background tasks: the bot can start a long program, check on it, read the end of its log and stop it, and it keeps track of it across restarts.
- The bot reads the end of long logs and output, where the useful part usually is.
- Daily computer actions: you get a note at 80%. At the limit a job pauses with a Keep going card and goes on by itself the next day or when you raise the limit.
- A step cut off halfway is no longer run; the bot is told to do it in smaller pieces. Old output is trimmed during long turns, and a bot stuck repeating the same step with the same result is stopped.
- Sandbox hardening: the computer's background services no longer follow links that the bot could plant in its own folders (MCP server logs and settings, software-source state, background tasks, the secret hub's server folders).

## 1.0.18

- Settings > Potato Bot has a new "Computer actions per day" box under the daily limit. It sets how many times each bot can use its computer in a day (10 to 5000, 500 by default). Before, a bot that hit the limit said you could raise it, but there was no way to.

## 1.0.17

- Pictures you attach in a chat now reach your bot. A model that can see images gets the picture itself; one that can't is told so, with where the file is.
- Attached files are copied onto the bot's computer at /home/pm/attachments when its computer is on, so the bot can open them. Attachments older than 7 days are cleaned up.
- DeepSeek models sometimes wrote a tool call as text, which showed up in the chat as DSML markup. The bot now reads those calls and runs them, and the markup is never shown.

## 1.0.16

- Lend an App: the bot's view of a lent app is quicker. Pictures go to the bot's screen as plain image data instead of text.
- Lend an App: the bot also spots password boxes that have no label, and never types into them or reads them.
- Lend an App: Chrome and Electron apps are asked to show their buttons and labels. If an app still shows none, the bot is told to use the picture.
- Lend an App: clearer words on the card and the picker. The picker refreshes itself while open, lists chat apps first, and folds away apps that were opened as administrator.
- Nothing here takes focus from what you are doing; a new test fails the build if the lend code ever could.

## 1.0.15

- Lend an App: minimizing a lent app no longer freezes it for the bot. The app goes see-through instead and the bot keeps working; click its taskbar button to take control again.
- Lend an App: in Hidden mode the app stays above your other windows (invisible and click-through), so apps that stop drawing when covered keep drawing.
- Lend an App: if a lent app's picture stops updating, the Computer tab shows "Picture paused" and the bot is told its picture may be old.

## 1.0.14

- New Lab: Lend an App (Windows only, off by default). Turn it on in Settings > Labs, then lend an open app from your PC, for example LINE, to your bot from the Computer tab ("Apps from your PC").
- Visible mode puts a border on the app; you can Take control and Hand back at any time. Hidden mode lets the bot work on it see-through.
- The bot can look at the app and act in it with the new `app_observe` and `app_act` tools. It never moves your real mouse, it will not type into password fields, and it works only in your own direct chats.
- If the bot's sandbox is running, the lent app also shows as a window on the bot's screen. After a sandbox restart the view reconnects.
- Not tried on a clean PC yet.

## 1.0.13

- Spaces chat on the PC looks like a group chat now: everyone, you and the bots included, is on the left with a round picture, name and time, and a person's next lines sit under their name.
- Bots have a square picture, a BOT tag and whose bot it is.
- A reply shows a small line above it with who and what it answers; click it to jump there.
- Names called with `@` are highlighted, and a message that mentions you is marked.
- Hovering a message shows its time and its menu on that message, not off to the side. Days are split by a date line.
- The phone keeps its chat bubbles.

## 1.0.12

- Spaces: you now pick a display name before making or joining your first space, and you can change it in Settings > Potato Bot > Labs. People already in a space are asked once. A change reaches every space you are in.
- Spaces: a bot's reply now shows as the bot, with its name, a Bot tag and who it belongs to, on the left like other people. It used to look like your own message, or read "Me's bot".
- Spaces on the phone shows who sent each message.
- Update every PC in a space together: older versions can't read the new name change and stop applying later changes in that space until they update.
- Still not tried: two real PCs talking to each other.

## 1.0.11

- The phone app is redone: a header on every screen, the message box stays just above the keyboard, and a new black-and-white look in light and dark.
- Watch a bot's computer live from the phone. To use its mouse and keyboard from the phone, first turn on "Can control the bot's computer" for that phone in Settings > Phone on your PC (off by default).
- Spaces on the phone, when Spaces is on: read spaces and channels, and send messages. Inviting, removing people and adding bots stay on the PC.
- Questions and approvals now sit in the chat instead of covering half the screen.
- Not tried yet on real phones: the keyboard behaviour, and a real sandbox screen over the phone.

## 1.0.10

- Fix: Settings > Phone was blank. It shows the pairing QR, your phones and the other phone settings again.

## 1.0.9

- Spaces screens redone on the Potato look: the Bots panel, the sheets, the space list, the channel list and the empty screen. Sheets fit narrow windows.
- Opening Invite no longer makes a new invite each time. You can see open invites and cancel them, so you are never locked out at three.
- The Spaces page no longer stays empty if it opened before Spaces was ready; it tries again on its own.
- Messages from the same person sit together, the composer has a file button and an @ picker for bots, and sending, failed and read-only states say what is going on.
- Still not tried: two real PCs talking to each other, and a real model answering inside a space.

## 1.0.8

- New, early and off by default: Spaces, small-group chat between people's own computers, with no server keeping your messages. Turn it on in Settings > Potato Bot > Labs > Spaces. You make a private space, invite friends with a link or QR text, talk in channels, share files, and add your own bots to a channel. Bots can join a channel and answer when someone calls them.
- Spaces works while people are online at the same time. If nobody else is online, your messages wait until someone is.
- Not tried yet: two real PCs talking to each other, and a real model answering inside a space. Some Spaces screens are still being reworked.

## 1.0.7

- The bot's computer screen is closed to every other user: the display now checks a key (X cookie) that only the sandbox account can read, a new one at every start. The secret hub and the tool hub were adjusted to match.
- A custom agent brain gets a private view of its folder, a kept 1 GB home and its own secrets.
- An existing sandbox gets the new guest files the next time it starts (no reset). The screen key applies at that start; a sandbox that is running keeps its old screen until it stops or idles out.

## 1.0.6

- New: the OpenCode Go key can be set in Settings, and each bot can pick a Go model.
- Two comments no longer name a folder on the maintainer's PC.

## 1.0.5

- New: use your bots from your phone. Settings > Phone shows a QR; scanning it pairs one phone (no password, no account) and the phone web app can be added to the home screen. It lists your bots with a status dot and Needs you, opens a chat with photos, live steps and Queued, answers cards (Allow once, Allow for this job, Deny, choices, Keep going or Stop), stops a job, pauses everything, and follows the phone language (English or Traditional Chinese). The sign-in card never takes a password on the phone: it says Sign in on your PC. Every phone has its own token; Settings lists phones and signs one out at once. Phones on the same Wi-Fi reach the PC directly; if the network blocks that, turn on Reach from outside your Wi-Fi (off by default) and scan again. Windows Firewall is read, never changed without your press. Notifications use Web Push sent from your PC (no hosted service). Bot screens are not on the phone yet.
- New: Reach from outside your Wi-Fi (Settings > Phone). Runs the bundled Cloudflare quick tunnel against the phone server only, as a separate process that survives app restarts and updates, so its address stays the same until it truly restarts. Cloudflare says quick tunnels are for testing and may stop at any time.
- The official cloudflared 2026.10.7 (win-x64, Apache-2.0) is now inside the app for the phone's away-from-home link. It is fetched and checked against a pinned sha256 at build time.
- Fixed: uninstalling the app (MSI) now ends the phone tunnel. The installer runs the app's own `--phone-cleanup` just before the files are removed, and only on a real uninstall: an update (one-click or a newer MSI) never stops the tunnel, so its address stays. The earlier hook only covered an NSIS installer, which is not what we ship.
- The web UI loads in smaller pieces (Settings and the Terminal window are their own chunks), so the app chunk is under 500 kB again without raising the warning limit.
- README: build-from-source steps that work on a clean clone, the phone app and its limits (https for installing and notifications, the tunnel address changes when the tunnel truly restarts), up to 10 bots, and the languages.
- The release check also requires the phone web app files, `cloudflared.exe`, `node.exe`, both languages and the uninstall action.

## 1.0.4

- New: live limits for the bot's computer. Settings > Potato Bot > Computer limits has a CPU limit (percent of this PC) and a Memory limit (GB). They apply at once, with no restart of the bot's computer, and are applied again at every start. The suggested limits are half the processors and a quarter of the memory (at least 2 GB). The page shows what the computer uses now. Heavy jobs run slower with lower limits. The limits are cgroup v2 settings set by a root-only script in the guest, so nothing the bot runs can change them; the control service, the secret hub and the firewall rules stay outside them.
- Lighter desktop: the screen is drawn with two threads instead of one per core, the screen stream is capped at about 15 frames a second, Chrome starts with fewer background features, and a stopped desktop no longer leaves Cinnamon's compositor running into the next start.
- New: "Give unused memory back to Windows" (Settings > Potato Bot > Sandbox) adds one line, autoMemoryReclaim=gradual, to your .wslconfig, only when you press the button. A copy is kept, a value you set yourself is never changed, and it takes effect the next time WSL starts. A quiet bot's computer also gives cached memory back after five minutes.
- Fixed: the Node.js inside the app was never used (the lookup returned its folder instead of node.exe), so a PC with no Node still could not start the bot. It is found now, and the brain starts with it first.

## 1.0.3

- Node.js is now inside the app (the official 22.20.0 win-x64 build). Nobody has to install Node any more, and the "Install Node.js" button is gone.
- Fixed: after installing Node the app still said it could not be used and asked again. A running app keeps the PATH it started with, so a Node installed later was never seen. The app now uses its own Node first and, if it ever needs a system one, reads the current PATH from Windows and the usual install folders.
- New: one-click updates. A quiet "Update available" notice (and Settings > Potato Bot > Updates > Check for updates). Update downloads the signed installer, checks its signature, stops the bots and the bot's computer cleanly, installs over the old version and restarts. Your bots, settings and the bot's computer are kept. If a bot's job is running you are warned first. Nothing installs until you press Update, and a failed update leaves the old version working.

## 1.0.2

- Fixed: Set up said "The sandbox files that ship with the app are missing." on a PC that is not a development machine. The app built its sandbox manager at start-up from the saved settings, before it had been given its app handle, so it could not find its own install folder and kept "no files" for the whole run (a development PC hid this by finding the source tree). The handle is now set first, the folder lookup waits for it, and release builds no longer look in the source tree at all.
- Fixed: the Professional persona was not in the installer. All persona packs are now bundled.
- New: a build-time check (`scripts/check-release-bundle.mjs`) fails the build if any file the app needs, such as the sandbox files, recipes, persona packs and licences, is not in the bundle.

## 1.0.1

- Fixed: on a clean PC with Windows' Linux feature on and no Linux distribution yet, the sandbox page said the feature "is on" and also "needs" it, and Set up stayed off for good. The app now treats "WSL can run" as ready even when `wsl --list` exits non-zero because no distribution is installed (checked by exit code and by text that is not translated, so it also works on Chinese and other localized Windows). Set up can then install the first distribution.
- New: when Windows needs a restart before WSL works, the page says one thing, "Restart your PC to finish, then come back.", keeps Set up off, and checks again whenever it is opened. The Windows feature button also reports a restart if WSL still cannot run after it exits 0.

## 1.0.0

- First public version.
