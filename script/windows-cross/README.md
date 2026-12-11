# 在 Linux 上交叉编译 Windows 11 x64 版本

这套脚本用于在 Linux（已在 Rocky Linux 9 上验证）中构建 `x86_64-pc-windows-msvc`
版本的 nginiz-ed / Zed，并生成可直接解压运行的 Windows 产物。

工具链完全安装在用户目录下，不需要 `sudo`：

- Rust 1.100.0 + `x86_64-pc-windows-msvc` target
- LLVM/Clang 19.1.7（`clang-cl`、`lld-link`、`llvm-rc`、`llvm-lib`）
- `cargo-xwin` 与微软 CRT / Windows SDK 头文件和导入库
- CMake、Ninja、NASM、7-Zip
- 便携版 Wine 11.23
- Windows SDK 10.0.26100 中的 `fxc.exe` 和 `d3dcompiler_47.dll`
- 兼容性运行库：`libtinfo5` 和 Ubuntu 22.04 的 `libstdc++6`（供 LLVM 官方二进制使用）

默认构建根目录为 `~/.cache/nginiz-ed-windows-cross`，可用
`ZED_WIN_BUILD_ROOT` 覆盖。

## 快速开始

```sh
cd /path/to/nginiz-ed
git checkout nginiz-ed-dev

# 首次使用：安装工具链（需要联网，约下载 3 GB）
./script/windows-cross/setup.sh

# 编译并打包
./script/windows-cross/build.sh
```

产物位于 `target/windows-x64/`：

```text
target/windows-x64/
├── Zed.exe
├── conpty.dll
├── x64/OpenConsole.exe
├── arm64/OpenConsole.exe
├── bin/zed.exe
├── tools/auto_update_helper.exe
├── extras/zed_explorer_command_injector.dll
├── zed-windows-x86_64-portable.zip
├── zed-remote-server-windows-x86_64.zip
└── SHA256SUMS
```

把 `zed-windows-x86_64-portable.zip` 解压到 Windows 11 上，双击 `Zed.exe` 即可运行。

## 脚本说明

- `setup.sh`：安装并验证交叉工具链。重复执行是安全的。
- `build.sh`：应用必要的交叉编译补丁、执行 release 构建、收集 ConPTY 和
  Windows 运行时文件、生成 ZIP。
  - `--skip-build`：跳过编译，只用已有产物重新打包。
  - `--no-zip`：只生成目录，不生成 ZIP。
- `env.sh`：设置 `PATH`、`RUSTUP_HOME`、`CARGO_HOME`、`XWIN_CACHE_DIR`、
  `GPUI_FXC_PATH` 等变量。需要在当前 shell 中手动编译时可以：

  ```sh
  source script/windows-cross/env.sh
  cargo xwin build --release --target x86_64-pc-windows-msvc -p zed
  ```

- `patches/`：构建时自动应用的补丁。
  - `0001-gpui-windows-cross-compile-shaders.patch`：把 Windows release 版本
    的 HLSL 编译从“仅 Windows 主机”改为按目标平台判断，并通过 Wine 调用
    `fxc.exe` 预编译着色器。
  - `0002-zed-cross-compile-link-args.patch`：按目标平台而不是构建主机添加
    `/stack:8388608` 和延迟加载参数（避免 Windows 栈溢出，并兼容缺少
    `windowsperformancerecordercontrol.dll` 的系统）。
  - `0003-zed-cross-compile-windows-resources.patch`：按目标平台（而不是构建
    主机）编译 Windows 资源，并用 LLVM 的 `llvm-rc` 把图标、版本信息和 DPI
    清单交叉编译后链接进 `Zed.exe`（见下方“工作原理”第 5 条）。
  - `build.sh` 还会修正 Cargo 缓存中的 livekit `jsep.h`：把
    `class PeerContext;` 改为 `struct PeerContext;`。clang-cl 的 MSVC ABI 会区分
    `class`/`struct` 的符号修饰，若不修改，链接 `Zed.exe` 时会出现
    `Box<PeerContext>::drop` 等未定义符号。

补丁会保留在工作区中，便于增量编译。需要恢复源码时：

```sh
git checkout -- crates/gpui_windows/build.rs crates/zed/build.rs
```

## 工作原理

1. `cargo-xwin` 使用 `clang-cl` 编译 C/C++ 依赖，使用 `lld-link` 链接 MSVC
   目标，并自动下载微软 CRT 和 Windows SDK 的头文件/库。
2. Windows release 构建的 GPUI 需要预编译的 Direct3D 着色器字节码。
   Linux 主机没有 `fxc.exe`，因此补丁在构建脚本中通过 Wine 调用从 Windows
   SDK 提取的原生 `fxc.exe`。脚本通过 `WINEDLLOVERRIDES` 强制使用 SDK 自带的
   `d3dcompiler_47.dll`，避免 Wine 内置编译器生成非 UTF-8 头文件。
3. `crates/zed/build.rs` 原本在 Windows 主机上通过 PowerShell 下载 ConPTY。
   交叉编译时该步骤不会执行，改由 `build.sh` 下载并打包 `conpty.dll` 和
   `OpenConsole.exe`。
4. 链接参数补丁确保生成的 `Zed.exe` 使用 8 MB 栈，并延迟加载性能记录器 DLL。
5. Windows 资源（RT_GROUP_ICON、RT_VERSION、RT_MANIFEST）由
   `crates/windows_resources` 通过 `embed-resource` + LLVM `llvm-rc` 生成
   COFF 资源并链接进 `Zed.exe`。上游只在 Windows 主机上执行这一步；补丁 0003
   改用 `CARGO_CFG_TARGET_OS` 判断，并把 `windows_resources`/`embed-resource`
   改为在 Linux 主机上也能编译，因此交叉编译产物同样带图标和版本信息。

## 注意事项

- 首次运行 `cargo xwin` 或 `setup.sh` 会下载微软 CRT / Windows SDK，使用即表示
  接受微软的许可条款。
- 产物未签名。Windows SmartScreen 可能提示，需要选择“更多信息”->“仍要运行”。
- 脚本生成的是便携版 ZIP，不包含 Inno Setup 安装包和 Appx 包；Windows
  资源管理器右键集成 DLL 位于 `extras/`，需要额外注册 Appx 才能启用。
- `Zed.exe` 的图标、版本信息（FileVersion/ProductVersion）和 DPI 清单由
  `crates/windows_resources` 生成：交叉编译时 `build.rs` 按**目标平台**判断，
  通过 LLVM 的 `llvm-rc` 编译资源并链接进 exe。若资源编译失败，先确认
  `llvm-rc` 在 PATH 中（`env.sh` 已把 LLVM 目录排在最前），且 `cargo xwin`
  能找到 `clang-cl`。
- 构建需要大约 30 GB 磁盘空间（工具链 + `target`），建议至少 16 GB 内存；
  本机 24 核 / 124 GB 内存的 release 构建大约需要 30–60 分钟。
- 如果下载 Rust 时出现 `tls handshake eof`，脚本已默认使用
  `RUSTUP_USE_CURL=1`；也可以设置 `RUSTUP_DIST_SERVER` 指向镜像。
- 如果 Windows SDK 的 ISO 链接失效，可从
  <https://learn.microsoft.com/windows/apps/windows-sdk/downloads> 获取新的
  ISO 链接，并通过 `SDK_ISO_URL=... ./script/windows-cross/setup.sh` 覆盖。

## 常见问题

**`error STL1000: Unexpected compiler version, expected Clang 19.0.0 or newer`**

LLVM 版本过低。请运行 `setup.sh` 更新到 LLVM 19.1.7；脚本会检测版本并重新解压。

**`error while loading shared libraries: libtinfo.so.5`**

LLVM 官方 Linux 二进制依赖 ncurses 5 ABI。`setup.sh` 会下载 Ubuntu 的
`libtinfo5`，`env.sh` 会自动把它加入 `LD_LIBRARY_PATH`。

**`version 'GLIBCXX_3.4.30' not found`**

LLVM 19 官方二进制使用较新的 libstdc++ 构建，而 Rocky 9 自带的是 GCC 11。
`setup.sh` 会下载 Ubuntu 22.04 的 `libstdc++6` 运行库，`env.sh` 会自动把它
加入 `LD_LIBRARY_PATH`。如果手动运行 LLVM 工具，请先 `source env.sh`。

**`cargo-xwin` 首次构建很慢**

第一次会下载 CRT、Windows SDK 和 WebRTC 预编译库；后续构建会使用缓存。

**Windows 上终端功能受限**

确认 `conpty.dll` 和 `x64\OpenConsole.exe` 与 `Zed.exe` 的相对位置未被改变。
