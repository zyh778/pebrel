<p align="center">
  <img src="extra/logo/nebula.png" alt="Pebrel icon" width="136" height="136" />
</p>

<h1 align="center">Pebrel</h1>

<p align="center">
  <strong>Pebrel (formerly Nebula) — a GPU-accelerated multi-host terminal, SSH/SFTP workspace, real-time resource monitor, and integrated AI assistant.</strong>
</p>

<p align="center">
  Built with Rust and GPUI for Windows (x64) and Linux (x64).<br />
  Multi-Host Terminals &amp; Splits · Integrated AI Chat &amp; Fast Completion · Live Resource &amp; GPU Monitor · SFTP · Encrypted Backup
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
  <img src="docs/screenshots/workspace-multi-host-en.png" alt="Pebrel multi-host grouped sidebar and split terminal workspace" width="960" />
</p>

---

## Core Features

### Multi-Host Terminal Management & Workspace
Manage local shells, WSL distributions, remote SSH servers, and serial devices in one GPU-accelerated native desktop workspace:

- **Host, Project & Shell Grouping**: Organize tabs in the sidebar **By Host**, **By Project**, **By Shell**, or in a flat list, with pinned tabs kept visible above collapsed groups. Click the `+` button on any host or project group divider to open a new session directly in that target.
- **Built-in SSH Host Manager**: Automatically imports `~/.ssh/config` aliases alongside saved host profiles with custom labels, OS icons, groups, tags, notes, jump hosts, proxies, private keys, SSH agent / interactive authentication, host-key verification, port forwarding, and one-key reconnect. Also supports native serial sessions (`serial:COM3,115200,8N1` or `serial:/dev/ttyUSB0,115200,8N1`).
- **Draggable Splits & Broadcast Input**: Split terminals horizontally or vertically, zoom individual panes, broadcast keystrokes simultaneously across split panes, and restore saved layouts and working directories across restarts.
- **Terminal Sticky Scroll**: When long output scrolls the previous command above the top edge of the viewport, that command stays pinned at the top row—click it to jump straight back.
- **Universal Output Hover Actions**: Hover over any command output on local, WSL, or SSH terminals (including multi-line commands and pasted command blocks) to **Copy Output** or click **Ask AI** side-by-side to send the command and output directly into your active AI conversation.
- **Productivity Tools**: Quick Terminal dropdown, searchable Command Palette, Quick Jump (`Ctrl+Shift+O`), Shell/Host Launcher (`Ctrl+K`), Saved Commands library with folders and batch management, and Runtime Control API (`pebrel ctl`).

---

### Integrated AI Chat & Fast Command Completion
Work with frontier and local LLMs right beside your terminal—without context switching:

<p align="center">
  <img src="docs/screenshots/ai-chat-sidebar-en.png" alt="Pebrel integrated AI Chat sidebar with native LaTeX math and code actions" width="960" />
</p>

- **Streaming AI Chat Sidebar & Fullscreen Mode**: Real-time SSE streaming across OpenAI-compatible, Azure OpenAI, Anthropic, and Google Gemini protocols, with persistent local conversation history (`pebrel_ai_chats.json`), searchable provider/model picker, and a **Fullscreen Mode** toggle (`Esc` to exit) for wide centered reading.
- **Collapsible Reasoning & Native LaTeX Rendering**: Configure four thinking levels (`Off`, `Low`, `Medium`, `High`) with reasoning blocks collapsed by default. Responses render rich Markdown, syntax-highlighted code blocks, and **native LaTeX math formulas** without WebView overhead.
- **Direct Terminal & Command Actions**: Every AI code block provides one-click **Insert to Terminal**, **AI Save Command** (auto-categorizing into Saved Commands with AI-generated name and description), and **Copy** (raw code only).
- **Fast Non-Thinking Inline AI Completion**: Low-latency inline ghost-text command suggestions in the terminal prompt matching history-suggestion ergonomics, explicitly disabling thinking/reasoning mode across providers while isolating per-host history and redacting sensitive credentials.
- **Multi-Provider Management**: Built-in presets for OpenAI, Anthropic, Google Gemini, DeepSeek, Qwen, Kimi, Zhipu, Doubao, Xiaomi MiMo, OpenRouter, Ollama, Azure OpenAI, and custom OpenAI-compatible endpoints. API keys are stored in the OS credential manager (never written in plaintext to config files), with one-click **Enable All / Disable All** and per-row **Delete**.
- **AI CLI Agent Integration**: First-class detection, lifecycle hooks, activity badges, notifications, and native Answer Reader for Claude Code, Codex, Gemini CLI, OpenCode, and other terminal agents.

<details>
<summary>Preview: AI Chat Fullscreen Reading Mode</summary>

<p align="center">
  <img src="docs/screenshots/ai-chat-fullscreen-en.png" alt="Pebrel AI Chat fullscreen reading mode" width="960" />
</p>

</details>

---

### Real-Time System & GPU Resource Monitoring
Inspect live machine health directly inside the right sidebar—automatically following whichever local or remote SSH terminal is focused:

<p align="center">
  <img src="docs/screenshots/resource-monitor-en.png" alt="Pebrel real-time SSH resource monitor showing CPU sparkline, memory, swap, network, and disk usage" width="960" />
</p>

- **Zero-Intrusion Local & Remote SSH Telemetry**: Samples local machines and remote SSH hosts (Linux `/proc` and Windows PowerShell/CIM) over an isolated read-only background channel, never injecting commands into your interactive terminal.
- **Live 1s Sparklines & Capacity Bars**: Displays real-time **CPU utilization** with a 60-sample history curve, **Memory** and **Swap** usage bars, **Network Upload/Download** throughput and history, and mounted **Disk** capacities.
- **Per-Device GPU Monitoring**: Dedicated **GPU** monitor tab tracks multi-GPU nodes individually by device UUID—showing per-card utilization sparklines, VRAM usage, temperature, and power draw.
- **Collapsible Metric Sections**: Fold individual sections or use **Collapse all / Expand all** to keep only the counters you care about in view.

---

### SFTP Remote File Browser, Editor & Git/VCS
Manage remote and local files alongside your terminals without opening a separate client:

<p align="center">
  <img src="docs/screenshots/sftp-file-browser-en.png" alt="Pebrel built-in SFTP remote file browser" width="960" />
</p>

- **Native SFTP Browser**: Automatically tracks the active SSH session directory, supporting streaming previews, remote UTF-8 file editing, drag-and-drop uploads/downloads with conflict detection and **Skip unchanged** mode, transfer progress/cancellation, and one-click **Copy Path** from both the address bar and file/folder actions.
- **Local & WSL File Tree, Built-in Editor & Git/SVN**: Browse local and WSL directories, edit code or preview Markdown/LaTeX documents natively, review Git/SVN changes and history, and resolve conflicts in the built-in 3-way visual Merge Editor.

---

### End-to-End Encrypted Backup & Restore
Keep your workspace configuration safely synchronized across machines:

- **Client-Side Encryption**: Settings, SSH hosts, saved commands, and history are encrypted locally with **Argon2id + AES-256-GCM** before leaving your machine.
- **Flexible Remote Targets**: Sync to **WebDAV** (including Nutstore / Jianguoyun), **S3-compatible** object storage, **SFTP**, or local/network folders, or import/export local `.pebrel-backup` archives.
- **Scheduled Backup & Retention Policy**: Enable automatic periodic backups (`1h`, `6h`, `12h`, `Daily`, `Weekly`), configure snapshot retention counts (`3`, `5`, `10`, `20`, `50`), and restore from the latest or any historical remote snapshot in one click.

---

### Themes, Visual Polish & Extensibility
- **Themes & Dual-Sidebar Frosted Blur**: Ships with curated dark and light themes (including Nord, Nebula, Catppuccin, Mint, Breeze, and more), a **Community Themes** browser, built-in Theme Editor, wallpaper backgrounds with adjustable dual-sidebar Gaussian blur (`0–40 px`, clamped strictly to sidebar boundaries), and GLSL/WGSL background effects.
- **Configuration, Plugins & Localization**: Supports hot-reloading **Luau** (`pebrel config init`) and TOML configuration, local plugins (`pebrel plugin`), and 11 interface languages (following your system language by default).

---

## Installation

Download the latest prebuilt binaries for **Windows x64** and **Linux x64** from [GitHub Releases](https://github.com/zyh778/pebrel/releases):

| Platform | Architecture | Packages |
| --- | --- | --- |
| Windows 10 1809+ / 11 | x64 | `Pebrel-v*-windows-x64-setup.exe` (installer), `.zip` (portable) |
| Linux (Preview, glibc 2.35+) | x64 | `.AppImage`, `.deb`, `.tar.gz` |

For detailed platform prerequisites and legacy upgrade notes, see [INSTALL.md](INSTALL.md).

## Building from Source

Install the pinned Rust toolchain declared in [rust-toolchain.toml](rust-toolchain.toml) and platform dependencies from [INSTALL.md](INSTALL.md), then run:

```bash
git clone https://github.com/zyh778/pebrel.git
cd pebrel
cargo build --release --locked -p nebula --bin pebrel --features gpui-shell
```

## Special Thanks & Acknowledgments

**Special thanks to the original Pebrel project ([Kuddev/pebrel](https://github.com/Kuddev/pebrel))**, created by **[@Kuddev](https://github.com/Kuddev)** and all **[upstream contributors](https://github.com/Kuddev/pebrel/graphs/contributors)**!

`zyh778/pebrel` is forked from and built upon the outstanding foundation of `Kuddev/pebrel`—including its GPUI desktop architecture, terminal emulation core, SSH/SFTP stack, resource/GPU monitoring framework, native scientific/LaTeX renderer, Luau configuration, and Runtime Control API. We deeply appreciate the upstream team's engineering craftsmanship and open-source spirit.

Third-party libraries, fonts, and license attributions are preserved in [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES) and [licenses/](licenses/).

## License

Licensed under [GPL-3.0](LICENSE).
