#!/usr/bin/env bash
# Tải thư viện PDFium vào target/debug và target/release (để chạy thử bằng `cargo run`)
set -euo pipefail
cd "$(dirname "$0")/.."
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) PKG=pdfium-mac-arm64; LIB=libpdfium.dylib ;;
  Darwin-x86_64) PKG=pdfium-mac-x64; LIB=libpdfium.dylib ;;
  Linux-x86_64) PKG=pdfium-linux-x64; LIB=libpdfium.so ;;
  Linux-aarch64) PKG=pdfium-linux-arm64; LIB=libpdfium.so ;;
  *) echo "Nền tảng chưa hỗ trợ"; exit 1 ;;
esac
TMP=$(mktemp -d)
curl -sL "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F7543/$PKG.tgz" | tar xz -C "$TMP"
for d in target/debug target/release; do mkdir -p "$d"; cp "$TMP/lib/$LIB" "$d/"; done
echo "Đã chép $LIB vào target/debug và target/release"
