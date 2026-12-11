#!/usr/bin/env bash
# Resolve the version string used in build artifact names.
#
# Usage:
#   script/jenkins/version.sh
#
# Precedence:
#   1. VERSION_OVERRIDE     explicit override (Jenkins parameter or local env)
#   2. exact git tag on HEAD (v1.2.3 -> 1.2.3)
#   3. <zed version>.<BUILD_NUMBER>   normal CI build (Jenkins provides BUILD_NUMBER)
#   4. <zed version>+g<short sha>     local build outside Jenkins
#
# The base version is read from crates/zed/Cargo.toml so that the fork's own
# release history is the single source of truth.
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

base_version="$(sed -n 's/^version = "\([^"]*\)"$/\1/p' crates/zed/Cargo.toml | head -n1)"
if [[ -z "$base_version" ]]; then
    echo "ERROR: cannot read the zed package version from crates/zed/Cargo.toml" >&2
    exit 1
fi

if [[ -n "${VERSION_OVERRIDE:-}" ]]; then
    printf '%s\n' "$VERSION_OVERRIDE"
elif tag="$(git describe --tags --exact-match HEAD 2>/dev/null)"; then
    printf '%s\n' "${tag#v}"
elif [[ -n "${BUILD_NUMBER:-}" ]]; then
    printf '%s.%s\n' "$base_version" "$BUILD_NUMBER"
else
    printf '%s+g%s\n' "$base_version" "$(git rev-parse --short=8 HEAD)"
fi
