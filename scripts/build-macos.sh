#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
target=aarch64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=14.0
test "$(uname -s)" = Darwin
test "$(uname -m)" = arm64
cargo build --release --locked --target "$target"

version="$(awk -F '"' '/^version = / { print $2; exit }' Cargo.toml)"
stage="$(mktemp -d)"
trap 'rm -r "$stage"' EXIT
app="$stage/EasyNovel.app"
iconset="$stage/EasyNovel.iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$iconset" dist
install -m 755 "target/$target/release/easynovel" "$app/Contents/MacOS/EasyNovel"

for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z "$size" "$size" static/logo.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$double" "$double" static/logo.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns -o "$app/Contents/Resources/EasyNovel.icns" "$iconset"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "https://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDisplayName</key><string>EasyNovel</string>
    <key>CFBundleName</key><string>EasyNovel</string>
    <key>CFBundleIdentifier</key><string>io.github.x00dy.easynovel</string>
    <key>CFBundleExecutable</key><string>EasyNovel</string>
    <key>CFBundleIconFile</key><string>EasyNovel.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
</dict>
</plist>
PLIST

plutil -lint "$app/Contents/Info.plist"
test "$(lipo -archs "$app/Contents/MacOS/EasyNovel")" = arm64
codesign --force --sign - "$app"
codesign --verify --strict "$app"

archive=dist/EasyNovel-macOS-arm64.zip
ditto -c -k --sequesterRsrc --keepParent "$app" "$stage/EasyNovel-macOS-arm64.zip"
ditto -x -k "$stage/EasyNovel-macOS-arm64.zip" "$stage/verified"
codesign --verify --strict "$stage/verified/EasyNovel.app"
mv "$stage/EasyNovel-macOS-arm64.zip" "$archive"
shasum -a 256 "$archive"
