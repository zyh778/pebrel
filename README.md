<p align="center">
  <img src="extra/logo/nebula.png" alt="Pebrel icon" width="136" height="136" />
</p>

<h1 align="center">Pebrel</h1>

<p align="center">
  <strong>Pebrel (formerly Nebula) — a GPU-accelerated terminal, SSH/SFTP workspace, and integrated AI assistant.</strong>
</p>

<p align="center">
  Built with Rust and GPUI for Windows (x64) and Linux (x64).<br />
  Split terminals · SSH &amp; SFTP · WSL · AI Chat &amp; Fast Command Completion · Encrypted Remote Backup
</p>

<p align="center">
  <a href="https://github.com/zyh778/pebrel/releases"><img src="https://img.shields.io/github/v/release/zyh778/pebrel?style=flat-square&color=2f81f7" alt="Release" /></a>
  <a href="https://github.com/zyh778/pebrel/stargazers"><img src="https://img.shields.io/github/stars/zyh778/pebrel?style=flat-square&color=ffd33d&logo=github" alt="Stars" /></a>
  <a href="https://github.com/zyh778/pebrel/commits"><img src="https://img.shields.io/github/last-commit/zyh778/pebrel?style=flat-square&color=3fb950" alt="Last commit" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/zyh778/pebrel?style=flat-square" alt="License" /></a>
</p>

<p align="center">
  <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.ja.md">日本語</a>
</p>

<p align="center">
  <img src="docs/screenshots/nebula-top-tabs.png" alt="Terminal tabs in Pebrel" width="960" />
</p>

## Key Features

### Terminal & Productivity
- **GPU-Accelerated Rendering**: Powered by Rust and GPUI with smooth scrolling, custom themes, fonts, and adjustable dual-sidebar frosted glass blur strictly clamped to each sidebar boundary.
- **Tabs, Splits & Grouped Sidebar**: Organize local, WSL, and SSH sessions by host or project directory, with quick `+` buttons on group dividers to open a new terminal in the corresponding host or project.
- **Terminal Sticky Scroll**: When long command output pushes the previous command prompt off the top of the viewport, the command stays pinned at the top row—click it to jump straight back to that command.
- **Universal Output Actions**: Hover over any command output on any local, WSL, or SSH host to **Copy Output** or click **Ask AI** (side-by-side) to send the command and output straight into the current AI conversation.

### Integrated AI Workspace
- **Multi-Provider AI Sidebar**: Supports OpenAI, Anthropic, Google Gemini, DeepSeek, Qwen, Kimi, Zhipu, Doubao, Xiaomi MiMo, OpenRouter, Ollama, Azure OpenAI, and custom OpenAI-compatible endpoints. All providers start disabled by default, with one-click Enable All / Disable All and per-row Delete controls.
- **Fast Non-Thinking AI Command Completion**: Inline ghost-text AI command suggestions consistent with history-based autosuggestions, explicitly disabling thinking/reasoning mode across providers for low-latency completions.
- **Collapsible Reasoning & Code Actions**: AI thinking blocks stay collapsed by default; code blocks include one-click Copy, Insert to Terminal, and AI Save Command (auto-categorizing and naming snippets).
- **AI CLI Integration**: First-class workspace support for Claude Code, Codex, Gemini CLI, OpenCode, and other terminal agents.

### SSH, SFTP & WSL
- **Built-in SSH & SFTP Browser**: Connect to remote hosts, browse remote files, upload/download with skip-unchanged support, and copy remote paths directly from both the address bar and file/folder action buttons.
- **Local & WSL File Tree**: Browse local and WSL project directories with one-click path copy and quick terminal launch.

### Encrypted Backup & Restore
- **Client-Side Encryption**: Encrypts settings, SSH hosts, and history locally (Argon2id + AES-256-GCM) before uploading to WebDAV (including Nutstore/Jianguoyun), S3-compatible storage, SFTP, or local/network folders.
- **Scheduled Backup & Retention Policy**: Configure automatic periodic backups (`1h`, `6h`, `12h`, `Daily`, `Weekly`) and customizable archive retention counts (`3`, `5`, `10`, `20`, `50`).
- **One-Click Remote Restore**: Restore directly from the latest or any historical remote snapshot, or import/export local `.pebrel-backup` files.

## Installation

Download the latest prebuilt binaries for **Windows x64** and **Linux x64** from [GitHub Releases](https://github.com/zyh778/pebrel/releases):

- **Windows x64**: `Pebrel-v*-windows-x64-setup.exe` (installer) or `.zip` (portable)
- **Linux x64**: `.AppImage`, `.deb`, or `.tar.gz`

For building from source and detailed platform instructions, see [INSTALL.md](INSTALL.md).

## Building from Source

```bash
git clone https://github.com/zyh778/pebrel.git
cd pebrel
cargo build --release
```

## License

Licensed under [GPL-3.0](LICENSE).
