# Notice

The sandbox guest and viewer scripts in this folder are partly ported from Rakazo (https://github.com/elie222/rakazo), commit f48fa5c7, licensed under the Apache License, Version 2.0. The licence text is in `LICENSE-APACHE-2.0` in this folder. Copyright 2026 Rakazo contributors. Each ported file keeps the Rakazo header, which names the source file and lists what Puppet Master changed. The per-folder `PORTED.md` files have the tables of files, changes and line counts.

Ported from Rakazo:

- `guest/control/`: `pm-sbx-control`, `pm-sbx-focus-or-launch`, `test_control.py`
- `guest/desktop/`: `pm-sbx-browser`, `pm-sbx-browser.desktop`, `pm-sbx-start-desktop.sh`, `pm-no-wslg.sh`, `pm-sbx-chrome-policy.json`, and the recipe data in `recipes/` (`base.json`, `light.json`, `coding.json`; `xfce.json`, `daily.json` and `zorin-look.json` are not Rakazo)
- `guest/egress/`: `pm-sbx-egress.sh`, `pm-sbx-egress-probe.sh`
- `guest/page-browser/`: `pm-sbx-page-browser`, `test_page_browser.py`
- `viewer/`: `embed.html`, `clipboard-bridge.js`, `mobile-keyboard.js`

Written by Puppet Master, not Rakazo: `guest/desktop/pm-sbx-boot.sh`, `pm-sbx-zorin-look.sh`, `pm-sbx-zorin-look.desktop`, `apply-recipe.py`, `profile-pm.sh`, `wsl.conf`, the MCP hub files, and `recipes/zorin-look.json`.

The viewer loads noVNC (MPL-2.0 and other licences in `viewer/novnc/`) and pako (`viewer/novnc/vendor/pako/`). Those keep their own licence files.

Written by Puppet Master for the Panacea computer: `guest/desktop/pm-sbx-start-wayland.sh`, `pm-sbx-hyprctl`, `pm-sbx-chrome-arch.sh`, `guest/control/pm-sbx-toplevel` and `tools/build-panacea-image.sh`.

The Panacea image (built by `tools/build-panacea-image.sh`, never installed on a person's PC by pacman) carries, each under its own licence:

- Panacea (https://github.com/EnsixD/Panacea), MIT, at the commit named in the build script: its quickshell shell and config, and one wallpaper (not the wallpaper pack). The licence text ships in the image as `/usr/local/share/PANACEA-LICENSE`.
- labwc (GPL-2.0-only; the window manager, used unmodified), swaybg (MIT), wlr-randr (MIT), wayvnc (ISC), quickshell (LGPL-3.0-only), foot (MIT), grim (MIT), wtype (MIT), PipeWire and WirePlumber (MIT), Mesa (MIT and others), Firefox (MPL-2.0), Qt 6 (LGPL-3.0 and others), Thunar, Mousepad, Ristretto and File Roller (GPL-2.0 or later), mpv (GPL-2.0 or later), galculator (GPL-2.0 or later), LibreOffice (MPL-2.0 and others), Noto CJK fonts (OFL-1.1).
- Google Chrome is NOT in the image. `guest/desktop/pm-sbx-chrome-arch.sh` downloads Google's own package from dl.google.com on the person's PC at set up (the same rule as the Ubuntu recipe `chrome.json`), so Google's licence terms are accepted by that download, not by us redistributing the file.
- websockify 0.13.0 from pypi.org (LGPL-3.0), in a virtual environment under `/opt/pm-sbx-venv`. It is used unmodified.
- Arch Linux itself and its packages, each under its own licence (mostly GPL and MIT). The source of every package is Arch's own repository; the Arch Linux Archive snapshot date written in the build script names the exact versions, and every package's licence file is in `/usr/share/licenses` inside the image.
