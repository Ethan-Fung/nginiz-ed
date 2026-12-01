# GPUI 框架与平台后端

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统是 Zed 自研的 UI 框架：元素树、布局、绘制、输入、状态与异步调度，以及 macOS / Windows / Linux / Web / iOS 五套平台后端。编辑器的全部界面都建立在它之上。

## 1. 职责与边界

负责：

- 状态模型：`App` 全局上下文、`Entity<T>` 实体句柄、`Context<T>` 更新上下文、`Global` 全局单例、`Subscription` 订阅生命周期。
- 渲染模型：`Element` / `IntoElement` / `Render` / `RenderOnce` 三层，布局走 flexbox（Taffy），绘制产出 scene 再交给 GPU。
- 输入与交互：按键事件、动作派发（`key_dispatch`）、命中测试（hitbox）、焦点、鼠标手势与拖拽。
- 调度：前台/背景执行器、`Task<R>` 生命周期、定时器、`spawn` 语义与取消。
- 平台抽象：窗口创建、输入法、剪贴板、菜单、系统字体与 GPU 后端（wgpu/Metal）。

不负责：

- 具体控件与皮肤——`ui`；主题配色——`theme`。
- 产品级状态（项目、编辑器、代理）——各自功能 crate。
- 平台沙箱与系统集成——`platform`。GPUI 只使用平台能力，不做安全策略。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `gpui` | `crates/gpui` | 100882 | 框架主体：App/Entity/Element/布局/绘制/输入/动作/执行器/文本系统 |
| `gpui_macros` | `crates/gpui_macros` | 3490 | `Render`、`IntoElement` 等派生宏与测试宏 |
| `gpui_platform` | `crates/gpui_platform` | 232 | 平台后端的选择与统一入口（编译期决策） |
| `gpui_shared_string` | `crates/gpui_shared_string` | 0 | `SharedString` 类型的独立 crate，便于跨包共享字符串类型 |
| `gpui_tokio` | `crates/gpui_tokio` | 101 | 把 tokio 运行时接入 GPUI 执行器的桥接层 |
| `gpui_util` | `crates/gpui_util` | 857 | 框架内部通用工具（路径、平台探测、字符串处理） |
| `gpui_wgpu` | `crates/gpui_wgpu` | 6238 | wgpu 渲染后端：设备、管线、纹理图集与提交 |
| `gpui_apple` | `crates/gpui_apple` | 4851 | Apple 平台公共层（CoreText/CoreGraphics/Metal 胶水） |
| `gpui_ios` | `crates/gpui_ios` | 3590 | iOS 窗口与输入实现 |
| `gpui_linux` | `crates/gpui_linux` | 17651 | Linux 后端：Wayland/X11 窗口、输入、剪贴板与渲染接入 |
| `gpui_macos` | `crates/gpui_macos` | 11987 | macOS 后端：NSWindow/NSView、菜单、输入法、屏幕与窗口装饰 |
| `gpui_web` | `crates/gpui_web` | 7207 | 浏览器后端：canvas 渲染、DOM 事件、WASM 目标 |
| `gpui_windows` | `crates/gpui_windows` | 13245 | Windows 后端：Win32 窗口、DirectWrite 文本、输入法与 DPI |

![图 1：GPUI 的模块划分与平台边界](assets/01-模块与平台边界.svg)

这张图回答：框架内部有哪几块、每帧数据朝哪个方向流动、平台差异被收在哪一层。

## 3. 对外接口

- **应用与实体（`App`、`Context<T>`、`Entity<T>`、`WeakEntity<T>`）**：`cx.new(|cx| ...)` 创建实体，`entity.update(cx, |value, cx| ...)` 修改状态并触发重绘；`WeakEntity::update` 在实体已释放时返回错误，这是跨实体持有引用的推荐方式。
- **元素（`IntoElement` / `Render` / `RenderOnce`）**：视图实现 `Render`，一次性组件实现 `RenderOnce` 并可用 `#[derive(IntoElement)]`；样式方法（`flex`、`p`、`gap`、`when`）风格接近 Tailwind。
- **窗口（`Window`）**：焦点、动作派发、滚动、命中测试与文本输入都在这里；`window.dispatch_action` 走标准动作路径。
- **动作（`Action`）**：`actions!` 宏或 `#[derive(Action)]` 定义，处理器通过 `on_action` / `cx.listener` 注册；动作名是跨分系统的稳定标识。
- **任务（`Task<R>`）**：`cx.spawn` 在前台、`cx.background_spawn` 在后台；`detach` 让任务脱离调用方生命周期，`Task::ready` 构造立即完成的任务。
- **执行器与定时器（`executor`、`cx.background_executor().timer`）**：测试中通过 GPUI 定时器推进时间，避免真实等待。

## 4. 依赖与数据边界

- 上游：`collections`、`util`、`gpui_util`、平台 crate；GPUI 不依赖任何产品 crate。
- 持久化：无。GPUI 不写数据库与配置文件；窗口位置等持久化由调用方负责。
- 平台假定：桌面端要求 GPU 可用（Metal / Vulkan / DX12 / OpenGL 之一）；Web 端以 canvas 渲染，能力是桌面端的子集。

## 5. 关键流程

1. **一帧渲染**：输入事件 → 应用状态更新（`Entity::update`）→ 脏视图重新 `render` 生成元素树 → Taffy 布局 → 生成 scene（图元、文本、阴影）→ 平台后端提交到 GPU。窗口不可见时跳过绘制但保留布局缓存。
2. **按键到动作**：按键事件 → 键位映射（`keymap`）解析成动作 + 上下文 → 从焦点元素向上冒泡 `on_action` → 未处理则走全局处理器。未绑定键位只产生文本输入。
3. **异步任务**：`cx.spawn` 任务在事件循环中轮询 → `await` 期间不阻塞 UI → 返回后用 `this.update(...)` 改状态；任务被丢弃即取消，取消点之后的副作用不会发生。
4. **窗口创建**：应用启动 → 平台后端创建原生窗口 → GPUI 建立 `Window` 与渲染上下文 → 首次布局与绘制 → 输入法与环境就绪。GPU 初始化失败时窗口创建失败并向用户报错。

## 6. 扩展点与配置

### 6.1 配置项

- 框架级无用户设置；行为由平台环境变量（如渲染后端选择、GPU 调试开关）与调用方传入的窗口选项决定。
- 测试相关：`gpui::test` 宏与固定随机种子（`ITERATIONS`/`SEED`）控制重复次数。

### 6.2 扩展点

- 新增平台后端：实现 `platform` 子模块约定的窗口/输入/渲染接口，并在 `gpui_platform` 注册。
- 新增渲染后端：以 `gpui_wgpu` 为参照实现设备与管线层。
- `Render` / `RenderOnce` 派生：新组件类型的标准接入方式。

## 7. 已知坑

- **单线程状态**：实体只能在主线程 `update`；在后台线程直接改字段会造成数据竞争或 panic。
- **`update` 期间再次 `update` 同一实体**：会 panic，嵌套更新必须换实体或用 `WeakEntity` 延后。
- **任务被丢弃即取消**：把 `Task` 存在局部变量里、函数返回就丢失，是「功能静默停止」的常见原因。
- **元素树是每帧重建的**：不要在元素里保存状态；状态属于实体，元素只是投影。
- **平台差异要显式处理**：输入法、菜单、窗口装饰、DPI 在五个后端上行为不同，跨平台功能必须按 `cfg` 分支验证。
- **测试时间源**：用 GPUI 执行器的定时器而不是通用异步定时器，否则 `run_until_parked` 会误判「没有任务可运行」。
