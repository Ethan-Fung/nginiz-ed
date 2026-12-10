#!/usr/bin/env bash
# Build the Windows 11 x64 release artifacts on a Linux Jenkins agent.
#
# Usage:
#   script/jenkins/build-windows.sh [build.sh options...]
#
# Environment:
#   SETUP_TOOLCHAIN=1   Run script/windows-cross/setup.sh when the cross
#                       toolchain is missing (first run downloads about 3 GB).
#
# Everything else (Rust/LLVM, Wine, fxc wrapper, cargo-xwin, xwin cache) is
# inherited from script/windows-cross/env.sh, so a build on the Jenkins agent
# behaves exactly like a local one. Options are forwarded to
# script/windows-cross/build.sh, e.g. --skip-build or --no-zip.
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

build_root="${ZED_WIN_BUILD_ROOT:-${XDG_CACHE_HOME:-$HOME/.cache}/nginiz-ed-windows-cross}"

toolchain_ready() {
    local file
    for file in \
        "$build_root/llvm/bin/clang-cl" \
        "$build_root/llvm/bin/lld-link" \
        "$build_root/fxc/fxc-wrapper.sh" \
        "$build_root/wine/bin/wine" \
        "$build_root/cargo/bin/cargo-xwin"
    do
        [[ -x "$file" ]] || return 1
    done
}

if ! toolchain_ready; then
    if [[ "${SETUP_TOOLCHAIN:-0}" == "1" ]]; then
        echo "==> Windows cross toolchain is missing; running setup.sh (downloads about 3 GB)"
        "$repo_root/script/windows-cross/setup.sh"
    else
        cat >&2 <<EOF
ERROR: the Windows cross toolchain is missing under:
  $build_root

Install it once on this agent with:
  ./script/windows-cross/setup.sh

or tick the "INSTALL_TOOLCHAIN" build parameter so the Jenkins job runs
setup.sh for this build.
EOF
        exit 1
    fi
fi

exec "$repo_root/script/windows-cross/build.sh" "$@"
