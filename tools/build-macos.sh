#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -x target/toolchain/bin/cargo ]]; then
    export PATH="$PWD/target/toolchain/bin:$PATH"
elif command -v rustup >/dev/null; then
    export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
fi
export CARGO_TARGET_DIR="$PWD/target"
cargo build --locked --release -p pipit -p pipit-plugin-host
arch=$(uname -m)
version=$(awk -F '"' '/^version = /{print $2; exit}' Cargo.toml)
mkdir -p dist
stage=$(mktemp -d "$PWD/target/package.XXXXXX")
app="$stage/Pipit.app"
contents="$app/Contents"
resources="$contents/Resources"
icons="$stage/Pipit.iconset"
mkdir -p "$contents/MacOS" "$resources" "$icons"
cp target/release/{pipit,pipit-plugin-host} "$contents/MacOS/"
cp -R THIRD_PARTY_NOTICES.md LICENSES "$resources/"
for exe in "$contents/MacOS/"*; do
    lipo -verify_arch "$arch" "$exe"
done
if [[ ! -f target/Pipit.icns || assets/pipit.ico -nt target/Pipit.icns ]]; then
    sips -s format png assets/pipit.ico --out "$stage/icon.png" >/dev/null
    for size in 16 32 128 256 512; do
        for scale in 1 2; do
            pixels=$(( size * scale ))
            suffix=''
            if [[ $scale == 2 ]]; then suffix='@2x'; fi
            sips -z "$pixels" "$pixels" "$stage/icon.png" --out "$icons/icon_${size}x${size}${suffix}.png" >/dev/null
        done
    done
    iconutil -c icns -o target/Pipit.icns "$icons"
fi
cp target/Pipit.icns "$resources/"
cat >"$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>CFBundleName</key><string>Pipit</string>
    <key>CFBundleDisplayName</key><string>Pipit</string>
    <key>CFBundleIdentifier</key><string>com.pipit.launcher</string>
    <key>CFBundleExecutable</key><string>pipit</string>
    <key>CFBundleIconFile</key><string>Pipit.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSDocumentsFolderUsageDescription</key><string>用于在 Pipit 中搜索文稿文件夹内的文件。</string>
    <key>NSDesktopFolderUsageDescription</key><string>用于在 Pipit 中搜索桌面文件。</string>
    <key>NSDownloadsFolderUsageDescription</key><string>用于在 Pipit 中搜索下载的文件。</string>
</dict></plist>
PLIST
plutil -lint "$contents/Info.plist"
codesign -f -s - "$contents/MacOS/pipit-plugin-host"
codesign -f -s - "$app"
codesign --verify --deep --strict --verbose=2 "$app"
"$contents/MacOS/pipit" --version
zip="Pipit-$version-macOS-$arch.zip"
ditto -c -k --keepParent "$app" "$stage/$zip"
if [[ -e dist/Pipit.app ]]; then mv dist/Pipit.app "$stage/previous.app"; fi
mv "$app" dist/
mv "$stage/$zip" dist/
shasum -a 256 "dist/$zip"
