#!/usr/bin/env bash
# Thin wrapper around publish-github-release.py (kept for existing entrypoints).
set -euo pipefail
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
exec python3 "$repo_root/script/jenkins/publish-github-release.py" "$@"
