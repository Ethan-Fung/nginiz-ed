#!/usr/bin/env bash
# Build the signed Windows installer release assets under versioned names.
#
# Usage: script/jenkins/package-windows.sh <version> [output-dir]
# Env:   NGINIZ_CHANNEL=dev|stable, BUILD_NUMBER, NGINIZ_TAG, NGINIZ_SIGNING_KEY
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

version="${1:?usage: package-windows.sh <version> [output-dir]}"
out_dir="${2:-$repo_root/dist}"
src_dir="${ZED_WIN_OUT_DIR:-$repo_root/target/windows-x64}"
channel="${NGINIZ_CHANNEL:-dev}"
build_number="${BUILD_NUMBER:-}"
[[ "$build_number" =~ ^[1-9][0-9]*$ ]] || {
    echo "ERROR: BUILD_NUMBER must be a positive decimal integer without leading zeros" >&2
    exit 1
}
case "$channel" in
    dev|stable) ;;
    *) echo "ERROR: NGINIZ_CHANNEL must be dev or stable" >&2; exit 1 ;;
esac
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+-${channel}\.${build_number}$ ]]; then
    echo "ERROR: version '$version' must match <major>.<minor>.<patch>-${channel}.${build_number}" >&2
    exit 1
fi
expected_tag="nginiz-${channel}-v${version}"
tag="${NGINIZ_TAG:-$expected_tag}"
if [[ "$tag" != "$expected_tag" ]]; then
    echo "ERROR: NGINIZ_TAG '$tag' must equal '$expected_tag'" >&2
    exit 1
fi
commit="$(git rev-parse HEAD)"

die() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }
[[ -d "$src_dir" ]] || die "build output directory does not exist: $src_dir"
remote_src="$src_dir/zed-remote-server-windows-x86_64.zip"
[[ -f "$remote_src" ]] || die "missing $remote_src"

installer="$("$repo_root/script/windows-installer/build-installer.sh" "$version" | tail -n 1)"
[[ -f "$installer" ]] || die "installer build did not return a file"

rm -rf "$out_dir"
mkdir -p "$out_dir"

installer_name="nginiz-ed-${version}-windows-x64-setup.exe"
remote_name="nginiz-ed-${version}-windows-x64-remote-server.zip"
build_info="nginiz-ed-${version}-windows-x64-BUILD_INFO.txt"
sums="nginiz-ed-${version}-windows-x64-SHA256SUMS.txt"

cp -f "$installer" "$out_dir/$installer_name"
cp -f "$remote_src" "$out_dir/$remote_name"

{
    echo "Nginized Windows x64 release artifacts"
    echo "Channel: $channel"
    echo "Version: $version"
    echo "Tag:     $tag"
    echo "Branch:  ${GIT_BRANCH_NAME:-$(git rev-parse --abbrev-ref HEAD)}"
    echo "Commit:  $commit"
    echo "Built:   $(date -u '+%Y-%m-%dT%H:%M:%SZ')"
    echo
    echo "Contents:"
    echo "  $installer_name  per-user installer / automatic update payload"
    echo "  $remote_name    remote server used for collaboration"
    echo "  nginiz-update.json(.sig) signed update manifest"
} > "$out_dir/$build_info"

python3 -B "$repo_root/script/jenkins/create-release-manifest.py" \
    --output-dir "$out_dir" \
    --channel "$channel" \
    --version "$version" \
    --build-number "$build_number" \
    --tag "$tag" \
    --commit "$commit" \
    --installer "$out_dir/$installer_name"

(
    cd "$out_dir"
    sha256sum \
        "$installer_name" "$remote_name" "$build_info" \
        nginiz-update.json nginiz-update.json.sig > "$sums"
)

printf '\nVersioned artifacts in %s:\n' "$out_dir"
find "$out_dir" -maxdepth 1 -type f -printf '  %f (%s bytes)\n' | sort
