#!/bin/bash
# Puppet Master original. Installs Google Chrome (the real one, not Chromium) into the Panacea computer, on the person's PC, at set up
# time: the same rule as the Ubuntu recipe chrome.json (Google's own package from dl.google.com; Google's file is never part of our
# image and never redistributed by us). Arch has no apt: the .deb is unpacked the way the AUR package google-chrome does it
# (an .deb is an `ar` archive that holds data.tar.xz; only /opt/google/chrome is taken from it).
#
# Runs as root inside the distro, called by the app (install.rs, ApplyRecipes on Panacea). It talks the same line language as
# apply-recipe.py: `PROGRESS n/total text` and `ERROR text`. Exit 0 = Chrome is there and its libraries are all found.
# The managed policy (no password manager, no sign-in, no sync) is the same file the Ubuntu recipe writes.
#
# Env for tests: PM_SBX_CHROME_DEB (a local file instead of the download), PM_SBX_CHROME_ROOT (a folder instead of /).

set -u
URL="https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb"
ROOT="${PM_SBX_CHROME_ROOT:-}"
ASSETS="${PM_SBX_ASSETS:-/usr/local/share/pm-sbx/desktop}"
TOTAL=6
WORK=""
step() { echo "PROGRESS $1/$TOTAL $2"; }
fail() { echo "ERROR $1"; exit "${2:-1}"; }
cleanup() { [ -n "$WORK" ] && rm -rf "$WORK"; }
trap cleanup EXIT

[ "$(id -u)" = 0 ] || [ -n "$ROOT" ] || fail "the Chrome install must run as root" 2

missing_libs() { ldd "$ROOT/opt/google/chrome/chrome" 2>/dev/null | grep 'not found' | awk '{print $1}' | sort -u | tr '\n' ' '; }

if [ -x "$ROOT/opt/google/chrome/chrome" ] && [ -z "$(missing_libs)" ]; then
  step "$TOTAL" "Google Chrome is already installed"
  exit 0
fi

WORK=$(mktemp -d /tmp/pm-chrome.XXXXXX) || fail "no temporary folder" 1
chmod 700 "$WORK"

step 1 "Downloading Google Chrome"
DEB="${PM_SBX_CHROME_DEB:-}"
if [ -z "$DEB" ]; then
  DEB="$WORK/chrome.deb"
  # Carries on from what is there (-C -) and gives up on a stall (under 1 KB/s for 2 min), never on total time. Only
  # tries that got no further count. A spliced or corrupt file fails the checks below and goes with $WORK.
  fails=0 best=0
  until curl -fsSL --proto '=https' --tlsv1.2 --connect-timeout 20 --speed-limit 1024 --speed-time 120 -C - -o "$DEB" "$URL"; do
    case $? in 22 | 33 | 36) rm -f "$DEB" ;; esac # the server would not carry on: from zero
    size=$(stat -c %s "$DEB" 2>/dev/null || echo 0)
    if [ "$size" -ge $((best + 1048576)) ]; then best=$size fails=0; fi
    fails=$((fails + 1))
    [ "$fails" -lt 5 ] || fail "NETWORK: Google Chrome could not be downloaded (dl.google.com)" 3
    sleep $((fails * 10))
  done
fi
[ "$(head -c 7 "$DEB" 2>/dev/null)" = '!<arch>' ] || fail "the Chrome download is not a package" 3
[ "$(stat -c %s "$DEB")" -gt 50000000 ] || fail "the Chrome download is too small" 3

step 2 "Unpacking Google Chrome"
bsdtar -xf "$DEB" -C "$WORK" data.tar.xz 2>/dev/null || fail "the Chrome package could not be opened" 4
# Only /opt/google/chrome may come out of it, and nothing that points outside.
if tar -tf "$WORK/data.tar.xz" | grep -E '(^|/)\.\.(/|$)|^/' | grep -q .; then fail "the Chrome package holds an unsafe path" 4; fi
mkdir -p "$ROOT/opt"
rm -rf "$ROOT/opt/google/chrome"
tar -xf "$WORK/data.tar.xz" -C "$ROOT/" --no-same-owner ./opt/google/chrome 2>/dev/null || fail "Chrome could not be unpacked" 4
[ -x "$ROOT/opt/google/chrome/chrome" ] || fail "the Chrome program is missing from its package" 4
chown -R root:root "$ROOT/opt/google/chrome" 2>/dev/null
chmod 4755 "$ROOT/opt/google/chrome/chrome-sandbox" 2>/dev/null

step 3 "Setting Chrome's rules"
install -d -m 0755 "$ROOT/etc/opt/chrome/policies/managed"
tr -d '\r' <"$ASSETS/pm-sbx-chrome-policy.json" >"$ROOT/etc/opt/chrome/policies/managed/pm-sbx.json" || fail "Chrome's rules could not be written" 5
chmod 0644 "$ROOT/etc/opt/chrome/policies/managed/pm-sbx.json"

step 4 "Adding Chrome to the apps"
# One entry in the launcher, through our wrapper (one profile, debug port, Wayland); the package's own entry is not taken.
install -d -m 0755 "$ROOT/usr/local/share/applications"
cat >"$ROOT/usr/local/share/applications/google-chrome.desktop" <<'DESKTOP'
[Desktop Entry]
Version=1.0
Name=Google Chrome
GenericName=Web Browser
Comment=Browse the web
Exec=/usr/local/bin/pm-sbx-browser %U
Terminal=false
Icon=/opt/google/chrome/product_logo_256.png
Type=Application
Categories=Network;WebBrowser;
MimeType=text/html;text/xml;application/xhtml+xml;x-scheme-handler/http;x-scheme-handler/https;
StartupWMClass=google-chrome
DESKTOP

step 5 "Checking Chrome's libraries"
libs=$(missing_libs)
[ -z "$libs" ] || fail "Chrome is missing libraries: $libs" 6

step 6 "Google Chrome is ready"
exit 0
