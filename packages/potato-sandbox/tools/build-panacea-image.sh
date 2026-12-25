#!/bin/bash
# Puppet Master original. Builds the Panacea bot-computer image (panacea.tar.zst) REPRODUCIBLY. Nothing is ever pacman-installed on
# a person's PC: the person's app only downloads, checks and imports the file this script makes.
#
# Inputs, all pinned below:
#   - the official Arch Linux WSL image (archlinux.org project, its WSL image host), sha256-checked
#   - an Arch Linux Archive snapshot DATE: pacman reads only that day's repositories, so a build next month is the same system
#   - Panacea (github.com/EnsixD/Panacea, MIT) at one commit, only its shell and config, ONE wallpaper (not the 300+ pack)
#   - websockify from pypi.org, one version, one sha256
#
# Run on the Windows build PC, in Git Bash, from the repo:
#   bash packages/potato-sandbox/tools/build-panacea-image.sh host <work-folder> [<local .wsl file>]
# It imports a throw-away distro (pm-panacea-build) from the .wsl file, copies this script and the guest files in over stdin, runs the
# `provision` half inside it as root (about 30 minutes, ~0.7 GB download), exports it, compresses it with zstd and prints the size,
# sha256 and the guest digest rules. The throw-away distro is removed at the end. It never touches any other distro.
# The `provision` half only ever runs inside that throw-away Arch.
#
# Only the guest files changed? Renew them in an image built before (no package download):
#   bash packages/potato-sandbox/tools/build-panacea-image.sh refresh <new-work-folder> <earlier panacea.tar.zst>
#
# Result: <work-folder>/panacea.tar.zst. For a dev run, point the app at it (debug builds only):
#   PM_SBX_IMAGE_FILE=<path to panacea.tar.zst>  PM_SBX_IMAGE_SHA256=<printed sha256>
# For release the file is hosted and `images.json` gets its entry (file, size, sha256, guest_digest).
#
# Licences of what goes in: Panacea MIT, labwc GPL-2.0, swaybg MIT, wayvnc ISC, quickshell LGPL-3.0, websockify LGPL-3.0, foot MIT,
# the Arch packages each their own (mostly GPL and MIT; the source of every one is Arch's repository snapshot named by ARCHIVE_DATE).

set -euo pipefail

ARCH_WSL_VERSION="2026.11.01.182233"
ARCH_WSL_SHA256="f8b934f77d0afcbe6e3730d6e4f378e8ee3c90d51479395004e1d92fe3b3c9b1"
ARCH_WSL_URL="https://geo.mirror.pkgbuild.com/wsl/${ARCH_WSL_VERSION}/archlinux-${ARCH_WSL_VERSION}.wsl"
ARCHIVE_DATE="2026/11/24"
PANACEA_REPO="https://github.com/EnsixD/Panacea.git"
PANACEA_COMMIT="2d68047e97fecd34802ed8221a0d113f43a0537f"
WEBSOCKIFY_VERSION="0.13.0"
WEBSOCKIFY_WHEEL_SHA256="ac497a8dafc7f51d28ca989f01cdf5f8add663a497d425a56b159dcb8d6a314c"
# What the lab proved; the build stops if the snapshot gives something else.
EXPECT_PKG="wayvnc 0.10.2 quickshell 0.3.2 labwc 0.20.3"
BUILD_DISTRO="pm-panacea-build"

# The packages (explicit; pacman adds their dependencies). Set B of the phase 0 measurement, with Firefox as the browser, plus what a
# normal desktop has: labwc (windows with a title bar and close/minimise/maximise buttons), the file manager, image viewer, video
# player, calculator, archive tool, text editor, LibreOffice, CJK fonts, and the libraries Google Chrome needs (Chrome itself is NOT
# here: Google's own package is downloaded on the person's PC at set up, see guest/desktop/pm-sbx-chrome-arch.sh).
PACKAGES=(
  labwc wlr-randr swaybg wayvnc quickshell grim wtype foot mesa wl-clipboard cliphist jq
  qt6-wayland qt6-declarative qt6-webengine qt6-multimedia qt6-svg
  pipewire pipewire-pulse pipewire-audio wireplumber cava playerctl brightnessctl upower
  python python-pip git curl openssl xdg-utils fish
  iproute2 iptables nftables procps-ng util-linux file which unzip zip
  firefox thunar thunar-archive-plugin gvfs tumbler mousepad ristretto mpv file-roller galculator libreoffice-fresh libreoffice-fresh-zh-tw
  papirus-icon-theme adwaita-icon-theme
  ttf-jetbrains-mono-nerd noto-fonts noto-fonts-emoji noto-fonts-cjk
  nss nspr alsa-lib libcups at-spi2-core libxkbcommon libxcomposite libxdamage libxrandr libxfixes libdrm pango
)

# ---- the last gate ------------------------------------------------------------------------------------------------------------

# Fails when the image (.tar or .tar.zst) holds this PC's name or Windows user name. Both come from the environment, never from
# this file. A name of 6 or more letters is searched everywhere; a shorter one is also an ordinary word or a run of random bytes,
# so it only counts where it names a host (the journal's _HOSTNAME=, a hosts line, <name>.local or .mshome.net).
gate() {
  local file="${1:?usage: $0 gate <image.tar|image.tar.zst>}" name esc pat="" n st
  : "${USERNAME:?the gate needs USERNAME}" "${COMPUTERNAME:?the gate needs COMPUTERNAME}"
  for name in "$USERNAME" "$COMPUTERNAME"; do
    esc="$(printf '%s' "$name" | sed 's/[][\.^$*+?(){}|]/\\&/g')"
    if [ "${#name}" -ge 6 ]; then pat+="|$esc"
    else pat+="|(HOSTNAME=|127\.0\.[01]\.1[[:space:]]+)$esc([^A-Za-z0-9-]|\$)|(^|[^A-Za-z0-9-])$esc\.(local|mshome\.net)"; fi
  done
  set +e
  n="$(zstd -dcf -q "$(cygpath -m "$file")" | LC_ALL=C grep -a -i -c -E "${pat#|}"; echo " ${PIPESTATUS[*]}")"
  set -e
  read -r n st <<<"$(echo $n)"
  case "$st" in
    "0 1") echo "GATE passed: no build PC name or user name in $file" ;;
    "0 0") echo "GATE FAILED: $file holds the build PC name or user name ($n lines)" >&2; return 1 ;;
    *) echo "GATE FAILED: $file could not be searched" >&2; return 1 ;;
  esac
}

# ---- host half (Git Bash on Windows) -----------------------------------------------------------------------------------------

host() {
  local work="${1:?usage: $0 host <work-folder> [<local .wsl file>]}"
  local wslfile="${2:-}" step="${3:-provision}"
  local here root
  here="$(cd "$(dirname "$0")" && pwd)"
  root="$(cd "$here/.." && pwd)"
  mkdir -p "$work"
  work="$(cd "$work" && pwd)"
  if [ "$step" = refresh ]; then
    # wsl.exe imports a plain tar: unpack the earlier image next to the result.
    zstd -d -f -q "$(cygpath -m "$wslfile")" -o "$(cygpath -m "$work/base.tar")"
    wslfile="$work/base.tar"
    # The imported image must NOT run its boot hook: it puts the sandbox firewall rules up, and all WSL distros share one network.
    # A second etc/wsl.conf without the command goes at the end of the tar (the later entry wins); guest_files writes the real one back.
    rm -rf "$work/noboot" && mkdir -p "$work/noboot/etc"
    tr -d '\r' <"$root/guest/desktop/wsl.conf" | grep -v '^command=' >"$work/noboot/etc/wsl.conf"
    tar -rf "$work/base.tar" --owner=0 --group=0 --mode=0644 -C "$work/noboot" ./etc/wsl.conf
    rm -rf "$work/noboot"
  elif [ -z "$wslfile" ]; then
    wslfile="$work/archlinux-${ARCH_WSL_VERSION}.wsl"
    [ -f "$wslfile" ] || curl -fL --retry 3 -o "$wslfile" "$ARCH_WSL_URL"
  fi
  [ "$step" = refresh ] || [ "$(sha256sum "$wslfile" | cut -d' ' -f1)" = "$ARCH_WSL_SHA256" ] || { echo "the Arch WSL image does not match its pinned sha256" >&2; exit 1; }
  if wsl.exe -l -q 2>/dev/null | tr -d '\0\r' | grep -qx "$BUILD_DISTRO"; then
    echo "a distro called $BUILD_DISTRO already exists; remove it first (wsl --unregister $BUILD_DISTRO)" >&2; exit 1
  fi
  export MSYS_NO_PATHCONV=1
  local win_dir win_file
  win_dir="$(cygpath -w "$work/distro")"; win_file="$(cygpath -w "$wslfile")"
  mkdir -p "$work/distro"
  wsl.exe --import "$BUILD_DISTRO" "$win_dir" "$win_file" --version 2
  # This script and the guest files go in as a tar over stdin (the distro mounts no Windows drive in the product, and neither need we).
  # Only files git tracks, without the tests: a cache or a stray file in this checkout may carry this PC's folder paths.
  (cd "$root" && git ls-files -z -- guest && printf 'tools/build-panacea-image.sh\0') | tar -cf - -C "$root" --null --exclude='test_*' -T - | wsl.exe -d "$BUILD_DISTRO" -u root -- sh -c 'rm -rf /tmp/pm-build && mkdir -p /tmp/pm-build && tar -xf - -C /tmp/pm-build'
  wsl.exe -d "$BUILD_DISTRO" -u root -- bash /tmp/pm-build/tools/build-panacea-image.sh "$([ "$step" = refresh ] && echo inside-refresh || echo provision)"
  wsl.exe --terminate "$BUILD_DISTRO"
  rm -f "$work/panacea.tar"
  wsl.exe --export "$BUILD_DISTRO" "$(cygpath -w "$work/panacea.tar")"
  # wsl.exe answers "completed successfully" even when tar skipped the export (a socket in the file system): look at the file.
  [ -s "$work/panacea.tar" ] || { echo "the export is missing or empty; the build distro $BUILD_DISTRO was kept for a look" >&2; exit 1; }
  gate "$work/panacea.tar" || { echo "the build distro $BUILD_DISTRO and panacea.tar were kept for a look" >&2; exit 1; }
  wsl.exe --unregister "$BUILD_DISTRO"
  rm -f "$work/base.tar"
  # zstd is a Windows program here: it needs Windows paths (MSYS_NO_PATHCONV is on).
  zstd -19 -T0 -f -q "$(cygpath -m "$work/panacea.tar")" -o "$(cygpath -m "$work/panacea.tar.zst")"
  rm -f "$work/panacea.tar"
  echo "IMAGE $work/panacea.tar.zst"
  echo "size=$(stat -c %s "$work/panacea.tar.zst")"
  echo "sha256=$(sha256sum "$work/panacea.tar.zst" | cut -d' ' -f1)"
}

# ---- provision half (root, inside the throw-away Arch) -------------------------------------------------------------------------

guest_files() {
  local share=/usr/local/share/pm-sbx build=/tmp/pm-build
  echo "== the PM guest files (the same copies the Ubuntu images carry)"
  rm -rf "$share"
  install -d -m 0755 /usr/local/sbin /usr/local/bin /etc/pm-sbx /var/log/pm-sbx "$share"
  tar -x -m -C "$share" -f - < <(tar -cf - -C "$build/guest" .)
  # The files came over the Windows share path: whoever they belong to there, in the image they belong to root and nobody else writes them.
  chown -R root:root "$share" && chmod -R go-w "$share"
  local g="$share"
  put() { tr -d '\r' <"$1" >"$2" && chmod "$3" "$2"; }
  put "$g/desktop/pm-no-wslg.sh" /usr/local/sbin/pm-no-wslg.sh 0755
  put "$g/desktop/pm-sbx-boot.sh" /usr/local/sbin/pm-sbx-boot.sh 0755
  put "$g/egress/pm-sbx-egress.sh" /usr/local/sbin/pm-sbx-egress.sh 0755
  put "$g/egress/pm-sbx-egress-probe.sh" /usr/local/sbin/pm-sbx-egress-probe.sh 0755
  put "$g/desktop/wsl.conf" /etc/wsl.conf 0644
  put "$g/desktop/profile-pm.sh" /etc/profile.d/pm-sandbox.sh 0644
  put "$g/desktop/pm-sbx-start-desktop.sh" /usr/local/bin/pm-sbx-start-desktop 0755
  put "$g/desktop/pm-sbx-hyprctl" /usr/local/bin/hyprctl 0755
  put "$g/desktop/pm-sbx-browser" /usr/local/bin/pm-sbx-browser 0755
  put "$g/control/pm-sbx-toplevel" /usr/local/bin/pm-sbx-toplevel 0755
  put "$g/desktop/pm-sbx-launchers.json" /etc/pm-sbx/launchers.json 0644
  for f in pm-sbx-control pm-sbx-focus-or-launch pm-sbx-cli pm-sbx-computer-mcp pm-sbx-mcp-hub; do put "$g/control/$f" "/usr/local/bin/$f" 0755; done
  put "$g/control/pm-sbx-secret-hub" /usr/local/sbin/pm-sbx-secret-hub 0750
  put "$g/control/pm-sbx-key-relay" /usr/local/sbin/pm-sbx-key-relay 0750
  put "$g/control/pm-sbx-cdp-relay" /usr/local/sbin/pm-sbx-cdp-relay 0750
  put "$g/control/pm-sbx-limits" /usr/local/sbin/pm-sbx-limits 0750
  put "$g/control/pm-sbx-acp-tools" /usr/local/sbin/pm-sbx-acp-tools 0750
  install -d -m 0755 /usr/local/lib/pm-acp
  put "$g/control/pm-sbx-bot-tools" /usr/local/lib/pm-acp/pm-sbx-bot-tools 0755
  put "$g/page-browser/pm-sbx-page-browser" /usr/local/bin/pm-sbx-page-browser 0755
  install -d -m 0755 /opt/pm-connectors
  install -d -o root -g root -m 0700 /var/lib/pm-sbx-root /var/log/pm-sbx-mcp
  install -d -o pm -g pm -m 0700 /var/lib/pm-sbx /home/pm/.browser-profiles
  install -d -o pm -g pm -m 0755 /var/log/pm-sbx/mcp
  printf 'PM_SBX_SESSION=panacea\n' >/etc/pm-sbx/desktop.conf
  # The Arch image starts systemd by default; ours does not (wsl.conf above says so). Nothing may be left that starts a service we did not choose.
  systemctl mask systemd-resolved.service >/dev/null 2>&1 || true
}

clean_up() {
  echo "== clean up"
  pacman --noconfirm -Scc >/dev/null 2>&1 || true
  rm -rf /var/cache/pacman/pkg/* /var/lib/pacman/sync/* /usr/share/man/* /usr/share/doc/* /usr/share/info/* /tmp/* /var/tmp/* /root/.cache 2>/dev/null || true
  rm -rf /home/pm/.cache 2>/dev/null || true
  find /usr/share/locale -mindepth 1 -maxdepth 1 ! -name 'en*' ! -name locale.alias -exec rm -rf {} + 2>/dev/null || true
  : >/etc/machine-id
  # gpg-agent and friends stay up after pacman ran; their sockets cannot go into the export tar.
  gpgconf --homedir /etc/pacman.d/gnupg --kill all >/dev/null 2>&1 || true
  pkill -x gpg-agent >/dev/null 2>&1 || true
  pkill -x dirmngr >/dev/null 2>&1 || true
  pkill -x keyboxd >/dev/null 2>&1 || true
  find /etc /root /home /var /opt /usr -xdev -type s -delete 2>/dev/null || true
  # Nothing made on the build PC may ship: pacman's local signing key (the public keyring stays) and the build's logs.
  rm -rf /etc/pacman.d/gnupg/private-keys-v1.d/* /etc/pacman.d/gnupg/openpgp-revocs.d/* /etc/pacman.d/gnupg/secring.gpg
  systemctl stop systemd-journald.socket systemd-journald-dev-log.socket systemd-journald.service >/dev/null 2>&1 || true
  rm -rf /var/log/journal/*
  find /var/log -type f -delete
  # Seeds, host keys and a copied machine id: none may be shared between PCs (most are not there; removed in case a package adds one).
  rm -f /var/lib/systemd/random-seed /var/lib/systemd/credential.secret /etc/ssh/ssh_host_*
  [ -L /var/lib/dbus/machine-id ] || rm -f /var/lib/dbus/machine-id
  # WSL copies the build PC's time zone in.
  ln -sfn /usr/share/zoneinfo/UTC /etc/localtime
  echo UTC >/etc/timezone
  du -sm / --exclude=/proc --exclude=/sys --exclude=/dev --exclude=/run --exclude=/mnt 2>/dev/null | tail -1 | sed 's/^/unpacked MB: /'
}

# Root, inside an already built image that was imported again: only the guest files are renewed.
refresh() {
  [ "$(id -u)" = 0 ] && [ -f /etc/arch-release ] && [ -d /usr/local/share/pm-sbx ] || { echo "refresh runs as root inside a built Panacea image only" >&2; exit 1; }
  ! grep -q '^command=' /etc/wsl.conf || { echo "the imported image still has its boot hook" >&2; exit 1; }
  guest_files
  clean_up
  echo "REFRESH_DONE"
}

provision() {
  [ "$(id -u)" = 0 ] && [ -f /etc/arch-release ] || { echo "provision runs as root inside the Arch build distro only" >&2; exit 1; }

  echo "== pacman: Arch Linux Archive snapshot $ARCHIVE_DATE"
  printf 'Server = https://archive.archlinux.org/repos/%s/$repo/os/$arch\n' "$ARCHIVE_DATE" >/etc/pacman.d/mirrorlist
  # Signatures stay ON (the stock SigLevel): the keyring of the image is set up and filled before the first package is read.
  pacman-key --init >/dev/null 2>&1 && pacman-key --populate archlinux >/dev/null 2>&1
  local pm=(pacman --noconfirm --needed)
  pacman --help 2>&1 | grep -q disable-sandbox && pm+=(--disable-sandbox)
  # The archive server is slow at times and answers "Operation too slow": no download timeout, and a few tries.
  pm+=(--disable-download-timeout)
  retry() { local n; for n in 1 2 3 4 5 6; do "$@" && return 0; echo "try $n failed, waiting" >&2; sleep 30; done; return 1; }
  retry "${pm[@]}" -Syyu
  # The archive keeps the FIRST file uploaded under a package name, and aml-1.0.0-1 was rebuilt without a version bump: the archive's copy
  # does not match its own snapshot database (checksum error). The current mirror has the rebuilt file; it goes into pacman's cache first,
  # and pacman then checks it against the snapshot's sha256 AND its signature like every other package (the value below is the
  # snapshot database's entry for it).
  local aml=aml-1.0.0-1-x86_64.pkg.tar.zst aml_sha=d3a87fac8acf0b557f408a6911cabc2385b54275f7b81049fc0227e4af8a13cb
  rm -f "/var/cache/pacman/pkg/$aml"
  curl -fL --retry 5 -o "/var/cache/pacman/pkg/$aml" "https://geo.mirror.pkgbuild.com/extra/os/x86_64/$aml"
  echo "$aml_sha  /var/cache/pacman/pkg/$aml" | sha256sum -c -
  retry "${pm[@]}" -S "${PACKAGES[@]}"
  set -- $EXPECT_PKG
  while [ $# -ge 2 ]; do
    pacman -Q "$1" | grep -q " $2" || { echo "snapshot gave $(pacman -Q "$1"), expected $1 $2" >&2; exit 1; }
    shift 2
  done

  echo "== system: locale, host name, the user pm"
  sed -i 's/^#\(en_US.UTF-8 UTF-8\)/\1/' /etc/locale.gen && locale-gen >/dev/null
  echo 'LANG=en_US.UTF-8' >/etc/locale.conf
  id -u pm >/dev/null 2>&1 || useradd --uid 1000 --create-home --shell /bin/bash pm
  getent group pm-lend >/dev/null 2>&1 || groupadd --system --gid 59998 pm-lend; id -u pm-lend >/dev/null 2>&1 || useradd --system --uid 59998 --gid 59998 --no-create-home --shell /usr/sbin/nologin pm-lend
  passwd -l pm >/dev/null 2>&1 || true
  passwd -l root >/dev/null 2>&1 || true
  install -d -o pm -g pm -m 0755 /home/pm/Downloads
  printf '127.0.0.1 localhost\n127.0.1.1 pm-sandbox\n::1 localhost ip6-localhost ip6-loopback\nff02::1 ip6-allnodes\nff02::2 ip6-allrouters\n' >/etc/hosts
  echo pm-sandbox >/etc/hostname

  echo "== Panacea $PANACEA_COMMIT (shell, config, one wallpaper)"
  rm -rf /tmp/panacea-src && mkdir -p /tmp/panacea-src
  chown pm:pm /tmp/panacea-src
  # install.sh calls sudo for system parts that are skipped by the flags; a no-op sudo makes sure nothing else can run as root.
  printf '#!/bin/sh\nexit 0\n' >/usr/local/bin/sudo && chmod 0755 /usr/local/bin/sudo
  # The installer may not download anything: network tools in front of it only write down that they were called and fail.
  rm -rf /tmp/nonet /tmp/nonet.log && mkdir -p /tmp/nonet
  for tool in curl wget git; do
    printf '#!/bin/sh\necho "%s $*" >>/tmp/nonet.log\nexit 1\n' "$tool" >"/tmp/nonet/$tool"
    chmod 0755 "/tmp/nonet/$tool"
  done
  # git: only its network commands are blocked. `ls-remote` only asks which commit a branch is at (the installer stamps a version with
  # it), downloads nothing and may fail; everything else (rev-parse and the like) is local and runs.
  cat >/tmp/nonet/git <<'GITSHIM'
#!/bin/sh
for a in "$@"; do
  case "$a" in
    ls-remote) exit 1 ;;
    clone|fetch|pull|submodule|remote) echo "git $*" >>/tmp/nonet.log; exit 1 ;;
  esac
done
exec /usr/bin/git "$@"
GITSHIM
  chmod 0755 /tmp/nonet/git
  su - pm -c "
    set -e
    cd /tmp/panacea-src
    git clone -q --filter=blob:none --no-checkout '$PANACEA_REPO' Panacea
    cd Panacea
    git sparse-checkout set --no-cone '/panacea/' '/hypr/' '/foot/' '/fish/' '/nano/' '/fastfetch/' '/niri/' '/bin/' '/install.sh' '/VERSION' '/LICENSE' '/wallpapers/NothingWall.png'
    git checkout -q '$PANACEA_COMMIT'
    test \"\$(git rev-parse HEAD)\" = '$PANACEA_COMMIT'
    PATH=/tmp/nonet:\$PATH bash ./install.sh --no-deps --yes --no-grub --no-sddm --no-services --no-wallpapers --no-restart
  "
  rm -f /usr/local/bin/sudo
  if [ -s /tmp/nonet.log ]; then echo "the Panacea installer tried to download something that is not pinned:" >&2; cat /tmp/nonet.log >&2; exit 5; fi
  cp /tmp/panacea-src/Panacea/LICENSE /usr/local/share/PANACEA-LICENSE 2>/dev/null || true
  rm -rf /tmp/panacea-src
  # Hyprland, voice typing and live wallpaper parts are not in this image: nothing else of Panacea's installer is kept.
  rm -rf /home/pm/.config/niri /home/pm/.config/voxtype /home/pm/.config/systemd 2>/dev/null || true
  # Panacea's installer sets fish as the login shell; the sandbox user keeps bash (Panacea's own terminal still runs fish where it asks for it).
  usermod -s /bin/bash pm
  chown -R pm:pm /home/pm
  echo "== audit of what the installer left in the home of pm (nothing may come from outside the pinned sources)"
  ls -laR /home/pm/.local 2>/dev/null | sed -n 1,80p || true
  ls /home/pm/.config || true

  echo "== websockify $WEBSOCKIFY_VERSION (pypi.org, pinned wheel hash)"
  python -m venv /opt/pm-sbx-venv
  printf 'websockify==%s --hash=sha256:%s\n' "$WEBSOCKIFY_VERSION" "$WEBSOCKIFY_WHEEL_SHA256" >/tmp/ws-req.txt
  # --no-deps: websockify lists numpy, which it only uses to unmask faster (it falls back to plain Python without it) and which would be
  # one more unpinned download. Every byte that goes through this relay is a screen picture or a key press, so plain Python is plenty.
  /opt/pm-sbx-venv/bin/pip install --no-cache-dir --no-deps --require-hashes -r /tmp/ws-req.txt
  /opt/pm-sbx-venv/bin/pip uninstall -y pip >/dev/null 2>&1 || true
  rm -f /tmp/ws-req.txt
  chown -R root:root /opt/pm-sbx-venv && chmod -R go-w /opt/pm-sbx-venv

  guest_files

  echo "== apps: plain names in the launcher, nothing that is not an app, video player that opens an empty window"
  # A copy of a system entry in /usr/local/share/applications wins over the system one (XDG order), so the package files stay as they are.
  install -d -m 0755 /usr/local/share/applications /etc/mpv
  app_name() {  # <desktop id> <new name>: the same entry with a plain name
    local src=/usr/share/applications/$1.desktop
    [ -f "$src" ] || { echo "no desktop entry $1 (the package changed?)" >&2; exit 6; }
    sed -E '0,/^Name=.*/s//Name='"$2"'/' "$src" >/usr/local/share/applications/$1.desktop
  }
  app_hide() {  # <desktop id>: not listed in the launcher
    local src=/usr/share/applications/$1.desktop
    [ -f "$src" ] || return 0
    sed -e '/^NoDisplay=/d' -e '0,/^\[Desktop Entry\]/s//[Desktop Entry]\nNoDisplay=true/' "$src" >/usr/local/share/applications/$1.desktop
    grep -q '^NoDisplay=true' /usr/local/share/applications/$1.desktop || { echo "could not hide $1" >&2; exit 6; }
  }
  app_name thunar Files
  app_name foot Terminal
  app_name org.xfce.mousepad "Text Editor"
  app_name org.xfce.ristretto "Image Viewer"
  app_name org.gnome.FileRoller "Archive Manager"
  app_name mpv "Video Player"
  app_name galculator Calculator
  for id in foot-server footclient thunar-bulk-rename thunar-settings org.xfce.mousepad-settings xfce4-about org.freedesktop.Xwayland             org.gnupg.pinentry-qt xdg-desktop-portal-gtk qv4l2 qvidcap libreoffice-base libreoffice-math libreoffice-xsltfilter             libreoffice-startcenter avahi-discover bssh bvnc; do app_hide "$id"; done
  printf 'idle=yes
force-window=yes
' >/etc/mpv/mpv.conf

  echo "== Chrome's libraries: Google's package is fetched here only to check them, then deleted (the person's PC downloads its own at set up)"
  rm -rf /tmp/chrome-probe && mkdir -p /tmp/chrome-probe
  PM_SBX_CHROME_ROOT=/tmp/chrome-probe PM_SBX_ASSETS=/usr/local/share/pm-sbx/desktop bash /usr/local/share/pm-sbx/desktop/pm-sbx-chrome-arch.sh || { echo "the Chrome dependency check failed" >&2; exit 7; }
  rm -rf /tmp/chrome-probe

  echo "== the desktop user must not be able to become root (the same rules apply-recipe.py enforces on the Ubuntu images)"
  if id -nG pm | tr ' ' '
' | grep -qxE 'sudo|admin|wheel'; then echo "pm is in a sudo group" >&2; exit 4; fi
  if grep -rEqs '^[[:space:]]*pm[[:space:]]' /etc/sudoers /etc/sudoers.d 2>/dev/null; then echo "sudoers names pm" >&2; exit 4; fi
  ! command -v sudo >/dev/null 2>&1 && ! command -v doas >/dev/null 2>&1 || { echo "sudo or doas is installed" >&2; exit 4; }
  grep -qE '^root:[!*]' /etc/shadow || { echo "root has a password" >&2; exit 4; }

  clean_up
  echo "PROVISION_DONE"
}

case "${1:-}" in
  host) shift; host "$@" ;;
  refresh) host "${2:?usage: $0 refresh <work-folder> <image.tar.zst>}" "${3:?usage: $0 refresh <work-folder> <image.tar.zst>}" refresh ;;
  gate) gate "${2:-}" ;;
  provision) provision ;;
  inside-refresh) refresh ;;
  *) echo "usage: $0 host <work-folder> [<local .wsl file>]   (the provision half is run by host inside the build distro)" >&2; exit 2 ;;
esac
