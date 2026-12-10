#!/usr/bin/env bash
# Publish the cross-compiled Windows artifacts under versioned file names.
#
# Usage:
#   script/jenkins/package-windows.sh <version> [output-dir]
#
# Input   (ZED_WIN_OUT_DIR, default target/windows-x64):
#   zed-windows-x86_64-portable.zip
#   zed-remote-server-windows-x86_64.zip
#
# Output  (default <repo>/dist):
#   nginiz-ed-<version>-windows-x64-portable.zip
#   nginiz-ed-<version>-windows-x64-remote-server.zip
#   nginiz-ed-<version>-windows-x64-BUILD_INFO.txt
#   nginiz-ed-<version>-windows-x64-SHA256SUMS.txt
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

version="${1:?usage: package-windows.sh <version> [output-dir]}"
out_dir="${2:-$repo_root/dist}"
src_dir="${ZED_WIN_OUT_DIR:-$repo_root/target/windows-x64}"

die() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }

[[ -d "$src_dir" ]] || die "build output directory does not exist: $src_dir (run the build first)"
portable_src="$src_dir/zed-windows-x86_64-portable.zip"
remote_src="$src_dir/zed-remote-server-windows-x86_64.zip"
[[ -f "$portable_src" ]] || die "missing $portable_src"
[[ -f "$remote_src" ]] || die "missing $remote_src"

portable="nginiz-ed-${version}-windows-x64-portable.zip"
remote="nginiz-ed-${version}-windows-x64-remote-server.zip"
build_info="nginiz-ed-${version}-windows-x64-BUILD_INFO.txt"
sums="nginiz-ed-${version}-windows-x64-SHA256SUMS.txt"

rm -rf "$out_dir"
mkdir -p "$out_dir"

cp -f "$portable_src" "$out_dir/$portable"
cp -f "$remote_src" "$out_dir/$remote"

{
    echo "nginiz-ed Windows x64 release artifacts"
    echo "Version: $version"
    echo "Branch:  ${GIT_BRANCH_NAME:-$(git rev-parse --abbrev-ref HEAD)}"
    echo "Commit:  $(git rev-parse HEAD)"
    echo "Built:   $(date -u '+%Y-%m-%dT%H:%M:%SZ')"
    if [[ -n "${BUILD_URL:-}" ]]; then
        echo "CI job:  $BUILD_URL"
    fi
    echo
    echo "Contents:"
    echo "  $portable  portable bundle (Zed.exe, conpty.dll, OpenConsole.exe, ...)"
    echo "  $remote    remote server used for collaboration"
} > "$out_dir/$build_info"

(
    cd "$out_dir"
    sha256sum "$portable" "$remote" "$build_info" > "$sums"
)

printf '\nVersioned artifacts in %s:\n' "$out_dir"
find "$out_dir" -maxdepth 1 -type f -printf '  %f (%s bytes)\n' | sort
