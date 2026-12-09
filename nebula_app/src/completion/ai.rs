//! Asynchronous AI command prediction for terminal prompt input.
//!
//! Strictly isolated from deterministic local completion:
//! - Never reads host filesystem paths for WSL or SSH sessions.
//! - Skips sensitive credential-bearing lines and redacts long tokens before
//!   constructing prompts.
//! - Uses a bounded per-pane LRU cache invalidated on command submission.
//! - Produces insert-only [`NebulaCompletionItem`] candidates (`NebulaCompletionKind::Ai`)
//!   that require explicit user acceptance and never execute commands.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::ai_assistant::redact_secrets;
use crate::ai_chat::model::{ChatRole, ThinkingLevel, preferred_provider_and_model};
use crate::ai_chat::stream::{ChatStreamRequest, ChatTurnMessage, complete_once};
use crate::ai_providers::{AiProvider, ProviderStore, is_provider_configured};
use crate::display::{NebulaCompletionItem, NebulaCompletionKind, SuggestEnv};

const MAX_CACHE_ENTRIES: usize = 32;
const MAX_CANDIDATES: usize = 3;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(4);

const SYSTEM_PROMPT: &str = "You autocomplete a single shell command inline like shell history autosuggestion. \
Given the shell environment, working directory, recent commands, and the exact partial command typed so far, \
reply immediately with ONLY ONE complete single-line shell command that strictly starts with the exact typed prefix. \
Do NOT think step by step, do NOT output markdown fences, backticks, numbering, quotes, or explanations. \
If no safe or sensible completion exists, output nothing.";

#[derive(Debug, Default)]
pub(crate) struct Cache {
    entries: Mutex<VecDeque<(String, Vec<NebulaCompletionItem>)>>,
}

impl Cache {
    pub(crate) fn invalidate(&self) {
        self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    }

    fn get(&self, key: &str) -> Option<Vec<NebulaCompletionItem>> {
        let guard = self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    fn put(&self, key: String, items: Vec<NebulaCompletionItem>) {
        let mut guard = self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(pos) = guard.iter().position(|(k, _)| k == &key) {
            guard.remove(pos);
        }
        guard.push_front((key, items));
        while guard.len() > MAX_CACHE_ENTRIES {
            guard.pop_back();
        }
    }
}

pub(crate) struct AiPredictionRequest {
    cache: Arc<Cache>,
    cache_key: String,
    provider: AiProvider,
    model: String,
    line: String,
    env_label: String,
    shell_dialect: String,
    cwd: String,
    recent_commands: Vec<String>,
}

pub fn looks_sensitive_input(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    const SENSITIVE_PATTERNS: &[&str] = &[
        "password",
        "passwd",
        "secret",
        "api_key",
        "apikey",
        "private_key",
        "access_token",
        "auth_token",
        "bearer ",
        "authorization:",
        "aws_secret",
        "openai_api_key",
        "anthropic_api_key",
    ];
    SENSITIVE_PATTERNS.iter().any(|needle| lower.contains(needle))
}

fn environment_descriptor(env: &SuggestEnv) -> String {
    match env {
        SuggestEnv::Local => format!("local ({})", std::env::consts::OS),
        SuggestEnv::Wsl { distro } if distro.is_empty() => "wsl (linux)".to_owned(),
        SuggestEnv::Wsl { distro } => format!("wsl:{distro} (linux)"),
        SuggestEnv::Ssh { destination } => format!("ssh ({})", redact_secrets(destination)),
        SuggestEnv::Shell { scope } => format!("shell ({})", redact_secrets(&format!("{scope:?}"))),
    }
}

impl AiPredictionRequest {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build(
        cache: Arc<Cache>,
        provider_store: &ProviderStore,
        cwd: &str,
        env: &SuggestEnv,
        shell_dialect: String,
        line: &str,
        cursor: usize,
        recent_history: Vec<String>,
    ) -> Option<Self> {
        if cursor != line.len()
            || line.trim().chars().count() < 2
            || line.contains(['\n', '\r'])
            || looks_sensitive_input(line)
        {
            return None;
        }
        let (provider, model) = preferred_provider_and_model(provider_store)?;
        if !is_provider_configured(&provider) || model.trim().is_empty() {
            return None;
        }
        let env_label = environment_descriptor(env);
        let cache_key = format!("{}\0{}\0{}\0{}\0{}", provider.id, model, env_label, cwd, line);
        let recent_commands = recent_history
            .into_iter()
            .filter(|cmd| !looks_sensitive_input(cmd))
            .take(5)
            .map(|cmd| redact_secrets(&cmd))
            .collect();
        Some(Self {
            cache,
            cache_key,
            provider,
            model,
            line: line.to_owned(),
            env_label,
            shell_dialect,
            cwd: redact_secrets(cwd),
            recent_commands,
        })
    }

    pub(crate) fn predict(&self, cancellation: &super::Cancellation) -> Vec<NebulaCompletionItem> {
        if cancellation.is_cancelled() {
            return Vec::new();
        }
        if let Some(cached) = self.cache.get(&self.cache_key) {
            return cached;
        }
        let history_block = if self.recent_commands.is_empty() {
            "-".to_owned()
        } else {
            self.recent_commands.join("\n")
        };
        let redacted_prefix = redact_secrets(&self.line);
        let user_prompt = format!(
            "Environment: {}\nShell syntax: {}\nWorking directory: {}\nRecent commands:\n{}\n\nPartial command to complete:\n{}",
            self.env_label,
            self.shell_dialect,
            if self.cwd.trim().is_empty() { "-" } else { &self.cwd },
            history_block,
            redacted_prefix,
        );
        let stream_req = ChatStreamRequest {
            provider: self.provider.clone(),
            model: self.model.clone(),
            thinking: ThinkingLevel::Off,
            system_prompt: Some(SYSTEM_PROMPT.to_owned()),
            messages: vec![ChatTurnMessage { role: ChatRole::User, content: user_prompt }],
            max_tokens: Some(48),
            temperature: Some(0.0),
            timeout: REQUEST_TIMEOUT,
        };
        let Ok(raw) = complete_once(&stream_req, cancellation.as_atomic()) else {
            return Vec::new();
        };
        if cancellation.is_cancelled() {
            return Vec::new();
        }
        let items = parse_prediction_candidates(&self.line, &raw);
        self.cache.put(self.cache_key.clone(), items.clone());
        items
    }
}

pub fn parse_prediction_candidates(prefix: &str, raw_response: &str) -> Vec<NebulaCompletionItem> {
    let mut items = Vec::new();
    if prefix.is_empty() {
        return items;
    }
    for raw_line in raw_response.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            continue;
        }
        let unquoted =
            trimmed.strip_prefix('`').and_then(|s| s.strip_suffix('`')).unwrap_or(trimmed);
        let candidate_line =
            unquoted.strip_prefix("$ ").or_else(|| unquoted.strip_prefix("❯ ")).unwrap_or(unquoted);
        if candidate_line.chars().any(char::is_control) || candidate_line.len() > 240 {
            continue;
        }
        let (full, suffix) = if let Some(rest) = candidate_line.strip_prefix(prefix) {
            if rest.trim().is_empty() {
                continue;
            }
            (candidate_line.to_owned(), rest.to_owned())
        } else if let Some(rest) = candidate_line.strip_prefix(prefix.trim_start()) {
            if rest.trim().is_empty() {
                continue;
            }
            (format!("{prefix}{rest}"), rest.to_owned())
        } else {
            continue;
        };
        if !items.iter().any(|existing: &NebulaCompletionItem| existing.label == full) {
            items.push(NebulaCompletionItem {
                label: full,
                insert: suffix,
                replace_chars: 0,
                replace_after_chars: 0,
                kind: NebulaCompletionKind::Ai,
            });
            if items.len() >= MAX_CANDIDATES {
                break;
            }
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;

    use super::*;
    use crate::ai_providers::ProviderKind;

    #[test]
    fn sensitive_lines_are_never_eligible_for_remote_prediction() {
        let mut ollama = AiProvider::preset(ProviderKind::Ollama, "ollama");
        ollama.enabled = true;
        let store = ProviderStore {
            active_id: "ollama".into(),
            providers: vec![ollama],
            ..ProviderStore::default()
        };
        let cache = Arc::new(Cache::default());

        for secret_line in [
            "export OPENAI_API_KEY=sk-1234",
            "curl -H 'Authorization: Bearer tok' https://api.example.com",
            "mysql -u root --password=supersecret",
        ] {
            assert!(
                AiPredictionRequest::build(
                    cache.clone(),
                    &store,
                    "/tmp",
                    &SuggestEnv::Local,
                    "posix".into(),
                    secret_line,
                    secret_line.len(),
                    Vec::new(),
                )
                .is_none(),
                "must block sensitive input: {secret_line}"
            );
        }
    }

    #[test]
    fn parser_extracts_clean_suffixes_and_ignores_fences_or_mismatches() {
        let raw =
            "```sh\ngit log --oneline --graph\ngit log -n 10 --stat\necho unrelated\ngit log\n```";
        let items = parse_prediction_candidates("git log", raw);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].label, "git log --oneline --graph");
        assert_eq!(items[0].insert, " --oneline --graph");
        assert_eq!(items[0].kind, NebulaCompletionKind::Ai);
        assert_eq!(items[1].insert, " -n 10 --stat");
    }

    #[test]
    fn end_to_end_prediction_redacts_long_tokens_and_caches_per_session() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut data = Vec::new();
            let mut chunk = [0_u8; 2048];
            let mut expected_total = None;
            loop {
                let n = sock.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&chunk[..n]);
                if expected_total.is_none() {
                    if let Some(header_end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                        let body_start = header_end + 4;
                        let headers = String::from_utf8_lossy(&data[..header_end]);
                        let content_len = headers
                            .lines()
                            .find_map(|line| {
                                let (k, v) = line.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())
                                    .flatten()
                            })
                            .unwrap_or(0);
                        expected_total = Some(body_start + content_len);
                    }
                }
                if let Some(total) = expected_total {
                    if data.len() >= total {
                        break;
                    }
                }
            }
            let req = String::from_utf8_lossy(&data);
            assert!(!req.contains("0123456789abcdef0123456789abcdef0123456789abcdef"));
            assert!(req.contains("[redacted]"), "got: {req}");
            let resp = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream\r\n",
                "Connection: close\r\n\r\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"docker ps --format 'table {{.Names}}'\\ndocker ps -a\"}}]}\n\n",
                "data: [DONE]\n\n"
            );
            sock.write_all(resp.as_bytes()).unwrap();
        });

        let mut ollama = AiProvider::preset(ProviderKind::Ollama, "ollama");
        ollama.base_url = format!("http://{addr}/v1");
        ollama.model = "qwen3".into();
        ollama.enabled = true;
        let store = ProviderStore {
            active_id: "ollama".into(),
            providers: vec![ollama],
            ..ProviderStore::default()
        };
        let cache = Arc::new(Cache::default());

        let req = AiPredictionRequest::build(
            cache.clone(),
            &store,
            "/srv/app",
            &SuggestEnv::Local,
            "posix".into(),
            "docker ps",
            "docker ps".len(),
            vec![
                "curl https://example.com/0123456789abcdef0123456789abcdef0123456789abcdef".into(),
            ],
        )
        .unwrap();

        let cancel = super::super::Cancellation::default();
        let first = req.predict(&cancel);
        server.join().unwrap();
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].insert, " --format 'table {{.Names}}'");

        // Second identical lookup hits the per-pane cache without touching the closed socket.
        let cached = req.predict(&cancel);
        assert_eq!(cached, first);
    }
}
