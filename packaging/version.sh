#!/usr/bin/env bash
# Print the project version from the latest v* git tag (v0.1.0 -> 0.1.0). Cargo.toml has no
# version: the tags are the only source. $VERSION overrides it, for the release workflow.
set -euo pipefail
if [ -n "${VERSION:-}" ]; then
    echo "$VERSION"
    exit 0
fi
cd "$(dirname "$0")/.."
tag=$(git describe --tags --abbrev=0 --match 'v*' 2>/dev/null) || {
    echo "no v* git tag found; tag a release or set VERSION" >&2
    exit 1
}
echo "${tag#v}"
