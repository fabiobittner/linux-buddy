#!/usr/bin/env bash
# Removes everything install.sh added, plus the saved results.
set -euo pipefail
data=${XDG_DATA_HOME:-$HOME/.local/share}
gnome-extensions disable buddy-probe@linux-buddy 2>/dev/null || true
rm -rf "$data/buddy-probe" "$data/gnome-shell/extensions/buddy-probe@linux-buddy" \
    "${XDG_STATE_HOME:-$HOME/.local/state}/buddy-probe"
rm -f "$data/applications/org.linuxbuddy.Probe.desktop"
echo "Removed."
