#!/usr/bin/env bash
# Installs Buddy Probe for the current user. Needs no root rights.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
app=$data/buddy-probe
extension=$data/gnome-shell/extensions/buddy-probe@linux-buddy

# "nix" builds a wrapped copy; "plain" uses the gjs and GTK 4 GNOME ships with.
if command -v gjs >/dev/null && gjs -c "imports.gi.versions.Gtk='4.0'; imports.gi.Gtk" 2>/dev/null; then
    mode=plain
elif command -v nix-build >/dev/null; then
    mode=nix
else
    echo "Please install the packages for gjs and GTK 4 first (Ubuntu/Debian: gjs gir1.2-gtk-4.0, Fedora: gjs gtk4)." >&2
    exit 1
fi

mkdir -p "$app" "$extension" "$data/applications"
if [ "$mode" = nix ]; then
    echo "Building a wrapped copy with Nix. This can take a minute the first time."
    nix-build "$here/default.nix" -o "$app/result" >/dev/null
    exec_line="$app/result/bin/buddy-probe"
else
    cp "$here/probe.js" "$here/xwayland.js" "$app/"
    exec_line="gjs -m \"$app/probe.js\""
fi
cp "$here/extension/metadata.json" "$here/extension/extension.js" "$extension/"
sed "s|@EXEC@|$exec_line|" "$here/org.linuxbuddy.Probe.desktop" > "$data/applications/org.linuxbuddy.Probe.desktop"

echo "Installed. Now log out and log in again, then open \"Buddy Probe\" from your apps."
