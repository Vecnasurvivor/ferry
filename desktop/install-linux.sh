#!/bin/sh
# Installs Ferry for your user only (no root): the app, the `ferry` program agents use, an icon and a menu entry.
# Works inside the packaged installer and in the source folder after building. Remove with: install-linux.sh --uninstall
set -eu
here=$(cd "$(dirname "$0")" && pwd)
data="${XDG_DATA_HOME:-$HOME/.local/share}"
app="$data/ferry-app"
icon="$data/icons/hicolor/256x256/apps/ferry.png"
entry="$data/applications/ferry.desktop"

if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$app/ferry-desktop" "$app/ferry" "$icon" "$entry"
    rmdir "$app" 2>/dev/null || true
    echo "Ferry is removed. Your pairing and settings stay in ~/.config/ferry."
    exit 0
fi

if [ -x "$here/ferry-desktop" ]; then
    desktop="$here/ferry-desktop" agent="$here/ferry" picture="$here/icon-256.png"
else
    desktop="$here/target/release/ferry-desktop" agent="$here/../engine/target/release/ferry" picture="$here/assets/icon-256.png"
fi
[ -x "$desktop" ] && [ -x "$agent" ] || { echo "Build first: cargo build --release in engine/ and desktop/"; exit 1; }

mkdir -p "$app" "$(dirname "$icon")" "$(dirname "$entry")"
install -m 755 "$desktop" "$app/ferry-desktop" # `install` replaces a running program safely
install -m 755 "$agent" "$app/ferry"
install -m 644 "$picture" "$icon"
cat > "$entry" <<EOF
[Desktop Entry]
Type=Application
Name=Ferry
Comment=Your phone and computer, connected
Exec="$app/ferry-desktop"
Icon=ferry
Terminal=false
Categories=Utility;
StartupWMClass=ferry
EOF
update-desktop-database "$data/applications" 2>/dev/null || true

echo "Ferry is installed. Open it from your app menu."
echo "For agents: claude mcp add ferry -- $app/ferry"
for tool in ffmpeg:"seeing the phone screen" adb:"USB cable" pacat:"phone sound" notify-send:"approval notifications"; do
    command -v "${tool%%:*}" >/dev/null || echo "Not found: ${tool%%:*} (needed for ${tool#*:})"
done
