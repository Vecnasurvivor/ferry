#!/bin/sh
# Makes the files you can hand over, in dist/: a one-file Linux installer (no root needed) and the Android app.
# Build first: engine/ and desktop/ with cargo, android/ with gradle.
# ponytail: the installer runs on this kind of Linux or newer; the APK is the release build, signed with the key set in ~/.gradle/gradle.properties.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
dist="$root/dist"
stage=$(mktemp -d)
mkdir -p "$dist"
cp "$root/desktop/target/release/ferry-desktop" "$root/engine/target/release/ferry" "$root/desktop/assets/icon-256.png" "$root/desktop/install-linux.sh" "$stage/"
sh "$root/desktop/fetch-extras.sh" "$stage" linux
installer="$dist/ferry-linux-$(uname -m).run"
cat > "$installer" <<'EOF'
#!/bin/sh
# Ferry installer. Run: sh this-file          Remove again: sh this-file --uninstall
set -eu
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
sed '1,/^__FILES__$/d' "$0" | tar xz -C "$t"
sh "$t/install-linux.sh" "$@"
exit 0
__FILES__
EOF
tar cz -C "$stage" . >> "$installer"
chmod +x "$installer"
rm -rf "$stage"
cp "$root/android/app/build/outputs/apk/release/app-release.apk" "$dist/ferry-android.apk"
ls -lh "$dist"
