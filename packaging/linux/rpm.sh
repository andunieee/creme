#!/usr/bin/env bash
# Build dist/<package>-<version>-1.x86_64.rpm from dist/stage/<network>/root (run
# packaging/linux/stage.sh <network> first). Needs rpmbuild.
# Usage: packaging/linux/rpm.sh [mainnet|testnet]
set -euo pipefail
cd "$(dirname "$0")/../.."
network="${1:-testnet}"
# shellcheck source=packaging/linux/flavor.sh
source packaging/linux/flavor.sh "$network"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
[ -d "dist/stage/$network/root" ] || packaging/linux/stage.sh "$network"

top=$(mktemp -d)
root=$(realpath "dist/stage/$network/root")
cat > "$top/$package.spec" <<SPEC
Name: $package
Version: $version
Release: 1
Summary: Liquid wallet that pays with Cassis ($display)
License: Unspecified
URL: https://github.com/andunieee/creme
Requires: libxkbcommon
%define _build_id_links none
%define __strip /bin/true
%description
Crème is a Liquid wallet for desktop and Android whose main way to pay is Cassis.
%install
cp -a $root/. %{buildroot}/
%files
/opt/$package
/usr/bin/$package
/usr/share/applications/$app_id.desktop
/usr/share/metainfo/$app_id.metainfo.xml
/usr/share/icons/hicolor/*/apps/$app_id.png
SPEC
rpmbuild --define "_topdir $top" -bb "$top/$package.spec"
mkdir -p dist
cp "$top"/RPMS/x86_64/*.rpm dist/
