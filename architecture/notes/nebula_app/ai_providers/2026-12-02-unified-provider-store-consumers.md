# Unified AI provider store across chat, terminal prediction and prompt suggestions

## Status

Implemented locally.

## Context

`Settings -> AI Providers` (`nebula_app/src/ai_providers.rs` and
`nebula_app/src/gpui_shell/settings_pane/providers.rs`) evolved along two paths:

1. Upstream `v2.4.0`–`v2.6.4` added multi-model lists (`models`), subagent/effort
   defaults, CLI configuration export (`codex_config.rs` / Claude), and empty-input
   next-message prompt suggestions (`nebula_app/src/prompt_suggestions.rs`).
2. Local `v2.3.0` added right-sidebar streaming AI chat (`nebula_app/src/ai_chat/`)
   and terminal inline AI command prediction (`nebula_app/src/completion/ai.rs`).

Splitting provider configuration into separate settings pages or separate JSON
stores would force users to duplicate endpoints and OS keyring credentials.

## Evidence

- [`nebula_app/src/ai_providers.rs`](../../../nebula_app/src/ai_providers.rs) owns
  `ProviderStore` (`pebrel_providers.json`) and OS credential storage (`Pebrel/AI/{id}`).
- [`nebula_app/src/ai_chat/mod.rs`](../../../nebula_app/src/ai_chat/mod.rs) selects
  `(provider_id, model)` pairs from `ProviderStore::available_models()` and resolves
  keys via `ProviderStore::resolve_api_key()`.
- [`nebula_app/src/completion/ai.rs`](../../../nebula_app/src/completion/ai.rs) and
  [`nebula_app/src/prompt_suggestions.rs`](../../../nebula_app/src/prompt_suggestions.rs)
  read the active enabled `ApiProvider` (`store.active_provider()`) and its resolved
  credential on background worker threads.
- [`nebula_app/src/update_proxy.rs`](../../../nebula_app/src/update_proxy.rs) provides
  `pub(crate) fn resolve(...)` with explicit loopback bypass so local test servers
  and local gateways never traverse external proxies.

## Decision

1. Keep a single `Settings -> AI Providers` navigation section (`section 3` in
   [`settings_pane/navigation.rs`](../../../nebula_app/src/gpui_shell/settings_pane/navigation.rs))
   backed by `ProviderStore`.
2. Preserve `ApiProvider.models` alongside `ApiProvider.model` so `available_models()`
   exposes every configured model to the sidebar AI Chat model picker while
   `active_provider()` supplies the primary route and default model to terminal AI
   command prediction and agent prompt suggestions.
3. Emit `SettingsPaneEvent::Changed` from [`settings_pane/providers.rs`](../../../nebula_app/src/gpui_shell/settings_pane/providers.rs)
   whenever a provider is saved, added, deleted, toggled, switched, or updated via
   model discovery so live workspace consumers refresh immediately without restart.

## Rejected alternatives

- Separate provider tables for AI Chat vs. CLI/Agent tools: duplicates endpoints,
  proxy handling, and keyring entries.
- Hiding `Settings -> AI Providers` behind experimental flags: breaks discoverability
  for all three user-facing AI features.

## Consequences

One provider configuration and OS credential entry serves sidebar AI Chat, terminal
AI command prediction, agent prompt suggestions, and explicit CLI export. Outbound
HTTP requests across `ai_providers.rs` and `ai_chat/stream.rs` share `update_proxy::resolve`
error handling and loopback bypass.

## Validation

Unit and GPUI tests in `ai_providers`, `ai_chat`, `ai_chat_panel::tests`,
`completion::ai`, `prompt_suggestions`, and `settings_pane::tests` verify section
navigation, credential isolation, multi-model enumeration, proxy resolution, and
change propagation.

## Supersedes

None. Extends [`2026-10-19-provider-models-and-vector-assets.md`](2026-10-19-provider-models-and-vector-assets.md)
and [`../ai_chat/2026-11-30-sidebar-streaming-chat.md`](../ai_chat/2026-11-30-sidebar-streaming-chat.md).

## Revisit when

Individual AI consumers need independent per-feature provider overrides stored in
`nebula-settings` rather than following the shared `ProviderStore` active route
and per-chat model selection.
