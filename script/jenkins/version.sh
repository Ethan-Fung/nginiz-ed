#!/usr/bin/env bash
# Resolve the SemVer version used by the binary, installer, manifest and release.
#
# NGINIZ_CHANNEL is "dev" or "stable". Both channels bump the Cargo patch
# version so that builds produced from the current 1.32.0 base sort above the
# legacy 1.32.0+dev.<sha> portable builds. Each channel has its own monotonic
# Jenkins build number; the updater compares build numbers within a channel.
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

base_version="$(sed -n 's/^version = "\([^"]*\)"$/\1/p' crates/zed/Cargo.toml | head -n1)"
if [[ -z "$base_version" ]]; then
    echo "ERROR: cannot read the zed package version from crates/zed/Cargo.toml" >&2
    exit 1
fi

IFS=. read -r major minor patch <<<"$base_version"
patch=$((patch + 1))
bumped="${major}.${minor}.${patch}"
channel="${NGINIZ_CHANNEL:-dev}"

if [[ -n "${VERSION_OVERRIDE:-}" ]]; then
    printf '%s\n' "$VERSION_OVERRIDE"
elif [[ ! "${BUILD_NUMBER:-}" =~ ^[0-9]+$ ]]; then
    printf '%s-%s.local.g%s\n' "$bumped" "$channel" "$(git rev-parse --short=8 HEAD)"
else
    case "$channel" in
        dev|stable) printf '%s-%s.%s\n' "$bumped" "$channel" "$BUILD_NUMBER" ;;
        *) echo "ERROR: NGINIZ_CHANNEL must be dev or stable" >&2; exit 2 ;;
    esac
fi
