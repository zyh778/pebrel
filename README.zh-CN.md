<p align="center">
  <img src="extra/logo/nebula.png" alt="Pebrel 图标" width="136" height="136" />
</p>

<h1 align="center">Pebrel</h1>

<p align="center">
  <strong>GPU 加速多主机终端、SSH/SFTP 工作区、实时资源监控与内置 AI 助手。</strong>
</p>

<p align="center">
  基于 Rust 与 GPUI 原生构建，支持 Windows (x64) 与 Linux (x64)。<br />
  多主机终端与分屏 · 内置 AI 对话与极速补全 · 实时资源与 GPU 监控 · SFTP 文件浏览 · 端到端加密备份
</p>

<p align="center">
  <a href="https://github.com/zyh778/pebrel/releases"><img src="https://img.shields.io/github/v/release/zyh778/pebrel?style=flat-square&color=2f81f7" alt="最新版本" /></a>
  <a href="https://github.com/zyh778/pebrel/stargazers"><img src="https://img.shields.io/github/stars/zyh778/pebrel?style=flat-square&color=ffd33d&logo=github" alt="Stars" /></a>
  <a href="https://github.com/zyh778/pebrel/commits"><img src="https://img.shields.io/github/last-commit/zyh778/pebrel?style=flat-square&color=3fb950" alt="最近提交" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/zyh778/pebrel?style=flat-square" alt="开源协议" /></a>
</p>

<p align="center">
  <a href="README.md">English</a> · <strong>简体中文</strong> · <a href="README.ja.md">日本語</a>
</p>

<p align="center">
  <img src="docs/screenshots/workspace-multi-host-zh.png" alt="Pebrel 多主机分组侧边栏与分屏终端工作区" width="960" />
</p>

---

## 核心功能

### 多主机终端管理与高效工作区
在一个原生 GPU 加速的桌面工作区中，统一管理本地终端、WSL 发行版、远端 SSH 服务器与串口设备：

- **按主机 / 项目 / Shell 分组管理**：左侧边栏支持按 **主机**、**项目目录**、**Shell** 或平铺方式管理会话，固定标签（Pin）在折叠分组上方保持常驻；每个主机或项目分组分界线右侧提供 `+` 快捷按钮，一键在对应主机或目录打开新终端。
- **内置 SSH 主机管理器**：自动读取 `~/.ssh/config` 别名并与已保存主机合并管理，支持自定义主机别名、系统图标、分组、标签、备注、跳板机与代理、私钥 / SSH Agent / 交互式认证、主机密钥校验、端口转发与一键重连；同时支持原生串口终端（如 `serial:COM3,115200,8N1` 或 `serial:/dev/ttyUSB0,115200,8N1`）。
- **自由分屏与广播输入**：支持拖拽分屏、单窗格缩放、**多窗格同步广播输入**，重启后可自动恢复工作区布局与目录。
- **滚动历史上一条指令常驻（Sticky Scroll）**：当长输出将上一条指令顶出终端顶部视口时，该指令自动常驻固定在最上方一行，点击即可瞬间跳转回该指令位置。
- **全主机/全终端输出快捷操作**：在任意本地、WSL 或远程 SSH 终端（包含多行命令与粘贴的多条命令块）悬停命令输出区域，即可使用并排的「**复制本次输出**」与「**询问 AI**」按钮，一键复制或直接发送到当前 AI 对话中排障分析。
- **全套效率工具**：支持全局下拉快速终端、命令面板、快速跳转（`Ctrl+Shift+O`）、启动器（`Ctrl+K`）、支持分组与批量管理的常用命令库，以及面向自动化的 Runtime Control API（`pebrel ctl`）。

---

### 内置 AI 对话与极速命令补全
在终端身旁直接与云端大模型或本地模型协作，无需频繁切换窗口：

<p align="center">
  <img src="docs/screenshots/ai-chat-sidebar-zh.png" alt="Pebrel 内置 AI 对话侧栏与原生 LaTeX 公式、代码块操作" width="960" />
</p>

- **右侧流式 AI 对话与全屏阅读模式**：支持 OpenAI 兼容、Azure OpenAI、Anthropic 与 Google Gemini 协议的实时 SSE 流式输出，内置持久化本地会话历史（`pebrel_ai_chats.json`）、可搜索的供应商/模型选择器，以及可一键切换的 **全屏模式**（居中宽栏阅读，按 `Esc` 退出）。
- **思考过程折叠与原生 LaTeX 公式排版**：支持四档思考程度（`关闭` / `低` / `中` / `高`），思考过程默认折叠；回复完整支持 Markdown、语法高亮代码块与 **原生 LaTeX 数学公式渲染**（不依赖 WebView）。
- **代码块直连终端与 AI 归类保存**：每个 AI 回复的代码块右上角均提供「**插入到终端**」、「**AI 保存命令**」（自动归类分组并生成命令名称与说明）与「**复制**」（仅复制纯代码内容）。
- **极速非思考内联 AI 命令补全**：与历史命令同款的行内幽灵文本交互，跨供应商显式关闭思考/推理模式以大幅降低延迟，同时按本地 / WSL / SSH 作用域严格隔离上下文并自动脱敏凭据。
- **多供应商统一管理**：内置 OpenAI、Anthropic、Google Gemini、DeepSeek、Qwen、Kimi、Zhipu、Doubao、Xiaomi MiMo、OpenRouter、Ollama、Azure OpenAI 及自定义 OpenAI 兼容接口；API Key 统一存入系统凭据管理器（绝不明文写入配置文件），支持一键「全部启用 / 全部关闭」与逐行「删除」。
- **AI CLI Agent 原生协作**：深度适配 Claude Code、Codex、Gemini CLI、OpenCode 等终端 Agent，支持活动状态徽章、Hook 生命周期通知与原生回答阅读器。

<details>
<summary>展开预览：AI 对话全屏阅读模式</summary>

<p align="center">
  <img src="docs/screenshots/ai-chat-fullscreen-zh.png" alt="Pebrel AI 对话全屏模式" width="960" />
</p>

</details>

---

### 实时系统与 GPU 资源监控
在右侧边栏实时掌握当前终端所在主机的负载状态，切换本机或任意 SSH 远端标签页时自动跟随切换：

<p align="center">
  <img src="docs/screenshots/resource-monitor-zh.png" alt="Pebrel 实时 SSH 资源监控面板：CPU 曲线、内存、交换空间、网络与磁盘" width="960" />
</p>

- **无侵入式本机与远端 SSH 采样**：通过独立的只读后台通道采集本机或远端服务器指标（支持 Linux `/proc` 与 Windows PowerShell/CIM），绝不向交互终端写入任何探测命令。
- **每秒刷新的历史曲线与容量条**：直观展示 **CPU 使用率**（含 60 秒实时趋势折线图）、**内存** 与 **交换空间（Swap）** 占用、**网络上传/下载速率** 及历史曲线，以及各挂载点的 **磁盘空间** 占用。
- **多卡 GPU 独立监控**：内置独立 **GPU** 监控标签页，按设备 UUID 逐卡展示算力利用率曲线、显存占用、温度与功耗。
- **指标分组自由折叠**：支持逐项折叠或点击「全部折叠 / 全部展开」，让窄侧栏聚焦核心指标。

---

### SFTP 远端文件浏览器、内置编辑器与 Git/VCS
无需切换第三方工具，在终端旁直接完成远程文件管理与代码查阅：

<p align="center">
  <img src="docs/screenshots/sftp-file-browser-zh.png" alt="Pebrel 内置 SFTP 远端文件浏览器" width="960" />
</p>

- **内置 SFTP 远端文件浏览器**：自动跟随当前 SSH 会话工作目录，支持远端文件流式预览与 UTF-8 直接编辑、拖拽上传/下载（支持冲突检测与「**跳过未变**」开关）、传输进度与取消，地址栏及文件/文件夹悬停按钮均支持一键「**复制路径**」。
- **本地/WSL 文件树、文档阅读与 Git/SVN**：浏览本地与 WSL 项目目录，内置代码与 Markdown/LaTeX 原生文档阅读器、Git/SVN 变更与提交历史面板，以及三栏可视化合并冲突编辑器。

---

### 端到端加密备份与恢复
安全、便捷地在多台设备之间同步你的终端与主机配置：

- **本地端到端加密**：设置、SSH 主机配置、常用命令与历史记录在本机经 **Argon2id + AES-256-GCM** 加密后再上传。
- **多协议远端存储**：支持 **WebDAV**（含坚果云）、**S3 兼容存储**、**SFTP** 及本地/网络共享目录，也支持导出/导入本地 `.pebrel-backup` 加密归档。
- **定时备份、保留策略与一键还原**：可开启定时自动备份（`1 小时` / `6 小时` / `12 小时` / `每天` / `每周`）、自定义远端历史保留份数（`3` / `5` / `10` / `20` / `50` 份），并支持一键从最新或任意历史远端快照还原。

---

### 主题外观、配置与扩展性
- **多套主题与双侧边栏高斯模糊**：内置多款精选深色/浅色主题（Nord、Nebula、Catppuccin、Mint、Breeze 等），支持「**社区主题**」浏览与安装、主题编辑器、自定义壁纸与严格限定在左右侧边栏边界内的可调高斯模糊（`0–40 px`），以及 GLSL/WGSL 终端背景特效。
- **灵活配置、插件与多语言**：支持可热重载的 **Luau**（`pebrel config init`）与 TOML 配置、本地插件系统（`pebrel plugin`），内置 11 种界面语言（默认跟随系统语言）。

---

## 下载与安装

前往 [GitHub Releases](https://github.com/zyh778/pebrel/releases) 下载适用于 **Windows x64** 与 **Linux x64** 的最新安装包：

| 平台 | 架构 | 安装包 |
| --- | --- | --- |
| Windows 10 1809+ / 11 | x64 | `Pebrel-v*-windows-x64-setup.exe`（安装版）、`.zip`（便携版） |
| Linux（Preview，glibc 2.35+） | x64 | `.AppImage`、`.deb`、`.tar.gz` |

更多系统依赖与旧版迁移说明请参阅 [INSTALL.md](INSTALL.md)。

## 从源码构建

安装 [rust-toolchain.toml](rust-toolchain.toml) 中指定的 Rust 工具链及 [INSTALL.md](INSTALL.md) 所列平台依赖后执行：

```bash
git clone https://github.com/zyh778/pebrel.git
cd pebrel
cargo build --release --locked -p nebula --bin pebrel --features gpui-shell
```

## 特别鸣谢

**特别鸣谢原项目 [Kuddev/pebrel](https://github.com/Kuddev/pebrel)**、原作者 **[@Kuddev](https://github.com/Kuddev)** 以及所有 **[上游贡献者](https://github.com/Kuddev/pebrel/graphs/contributors)**！

`zyh778/pebrel` 基于优秀的开源项目 `Kuddev/pebrel`（原名 Nebula）衍生与定制开发，承袭了原项目扎实的 GPUI 桌面架构、高性能终端核心、SSH/SFTP 传输层、资源与 GPU 监控基础框架、原生数学公式排版引擎、Luau 配置系统以及 Runtime Control API。衷心感谢上游作者与社区的开源贡献与工程沉淀。

项目所使用的第三方组件、字体与许可证声明统一保留在 [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES) 与 [licenses/](licenses/) 目录中。

## 开源协议

本项目基于 [GPL-3.0](LICENSE) 协议开源。
