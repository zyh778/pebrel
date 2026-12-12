<p align="center">
  <img src="extra/logo/nebula.png" alt="Pebrel アイコン" width="136" height="136" />
</p>

<h1 align="center">Pebrel</h1>

<p align="center">
  <strong>GPU アクセラレーション対応マルチホストターミナル、SSH/SFTP ワークスペース、リアルタイムリソースモニター、内蔵 AI アシスタント。</strong>
</p>

<p align="center">
  Rust と GPUI で構築された Windows (x64) / Linux (x64) 向けネイティブデスクトップアプリ。<br />
  マルチホスト管理・分割ペイン · 内蔵 AI チャット＆高速補完 · リソース＆GPU モニター · SFTP · 暗号化バックアップ
</p>

<p align="center">
  <a href="https://github.com/zyh778/pebrel/releases"><img src="https://img.shields.io/github/v/release/zyh778/pebrel?style=flat-square&color=2f81f7" alt="Release" /></a>
  <a href="https://github.com/zyh778/pebrel/stargazers"><img src="https://img.shields.io/github/stars/zyh778/pebrel?style=flat-square&color=ffd33d&logo=github" alt="Stars" /></a>
  <a href="https://github.com/zyh778/pebrel/commits"><img src="https://img.shields.io/github/last-commit/zyh778/pebrel?style=flat-square&color=3fb950" alt="Last commit" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/zyh778/pebrel?style=flat-square" alt="License" /></a>
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <strong>日本語</strong>
</p>

<p align="center">
  <img src="docs/screenshots/workspace-multi-host-en.png" alt="Pebrel マルチホストサイドバーと分割ターミナル" width="960" />
</p>

---

## 主な機能

### マルチホストターミナル管理とワークスペース
- **ホスト / プロジェクト / シェル別グルーピング**：ローカルシェル、WSL、SSH リモートホスト、シリアル接続をひとつのサイドバーで一元管理。ピン留めタブやグループ境界の `+` ボタンから素早く新規ターミナルを起動できます。
- **内蔵 SSH ホストマネージャー**：`~/.ssh/config` の自動読み込み、ラベル・OS アイコン・グループ・タグ・踏み台・プロキシ・ポートフォワーディング・自動再接続に対応。
- **分割ペイン・ブロードキャスト入力・生産性機能**：ドラッグ可能な分割ペイン、複数ペイン同時入力、直前コマンドを上端に固定する **Sticky Scroll**、全ホスト・全ターミナル対応の出力ホバー操作（**出力コピー**＆**AI に質問**）、保存済みコマンド管理を備えています。

### 内蔵 AI チャットと高速コマンド補完

<p align="center">
  <img src="docs/screenshots/ai-chat-sidebar-en.png" alt="Pebrel 内蔵 AI チャットサイドバー" width="960" />
</p>

- **ストリーミング AI チャット＆全画面モード**：OpenAI 互換・Azure OpenAI・Anthropic・Google Gemini の SSE ストリーミング、ローカル会話履歴（`pebrel_ai_chats.json`）、モデル検索、4 段階の思考レベル（デフォルト折りたたみ）、**全画面表示**（`Esc` で終了）、WebView 不要の **ネイティブ LaTeX 数式レンダリング**に対応。
- **コードブロックの即座アクション**：コピー、ターミナルへの直接挿入、AI による自動分類・命名付きコマンド保存をワンクリックで実行できます。
- **低遅延インライン AI コマンド補完**：プロバイダー側で思考モードを明示的に無効化し、履歴補完と同じ操作感で高速なゴーストテキスト提案を表示します。
- **マルチプロバイダー管理＆AI CLI 連携**：13 種類のプリセット＆カスタムエンドポイント、OS 認証情報ストアによる安全な API キー管理、一括有効/無効・削除、Claude Code / Codex / Gemini CLI / OpenCode などのワークフローに対応。

### リアルタイムシステム＆GPU リソース監視

<p align="center">
  <img src="docs/screenshots/resource-monitor-en.png" alt="Pebrel リアルタイムリソースモニター" width="960" />
</p>

- **ローカル＆リモート SSH の自動追従監視**：フォーカス中のローカルまたはリモート SSH ターミナル（Linux `/proc`・Windows PowerShell/CIM）の **CPU 使用率（60 秒グラフ）**、**メモリ / スワップ**、**ネットワーク送受信速度**、**ディスク使用量** を 1 秒間隔でリアルタイム表示。
- **マルチ GPU モニター**：GPU ごとに UUID 単位で利用率グラフ、VRAM、温度、消費電力を個別監視できます。

### SFTP ファイルブラウザ・エディタ・Git/VCS

<p align="center">
  <img src="docs/screenshots/sftp-file-browser-en.png" alt="Pebrel SFTP リモートファイルブラウザ" width="960" />
</p>

- **内蔵 SFTP ブラウザ**：アクティブな SSH ディレクトリに追従し、ファイルプレビュー、リモート UTF-8 編集、変更なしスキップ対応のアップロード/ダウンロード、ワンクリックのパスコピーに対応。
- **ローカル/WSL ファイルツリー＆Git/SVN**：コード/Markdown 編集、ネイティブ数式ドキュメントリーダー、3 ペインビジュアルマージエディタを内蔵しています。

### エンドツーエンド暗号化バックアップと復元
- **クライアント側暗号化**：設定・SSH ホスト・履歴をローカルで **Argon2id + AES-256-GCM** 暗号化してから、WebDAV・S3 互換・SFTP・ローカルフォルダへ同期。
- **定期自動バックアップ＆世代保持**：自動実行間隔（1h / 6h / 12h / 毎日 / 毎週）と保持世代数（3 / 5 / 10 / 20 / 50）を設定し、リモートスナップショットからワンクリック復元が可能です。

## インストール

[GitHub Releases](https://github.com/zyh778/pebrel/releases) から **Windows x64** / **Linux x64** 向けバイナリをダウンロードしてください。ソースからのビルド手順は [INSTALL.md](INSTALL.md) を参照してください。

```bash
git clone https://github.com/zyh778/pebrel.git
cd pebrel
cargo build --release --locked -p nebula --bin pebrel --features gpui-shell
```

## 特別な謝辞（Special Thanks）

**オリジナルプロジェクト [Kuddev/pebrel](https://github.com/Kuddev/pebrel)**、作者の **[@Kuddev](https://github.com/Kuddev)** 氏、およびすべての **[アップストリーム貢献者](https://github.com/Kuddev/pebrel/graphs/contributors)** の皆様に心より感謝申し上げます。

`zyh778/pebrel` は `Kuddev/pebrel`（旧称 Nebula）をベースにフォーク・発展させたプロジェクトであり、GPUI デスクトップ基盤、ターミナルコア、SSH/SFTP エンジン、リソース＆GPU 監視フレームワーク、ネイティブ数式レンダラー、Luau 設定、Runtime Control API といった卓越した基盤の上に成り立っています。

サードパーティライブラリおよびフォントの著作権・ライセンス表記は [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES) と [licenses/](licenses/) に記載されています。

## ライセンス

[GPL-3.0](LICENSE)
