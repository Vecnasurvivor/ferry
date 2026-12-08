#!/bin/sh
# Builds Ferry anywhere (tunnel/, Rust + iroh) for the phone (64-bit ARM) into the app's jniLibs. Run before gradle.
# Needs the Android NDK (sdkmanager "ndk;30.0.16248370") and `rustup target add aarch64-linux-android`.
# ponytail: arm64 only (every phone from the last years); add armeabi-v7a if an old 32-bit phone must work.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
ndk=${ANDROID_NDK:-$(ls -d "$HOME"/Android/sdk/ndk/*/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android30-clang | tail -1 | sed 's|/toolchains/.*||')}
bin="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CC_aarch64_linux_android="$bin/aarch64-linux-android30-clang"
export AR_aarch64_linux_android="$bin/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
cd "$root/tunnel"
cargo build --release --lib --target aarch64-linux-android -j 2
mkdir -p "$root/android/app/src/main/jniLibs/arm64-v8a"
cp target/aarch64-linux-android/release/libferry_tunnel.so "$root/android/app/src/main/jniLibs/arm64-v8a/"
ls -lh "$root/android/app/src/main/jniLibs/arm64-v8a/libferry_tunnel.so"
