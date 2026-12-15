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

# SHA-256 digests of the runtime libraries unpacked by setup.sh, computed from
# the official Ubuntu packages. env.sh refuses to expose extracted copies that
# do not match these pinned digests.
WC_LIBSTDCXX_SHA256="ff0825e113603c3866680d5d52216bc6d8eedf3a59f52a0aef67ff01994db128"
WC_LIBTINFO_SHA256="1c06a4763dbf60d26a8d82ea2ecc920224c2eab2b2a6b515dd505727cf3a2a2c"

wc_log() {
    if declare -F log >/dev/null 2>&1; then
        log "$@"
    else
        printf '==> %s\n' "$*"
    fi
}

wc_sha256_file() {
    local file="$1"
    local output=""
    local digest=""

    if command -v sha256sum >/dev/null 2>&1; then
        output="$(LC_ALL=C sha256sum -- "$file")" || return 1
        digest="${output%%[[:space:]]*}"
    elif command -v shasum >/dev/null 2>&1; then
        output="$(LC_ALL=C shasum -a 256 -- "$file")" || return 1
        digest="${output%%[[:space:]]*}"
    elif command -v openssl >/dev/null 2>&1; then
        output="$(LC_ALL=C openssl dgst -sha256 "$file")" || return 1
        digest="${output##* }"
    else
        printf 'ERROR: no SHA-256 tool found (need sha256sum, shasum, or openssl)\n' >&2
        return 1
    fi

    # GNU coreutils prefixes the digest with a backslash when it had to escape
    # the file name (e.g. a Windows path with backslashes); the digest itself is
    # still the first 64 hex characters.
    digest="${digest#\\}"
    digest="${digest,,}"
    if [[ ! "$digest" =~ ^[0-9a-f]{64}$ ]]; then
        printf 'ERROR: SHA-256 tool returned an unexpected result for %s: %s\n' "$file" "$output" >&2
        return 1
    fi
    printf '%s\n' "$digest"
}

wc_verify_sha256() {
    local file="$1"
    local expected_raw="${2:-}"
    local expected="${expected_raw,,}"
    local description="${3:-$1}"
    local actual=""

    if [[ ! "$expected" =~ ^[0-9a-f]{64}$ ]]; then
        printf 'ERROR: invalid pinned SHA-256 for %s: %s\n' "$description" "$expected_raw" >&2
        return 1
    fi
    if [[ ! -f "$file" || ! -r "$file" ]]; then
        printf 'ERROR: %s is missing or unreadable: %s\n' "$description" "$file" >&2
        return 1
    fi
    if ! actual="$(wc_sha256_file "$file")"; then
        printf 'ERROR: could not compute SHA-256 for %s: %s\n' "$description" "$file" >&2
        return 1
    fi
    if [[ "$actual" != "$expected" ]]; then
        printf 'ERROR: SHA-256 mismatch for %s\n  file:     %s\n  expected: %s\n  actual:   %s\n' \
            "$description" "$file" "$expected" "$actual" >&2
        return 1
    fi
}

wc_require_https_url() {
    local url="$1"
    local description="${2:-download}"

    if [[ ! "$url" =~ ^https://[^/[:space:]]+ ]]; then
        printf 'ERROR: refusing non-HTTPS URL for %s (HTTP fallback is disabled; only https:// is allowed): %s\n' \
            "$description" "$url" >&2
        return 1
    fi
}

# Download with a pinned SHA-256. An existing cache entry is verified before it
# is reused; a new download is written to <out>.part, verified, and only then
# moved into place. Any mismatch is fatal and leaves no unverified output.
wc_fetch_verified() {
    local url="${1:-}"
    local out="${2:-}"
    local expected_raw="${3:-}"
    local expected="${expected_raw,,}"
    local description="${4:-$(basename -- "$out")}"
    local part="${out}.part"

    wc_require_https_url "$url" "$description" || return 1
    if [[ -z "$out" ]]; then
        printf 'ERROR: no output path given for %s\n' "$description" >&2
        return 1
    fi
    if [[ ! "$expected" =~ ^[0-9a-f]{64}$ ]]; then
        printf 'ERROR: no valid pinned SHA-256 for %s: %s\n' "$description" "$expected_raw" >&2
        return 1
    fi

    if [[ -e "$out" || -L "$out" ]]; then
        if [[ ! -f "$out" || ! -s "$out" ]]; then
            printf 'ERROR: cached %s is not a non-empty regular file: %s\n' "$description" "$out" >&2
            return 1
        fi
        wc_log "Verifying cached $description"
        if ! wc_verify_sha256 "$out" "$expected" "$description"; then
            printf 'ERROR: refusing to use cached %s at %s; delete it and re-run setup.\n' "$description" "$out" >&2
            return 1
        fi
        wc_log "Using cached $description (SHA-256 verified)"
        return 0
    fi

    if [[ -L "$part" || ( -e "$part" && ! -f "$part" ) ]]; then
        printf 'ERROR: temporary download path is not a regular file: %s\n' "$part" >&2
        return 1
    fi

    wc_log "Downloading $description"
    local -a curl_args=(
        curl --disable --fail --location --retry 5 --retry-delay 2
        --connect-timeout 30 --proto '=https' --proto-redir '=https'
        --tlsv1.2 --progress-bar
    )
    if [[ -f "$part" && -s "$part" ]]; then
        curl_args+=(-C -)
    elif [[ -e "$part" ]]; then
        rm -f -- "$part" || return 1
    fi
    if ! "${curl_args[@]}" --output "$part" "$url"; then
        printf 'ERROR: failed to download %s from %s\n' "$description" "$url" >&2
        return 1
    fi
    if ! wc_verify_sha256 "$part" "$expected" "$description"; then
        if ! rm -f -- "$part"; then
            printf 'WARNING: could not remove unverified temporary file: %s\n' "$part" >&2
        fi
        printf 'ERROR: downloaded %s failed SHA-256 verification; refusing to use unverified data.\n' "$description" >&2
        return 1
    fi
    if ! mv -f -- "$part" "$out"; then
        printf 'ERROR: could not move verified download into place: %s -> %s\n' "$part" "$out" >&2
        return 1
    fi
    wc_log "Verified SHA-256 for $description"
}

_WC_SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
_WC_REPO_ROOT="$(cd -- "$_WC_SCRIPT_DIR/../.." && pwd)"
_WC_BUILD_ROOT="${ZED_WIN_BUILD_ROOT:-${XDG_CACHE_HOME:-$HOME/.cache}/nginiz-ed-windows-cross}"

_WC_RUNTIME_LIBS=()
_WC_LIBSTDCXX_DIR="$_WC_BUILD_ROOT/libstdcxx/usr/lib/x86_64-linux-gnu"
_WC_LIBTINFO_DIR="$_WC_BUILD_ROOT/libtinfo5/lib/x86_64-linux-gnu"
# setup.sh sets _WC_SETUP_BOOTSTRAP while it verifies/reinstalls these itself.
if [[ "${_WC_SETUP_BOOTSTRAP:-0}" != "1" ]]; then
    if [[ -d "$_WC_LIBSTDCXX_DIR" ]]; then
        if ! wc_verify_sha256 "$_WC_LIBSTDCXX_DIR/libstdc++.so.6" "$WC_LIBSTDCXX_SHA256" "Ubuntu 22.04 libstdc++6 runtime"; then
            printf 'ERROR: refusing to add an unverified libstdc++ directory to LD_LIBRARY_PATH: %s\nRe-run setup.sh to reinstall the verified runtime libraries.\n' "$_WC_LIBSTDCXX_DIR" >&2
            return 1
        fi
        _WC_RUNTIME_LIBS+=("$_WC_LIBSTDCXX_DIR")
    fi
    if [[ -d "$_WC_LIBTINFO_DIR" ]]; then
        if ! wc_verify_sha256 "$_WC_LIBTINFO_DIR/libtinfo.so.5" "$WC_LIBTINFO_SHA256" "Ubuntu libtinfo5 runtime"; then
            printf 'ERROR: refusing to add an unverified libtinfo5 directory to LD_LIBRARY_PATH: %s\nRe-run setup.sh to reinstall the verified runtime libraries.\n' "$_WC_LIBTINFO_DIR" >&2
            return 1
        fi
        _WC_RUNTIME_LIBS+=("$_WC_LIBTINFO_DIR")
    fi
fi

export ZED_WIN_REPO_ROOT="$_WC_REPO_ROOT"
export ZED_WIN_BUILD_ROOT="$_WC_BUILD_ROOT"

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

unset _WC_SCRIPT_DIR _WC_REPO_ROOT _WC_BUILD_ROOT _WC_CMAKE_DIR _WC_LIBTINFO_DIR _WC_LIBSTDCXX_DIR _WC_RUNTIME_LIBS
