#!/usr/bin/env bash
# Resolve the SemVer version used by the binary, installer, manifest and release.
#
# NGINIZ_CHANNEL is "dev" or "stable". Both channels bump the Cargo patch
# version so that builds produced from the current 1.32.0 base sort above the
# legacy 1.32.0+dev.<sha> portable builds. Each channel has its own monotonic
# Jenkins build number; the updater compares build numbers within a channel.
#
# Release builds derive the only valid version from the base version, channel
# and BUILD_NUMBER: <bumped>-<channel>.<BUILD_NUMBER>. VERSION_OVERRIDE is
# accepted only when it equals that value exactly.
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

base_version="$(sed -n 's/^version = "\([^"]*\)"$/\1/p' crates/zed/Cargo.toml | head -n1)"
if [[ -z "$base_version" ]]; then
    echo "ERROR: cannot read the zed package version from crates/zed/Cargo.toml" >&2
    exit 1
fi
if [[ ! "$base_version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "ERROR: base version '$base_version' is not a numeric major.minor.patch version" >&2
    exit 1
fi

IFS=. read -r major minor patch <<<"$base_version"
patch=$((10#$patch + 1))
bumped="${major}.${minor}.${patch}"
channel="${NGINIZ_CHANNEL:-dev}"

case "$channel" in
    dev|stable) ;;
    *) echo "ERROR: NGINIZ_CHANNEL must be dev or stable" >&2; exit 2 ;;
esac

if [[ -z "${BUILD_NUMBER:-}" ]]; then
    if [[ -n "${VERSION_OVERRIDE:-}" ]]; then
        echo "ERROR: VERSION_OVERRIDE requires a positive BUILD_NUMBER" >&2
        exit 1
    fi
    printf '%s-%s.local.g%s\n' "$bumped" "$channel" "$(git rev-parse --short=8 HEAD)"
    exit 0
fi

if [[ ! "$BUILD_NUMBER" =~ ^[1-9][0-9]*$ ]]; then
    echo "ERROR: BUILD_NUMBER must be a positive decimal integer without leading zeros" >&2
    exit 1
fi

generated="${bumped}-${channel}.${BUILD_NUMBER}"
if [[ -n "${VERSION_OVERRIDE:-}" && "$VERSION_OVERRIDE" != "$generated" ]]; then
    echo "ERROR: VERSION_OVERRIDE '$VERSION_OVERRIDE' must equal the generated version '$generated'" >&2
    exit 1
fi
printf '%s\n' "$generated"
