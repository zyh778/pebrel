# Asynchronous AI command prediction in terminal completion

## Status

Accepted (2026-11-30).

## Context

Users typing commands at the main terminal prompt want AI-powered predictive completion alongside deterministic history, path, Git, and workspace script completion. Network latency (hundreds of milliseconds) and privacy/scope constraints mean AI prediction must never block keystrokes, leak credentials, or mix host filesystem data into WSL/SSH panes.

## Evidence

- [`architecture/notes/nebula_app/completion/2026-09-30-request-boundary.md`](2026-09-30-request-boundary.md) and [`architecture/notes/nebula_app/gpui_shell/terminal/view/2026-10-07-completion-query-ownership.md`](../gpui_shell/terminal/view/2026-10-07-completion-query-ownership.md) establish that `completion::Session` owns source selection and caches while `TerminalView` owns async task lifetimes and staleness validation.
- [`nebula_app/src/ai_assistant.rs`](../../../nebula_app/src/ai_assistant.rs) provides `redact_secrets` for scrubbing 40+ character tokens before outbound AI requests.
- `nebula_settings/src/lib.rs` was within 45 lines of the 2,000-line ceiling and `nebula_app/src/gpui_shell/terminal/element.rs` was within 52 lines, requiring cohesive submodule extraction (`nebula_settings/src/completion.rs` and `terminal/element/completion_popup.rs`) rather than growing monolith files.

## Decision

1. Persist the user toggle as `ai_completion` (default `true`) in [`nebula_settings/src/completion.rs`](../../../nebula_settings/src/completion.rs) with zero production dependencies, hot-applied to open panes via `Settings` and `TerminalView::apply_settings`.
2. Build self-contained prediction snapshots in [`nebula_app/src/completion/ai.rs`](../../../nebula_app/src/completion/ai.rs) (`Session::ai_request`): require cursor at end-of-line, reject credential-bearing command lines (`looks_sensitive_input`), redact long tokens in both the typed prefix and environment-scoped `NebulaHistory::recent` entries, and cache results per pane until `Session::invalidate()` runs on command submission.
3. Schedule AI prediction in [`nebula_app/src/gpui_shell/terminal/view/ai_completion.rs`](../../../nebula_app/src/gpui_shell/terminal/view/ai_completion.rs) behind a 280 ms trailing-edge debounce (`ai_suggestion_task: Option<suggest::Pending>`). Dropping or replacing the task cancels both the timer and the in-flight HTTP stream.
4. Apply returned `NebulaCompletionKind::Ai` candidates only when the full `QueryContext` still matches: fill inline ghost text only when deterministic local completion produced no hint, and append deduplicated `AI`-tagged rows in popup mode without stealing `completion_selected` or executing commands.

## Rejected alternatives

- Running AI HTTP calls inside `completion::Request::calculate`: rejected because `calculate` drives immediate local history/path completion on every keystroke; coupling network I/O into it would delay local suggestions by hundreds of milliseconds.
- Sending raw terminal scrollback or host directory listings in prediction prompts: rejected to preserve strict WSL/SSH environment isolation and avoid leaking terminal output on routine typing.

## Consequences

- Deterministic local completion remains instantaneous and authoritative for inline ghost text; AI predictions seamlessly fill gaps for novel flag combinations and appear as `AI`-tagged popup choices.
- Disabling `AI command prediction` in `Settings -> Terminal` immediately cancels any in-flight prediction task.

## Validation

- Unit and mock-SSE tests in [`nebula_app/src/completion/ai.rs`](../../../nebula_app/src/completion/ai.rs) verifying secret-line rejection, token redaction, fence/prompt sanitization, and per-pane cache hits.
- Settings round-trip and reset coverage in [`nebula_settings/src/completion.rs`](../../../nebula_settings/src/completion.rs) and [`nebula_settings/src/reset.rs`](../../../nebula_settings/src/reset.rs).

## Supersedes

None.

## Revisit when

- Native mid-line cursor editing (`cursor < line.len()`) gains suffix-aware prompt framing with verified shell token boundaries.
