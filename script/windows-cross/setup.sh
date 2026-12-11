#!/usr/bin/env bash
# Install a self-contained Linux -> Windows (x86_64-pc-windows-msvc) toolchain.
#
# No root privileges are required. Everything is installed below
# $ZED_WIN_BUILD_ROOT (default: ~/.cache/nginiz-ed-windows-cross).
#
# The script downloads:
#   - Rust 1.100.0 + the Windows MSVC target (rustup)
#   - LLVM/Clang 19.1.7 (clang-cl, lld-link, llvm-rc, llvm-lib, ...)
#   - cargo-xwin and Microsoft's CRT/Windows SDK headers and libraries
#   - CMake 3.31.9, Ninja 1.13.1 and 7-Zip
#   - Portable Wine 11.23
#   - Windows SDK 10.0.26100.9457 (only fxc.exe and d3dcompiler_47.dll are kept)
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=env.sh
source "$SCRIPT_DIR/env.sh"

ROOT="$ZED_WIN_BUILD_ROOT"
DL="$ROOT/dl"
TOOLS="$ROOT/tools"
mkdir -p "$DL" "$TOOLS" "$ROOT/fxc" "$ROOT/libtinfo5"

LLVM_VERSION="19.1.7"
LLVM_URL="https://github.com/llvm/llvm-project/releases/download/llvmorg-${LLVM_VERSION}/LLVM-${LLVM_VERSION}-Linux-X64.tar.xz"
LIBTINFO_URL="http://old-releases.ubuntu.com/ubuntu/pool/universe/n/ncurses/libtinfo5_6.4-2ubuntu0.1_amd64.deb"
# LLVM 19's Linux binaries are built against a newer libstdc++ than Rocky 9
# ships; this Jammy build only needs glibc symbols available in el9.
LIBSTDCXX_URL="http://archive.ubuntu.com/ubuntu/pool/main/g/gcc-12/libstdc++6_12.3.0-1ubuntu1~22.04.3_amd64.deb"
WINE_VERSION="11.23"
WINE_URL="https://github.com/Kron4ek/Wine-Builds/releases/download/${WINE_VERSION}/wine-${WINE_VERSION}-amd64-wow64.tar.xz"
CMAKE_VERSION="3.31.9"
CMAKE_URL="https://github.com/Kitware/CMake/releases/download/v${CMAKE_VERSION}/cmake-${CMAKE_VERSION}-linux-x86_64.tar.gz"
NINJA_VERSION="1.13.1"
NINJA_URL="https://github.com/ninja-build/ninja/releases/download/v${NINJA_VERSION}/ninja-linux.zip"
SEVENZIP_URL="https://github.com/ip7z/7zip/releases/download/26.06/7z2606-linux-x64.tar.xz"
NASM_VERSION="2.16.03"
NASM_URL="https://www.nasm.us/pub/nasm/releasebuilds/${NASM_VERSION}/nasm-${NASM_VERSION}.tar.xz"
RUSTUP_URL="https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init"
# Windows 11 SDK 10.0.26100.9457 (September 2026 release). If this link ever
# stops working, replace it with the current ISO link from
# https://learn.microsoft.com/windows/apps/windows-sdk/downloads
SDK_ISO_URL="${SDK_ISO_URL:-https://go.microsoft.com/fwlink/?linkid=2382417}"
SDK_MSI_NAME="Installers/Windows SDK for Windows Store Apps Tools-x86_en-us.msi"
CONPTY_URL="https://github.com/microsoft/terminal/releases/download/v1.25.1912.0/Microsoft.Windows.Console.ConPTY.1.25.260710002-preview.nupkg"

log() { printf '\n\033[1;34m==> %s\033[0m\n' "$*"; }
warn() { printf '\033[1;33mWARNING:\033[0m %s\n' "$*" >&2; }
die() { printf '\033[1;31mERROR:\033[0m %s\n' "$*" >&2; exit 1; }

have() { command -v "$1" >/dev/null 2>&1; }

check_prerequisites() {
    log "Checking host prerequisites"
    local missing=()
    for tool in curl tar xz unzip python3 perl make gcc g++ file strings ar; do
        have "$tool" || missing+=("$tool")
    done
    if ((${#missing[@]} > 0)); then
        die "Missing host tools: ${missing[*]}. On Rocky/RHEL run: sudo dnf install -y gcc gcc-c++ make perl curl tar xz unzip python3 binutils file"
    fi
}

fetch() {
    local url="$1" out="$2"
    if [[ -s "$out" ]]; then
        log "Using cached $(basename "$out")"
        return
    fi
    log "Downloading $(basename "$out")"
    if [[ -f "$out.part" ]]; then
        curl -fL --retry 5 --retry-delay 2 --connect-timeout 30 -C - --progress-bar -o "$out.part" "$url"
    else
        curl -fL --retry 5 --retry-delay 2 --connect-timeout 30 --progress-bar -o "$out.part" "$url"
    fi
    mv "$out.part" "$out"
}

install_llvm() {
    local clang_version=""
    if [[ -x "$ROOT/llvm/bin/clang" ]]; then
        clang_version="$("$ROOT/llvm/bin/clang" --version 2>/dev/null || true)"
    fi
    if [[ "$clang_version" == *"clang version ${LLVM_VERSION}"* ]]; then
        log "LLVM ${LLVM_VERSION} already installed"
        return
    fi
    fetch "$LLVM_URL" "$DL/llvm-${LLVM_VERSION}.tar.xz"
    log "Extracting LLVM ${LLVM_VERSION}"
    rm -rf "$ROOT/llvm"
    mkdir -p "$ROOT/llvm"
    tar -xf "$DL/llvm-${LLVM_VERSION}.tar.xz" -C "$ROOT/llvm" --strip-components=1
}

install_libtinfo5() {
    # LLVM's official Linux binaries are linked against the ncurses 5 ABI.
    if [[ -e "$ROOT/libtinfo5/lib/x86_64-linux-gnu/libtinfo.so.5" ]]; then
        log "libtinfo5 already installed"
        return
    fi
    fetch "$LIBTINFO_URL" "$DL/libtinfo5.deb"
    log "Extracting libtinfo5"
    rm -rf "$ROOT/libtinfo5" "$ROOT/libtinfo5-deb"
    mkdir -p "$ROOT/libtinfo5" "$ROOT/libtinfo5-deb"
    "$TOOLS/7zz" x -y -o"$ROOT/libtinfo5-deb" "$DL/libtinfo5.deb" >/dev/null
    local data_archive
    data_archive="$(find "$ROOT/libtinfo5-deb" -maxdepth 1 -name 'data.tar.*' | head -n 1)"
    [[ -n "$data_archive" ]] || die "Could not find data.tar.* in libtinfo5 deb"
    tar -xf "$data_archive" -C "$ROOT/libtinfo5"
    export LD_LIBRARY_PATH="$ROOT/libtinfo5/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
}

install_libstdcxx() {
    if [[ -e "$ROOT/libstdcxx/usr/lib/x86_64-linux-gnu/libstdc++.so.6" ]]; then
        log "libstdc++ runtime already installed"
        return
    fi
    fetch "$LIBSTDCXX_URL" "$DL/libstdc++6.deb"
    log "Extracting libstdc++ runtime"
    rm -rf "$ROOT/libstdcxx" "$ROOT/libstdcxx-deb"
    mkdir -p "$ROOT/libstdcxx" "$ROOT/libstdcxx-deb"
    "$TOOLS/7zz" x -y -o"$ROOT/libstdcxx-deb" "$DL/libstdc++6.deb" >/dev/null
    local data_archive
    data_archive="$(find "$ROOT/libstdcxx-deb" -maxdepth 1 -name 'data.tar*' | head -n 1)"
    [[ -n "$data_archive" ]] || die "Could not find data.tar.* in libstdc++ deb"
    tar -xf "$data_archive" -C "$ROOT/libstdcxx"
    export LD_LIBRARY_PATH="$ROOT/libstdcxx/usr/lib/x86_64-linux-gnu:$ROOT/libtinfo5/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
}

install_helpers() {
    if [[ ! -x "$TOOLS/7zz" ]]; then
        fetch "$SEVENZIP_URL" "$DL/7z.tar.xz"
        log "Extracting 7-Zip"
        tar -xf "$DL/7z.tar.xz" -C "$TOOLS"
        chmod +x "$TOOLS/7zz"
    fi

    if [[ ! -x "$TOOLS/ninja" ]]; then
        fetch "$NINJA_URL" "$DL/ninja-linux.zip"
        log "Extracting Ninja"
        unzip -q -o "$DL/ninja-linux.zip" -d "$TOOLS"
        chmod +x "$TOOLS/ninja"
    fi

    if ! compgen -G "$TOOLS/cmake-${CMAKE_VERSION}-*" >/dev/null; then
        fetch "$CMAKE_URL" "$DL/cmake-${CMAKE_VERSION}.tar.gz"
        log "Extracting CMake ${CMAKE_VERSION}"
        tar -xzf "$DL/cmake-${CMAKE_VERSION}.tar.gz" -C "$TOOLS"
    fi
    export PATH="$TOOLS:$TOOLS/cmake-${CMAKE_VERSION}-linux-x86_64/bin:$PATH"
}

install_nasm() {
    # aws-lc-sys and ring use NASM for their Windows x64 assembly.
    local nasm_version=""
    if [[ -x "$TOOLS/nasm/bin/nasm" ]]; then
        nasm_version="$("$TOOLS/nasm/bin/nasm" -v 2>/dev/null || true)"
    fi
    if [[ "$nasm_version" == "NASM version ${NASM_VERSION}"* ]]; then
        log "NASM ${NASM_VERSION} already installed"
        return
    fi
    fetch "$NASM_URL" "$DL/nasm-${NASM_VERSION}.tar.xz"
    log "Building NASM ${NASM_VERSION}"
    rm -rf "$ROOT/nasm-build"
    mkdir -p "$ROOT/nasm-build"
    tar -xf "$DL/nasm-${NASM_VERSION}.tar.xz" -C "$ROOT/nasm-build" --strip-components=1
    (
        cd "$ROOT/nasm-build"
        ./configure --prefix="$TOOLS/nasm" >/dev/null
        make -j"$(nproc)" >/dev/null
        make install >/dev/null
    )
    rm -rf "$ROOT/nasm-build"
}

install_wine() {
    local wine_version=""
    if [[ -x "$ROOT/wine/bin/wine" ]]; then
        wine_version="$("$ROOT/wine/bin/wine" --version 2>/dev/null || true)"
    fi
    if [[ "$wine_version" == "wine-${WINE_VERSION}" ]]; then
        log "Wine ${WINE_VERSION} already installed"
        return
    fi
    fetch "$WINE_URL" "$DL/wine-${WINE_VERSION}.tar.xz"
    log "Extracting Wine ${WINE_VERSION}"
    rm -rf "$ROOT/wine"
    mkdir -p "$ROOT/wine"
    tar -xf "$DL/wine-${WINE_VERSION}.tar.xz" -C "$ROOT/wine" --strip-components=1
}

install_rust() {
    local installed_targets="" rustc_version=""
    if [[ -x "$CARGO_HOME/bin/rustc" ]]; then
        rustc_version="$("$CARGO_HOME/bin/rustc" --version 2>/dev/null || true)"
        if [[ "$rustc_version" == *"rustc ${RUSTUP_TOOLCHAIN}"* ]]; then
            installed_targets="$("$CARGO_HOME/bin/rustup" target list --installed \
                --toolchain "$RUSTUP_TOOLCHAIN" 2>/dev/null || true)"
            if grep -qx "$ZED_WIN_TARGET" <<<"$installed_targets" \
                && grep -qx "x86_64-unknown-linux-gnu" <<<"$installed_targets"; then
                log "Rust ${RUSTUP_TOOLCHAIN} and Windows target already installed"
                "$CARGO_HOME/bin/rustc" --version
                return
            fi
        fi
    fi

    if [[ ! -x "$CARGO_HOME/bin/rustup" ]]; then
        fetch "$RUSTUP_URL" "$DL/rustup-init"
        chmod +x "$DL/rustup-init"
        log "Installing Rust ${RUSTUP_TOOLCHAIN}"
        RUSTUP_USE_CURL=1 "$DL/rustup-init" -y --no-modify-path --profile minimal \
            --default-toolchain "$RUSTUP_TOOLCHAIN" \
            -c rustfmt -c clippy -c llvm-tools -t "$ZED_WIN_TARGET"
    fi

    # Network hiccups against static.rust-lang.org are common; retry a few times.
    local attempt
    for attempt in 1 2 3; do
        if "$CARGO_HOME/bin/rustup" toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal \
            -c rustfmt -c clippy -c llvm-tools >/dev/null \
            && "$CARGO_HOME/bin/rustup" target add --toolchain "$RUSTUP_TOOLCHAIN" "$ZED_WIN_TARGET" >/dev/null; then
            "$CARGO_HOME/bin/rustc" --version
            return
        fi
        warn "rustup failed (attempt $attempt/3); retrying"
        sleep 3
    done
    die "Could not install Rust ${RUSTUP_TOOLCHAIN} and ${ZED_WIN_TARGET}. If the network blocks static.rust-lang.org, set RUSTUP_DIST_SERVER to a mirror."
}

install_cargo_xwin() {
    if [[ -x "$CARGO_HOME/bin/cargo-xwin" ]]; then
        log "cargo-xwin already installed"
        return
    fi
    log "Installing cargo-xwin"
    "$CARGO_HOME/bin/cargo" install --locked cargo-xwin
}

install_fxc() {
    if [[ -f "$ROOT/fxc/fxc.exe" && -f "$ROOT/fxc/d3dcompiler_47.dll" \
        && -x "$ROOT/fxc/fxc-wrapper.sh" ]]; then
        log "fxc.exe and d3dcompiler_47.dll already available"
        return
    fi

    fetch "$SDK_ISO_URL" "$DL/windows-sdk.iso"

    local sdk_tmp="$ROOT/sdk-msi"
    local cab_tmp="$ROOT/sdk-cabs"
    local unpack_tmp="$ROOT/sdk-tools-unpacked"
    rm -rf "$sdk_tmp" "$cab_tmp" "$unpack_tmp"
    mkdir -p "$sdk_tmp" "$cab_tmp" "$unpack_tmp"

    log "Extracting the Windows SDK tools installer (this can take a while)"
    "$TOOLS/7zz" x -y -o"$sdk_tmp" "$DL/windows-sdk.iso" "$SDK_MSI_NAME" >/dev/null
    local msi="$sdk_tmp/$SDK_MSI_NAME"
    [[ -f "$msi" ]] || die "Windows SDK installer was not found in the ISO"

    # The MSI references the CAB payloads by hash. Pick the names out of the
    # MSI string table so this keeps working across SDK revisions.
    local cab_names cab_name
    cab_names="$({ strings -a "$msi"; strings -el "$msi"; } | grep -aoE '[0-9a-f]{32}\.cab' | sort -u)"
    [[ -n "$cab_names" ]] || die "Could not find CAB names in the Windows SDK tools MSI"

    local iso_paths=()
    while IFS= read -r cab_name; do
        iso_paths+=("Installers/$cab_name")
    done <<<"$cab_names"
    "$TOOLS/7zz" x -y -o"$cab_tmp" "$DL/windows-sdk.iso" "${iso_paths[@]}" >/dev/null

    local cab
    while IFS= read -r cab; do
        "$TOOLS/7zz" x -y -o"$unpack_tmp" "$cab" >/dev/null
    done < <(find "$cab_tmp" -type f -name '*.cab')

    local fxc_source="" d3d_source="" candidate candidate_type candidate_exports
    for candidate in "$unpack_tmp"/fil*; do
        [[ -f "$candidate" ]] || continue
        candidate_type="$(file -b "$candidate")"
        if [[ -z "$fxc_source" \
            && "$candidate_type" == *"PE32+ executable (console) x86-64"* ]] \
            && grep -aq 'fxc.pdb' "$candidate"; then
            fxc_source="$candidate"
            continue
        fi
        if [[ -z "$d3d_source" \
            && "$candidate_type" == *"PE32+ executable (DLL)"* \
            && "$candidate_type" == *"x86-64"* ]]; then
            candidate_exports="$("$ROOT/llvm/bin/llvm-readobj" --coff-exports "$candidate" 2>/dev/null || true)"
            if [[ "$candidate_exports" == *"Name: D3DCompile"* ]]; then
                d3d_source="$candidate"
            fi
        fi
    done
    [[ -n "$fxc_source" ]] || die "Could not locate fxc.exe in the Windows SDK CAB payloads"
    [[ -n "$d3d_source" ]] || die "Could not locate d3dcompiler_47.dll in the Windows SDK CAB payloads"

    mkdir -p "$ROOT/fxc"
    cp "$fxc_source" "$ROOT/fxc/fxc.exe"
    cp "$d3d_source" "$ROOT/fxc/d3dcompiler_47.dll"
    chmod +x "$ROOT/fxc/fxc.exe"

    cat >"$ROOT/fxc/fxc-wrapper.sh" <<EOF
#!/usr/bin/env bash
# Run Microsoft's fxc.exe under Wine, translating Unix absolute paths to Z: paths.
set -euo pipefail
root="\$(cd -- "\$(dirname -- "\${BASH_SOURCE[0]}")" && pwd)"
export WINEPREFIX="\${FXC_WINEPREFIX:-$ROOT/wineprefix}"
export WINEDEBUG="\${WINEDEBUG:--all}"
export WINEDLLOVERRIDES="d3dcompiler_47=n;\${WINEDLLOVERRIDES:-mscoree,mshtml=}"
args=()
for arg in "\$@"; do
    if [[ "\$arg" == /*/* ]]; then
        args+=("\$(WINEPREFIX="\$WINEPREFIX" "$ROOT/wine/bin/winepath" -w "\$arg")")
    else
        args+=("\$arg")
    fi
done
exec "$ROOT/wine/bin/wine" "\$root/fxc.exe" "\${args[@]}"
EOF
    chmod +x "$ROOT/fxc/fxc-wrapper.sh"

    log "Testing fxc.exe under Wine"
    local test_dir="$ROOT/fxc/test"
    rm -rf "$test_dir"
    mkdir -p "$test_dir"
    cat >"$test_dir/test.hlsl" <<'EOF'
float4 main() : SV_Target { return float4(1, 0, 0, 1); }
EOF
    "$ROOT/fxc/fxc-wrapper.sh" /T ps_4_1 /E main /Fh "$test_dir/test.h" /Vn TEST_BYTES "$test_dir/test.hlsl" >/dev/null
    grep -q 'const BYTE' "$test_dir/test.h" || die "fxc.exe did not produce bytecode"
    rm -rf "$test_dir"
}

warm_up_xwin() {
    log "Downloading Microsoft CRT and Windows SDK headers/libraries"
    "$CARGO_HOME/bin/cargo" xwin cache xwin

    log "Running a smoke-test Windows build"
    local hello="$ROOT/smoke-test"
    rm -rf "$hello"
    mkdir -p "$hello/src"
    cat >"$hello/Cargo.toml" <<'EOF'
[package]
name = "cross-smoke-test"
version = "0.1.0"
edition = "2021"
EOF
    cat >"$hello/src/main.rs" <<'EOF'
fn main() { println!("windows cross build works"); }
EOF
    (
        cd "$hello"
        CARGO_TARGET_DIR="$hello/target" "$CARGO_HOME/bin/cargo" xwin build --target "$ZED_WIN_TARGET"
    )
    if [[ "$(file -b "$hello/target/$ZED_WIN_TARGET/debug/cross-smoke-test.exe")" != *"PE32+ executable"* ]]; then
        die "Smoke-test did not produce a Windows PE executable"
    fi
    rm -rf "$hello"
}

main() {
    check_prerequisites
    install_helpers
    install_libtinfo5
    install_libstdcxx
    install_llvm
    install_nasm
    install_wine
    install_rust
    install_cargo_xwin
    install_fxc
    warm_up_xwin

    cat <<EOF

Windows x64 cross toolchain is ready.

  Build root:      $ROOT
  LLVM:            $ROOT/llvm
  Wine:            $ROOT/wine
  fxc wrapper:     $ROOT/fxc/fxc-wrapper.sh
  Rust toolchain:  $RUSTUP_TOOLCHAIN ($ZED_WIN_TARGET)

Next steps:
  cd "$ZED_WIN_REPO_ROOT"
  ./script/windows-cross/build.sh

To use the environment in your own shell:
  source "$ZED_WIN_REPO_ROOT/script/windows-cross/env.sh"
EOF
}

main "$@"
