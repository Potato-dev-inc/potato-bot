#!/bin/sh
# Puts one file from Windows into the bot's computer: stdin becomes a new file DIR/NAME (or STEM (2)EXT, (3)EXT, ... when that
# name is taken, the extension being the last dot of NAME). Written for Puppet Master. The app runs this text with
# `sh -c SCRIPT sh DIR NAME SIZE` as the sandbox user (pm), through the app's one door into the computer.
#   exit 0 done (the final path is printed)   exit 3 DIR is a symbolic link or not a folder
#   exit 4 the copy or the move failed        exit 5 the copy is not SIZE bytes (the temporary file is removed)
# The bytes go to a file made fresh by mktemp (never a link the bot could have planted); mv -n never replaces a name.
# Keep this ONE line (no newline in an argument): the app's gate refuses any argument that holds a newline.
[ -L "$1" ] && exit 3; mkdir -p -- "$1" || exit 3; [ -d "$1" ] || exit 3; tmp=$(mktemp -p "$1" .upload.XXXXXXXX) || exit 4; cat > "$tmp" || { rm -f -- "$tmp"; exit 4; }; if [ "$(stat -c %s -- "$tmp")" != "$3" ]; then rm -f -- "$tmp"; exit 5; fi; stem=$2; ext=; case $2 in ?*.*) ext=.${2##*.}; stem=${2%.*};; esac; n=1; cand="$1/$2"; while [ -e "$cand" ] || [ -L "$cand" ]; do n=$((n + 1)); cand="$1/$stem ($n)$ext"; done; mv -n -- "$tmp" "$cand" || { rm -f -- "$tmp"; exit 4; }; if [ -e "$tmp" ]; then rm -f -- "$tmp"; exit 4; fi; printf '%s\n' "$cand"
