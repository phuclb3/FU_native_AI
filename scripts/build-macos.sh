#!/usr/bin/env bash
# Đóng gói FU Native AI cho macOS (Universal: Apple Silicon + Intel) → .app và .dmg
# Yêu cầu: Xcode Command Line Tools + Rust (https://rustup.rs)
# Chạy:  bash scripts/build-macos.sh
set -euo pipefail
cd "$(dirname "$0")/.."

rustup target add aarch64-apple-darwin x86_64-apple-darwin
# AI nhúng (llama.cpp) dùng GPU Metal
cargo build --release --target aarch64-apple-darwin --features fuai-core/metal
cargo build --release --target x86_64-apple-darwin --features fuai-core/metal

APP="dist/FU Native AI.app"
rm -rf "$APP" && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$APP/Contents/Frameworks"
for bin in FUNativeAI fuai-cli; do
  lipo -create -output "$APP/Contents/MacOS/$bin" \
    "target/aarch64-apple-darwin/release/$bin" "target/x86_64-apple-darwin/release/$bin"
done

# PDFium (ảnh thu nhỏ trang PDF) — gộp 2 kiến trúc
TMP=$(mktemp -d)
for arch in arm64 x64; do
  mkdir -p "$TMP/$arch"
  curl -sL "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F7543/pdfium-mac-$arch.tgz" | tar xz -C "$TMP/$arch"
done
lipo -create -output "$APP/Contents/Frameworks/libpdfium.dylib" "$TMP/arm64/lib/libpdfium.dylib" "$TMP/x64/lib/libpdfium.dylib"

# Biểu tượng
ICONSET="$TMP/icon.iconset"; mkdir -p "$ICONSET"
for s in 16 32 64 128 256 512; do
  sips -z $s $s assets/icon.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s*2)) $((s*2)) assets/icon.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"

VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>FU Native AI</string>
  <key>CFBundleDisplayName</key><string>FU Native AI</string>
  <key>CFBundleIdentifier</key><string>vn.edu.fu.nativeai</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleExecutable</key><string>FUNativeAI</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST

# Ký ad-hoc để chạy được trên Apple Silicon
codesign --force --deep -s - "$APP"

# gói dùng cho tự cập nhật
tar -czf "dist/FU-Native-AI-macos-universal.app.tar.gz" -C dist "FU Native AI.app"

hdiutil create -volname "FU Native AI" -srcfolder "$APP" -ov -format UDZO "dist/FU-Native-AI-macos-universal.dmg"
echo "Xong: dist/FU-Native-AI-macos-universal.dmg"
