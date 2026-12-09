<p align="center">
  <img src="extra/logo/nebula.png" alt="Pebrel 图标" width="136" height="136" />
</p>

<h1 align="center">Pebrel</h1>

<p align="center">
  <strong>GPU 加速终端、SSH/SFTP 工作区与内置 AI 助手。</strong>
</p>

<p align="center">
  基于 Rust 与 GPUI 构建，支持 Windows (x64) 与 Linux (x64)。<br />
  分屏终端 · SSH 与 SFTP · WSL · AI 对话与极速命令补全 · 端到端加密定时备份
</p>

<p align="center">
  <a href="https://github.com/zyh778/pebrel/releases"><img src="https://img.shields.io/github/v/release/zyh778/pebrel?style=flat-square&color=2f81f7" alt="最新版本" /></a>
  <a href="https://github.com/zyh778/pebrel/stargazers"><img src="https://img.shields.io/github/stars/zyh778/pebrel?style=flat-square&color=ffd33d&logo=github" alt="Stars" /></a>
  <a href="https://github.com/zyh778/pebrel/commits"><img src="https://img.shields.io/github/last-commit/zyh778/pebrel?style=flat-square&color=3fb950" alt="最近提交" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/zyh778/pebrel?style=flat-square" alt="许可证" /></a>
</p>

<p align="center">
  <a href="README.md">English</a> · <strong>简体中文</strong> · <a href="README.ja.md">日本語</a>
</p>

<p align="center">
  <img src="docs/screenshots/nebula-top-tabs.png" alt="Pebrel 终端界面" width="960" />
</p>

## 核心特性

### 终端与效率增强
- **GPU 加速渲染**：基于 Rust 与 GPUI，支持丝滑滚动、自定义主题/字体，以及严格限定在左右侧边栏边界内的双侧边栏高斯模糊效果。
- **标签、分屏与分组侧边栏**：支持按主机或项目目录分组管理本地、WSL 和 SSH 会话，分组分界线右侧提供 `+` 按钮一键新建对应主机或目录的终端。
- **滚动历史上一条指令常驻（Sticky Scroll）**：当长输出将上一条指令顶出终端顶部视口时，该指令自动常驻固定在最上方一行，点击即可立即跳转回该指令位置。
- **全主机/全终端输出快捷操作**：在任意本地、WSL 或远程 SSH 终端悬停命令输出区域，均可使用并列一行的「复制本次输出」与「询问 AI」按钮，一键复制或直接发送到当前 AI 对话中进行分析。

### 内置 AI 工作区
- **多供应商管理**：支持 OpenAI、Anthropic、Google Gemini、DeepSeek、Qwen、Kimi、Zhipu、Doubao、Xiaomi MiMo、OpenRouter、Ollama、Azure OpenAI 及自定义 OpenAI 兼容接口；默认全部关闭，支持一键「全部启用 / 全部关闭」及单行「删除」按钮。
- **极速非思考 AI 命令补全**：补全交互与格式与历史命令建议保持一致（行内幽灵文本），并在各供应商请求中显式关闭思考模式以降低延迟。
- **思考折叠与代码块操作**：AI 思考过程默认折叠；代码块提供复制、插入到终端、AI 智能归类保存命令等快捷操作。
- **AI CLI 协作**：原生兼容 Claude Code、Codex、Gemini CLI、OpenCode 等终端 Agent 工作流。

### SSH、SFTP 与 WSL
- **内置 SSH 与 SFTP 文件浏览器**：支持远端文件浏览、上传/下载（支持跳过未变更文件），地址栏及远端文件/文件夹悬停按钮均支持一键「复制路径」。
- **本地与 WSL 文件树**：快速浏览项目目录、一键复制路径及在目标目录打开终端。

### 端到端加密备份与恢复
- **本地加密后同步**：设置、SSH 主机与历史记录在本机经 Argon2id + AES-256-GCM 加密后推送至 WebDAV（含坚果云）、S3 兼容存储、SFTP 或本地/网络目录。
- **定时备份与保留份数**：支持开启定时自动备份（1 小时 / 6 小时 / 12 小时 / 每天 / 每周）及自定义远端历史保留份数（3 / 5 / 10 / 20 / 50 份）。
- **远端一键还原**：支持直接从远端最新或任意历史快照还原配置，也支持导入/导出本地 `.pebrel-backup` 归档。

## 下载与安装

前往 [GitHub Releases](https://github.com/zyh778/pebrel/releases) 下载适用于 **Windows x64** 与 **Linux x64** 的最新安装包：

- **Windows x64**：`Pebrel-v*-windows-x64-setup.exe`（安装版）或 `.zip`（便携版）
- **Linux x64**：`.AppImage`、`.deb` 或 `.tar.gz`

更多安装与源码编译细节请参阅 [INSTALL.md](INSTALL.md)。

## 从源码构建

```bash
git clone https://github.com/zyh778/pebrel.git
cd pebrel
cargo build --release
```

## 开源协议

本项目基于 [GPL-3.0](LICENSE) 协议开源。
