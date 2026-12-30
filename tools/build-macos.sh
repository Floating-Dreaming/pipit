#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -x target/toolchain/bin/cargo ]]; then
    export PATH="$PWD/target/toolchain/bin:$PATH"
fi
export CARGO_TARGET_DIR="$PWD/target"
# macOS packages keep the five Required bundled plugins only; com.pipit.translate ships on Windows only (ADR-0050).
cargo build --locked --release \
    -p pipit \
    -p pipit-plugin-host \
    -p pipit-plugin-agent-sessions \
    -p pipit-plugin-developer-tools \
    -p pipit-plugin-ide-projects \
    -p pipit-plugin-system-tools \
    -p pipit-plugin-web-search
arch=$(uname -m)
host_target=$(rustc -vV | awk '/^host:/ {print $2}')
version=$(awk -F '"' '/^version = /{print $2; exit}' Cargo.toml)
label="${PIPIT_PACKAGE_LABEL:-v$version}"
mkdir -p dist
stage=$(mktemp -d "$PWD/target/package.XXXXXX")
# The translate plugin is not built or packaged on macOS (Windows-only per ADR-0050).
packages=(
    "pipit-plugin-agent-sessions|com.pipit.agent-sessions|plugins/first-party/agent-sessions|pipit-plugin-agent-sessions"
    "pipit-plugin-developer-tools|com.pipit.developer-tools|plugins/first-party/developer-tools|pipit-plugin-developer-tools"
    "pipit-plugin-ide-projects|com.pipit.ide-projects|plugins/first-party/ide-projects|pipit-plugin-ide-projects"
    "pipit-plugin-system-tools|com.pipit.system-tools|plugins/first-party/system-tools|pipit-plugin-system-tools"
    "pipit-plugin-web-search|com.pipit.web-search|plugins/first-party/web-search|pipit-plugin-web-search"
)
plugin_packages="$stage/plugin-packages"
mkdir -p "$plugin_packages"
for spec in "${packages[@]}"; do
    IFS='|' read -r crate id source binary <<<"$spec"
    lipo "target/release/$binary" -verify_arch "$arch"
    plugin_stage="$stage/plugins/$id"
    mkdir -p "$plugin_stage/native/$host_target"
    cp "$source/manifest.pipit" "$plugin_stage/manifest.pipit"
    cp "target/release/$binary" "$plugin_stage/native/$host_target/plugin"
    target/release/pipit plugin pack "$plugin_stage" --out "$plugin_packages/$id.pipitpkg"
    target/release/pipit plugin validate "$plugin_packages/$id.pipitpkg"
done
if [[ "${PIPIT_SKIP_PLUGIN_VALIDATION:-0}" != "1" ]]; then
    scripts/validate-first-party-plugins.sh "$PWD/target/release/pipit" "$plugin_packages"
fi
app="$stage/Pipit.app"
contents="$app/Contents"
resources="$contents/Resources"
icons="$stage/Pipit.iconset"
mkdir -p "$contents/MacOS" "$resources" "$icons"
cp target/release/{pipit,pipit-plugin-host} "$contents/MacOS/"
cp -R THIRD_PARTY_NOTICES.md LICENSES "$resources/"
cp README.md docs/plugin-sdk-guide.md docs/plugin-package-spec.md "$resources/"
cp -R "$plugin_packages" "$resources/plugin-packages"
for exe in "$contents/MacOS/"*; do
    lipo "$exe" -verify_arch "$arch"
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
# Default is ad-hoc signing (`-`), which gives every build a new CDHash. macOS
# TCC binds Accessibility/Screen Recording/File permissions to the code
# signature, so ad-hoc updates look like a different app and re-request
# permissions. Set PIPIT_SIGN_IDENTITY to a stable certificate (Developer ID
# Application, or a fixed self-signed code-signing identity) to keep the
# designated requirement stable across versions.
sign_identity="${PIPIT_SIGN_IDENTITY:--}"
codesign -f -s "$sign_identity" "$contents/MacOS/pipit-plugin-host"
codesign -f -s "$sign_identity" "$app"
codesign --verify --deep --strict --verbose=2 "$app"
for spec in "${packages[@]}"; do
    IFS='|' read -r crate id source binary <<<"$spec"
    test -f "$resources/plugin-packages/$id.pipitpkg"
done
"$contents/MacOS/pipit" --version
package_name="Pipit-$label-macOS-$arch"
package_root="$stage/$package_name"
mkdir -p "$package_root"
cp -R "$app" "$package_root/Pipit.app"
cp -R "$plugin_packages" "$package_root/plugin-packages"
cp README.md THIRD_PARTY_NOTICES.md "$package_root/"
cp -R LICENSES "$package_root/"
cp docs/plugin-sdk-guide.md docs/plugin-package-spec.md "$package_root/"
zip="Pipit-$label-macOS-$arch.zip"
ditto -c -k --keepParent "$package_root" "$stage/$zip"
# DMG for drag-to-Applications installation; the zip stays for automation and
# users who prefer extracting it manually. Built from the already signed app
# bundle, with an /Applications symlink beside Pipit.app.
dmg="Pipit-$label-macOS-$arch.dmg"
dmg_root="$stage/dmg"
mkdir -p "$dmg_root"
cp -R "$app" "$dmg_root/Pipit.app"
ln -s /Applications "$dmg_root/Applications"
hdiutil create -volname Pipit -srcfolder "$dmg_root" -ov -format UDZO "$stage/$dmg"
hdiutil verify "$stage/$dmg"
rm -rf "$PWD/dist/Pipit.app" "$PWD/dist/plugin-packages"
mkdir -p "$PWD/dist/plugin-packages"
cp -R "$app" "$PWD/dist/"
cp -R "$plugin_packages/." "$PWD/dist/plugin-packages/"
cp target/release/pipit target/release/pipit-plugin-host "$PWD/dist/"
cp "$stage/$zip" "$PWD/dist/"
cp "$stage/$dmg" "$PWD/dist/"
(
    cd "$PWD/dist"
    shasum -a 256 "$zip" "$dmg" pipit pipit-plugin-host plugin-packages/*.pipitpkg > SHA256SUMS.txt
)
shasum -a 256 "dist/$zip" "dist/$dmg"
