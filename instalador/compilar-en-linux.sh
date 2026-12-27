#!/bin/bash
# Compila Óxido para Windows y crea su instalador en publicado/, desde Ubuntu 24.04 como root.
# Usa el Rust de Ubuntu y compila la biblioteca estándar, así no necesita static.rust-lang.org.
set -euo pipefail
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$PWD/target}
command -v makensis x86_64-w64-mingw32-gcc /usr/lib/rust-1.97/bin/cargo >/dev/null ||
  { apt-get update && apt-get install -y rustc-1.97 cargo-1.97 rust-1.97-src mingw-w64 nsis; }

# Ubuntu quita de std la dependencia windows-link; sin ella no compila para Windows.
STD=$(echo /usr/src/rustc-1.97*/library/std/Cargo.toml)
grep -q windows_link "$STD" ||
  printf '\n[target."cfg(windows)".dependencies.windows-link]\npath = "../windows_link"\n' >> "$STD"

RUSTC_BOOTSTRAP=1 RUSTC=/usr/lib/rust-1.97/bin/rustc CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
  /usr/lib/rust-1.97/bin/cargo build --release --target x86_64-pc-windows-gnu -Zbuild-std=std,panic_abort

O=$(mktemp -d)
cp "$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release/oxido.exe" "$O/"
cp "$(find "${CARGO_HOME:-$HOME/.cargo}"/registry/src -path '*webview2-com-sys*/x64/WebView2Loader.dll' | sort | tail -1)" "$O/"
mkdir -p publicado
rm -f publicado/Instalar-Oxido-*.exe
makensis -V2 -DVERSION="$V" -DORIGEN="$O" instalador/oxido.nsi
mv "instalador/Instalar Oxido.exe" "publicado/Instalar-Oxido-$V.exe"
echo "$V" > publicado/version.txt
