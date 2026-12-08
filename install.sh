#!/bin/sh
# Installs Ferry for this Linux user, no root needed:
#   curl -fsSL https://raw.githubusercontent.com/Vecnasurvivor/ferry/main/install.sh | sh
# Run it again to update. Remove: sh ~/.local/share/ferry-app/install-linux.sh --uninstall
set -eu
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
echo "Downloading Ferry..."
curl -fsSL -o "$t/ferry.run" "https://github.com/Vecnasurvivor/ferry/releases/latest/download/ferry-linux-$(uname -m).run"
sh "$t/ferry.run"
