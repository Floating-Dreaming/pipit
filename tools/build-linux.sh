#!/bin/bash
# Build a portable Linux x86_64 tarball: pipit, pipit-plugin-host, and the five
# required first-party plugin packages next to the executable.
set -euo pipefail

root="${PIPIT_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}"
cd "$root"

if [[ -x target/toolchain/bin/cargo ]]; then
    export PATH="$root/target/toolchain/bin:$PATH"
fi
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"

host_target=$(rustc -vV | awk '/^host:/ {print $2}')
if [[ "$host_target" != "x86_64-unknown-linux-gnu" ]]; then
    echo "Linux release packages are built for x86_64-unknown-linux-gnu, got $host_target" >&2
    exit 1
fi

version=$(awk -F '"' '/^version = /{print $2; exit}' Cargo.toml)
label="${PIPIT_PACKAGE_LABEL:-v$version}"
package_name="Pipit-$label-linux-x86_64"

# Linux packages keep the five Required bundled plugins only; com.pipit.translate
# ships on Windows only (ADR-0050).
cargo build --locked --release \
    -p pipit \
    -p pipit-plugin-host \
    -p pipit-plugin-agent-sessions \
    -p pipit-plugin-developer-tools \
    -p pipit-plugin-ide-projects \
    -p pipit-plugin-system-tools \
    -p pipit-plugin-web-search

packages=(
    "com.pipit.agent-sessions|plugins/first-party/agent-sessions|pipit-plugin-agent-sessions"
    "com.pipit.developer-tools|plugins/first-party/developer-tools|pipit-plugin-developer-tools"
    "com.pipit.ide-projects|plugins/first-party/ide-projects|pipit-plugin-ide-projects"
    "com.pipit.system-tools|plugins/first-party/system-tools|pipit-plugin-system-tools"
    "com.pipit.web-search|plugins/first-party/web-search|pipit-plugin-web-search"
)

mkdir -p dist
stage=$(mktemp -d "$root/target/package.XXXXXX")
cleanup() {
    rm -rf "$stage"
}
trap cleanup EXIT

plugin_packages="$stage/plugin-packages"
mkdir -p "$plugin_packages"
for spec in "${packages[@]}"; do
    IFS='|' read -r id source binary <<<"$spec"
    plugin_stage="$stage/plugins/$id"
    mkdir -p "$plugin_stage/native/$host_target"
    cp "$source/manifest.pipit" "$plugin_stage/manifest.pipit"
    cp "target/release/$binary" "$plugin_stage/native/$host_target/plugin"
    chmod 755 "$plugin_stage/native/$host_target/plugin"
    target/release/pipit plugin pack "$plugin_stage" --out "$plugin_packages/$id.pipitpkg"
    target/release/pipit plugin validate "$plugin_packages/$id.pipitpkg"
done

package_root="$stage/$package_name"
mkdir -p "$package_root/plugin-packages"
cp target/release/pipit target/release/pipit-plugin-host "$package_root/"
chmod 755 "$package_root/pipit" "$package_root/pipit-plugin-host"
cp -R "$plugin_packages/." "$package_root/plugin-packages/"
cp README.md THIRD_PARTY_NOTICES.md "$package_root/"
cp -R LICENSES "$package_root/"
cp docs/plugin-sdk-guide.md docs/plugin-package-spec.md "$package_root/"

for id in com.pipit.agent-sessions com.pipit.developer-tools com.pipit.ide-projects com.pipit.system-tools com.pipit.web-search; do
    test -f "$package_root/plugin-packages/$id.pipitpkg"
done
if [[ -e "$package_root/plugin-packages/com.pipit.translate.pipitpkg" ]]; then
    echo "Linux package must not include com.pipit.translate (Windows-only per ADR-0050)" >&2
    exit 1
fi

tarball="Pipit-$label-linux-x86_64.tar.gz"
tar -C "$stage" -czf "$stage/$tarball" "$package_name"

rm -rf "$root/dist/plugin-packages" "$root/dist/$package_name"
mkdir -p "$root/dist/plugin-packages" "$root/dist/$package_name"
cp -R "$plugin_packages/." "$root/dist/plugin-packages/"
cp -R "$package_root/." "$root/dist/$package_name/"
cp target/release/pipit target/release/pipit-plugin-host "$root/dist/"
cp "$stage/$tarball" "$root/dist/"
(
    cd "$root/dist"
    sha256sum "$tarball" pipit pipit-plugin-host plugin-packages/*.pipitpkg > SHA256SUMS-linux.txt
)
sha256sum "dist/$tarball"
echo "Packed dist/$tarball"
