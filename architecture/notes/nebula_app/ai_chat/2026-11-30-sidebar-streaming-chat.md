# Sidebar streaming AI chat domain and presentation boundary

## Status

Accepted (2026-11-30).

## Context

Users need an integrated sidebar AI conversation workflow supporting custom provider credentials, multi-model selection, configurable reasoning effort (`ThinkingLevel`), persistent conversation history, New Chat creation, live token streaming, and syntax-highlighted Markdown code blocks with one-click raw-code copying. At the same time, `nebula_app/src/gpui_shell/workspace.rs` is under a ratcheted line budget, API secrets must remain outside JSON/settings files, and untrusted Markdown from remote models must not trigger uncontrolled external media fetches.

## Evidence

- [`nebula_app/src/ai_providers.rs`](../../../nebula_app/src/ai_providers.rs) already isolates provider metadata (`pebrel_providers.json`) from OS credential storage (`Pebrel/AI/{id}`) via `Zeroizing<String>`.
- [`nebula_app/src/atomic_file.rs`](../../../nebula_app/src/atomic_file.rs) provides cross-platform sibling-temp atomic replacement and lock files for durable JSON state.
- [`nebula_app/src/gpui_shell/copy_feedback.rs`](../../../nebula_app/src/gpui_shell/copy_feedback.rs) defines the entity-owned 1.5-second generation-guarded `Copy → Check` visual contract.
- [`nebula_app/src/gpui_shell/terminal/answer_reader.rs`](../../../nebula_app/src/gpui_shell/terminal/answer_reader.rs) demonstrates blocking uncontrolled `Image`, `ImageReference`, and `Html` AST nodes before `gpui-component` can fetch external URLs.

## Decision

1. Place UI-neutral conversation types, bounded history storage (`pebrel_ai_chats.json`, capped at 100 sessions and 200 messages per session via `atomic_file::write`), and multi-protocol SSE streaming (`OpenAI`-compatible, `Azure OpenAI`, `Anthropic`, `Google Gemini`) in [`nebula_app/src/ai_chat/`](../../../nebula_app/src/ai_chat/mod.rs).
2. Run blocking `ureq` SSE reads on a dedicated worker thread with `Arc<AtomicBool>` cooperative cancellation and `update_proxy::resolve` proxy routing, bridging incremental `StreamEvent` deltas to GPUI over `futures::channel::mpsc::unbounded`. Automatically retry once without reasoning parameters when an endpoint returns HTTP 400/422 for `ThinkingLevel != Off`.
3. Keep GPUI presentation in [`nebula_app/src/gpui_shell/ai_chat_panel/`](../../../nebula_app/src/gpui_shell/ai_chat_panel/mod.rs) and host the panel inside [`DetailsPanelState`](../../../nebula_app/src/gpui_shell/workspace/details_panel.rs) so `workspace.rs` incurs zero line growth.
4. Stabilize unterminated fenced code blocks in the transient view buffer during streaming, guard untrusted media AST nodes, and attach a hover-revealed 32px overlay Copy button backed by `Entity<CopyFeedback>` that copies raw code without fences or language tags.

## Rejected alternatives

- Adding an async HTTP client crate (`reqwest`/`hyper`): rejected because `ureq` v3 is already in `nebula_app` with `socks-proxy` and `rustls`, and streaming line-by-line SSE over `BufReader` requires zero new dependencies.
- Storing API keys inside `pebrel_ai_chats.json` or `pebrel_providers.json`: rejected because secrets belong exclusively in the OS credential store or transient environment variables.
- Hosting AI chat state directly on `NebulaWorkspace`: rejected because `workspace.rs` is ratcheted and right-sidebar tool routing already belongs to `workspace/details_panel.rs`.

## Consequences

- Provider edits and API key updates in `Settings -> AI Providers` immediately notify the sidebar `AiChatPanel` model picker via `SettingsPaneEvent::Changed`.
- Non-reasoning models work transparently even when the user keeps the default `Medium` thinking level, at the cost of one fast HTTP 400 retry before streaming starts.

## Validation

- Unit tests in [`nebula_app/src/ai_chat/store.rs`](../../../nebula_app/src/ai_chat/store.rs) and [`nebula_app/src/ai_chat/stream.rs`](../../../nebula_app/src/ai_chat/stream.rs) (local mock SSE server covering reasoning tags, HTTP 400 fallback, and mid-stream cancellation).
- GPUI visual interaction tests in [`nebula_app/src/gpui_shell/ai_chat_panel/tests.rs`](../../../nebula_app/src/gpui_shell/ai_chat_panel/tests.rs) verifying thinking selection, live streaming, raw-code clipboard copy, controlled-clock `CopyFeedback` expiry, and session history.

## Supersedes

None.

## Revisit when

- A provider protocol introduces binary framing that cannot be read as line-delimited SSE or JSON.
- Conversation transcripts grow large enough to warrant per-session files instead of a single bounded JSON store.
