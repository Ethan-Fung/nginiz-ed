# 界面中文本地化术语表（试点）

> 本文件是中文译名的单一来源；新增/修改译名时同步这里与 `locales/zh-CN.json`。
> 首版只覆盖 P0 试点（应用菜单、设置语言项、欢迎页、少量对话框），P1–P4 按批次扩充。

| 英文 | 中文 | 说明 |
|---|---|---|
| Open | 打开 | 动词；菜单项可用「打开」 |
| File | 文件 | 不放「档案」 |
| Edit | 编辑 | |
| Selection | 选择 | |
| View | 视图 | |
| Go | 转到 | |
| Run | 运行 | |
| Window | 窗口 | |
| Help | 帮助 | |
| Settings | 设置 | |
| Language | 语言 | |
| Interface | 界面 | |
| Panel | 面板 | |
| Command Palette | 命令面板 | |
| Save | 保存 | |
| Close | 关闭 | |
| Copy | 复制 | |
| Cancel | 取消 | |
| OK | 确定 | 不用「好」 |
| Welcome | 欢迎 | |
| Workspace | 工作区 | 设置项/文档语境 |
| Project | 项目 | 产品概念优先「项目」 |
| Buffer | 缓冲区 | |
| Extension | 扩展 | |
| Debugger | 调试器 | |
| Terminal | 终端 | |
| Agent | 代理 | 产品名/协议名例外 |
| Thread | 会话 | 代理语境；并发语境保留「线程」 |

## 保留英文

- 产品名与组织名：Nginized（本软件显示名）、Zed（上游服务与组织名）、GitHub、GitLab、OpenAI、Anthropic、Microsoft 等。
- 技术缩写：LSP、JSON、API、URL、HTTP、HTML、CSS、AI、GPU、CPU、RPC、DAP、ACP、WASM。
- 文件路径、代码、命令、键位组合、设置 JSON path、action id、扩展名、语言名（Rust、TypeScript 等）。
- 用户内容与外部来源文本（见 L2 业务规则 R10）。

## 中文书写约定

- 标签/按钮末尾不加中文句号；完整句子用全角标点。
- 中英混排时不额外加空格（遵循项目既有文案）；数字与英文缩写按原样保留。
- 同一英文词在不同语境含义不同（如 Thread）时用 `trc!` 上下文区分，不共用一条译文。
