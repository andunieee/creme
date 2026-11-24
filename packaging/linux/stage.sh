#!/usr/bin/env bash
# Build the release desktop app and lay it out for the Linux packages, in dist/stage/<network>:
#   portable/<package>  the portable folder: bin/creme
#   root                what the .deb and .rpm install: that folder as /opt/<package>, a launcher in
#                       /usr/bin, the menu entry, icons and AppStream metadata in /usr/share
# Usage: packaging/linux/stage.sh [mainnet|testnet]
set -euo pipefail
cd "$(dirname "$0")/../.."
network="${1:-testnet}"
# shellcheck source=packaging/linux/flavor.sh
source packaging/linux/flavor.sh "$network"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)

cargo build --release --bin creme "${features[@]}"
target=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import sys,json; print(json.load(sys.stdin)["target_directory"])')

stage=dist/stage/$network
rm -rf "$stage"
portable=$stage/portable/$package
install -Dm755 "$target/release/creme" "$portable/bin/creme"

root=$stage/root
mkdir -p "$root/opt" "$root/usr/bin"
cp -a "$portable" "$root/opt/$package"
ln -s "/opt/$package/bin/creme" "$root/usr/bin/$package"

install -d "$root/usr/share/applications"
sed -e "s|@PACKAGE@|$package|g" \
    -e "s|@APP_ID@|$app_id|g" \
    -e "s|@NAME@|$display|g" \
    -e "s|@EXEC@|/opt/$package/bin/creme|g" \
    packaging/linux/creme.desktop.in > "$root/usr/share/applications/$app_id.desktop"
install -Dm644 packaging/linux/creme.metainfo.xml.in "$root/usr/share/metainfo/$app_id.metainfo.xml"
sed -i -e "s|@APP_ID@|$app_id|g" -e "s|@NAME@|$display|g" -e "s|@VERSION@|$version|g" \
    "$root/usr/share/metainfo/$app_id.metainfo.xml"
for s in 16 24 32 48 64 128 256 512 1024; do
    install -Dm644 "packaging/icons/$s.png" "$root/usr/share/icons/hicolor/${s}x${s}/apps/$app_id.png"
done
