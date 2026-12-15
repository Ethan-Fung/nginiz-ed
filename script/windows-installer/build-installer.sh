#!/usr/bin/env bash
# Package the cross-compiled Windows bundle as a per-user Inno Setup installer.
#
# Usage: script/windows-installer/build-installer.sh <version>
# Env:   NGINIZ_ISCC (optional path to ISCC.exe inside the Wine prefix)
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
# shellcheck source=../windows-cross/env.sh
source "$repo_root/script/windows-cross/env.sh"

version="${1:?usage: build-installer.sh <version>}"
resources="${ZED_WIN_OUT_DIR:?ZED_WIN_OUT_DIR is not set}"
out_dir="$resources"
iss="$repo_root/script/windows-installer/nginiz-ed.iss"
iscc="${NGINIZ_ISCC:-}"
if [[ -z "$iscc" ]]; then
    for candidate in "$ZED_WIN_BUILD_ROOT"/wineprefix/drive_c/InnoSetup*/ISCC.exe; do
        if [[ -f "$candidate" ]]; then
            iscc="$candidate"
            break
        fi
    done
fi
[[ -n "$iscc" && -f "$iscc" ]] || {
    echo "ERROR: ISCC.exe not found; install Inno Setup in the Wine prefix or set NGINIZ_ISCC" >&2
    exit 1
}
wine_bin="$ZED_WIN_BUILD_ROOT/wine/bin/wine"
winepath_bin="$ZED_WIN_BUILD_ROOT/wine/bin/winepath"
[[ -x "$wine_bin" && -x "$winepath_bin" ]] || {
    echo "ERROR: Wine tools are missing under $ZED_WIN_BUILD_ROOT/wine/bin" >&2
    exit 1
}

cp -f "$repo_root/crates/zed/resources/windows/app-icon-dev.ico" "$resources/app-icon-dev.ico"
if [[ ! -f "$resources/bin/zed" ]]; then
    cp -f "$repo_root/crates/zed/resources/windows/zed.sh" "$resources/bin/zed"
fi
for required in Zed.exe bin/zed.exe bin/zed conpty.dll x64/OpenConsole.exe arm64/OpenConsole.exe tools/auto_update_helper.exe; do
    [[ -f "$resources/$required" ]] || {
        echo "ERROR: Windows bundle is missing $required in $resources" >&2
        exit 1
    }
done

IFS=. read -r major minor patch <<<"${version%%-*}"
build_number="${BUILD_NUMBER:-0}"
[[ "$build_number" =~ ^[0-9]+$ ]] || build_number=0
version_info="$major.$minor.$patch.$((10#$build_number))"
output_base="nginiz-ed-${version}-windows-x64-setup"

export WINEPREFIX="$ZED_WIN_BUILD_ROOT/wineprefix"
export WINEDEBUG="${WINEDEBUG:--all}"
export WINEDLLOVERRIDES="${WINEDLLOVERRIDES:-d3dcompiler_47=n;mscoree,mshtml=}"
resources_win="$("$winepath_bin" -w "$resources")"
out_win="$("$winepath_bin" -w "$out_dir")"
iscc_win="$("$winepath_bin" -w "$iscc")"

echo "Building Windows installer: ${output_base}.exe (${version_info})"
xvfb-run -a "$wine_bin" "$iscc_win" "$("$winepath_bin" -w "$iss")" \
    "/dResourcesDir=$resources_win" \
    "/dOutputDir=$out_win" \
    "/dOutputBaseFilename=$output_base" \
    "/dAppVersion=$version" \
    "/dVersionInfoVersion=$version_info" \
    >"$ZED_WIN_BUILD_ROOT/inno-build.log" 2>&1 || {
        tail -40 "$ZED_WIN_BUILD_ROOT/inno-build.log" >&2
        exit 1
    }

installer="$out_dir/${output_base}.exe"
[[ -s "$installer" ]] || {
    echo "ERROR: installer was not produced at $installer" >&2
    tail -40 "$ZED_WIN_BUILD_ROOT/inno-build.log" >&2
    exit 1
}
printf '%s\n' "$installer"
