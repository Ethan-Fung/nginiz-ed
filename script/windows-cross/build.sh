#!/usr/bin/env bash
# Cross-compile Zed (nginiz-ed) for Windows 11 x64 and produce portable artifacts.
#
# Prerequisites:
#   ./script/windows-cross/setup.sh
#
# Usage:
#   ./script/windows-cross/build.sh [--skip-build] [--no-zip]
#
# Outputs (in target/windows-x64):
#   Zed.exe, conpty.dll, x64/OpenConsole.exe, bin/zed.exe, tools/auto_update_helper.exe
#   zed-windows-x86_64-portable.zip
#   zed-remote-server-windows-x86_64.zip
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=env.sh
source "$SCRIPT_DIR/env.sh"

ROOT="$ZED_WIN_BUILD_ROOT"
CARGO="$CARGO_HOME/bin/cargo"
TOOLS="$ROOT/tools"
SKIP_BUILD=0
NO_ZIP=0
CONPTY_VERSION="1.25.260710002-preview"
CONPTY_URL="https://github.com/microsoft/terminal/releases/download/v1.25.1912.0/Microsoft.Windows.Console.ConPTY.${CONPTY_VERSION}.nupkg"
CONPTY_SHA256="05fe9b571ea4fb198f5012405cb39a132cf23eee50feaa496524c149b2502692"

for arg in "$@"; do
    case "$arg" in
        --skip-build) SKIP_BUILD=1 ;;
        --no-zip) NO_ZIP=1 ;;
        -h|--help)
            sed -n '2,20p' "$0"
            exit 0
            ;;
        *)
            echo "Unknown argument: $arg" >&2
            exit 2
            ;;
    esac
done

log() { printf '\n\033[1;34m==> %s\033[0m\n' "$*"; }
die() { printf '\033[1;31mERROR:\033[0m %s\n' "$*" >&2; exit 1; }

preflight() {
    log "Checking cross toolchain"
    [[ -x "$ROOT/llvm/bin/clang-cl" ]] || die "LLVM is missing. Run $SCRIPT_DIR/setup.sh"
    [[ -x "$ROOT/llvm/bin/lld-link" ]] || die "LLVM is missing. Run $SCRIPT_DIR/setup.sh"
    [[ -x "$ROOT/fxc/fxc-wrapper.sh" ]] || die "fxc wrapper is missing. Run $SCRIPT_DIR/setup.sh"
    [[ -x "$ROOT/wine/bin/wine" ]] || die "Wine is missing. Run $SCRIPT_DIR/setup.sh"
    [[ -x "$CARGO" ]] || die "cargo is missing. Run $SCRIPT_DIR/setup.sh"
    [[ -x "$CARGO_HOME/bin/cargo-xwin" ]] || die "cargo-xwin is missing. Run $SCRIPT_DIR/setup.sh"
    local installed_targets
    installed_targets="$("$CARGO_HOME/bin/rustup" target list --installed --toolchain "$RUSTUP_TOOLCHAIN")"
    grep -qx "$ZED_WIN_TARGET" <<<"$installed_targets" \
        || die "Rust target $ZED_WIN_TARGET is missing. Run $SCRIPT_DIR/setup.sh"
}

apply_patches() {
    log "Checking cross-compilation patches"
    local patch
    # Patch files are only for changes not yet in the tree. Once a change is
    # committed, delete its patch: reverse --check stops matching as soon as
    # a later commit edits nearby context, which would abort every build.
    for patch in "$SCRIPT_DIR"/patches/*.patch; do
        [[ -f "$patch" ]] || continue
        if git -C "$ZED_WIN_REPO_ROOT" apply --check "$patch" 2>/dev/null; then
            git -C "$ZED_WIN_REPO_ROOT" apply "$patch"
            echo "  applied $(basename "$patch")"
        elif git -C "$ZED_WIN_REPO_ROOT" apply --reverse --check "$patch" 2>/dev/null; then
            echo "  already applied $(basename "$patch")"
        else
            die "Cannot apply $(basename "$patch"); the working tree has conflicting changes"
        fi
    done

    # clang-cl's MSVC ABI distinguishes `class T` from `struct T` in mangled
    # names. The livekit bindings forward-declare PeerContext as a class while
    # cxx generates it as a struct, so the Windows link ends up with undefined
    # Box<PeerContext>::drop / SdpObserver constructor symbols.
    local checkout header
    for checkout in "$CARGO_HOME"/git/checkouts/livekit-rust-sdks-*/*; do
        [[ -d "$checkout" ]] || continue
        header="$checkout/webrtc-sys/include/livekit/jsep.h"
        if [[ -f "$header" ]] && grep -q '^class PeerContext;' "$header"; then
            sed -i 's/^class PeerContext;/struct PeerContext;/' "$header"
            touch "$header"
            # Cargo does not always notice changes inside a git checkout's
            # rerun-if-changed list; drop the crate's artifacts to be sure.
            rm -rf "$ZED_WIN_REPO_ROOT/target/$ZED_WIN_TARGET/release/build/webrtc-sys" \
                "$ZED_WIN_REPO_ROOT/target/$ZED_WIN_TARGET/release/build/webrtc-sys-"* \
                "$ZED_WIN_REPO_ROOT/target/$ZED_WIN_TARGET/release/.fingerprint/webrtc-sys-"* \
                "$ZED_WIN_REPO_ROOT/target/$ZED_WIN_TARGET/release/deps/libwebrtc_sys-"* \
                "$ZED_WIN_REPO_ROOT/target/$ZED_WIN_TARGET/release/deps/webrtc_sys-"*
            echo "  patched $(basename "$checkout")/webrtc-sys/include/livekit/jsep.h"
        fi
    done
}

build() {
    log "Building Windows x64 binaries (release)"
    cd "$ZED_WIN_REPO_ROOT"
    export NGINIZ_CHANNEL="${NGINIZ_CHANNEL:-dev}"
    export NGINIZ_DEFAULT_CHANNEL="$NGINIZ_CHANNEL"
    export NGINIZ_UPDATE_REPO="${NGINIZ_UPDATE_REPO:-Ethan-Fung/nginiz-ed}"
    if [[ -z "${VERSION:-}" ]]; then
        VERSION="$(NGINIZ_CHANNEL="$NGINIZ_CHANNEL" ./script/jenkins/version.sh)"
    fi
    export ZED_APP_VERSION="$VERSION"
    echo "  version=$ZED_APP_VERSION channel=$NGINIZ_CHANNEL update_repo=$NGINIZ_UPDATE_REPO"
    "$CARGO" xwin build \
        --release \
        --target "$ZED_WIN_TARGET" \
        --config .cargo/bundle-config.toml \
        -p zed -p cli -p auto_update_helper -p explorer_command_injector -p remote_server
}

prepare_conpty() {
    local nupkg="$ROOT/dl/conpty.nupkg"
    local extract_dir="$ROOT/conpty"
    if [[ ! -f "$extract_dir/runtimes/win-x64/native/conpty.dll" ]]; then
        mkdir -p "$ROOT/dl"
        wc_fetch_verified "$CONPTY_URL" "$nupkg" "$CONPTY_SHA256" "ConPTY ${CONPTY_VERSION} package" \
            || die "Could not obtain verified ConPTY package; refusing to extract unverified download"
        log "Extracting ConPTY"
        rm -rf "$extract_dir"
        mkdir -p "$extract_dir"
        unzip -q -o "$nupkg" -d "$extract_dir"
    fi
}

package_artifacts() {
    local rel="$ZED_WIN_REPO_ROOT/target/$ZED_WIN_TARGET/release"
    local out="$ZED_WIN_OUT_DIR"
    [[ -f "$rel/zed.exe" ]] || die "zed.exe was not produced"
    [[ -f "$rel/cli.exe" ]] || die "cli.exe was not produced"
    [[ -f "$rel/auto-update-helper.exe" ]] || die "auto-update-helper.exe was not produced"
    [[ -f "$rel/remote-server.exe" ]] || die "remote-server.exe was not produced"
    [[ -f "$rel/explorer_command_injector.dll" ]] || die "explorer_command_injector.dll was not produced"

    prepare_conpty

    log "Assembling portable bundle in $out"
    rm -rf "$out"
    mkdir -p "$out/bin" "$out/tools" "$out/x64" "$out/arm64" "$out/extras"

    cp "$rel/zed.exe" "$out/Zed.exe"
    cp "$rel/cli.exe" "$out/bin/zed.exe"
    cp "$ZED_WIN_REPO_ROOT/crates/zed/resources/windows/zed.sh" "$out/bin/zed"
    cp "$rel/auto-update-helper.exe" "$out/tools/auto_update_helper.exe"
    cp "$rel/explorer_command_injector.dll" "$out/extras/zed_explorer_command_injector.dll"
    cp "$ROOT/conpty/runtimes/win-x64/native/conpty.dll" "$out/conpty.dll"
    cp "$ROOT/conpty/build/native/runtimes/x64/OpenConsole.exe" "$out/x64/OpenConsole.exe"
    cp "$ROOT/conpty/build/native/runtimes/arm64/OpenConsole.exe" "$out/arm64/OpenConsole.exe"

    local commit branch
    commit="$(git -C "$ZED_WIN_REPO_ROOT" rev-parse --short HEAD)"
    branch="$(git -C "$ZED_WIN_REPO_ROOT" rev-parse --abbrev-ref HEAD)"
    cat >"$out/BUILD_INFO.txt" <<EOF
Nginized Windows 11 x64 portable build
Branch: $branch
Commit: $commit
Built:  $(date -u '+%Y-%m-%d %H:%M:%S UTC')
Toolchain: Rust $RUSTUP_TOOLCHAIN, $ZED_WIN_TARGET, LLVM 19.1.7, cargo-xwin
EOF
    cat >"$out/README.txt" <<'EOF'
Nginized for Windows x64 (portable build)

Run Zed.exe to start the editor.

Layout:
  Zed.exe                          GUI application
  bin\zed.exe                      command-line interface
  tools\auto_update_helper.exe     update helper
  conpty.dll                       pseudo-console support
  x64\OpenConsole.exe              x64 console host used by conpty.dll
  arm64\OpenConsole.exe            arm64 console host (bundled for compatibility)
  extras\                          optional Explorer integration DLL

This build is unsigned. Windows SmartScreen may warn the first time you run it;
choose "More info" -> "Run anyway" if you trust the source.
EOF

    chmod +x "$out/Zed.exe" "$out/bin/zed.exe" "$out/tools/auto_update_helper.exe" 2>/dev/null || true

    if ((NO_ZIP == 0)); then
        log "Creating ZIP archives"
        # Write the archive outside of $out: creating it inside the directory
        # that is being archived makes the zip include itself recursively.
        local portable_zip_tmp="$ROOT/zed-windows-x86_64-portable.zip"
        rm -f "$portable_zip_tmp"
        python3 - "$out" "$portable_zip_tmp" <<'PY'
import os
import sys
import zipfile

root, archive = sys.argv[1], sys.argv[2]
archive_abs = os.path.abspath(archive)
with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
    for dirpath, _, filenames in os.walk(root):
        for filename in sorted(filenames):
            path = os.path.join(dirpath, filename)
            if os.path.abspath(path) == archive_abs:
                continue
            zf.write(path, os.path.relpath(path, root))
PY
        mv "$portable_zip_tmp" "$ZED_WIN_OUT_DIR/zed-windows-x86_64-portable.zip"

        local remote_tmp="$ROOT/remote-server-package"
        rm -rf "$remote_tmp"
        mkdir -p "$remote_tmp"
        cp "$rel/remote-server.exe" "$remote_tmp/remote_server.exe"
        (cd "$remote_tmp" && "$TOOLS/7zz" a -tzip -bso0 -bsp0 \
            "$ZED_WIN_OUT_DIR/zed-remote-server-windows-x86_64.zip" remote_server.exe)
        rm -rf "$remote_tmp"
    fi

    (cd "$ZED_WIN_OUT_DIR" && sha256sum \
        Zed.exe bin/zed.exe tools/auto_update_helper.exe conpty.dll \
        zed-windows-x86_64-portable.zip zed-remote-server-windows-x86_64.zip \
        >SHA256SUMS 2>/dev/null) || true

    log "Artifacts"
    find "$ZED_WIN_OUT_DIR" -maxdepth 2 -type f -printf '  %P (%s bytes)\n' | sort
}

preflight
if ((SKIP_BUILD == 0)); then
    log "Fetching Rust dependencies"
    "$CARGO" fetch --locked --target "$ZED_WIN_TARGET"
fi
apply_patches
if ((SKIP_BUILD == 0)); then
    build
else
    log "Skipping build (--skip-build)"
fi
package_artifacts
log "Done"
