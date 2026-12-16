#!/bin/bash
# Puppet Master original (not a Rakazo port). The Panacea half of pm-sbx-start-desktop: it is SOURCED by that script when
# /etc/pm-sbx/desktop.conf says PM_SBX_SESSION=panacea, with the shared helpers (log, die, pidfile, pid_of, alive_named, wait_port,
# require_loopback, gate, start_control, stop_one, valid_vnc_password, rand8). It never runs on its own.
#
# What runs: labwc (a window manager with a title bar, minimise, maximise and close on every window, like Windows) on a headless
# output (no GPU: WLR_BACKENDS=headless, pixman), Panacea quickshell on top of it, PipeWire
# inside one dbus session, and TWO wayvnc servers on ONE output:
#   control   takes mouse and keyboard
#   view      started with -d, drops every key, pointer and clipboard event
# Neither wayvnc has a password and NEITHER LISTENS ON TCP. Each listens on a unix socket inside a folder only this user can open
# (0700). In front of each stands one websockify bound to 127.0.0.1 that connects to that socket (--unix-target) and only lets a
# connection through that names the right token (--token-plugin=TokenFile). The token is the app's per-start control (or view)
# password, exactly the files the app pushes for the X11 desktops. A wrong, missing or swapped token is refused: the view token
# does not open the control socket and the control token does not open the view socket, because each websockify has ONE target.
# The app's relay adds the token to the websocket request itself, so the viewer page never holds it.
# The bot does not use the screen links: the control service sends keys and text with wtype, pointer events through its own RFB
# connection to the control wayvnc socket (wayvnc owns the one virtual pointer), takes pictures with grim and finds, focuses and closes
# windows with pm-sbx-toplevel (labwc has no command line of its own).

WL_VENV=/opt/pm-sbx-venv
WL_SOCKDIR="$VNCDIR/sock"
WL_CTL_SOCK="$WL_SOCKDIR/ctl.vnc"
WL_VIEW_SOCK="$WL_SOCKDIR/view.vnc"
WL_VIEW_PORT="${PM_SBX_VIEW_PORT:-6090}"
WL_CFG="$STATE/panacea"
WL_LABWC="$WL_CFG/labwc"

# Panacea is a Wayland desktop; none of the X11 variables may leak in (and WSLg stays cut: our own runtime dir).
wl_env() {
  unset DISPLAY WAYLAND_DISPLAY PULSE_SERVER XAUTHORITY
  export XDG_RUNTIME_DIR=/tmp/pm-runtime XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=labwc:wlroots
  export LANG=en_US.UTF-8 MOZ_ENABLE_WAYLAND=1 GDK_BACKEND=wayland QT_QPA_PLATFORM=wayland
  # LibreOffice picks its screen plugin from the display it finds; with no X server it must be told to use GTK (Wayland).
  export SAL_USE_VCL_PLUGIN=gtk3
  export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
  # /usr/local/bin holds the hyprctl stand-in Panacea's scripts call.
  export PATH="$HOME/.local/bin:/usr/local/bin:$PATH"
}

# labwc's own files, rewritten at every start: rc.xml (keys, window rules), menu.xml, themerc-override (the title bar) and autostart.
write_labwc_config() {
  mkdir -p "$WL_LABWC" && chmod 700 "$WL_CFG" "$WL_LABWC"
  local geom_w="${GEOM%x*}" geom_h="${GEOM#*x}"
  local wall="$HOME/.config/hypr/wallpaper/NothingWall.png"
  local pill="qs -c $HOME/.config/panacea ipc call pill"
  local m
  {
    echo '<?xml version="1.0"?>'
    echo '<labwc_config>'
    echo '  <core><decoration>server</decoration></core>'
    echo '  <placement><policy>cascade</policy></placement>'
    echo '  <theme><cornerRadius>8</cornerRadius><titlebar><layout>icon:max,close</layout><showTitle>yes</showTitle></titlebar>'
    echo '    <font place="ActiveWindow"><name>Noto Sans</name><size>10</size></font><font place="InactiveWindow"><name>Noto Sans</name><size>10</size></font></theme>'
    echo '  <desktops number="1"/>'
    # No minimise button: with no taskbar a minimised window would just vanish for a person with only a mouse (Alt+Tab, which a browser does not pass on, would be the only way back). Maximise and close are enough.
    # Every window gets labwc's title bar, also the ones that ask for none (foot does: Panacea's foot config says csd none).
    echo '  <windowRules><windowRule identifier="*"><serverDecoration>yes</serverDecoration></windowRule></windowRules>'
    # Only the keys below. labwc's own defaults are NOT loaded: they carry Alt+F4, which on a Windows PC is the key that closes
    # Potato Bot itself, and Alt+F4 here would be the same muscle memory. Close is Alt+Q, Win+Q and F9 (and the X in the title bar).
    echo '  <keyboard>'
    for m in W A; do
      echo "    <keybind key=\"$m-a\"><action name=\"Execute\" command=\"$pill launcher\"/></keybind>"
      echo "    <keybind key=\"$m-g\"><action name=\"Execute\" command=\"$pill launchpad\"/></keybind>"
      echo "    <keybind key=\"$m-o\"><action name=\"Execute\" command=\"$pill overview\"/></keybind>"
      echo "    <keybind key=\"$m-z\"><action name=\"Execute\" command=\"$pill controls\"/></keybind>"
      echo "    <keybind key=\"$m-i\"><action name=\"Execute\" command=\"$pill settings\"/></keybind>"
      echo "    <keybind key=\"$m-slash\"><action name=\"Execute\" command=\"$pill shortcuts\"/></keybind>"
      echo "    <keybind key=\"$m-n\"><action name=\"Execute\" command=\"$pill notifications\"/></keybind>"
      echo "    <keybind key=\"$m-e\"><action name=\"Execute\" command=\"$pill files\"/></keybind>"
      echo "    <keybind key=\"$m-c\"><action name=\"Execute\" command=\"$pill clipboard\"/></keybind>"
      echo "    <keybind key=\"$m-Return\"><action name=\"Execute\" command=\"foot\"/></keybind>"
      echo "    <keybind key=\"$m-q\"><action name=\"Close\"/></keybind>"
    done
    # F-keys reach the desktop through a browser even when Alt and Win combos do not.
    echo "    <keybind key=\"F1\"><action name=\"Execute\" command=\"$pill launcher\"/></keybind>"
    echo "    <keybind key=\"F2\"><action name=\"Execute\" command=\"$pill controls\"/></keybind>"
    echo "    <keybind key=\"F3\"><action name=\"Execute\" command=\"$pill settings\"/></keybind>"
    echo "    <keybind key=\"F4\"><action name=\"Execute\" command=\"$pill launchpad\"/></keybind>"
    echo "    <keybind key=\"F6\"><action name=\"Execute\" command=\"$pill overview\"/></keybind>"
    echo "    <keybind key=\"F7\"><action name=\"Execute\" command=\"$pill shortcuts\"/></keybind>"
    echo "    <keybind key=\"F8\"><action name=\"Execute\" command=\"foot\"/></keybind>"
    echo "    <keybind key=\"F9\"><action name=\"Close\"/></keybind>"
    echo '    <keybind key="A-Tab"><action name="NextWindow"/></keybind>'
    echo '    <keybind key="A-S-Tab"><action name="PreviousWindow"/></keybind>'
    echo '  </keyboard>'
    # The default mouse: drag and double click the title bar, the three buttons, resize at the edges, Alt+drag to move.
    echo '  <mouse><default/></mouse>'
    echo '</labwc_config>'
  } >"$WL_LABWC/rc.xml"
  # The right-click menus. labwc's built-in root menu has Exit, which would end the whole computer: ours has none.
  cat >"$WL_LABWC/menu.xml" <<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<openbox_menu>
  <menu id="root-menu">
    <item label="Terminal"><action name="Execute" command="foot"/></item>
    <item label="Files"><action name="Execute" command="thunar"/></item>
    <item label="Web browser"><action name="Execute" command="pm-sbx-browser"/></item>
  </menu>
  <menu id="client-menu">
    <item label="Maximize"><action name="ToggleMaximize"/></item>
    <item label="Close"><action name="Close"/></item>
  </menu>
</openbox_menu>
XML
  # A dark, plain title bar with big buttons (a screen seen through a browser is small).
  cat >"$WL_LABWC/themerc-override" <<'THEME'
border.width: 1
window.titlebar.padding.height: 6
window.button.width: 26
window.button.height: 26
window.active.title.bg.color: #2b2b2b
window.inactive.title.bg.color: #1c1c1c
window.active.label.text.color: #f0f0f0
window.inactive.label.text.color: #8a8a8a
window.active.button.unpressed.image.color: #f0f0f0
window.inactive.button.unpressed.image.color: #8a8a8a
window.active.border.color: #5a5a5a
window.inactive.border.color: #2b2b2b
THEME
  {
    echo '#!/bin/sh'
    echo "wlr-randr --output HEADLESS-1 --custom-mode ${geom_w}x${geom_h} >/dev/null 2>&1"
    [ -f "$wall" ] && echo "swaybg -i $wall -m fill >/dev/null 2>&1 &"
    echo "QT_QUICK_BACKEND=software QT_QPA_PLATFORM=wayland qs -c $HOME/.config/panacea &"
    # Clipboard history: the same watchers Panacea's own Hyprland config starts.
    echo "wl-paste --type text --watch cliphist store &"
    echo "wl-paste --type image --watch cliphist store &"
  } >"$WL_LABWC/autostart"
  chmod 700 "$WL_LABWC/autostart"
  chmod 600 "$WL_LABWC/rc.xml" "$WL_LABWC/menu.xml" "$WL_LABWC/themerc-override"
}

# A process of ours is the one in its pid file when that pid is alive and its command line still names the thing.
alive_key_wl() {
  local p; p=$(pid_of "$1")
  case "$1" in
    wayvnc-ctl) alive_named "$p" "unix:$WL_CTL_SOCK" ;;
    wayvnc-view) alive_named "$p" "unix:$WL_VIEW_SOCK" ;;
    ws-ctl) alive_named "$p" "--unix-target=$WL_CTL_SOCK" ;;
    ws-view) alive_named "$p" "--unix-target=$WL_VIEW_SOCK" ;;
    labwc) alive_named "$p" "labwc -C" ;;
    *) alive_named "$p" "$1" ;;
  esac
}

start_labwc() {
  if alive_key_wl labwc; then
    log "labwc already running"
    WAYLAND_DISPLAY=$(ls "$XDG_RUNTIME_DIR"/wayland-[0-9] 2>/dev/null | head -1 | xargs -r basename)
    export WAYLAND_DISPLAY
    return 0
  fi
  # A distro ended while the desktop was up leaves sockets behind; nothing of ours runs at this point.
  rm -f "$XDG_RUNTIME_DIR"/wayland-* 2>/dev/null
  write_labwc_config
  # PipeWire needs a session bus and there is no systemd user manager: start the three as plain processes inside one bus, then labwc.
  setsid nohup dbus-run-session sh -c "pipewire & pipewire-pulse & wireplumber & sleep 1; exec labwc -C $WL_LABWC" \
    >"$LOGS/labwc.log" 2>&1 </dev/null &
  echo $! >"$(pidfile labwc)"
  for _ in $(seq 1 150); do
    ls "$XDG_RUNTIME_DIR"/wayland-[0-9] >/dev/null 2>&1 && break
    sleep 0.1
  done
  WAYLAND_DISPLAY=$(ls "$XDG_RUNTIME_DIR"/wayland-[0-9] 2>/dev/null | head -1 | xargs -r basename)
  [ -n "$WAYLAND_DISPLAY" ] || die "labwc did not start; see $LOGS/labwc.log" 1
  export WAYLAND_DISPLAY
  # The autostart sets the screen size; the screen servers start only once it is the size the app expects (a server that starts
  # at the default 1280x720 would first show a small picture).
  for _ in $(seq 1 100); do
    wlr-randr 2>/dev/null | grep -Eq "^ +${GEOM} px.*current" && break
    sleep 0.1
  done
  log "labwc up (pid $(pid_of labwc), $WAYLAND_DISPLAY)"
}

# One wayvnc: no password, a unix socket, never TCP. `$3` is empty (control) or -d (view only: it drops all remote input).
start_wayvnc() {
  local key=$1 sock=$2 viewonly=$3
  if alive_key_wl "$key"; then return 0; fi
  rm -f "$sock"
  printf 'enable_auth=false\n' >"$WL_CFG/wayvnc.cfg"
  # shellcheck disable=SC2086
  setsid nohup wayvnc -C "$WL_CFG/wayvnc.cfg" -S "$WL_SOCKDIR/$key.ctl" -f 60 -L warning $viewonly "unix:$sock" \
    >"$LOGS/$key.log" 2>&1 </dev/null &
  echo $! >"$(pidfile "$key")"
  for _ in $(seq 1 100); do [ -S "$sock" ] && break; sleep 0.1; done
  # A wayvnc that dies right after making its socket (a Wayland error) takes the socket with it: look again.
  sleep 1
  [ -S "$sock" ] && alive_key_wl "$key" || die "$key did not start; see $LOGS/$key.log" 1
}

# The tokens are the app's view and control passwords (the rules make_vnc_passwords keeps for the X11 desktops). The files are
# rewritten at every start and only this user can read them.
WL_TOKENS_CHANGED=0
make_tokens() {
  local ctl view
  if [ -e "$PUSHED_VIEW" ] || [ -e "$PUSHED_CONTROL" ]; then
    [ -r "$PUSHED_VIEW" ] && [ -r "$PUSHED_CONTROL" ] || die "REFUSING: the app's VNC passwords are not both readable by $(id -un) in /run/pm-sbx" 3
    ctl=$(cat "$PUSHED_CONTROL"); view=$(cat "$PUSHED_VIEW")
    if ! valid_vnc_password "$ctl" || ! valid_vnc_password "$view" || [ "$ctl" = "$view" ]; then
      die "REFUSING: the app's VNC passwords must be two different 8-character letter/digit values" 3
    fi
  else
    log "FALLBACK: generating the screen tokens here (the app pushed none; manual testing only)"
    ctl=$(rand8); view=$(rand8)
    while [ "$view" = "$ctl" ] || [ "${#view}" -ne 8 ] || [ "${#ctl}" -ne 8 ]; do ctl=$(rand8); view=$(rand8); done
  fi
  # A running websockify keeps the token it was started with.
  WL_TOKENS_CHANGED=0
  [ "$(cat "$VNCDIR/tok.ctl" 2>/dev/null)" = "$ctl: 127.0.0.1:1" ] || WL_TOKENS_CHANGED=1
  [ "$(cat "$VNCDIR/tok.view" 2>/dev/null)" = "$view: 127.0.0.1:1" ] || WL_TOKENS_CHANGED=1
  ( umask 077; printf '%s: 127.0.0.1:1\n' "$ctl" >"$VNCDIR/tok.ctl"; printf '%s: 127.0.0.1:1\n' "$view" >"$VNCDIR/tok.view" )
  chmod 600 "$VNCDIR/tok.ctl" "$VNCDIR/tok.view"
}

stop_wl() {
  local p; p=$(pid_of "$1")
  if alive_key_wl "$1"; then kill "$p" 2>/dev/null && log "stopped $1 ($p)"; fi
  rm -f "$(pidfile "$1")"
}

# The WSL network is shared with the other distros, so a listener on our port may belong to somebody else (an older run, a lab).
# Ready means OUR process (the one in the pid file) holds the port: otherwise the token below would go to a stranger.
owns_port() {
  local port=$1 key=$2 pid
  pid=$(pid_of "$key")
  [ -n "$pid" ] || return 1
  ss -ltnpH 2>/dev/null | awk -v want="127.0.0.1:$port" '$4 == want' | grep -q "pid=$pid,"
}
require_owner() {
  owns_port "$1" "$3" || die "REFUSING: $2 is not the program listening on 127.0.0.1:$1 (something else holds the port)" 3
}

# One websockify: 127.0.0.1 only, ONE unix target, one token file. No --web (the app serves the viewer files itself).
# Its output goes nowhere on purpose: websockify prints the request line, and the request line holds the token.
start_websockify() {
  local key=$1 port=$2 sock=$3 tokens=$4
  if [ "$WL_TOKENS_CHANGED" = 1 ]; then stop_wl "$key"; fi
  if ! alive_key_wl "$key"; then
    setsid nohup "$WL_VENV/bin/websockify" "--unix-target=$sock" --token-plugin=TokenFile "--token-source=$tokens" "127.0.0.1:$port" \
      >/dev/null 2>&1 </dev/null &
    echo $! >"$(pidfile "$key")"
  fi
  wait_port "$port" "$key"
  require_loopback "$port" "$key"
  require_owner "$port" "$key" "$key"
}

# No wayvnc may be reachable over TCP, ever: every listener of a wayvnc process is checked, not only our ports.
refuse_wayvnc_tcp() {
  local pid
  for pid in $(pgrep -u "$(id -u)" -x wayvnc 2>/dev/null); do
    if ss -ltnpH 2>/dev/null | grep -q "pid=$pid,"; then die "REFUSING: a wayvnc listens on TCP" 3; fi
  done
}

wl_start() {
  wl_env
  mkdir -p "$WL_SOCKDIR" && chmod 700 "$VNCDIR" "$WL_SOCKDIR"
  start_labwc
  start_wayvnc wayvnc-ctl "$WL_CTL_SOCK" ""
  start_wayvnc wayvnc-view "$WL_VIEW_SOCK" "-d"
  refuse_wayvnc_tcp
  make_tokens
  start_websockify ws-ctl "$NOVNC_PORT" "$WL_CTL_SOCK" "$VNCDIR/tok.ctl"
  start_websockify ws-view "$WL_VIEW_PORT" "$WL_VIEW_SOCK" "$VNCDIR/tok.view"
  log "Panacea: control on 127.0.0.1:$NOVNC_PORT, view on 127.0.0.1:$WL_VIEW_PORT (unix sockets behind a token)"
}

wl_write_env() {
  mkdir -p "$STATE"
  {
    echo "unset DISPLAY PULSE_SERVER"
    echo "export XDG_RUNTIME_DIR=/tmp/pm-runtime XDG_SESSION_TYPE=wayland WAYLAND_DISPLAY=$WAYLAND_DISPLAY"
    echo 'export PATH="$HOME/.local/bin:/usr/local/bin:$PATH"'
  } >"$STATE/env"
  chmod 600 "$STATE/env"
}

wl_do_start() {
  # An image from before labwc (the first Panacea images ran sway) has neither: say so plainly (the app shows this line).
  command -v labwc >/dev/null 2>&1 && command -v wlr-randr >/dev/null 2>&1 || die "REFUSING: this Panacea was made from an older image (it has no labwc). Remove the sandbox and add Panacea again from the new image." 4
  gate
  # The control service (started below) drives labwc instead of X11: it reads these (see pm-sbx-control, allowed_wayland_argv).
  export PM_SBX_WAYLAND=1 PM_SBX_WL_CTL_SOCK="$WL_CTL_SOCK" PM_SBX_LAUNCHERS_OVERRIDE="${PM_SBX_WAYLAND_LAUNCHERS:-/usr/local/share/pm-sbx/desktop/pm-sbx-launchers-wayland.json}"
  mkdir -p "$PIDS" "$LOGS" "$VNCDIR" && chmod 700 "$STATE"
  mkdir -p /tmp/pm-runtime && chmod 700 /tmp/pm-runtime
  T0=$(date +%s)
  wl_start
  start_control
  require_owner "$CONTROL_PORT" "the control service" control
  wl_write_env
  echo "DESKTOP_READY session=$SESSION display=$WAYLAND_DISPLAY seconds=$(( $(date +%s) - T0 ))"
}

wl_do_stop() {
  stop_one control pm-sbx-control
  stop_wl ws-view
  stop_wl ws-ctl
  stop_wl wayvnc-view
  stop_wl wayvnc-ctl
  # labwc runs in its own process group (setsid): the group takes PipeWire, Panacea's shell and every window with it.
  p=$(pid_of labwc)
  if alive_key_wl labwc; then kill -TERM -- "-$p" 2>/dev/null && log "stopped labwc ($p)"; fi
  rm -f "$(pidfile labwc)"
  echo "DESKTOP_STOPPED"
}

wl_do_status() {
  for key in labwc wayvnc-ctl wayvnc-view ws-ctl ws-view; do
    if alive_key_wl "$key"; then echo "$key running (pid $(pid_of "$key"))"; else echo "$key stopped"; fi
  done
  alive_key control && echo "control running (pid $(pid_of control))" || echo "control stopped"
  for pt in "$NOVNC_PORT" "$WL_VIEW_PORT" "$CONTROL_PORT"; do
    port_listening "$pt" && echo "127.0.0.1:$pt listening" || echo "127.0.0.1:$pt not listening"
    w=$(wide_listener "$pt"); [ -z "$w" ] || echo "WARNING: non-loopback listener $w"
  done
}
