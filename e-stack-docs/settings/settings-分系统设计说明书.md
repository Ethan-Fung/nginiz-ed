# 配置、键位与设置界面

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统决定「用户说的配置如何变成程序里的值」：设置模型与默认值、JSON 设置文件与项目级覆盖、键位映射、编辑器配置文件（`.editorconfig`）与设置界面。

## 1. 职责与边界

负责：

- 设置模型：用类型化的设置结构（`settings_content`）声明每个设置项的默认值与可解析来源。
- 设置装载：全局 `settings.json`、项目 `.zed/settings.json`、语言/编辑器覆盖的合并顺序与热重载。
- 键位：`keymap.json` 解析、平台条件（`context`/`bindings`）、基础键位映射（VSCode/JetBrains 等预设）。
- 设置界面：按 schema 自动生成的可搜索设置页、配置文件编辑器与「打开设置文件」入口。
- 设置配置文件（profile）：个人/工作等多套设置集合的切换。

不负责：

- 各设置项的语义与消费——由定义该设置的 crate 负责（例如 `editor_settings` 在 `editor`）。
- 主题数据的定义（`theme`）与主题选择器交互（`theme_selector`）。
- 键位绑定的动作行为——动作本身属于 `workspace` 或各功能 crate。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `settings` | `crates/settings` | 9352 | 设置存储与装载：`SettingsStore`、设置文件、键位文件、编辑器配置与 VSCode 导入 |
| `settings_content` | `crates/settings_content` | 12860 | 全部设置项的类型化定义与默认值（编辑器、终端、代理、系统等） |
| `settings_json` | `crates/settings_json` | 2810 | JSON 设置文档模型：保留注释与路径、支持按路径读写与序列化回写 |
| `settings_macros` | `crates/settings_macros` | 153 | 设置注册与派生宏，减少样板代码 |
| `settings_ui` | `crates/settings_ui` | 32649 | 设置界面：分组、搜索、控件渲染与即时生效 |
| `settings_profile_selector` | `crates/settings_profile_selector` | 900 | 设置配置文件（profile）选择界面与切换 |
| `keymap_editor` | `crates/keymap_editor` | 6303 | 键位编辑器：查看、冲突检测、录制新键位并写回 `keymap.json` |
| `json_schema_store` | `crates/json_schema_store` | 662 | 为设置/配置文件提供 JSON schema（补全与校验的数据源） |

## 3. 对外接口

- **设置读取（`settings::Settings`）**：`Settings::get::<T>(cx)` 取某个设置结构；`SettingsStore::get_global` / `get` 按路径取局部设置。值是快照，设置变更后需要重新读取，不存在「自动同步的引用」。
- **设置注册（`settings::register_setting!`）**：把结构类型与默认值注册进存储，注册顺序决定默认值来源；同一类型重复注册会覆盖前一个。
- **设置文件（`settings::SettingsFile`）**：承载 JSON 文档并提供 `set`/`remove` 的路径更新，写回时保留用户注释与键顺序。
- **键位（`settings::KeymapFile`）**：解析 `bindings` 与 `context`，与默认键位合并；运行时键位查询由 GPUI 的 keymap 完成。
- **编辑器配置（`settings::editorconfig_store`）**：解析 `.editorconfig` 并作为项目级设置的覆盖源。
- **设置界面（`settings_ui`）**：以设置项 schema 生成页面，修改后立即写回设置文件并生效。

## 4. 依赖与数据边界

- 上游：`fs`/`paths`（文件位置）、`settings_json`（文档模型）、`gpui`（界面）、`json_schema_store`（schema）。
- 持久化：`~/.config/zed/settings.json` 与 `keymap.json`（Windows 为 `%AppData%\Zed\`）、项目内 `.zed/settings.json`、`.editorconfig`。本分系统写这些文件，不写数据库。
- 不允许反向依赖：`settings_content` 不依赖任何功能 crate；功能 crate 依赖 `settings` 读取配置，不允许 `settings` 反向依赖它们。

![图 1：一次设置加载的合并顺序](assets/01-加载与合并.svg)

这张图回答：默认值、用户、项目、编辑器配置谁覆盖谁，解析失败时旧值怎么保住。

## 5. 关键流程

1. **加载设置**：启动 → 读取用户设置文件 → 解析为 JSON 文档（保留注释）→ 按注册的顺序合并默认值与用户值 → 得到各设置结构。解析失败的条目单独报错并退回默认值，不让整个设置不可用。
2. **修改设置**：设置界面改值 → 更新 JSON 文档对应路径 → 写回文件 → 触发 `SettingsChanged` → 订阅者重新读取并应用。写文件失败时界面提示，内存值不生效。
3. **键位冲突**：用户在键位编辑器中录制 → 解析为动作 + 上下文 → 与现有绑定比较 → 有冲突时列出冲突项并可覆盖或取消。
4. **项目级覆盖**：打开项目 → 读取 `.zed/settings.json` 与 `.editorconfig` → 在全局设置之上按路径应用 → 文件变化时热重载。

## 6. 扩展点与配置

### 6.1 配置项

- 设置本身的元配置：`settings_file`（配置文件路径切换）、设置配置文件（profile）选择、是否启用 VSCode 键位预设。
- 每个设置项的默认值写在 `settings_content` 的 Rust 结构体里，用户值是覆盖。
- `ui_locale`：界面语言，默认 `zh-CN`，首版只提供简体中文；用户级、修改后重启生效，非法值回退默认。设置系统只负责读写与持久化；启动消费、资源加载与回退见[《界面中文本地化-功能设计说明书》](../ui/界面中文本地化/界面中文本地化-功能设计说明书.md)。

### 6.2 扩展点

- `register_setting!` 注册新设置结构；设置界面从 schema 自动生成控件，无需额外写 UI。
- `json_schema_store` 提供 schema 来源，新增配置文件类型时在此登记。
- `base_keymap_setting` 提供基础键位预设的扩展点。

## 7. 已知坑

- **设置值是快照**：缓存 `EditorSettings` 后在设置变更时不重新读取会一直用旧值。
- **写回必须保留注释**：直接用 `serde_json` 重写整个文件会丢掉用户注释与顺序，必须走 `settings_json` 的文档模型。
- **注册顺序影响默认值**：同一类型被两个 crate 注册时以最后一次为准，调试「默认值不对」先看注册点。
- **项目设置覆盖全局但无法覆盖某些安全项**：项目内设置不能越过工作区信任边界。
- **键位 context 是运行时求值**：同一按键在不同焦点下绑定不同动作，冲突检测只在同一 context 下有意义。

## 8. 功能文档

- [《设置加载与合并》](./设置加载与合并/设置加载与合并-功能设计说明书.md)：多作用域合并、热重载与回写。
