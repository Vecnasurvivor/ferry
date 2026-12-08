#!/bin/sh
# Downloads the two outside programs Ferry ships next to itself, checks them against pinned hashes, and puts them in $1:
#   scrcpy-server  runs on the phone for the fast USB picture (scrcpy 1.25, Apache-2.0)
#   adb            Google's Android Debug Bridge, so nobody has to install it (platform-tools 37.0.3)
# Usage: fetch-extras.sh <folder> [linux|win]
set -eu
out=$1 os=${2:-linux}
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
get() { # url sha256 file
    curl -fsSL -o "$t/$3" "$1"
    echo "$2  $t/$3" | sha256sum -c --quiet || { echo "Checksum mismatch for $1"; exit 1; }
}
get https://github.com/Genymobile/scrcpy/releases/download/v1.25/scrcpy-server-v1.25 \
    ce0306c7bbd06ae72f6d06f7ec0ee33774995a65de71e0a83813ecb67aec9bdb scrcpy-server
if [ "$os" = win ]; then
    get https://dl.google.com/android/repository/platform-tools_r37.0.3-win.zip \
        89d108360a3bf2924d3bea837239edaccc22fd6ff5befd3787c4348a9fe4f09d pt.zip
    files="platform-tools/adb.exe platform-tools/AdbWinApi.dll platform-tools/AdbWinUsbApi.dll platform-tools/NOTICE.txt"
else
    get https://dl.google.com/android/repository/platform-tools_r37.0.3-linux.zip \
        214548146cadb2ca3508143d8a1d4be4c59de5bb837253e3ede89ed74cf450d1 pt.zip
    files="platform-tools/adb platform-tools/NOTICE.txt"
fi
mkdir -p "$out" "$t/x"
if command -v unzip >/dev/null; then unzip -q "$t/pt.zip" -d "$t/x"; else powershell -NoProfile -Command "Expand-Archive '$t/pt.zip' '$t/x'"; fi
for f in $files; do cp "$t/x/$f" "$out/"; done
mv "$out/NOTICE.txt" "$out/adb-NOTICE.txt"
cp "$t/scrcpy-server" "$out/"
