#!/bin/sh
# Release build on Apple Silicon macOS. Install the listed Rust targets first.
set -eu
cd "$(dirname "$0")"
if [ -n "${MINGW_BIN:-}" ]; then export PATH="$MINGW_BIN:$PATH"; fi
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
out="${OUT_DIR:-$PWD/dist}"
mkdir -p "$out"
out=$(cd "$out" && pwd)
build() {
    target=$1
    platform=$2
    exe=${3:-swctl}
    cargo build --locked --release --offline --target "$target"
    dir="$out/$platform"
    mkdir -p "$dir"
    cp "target/$target/release/$exe" "$dir/"
    cp .env.example README.md "$dir/"
    file "$dir/$exe"
    (cd "$dir" && zip -q -X -FS "$out/swctl-$platform.zip" "$exe" .env.example README.md && unzip -tq "$out/swctl-$platform.zip")
}
build aarch64-apple-darwin macos-arm64
build x86_64-apple-darwin macos-x64
build x86_64-unknown-linux-musl linux-x64
build aarch64-unknown-linux-musl linux-arm64
build x86_64-pc-windows-gnullvm windows-x64 swctl.exe
(cd "$out" && shasum -a 256 swctl-linux-arm64.zip swctl-linux-x64.zip swctl-macos-arm64.zip swctl-macos-x64.zip swctl-windows-x64.zip > SHA256SUMS)
