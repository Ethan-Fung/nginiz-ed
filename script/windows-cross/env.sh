#!/usr/bin/env bash
# Shared environment for cross-compiling Zed (nginiz-ed) for Windows x64 from Linux.
#
# Usage:
#   source script/windows-cross/env.sh
#
# The build root can be overridden with ZED_WIN_BUILD_ROOT. It is intentionally
# kept outside the repository because the toolchain is several gigabytes.

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
    echo "This file must be sourced, not executed: source $0" >&2
    exit 1
fi

_WC_SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
export ZED_WIN_REPO_ROOT="$(cd -- "$_WC_SCRIPT_DIR/../.." && pwd)"
export ZED_WIN_BUILD_ROOT="${ZED_WIN_BUILD_ROOT:-${XDG_CACHE_HOME:-$HOME/.cache}/nginiz-ed-windows-cross}"

: "${RUSTUP_TOOLCHAIN:=1.100.0}"
export RUSTUP_TOOLCHAIN
# rustup's built-in HTTP client occasionally fails with "tls handshake eof"
# in restricted networks; using the system curl is more reliable.
export RUSTUP_USE_CURL="${RUSTUP_USE_CURL:-1}"

export RUSTUP_HOME="$ZED_WIN_BUILD_ROOT/rustup"
export CARGO_HOME="$ZED_WIN_BUILD_ROOT/cargo"
export XWIN_CACHE_DIR="$ZED_WIN_BUILD_ROOT/xwin-cache"

_WC_CMAKE_DIR="$(find "$ZED_WIN_BUILD_ROOT/tools" -maxdepth 1 -type d -name 'cmake-*' 2>/dev/null | sort | tail -n 1 || true)"
export PATH="$ZED_WIN_BUILD_ROOT/llvm/bin:${_WC_CMAKE_DIR:+$_WC_CMAKE_DIR/bin}:$ZED_WIN_BUILD_ROOT/tools/nasm/bin:$ZED_WIN_BUILD_ROOT/tools:$ZED_WIN_BUILD_ROOT/wine/bin:$CARGO_HOME/bin:$PATH"

_WC_RUNTIME_LIBS=()
_WC_LIBSTDCXX_DIR="$ZED_WIN_BUILD_ROOT/libstdcxx/usr/lib/x86_64-linux-gnu"
_WC_LIBTINFO_DIR="$ZED_WIN_BUILD_ROOT/libtinfo5/lib/x86_64-linux-gnu"
[[ -d "$_WC_LIBSTDCXX_DIR" ]] && _WC_RUNTIME_LIBS+=("$_WC_LIBSTDCXX_DIR")
[[ -d "$_WC_LIBTINFO_DIR" ]] && _WC_RUNTIME_LIBS+=("$_WC_LIBTINFO_DIR")
if ((${#_WC_RUNTIME_LIBS[@]} > 0)); then
    _WC_LD_LIBRARY_PATH="$(IFS=:; echo "${_WC_RUNTIME_LIBS[*]}")"
    export LD_LIBRARY_PATH="$_WC_LD_LIBRARY_PATH${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    unset _WC_LD_LIBRARY_PATH
fi

export GPUI_FXC_PATH="$ZED_WIN_BUILD_ROOT/fxc/fxc-wrapper.sh"
export WINEPREFIX="$ZED_WIN_BUILD_ROOT/wineprefix"
export WINEDEBUG="${WINEDEBUG:--all}"
# Force the SDK's native d3dcompiler_47.dll: Wine's builtin shader compiler
# can emit headers that are not valid UTF-8 (and therefore fail the build).
export WINEDLLOVERRIDES="${WINEDLLOVERRIDES:-d3dcompiler_47=n;mscoree,mshtml=}"

# Keep artifact paths short and stable.
export ZED_WIN_TARGET="x86_64-pc-windows-msvc"
export ZED_WIN_OUT_DIR="$ZED_WIN_REPO_ROOT/target/windows-x64"

unset _WC_SCRIPT_DIR _WC_CMAKE_DIR _WC_LIBTINFO_DIR _WC_LIBSTDCXX_DIR _WC_RUNTIME_LIBS
