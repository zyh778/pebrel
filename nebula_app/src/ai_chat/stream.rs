//! Multi-protocol streaming AI client (OpenAI-compatible, Azure OpenAI, Anthropic, Gemini).
//!
//! Runs on a background thread using `ureq` with proxy support, OS credential
//! lookup, SSE delta parsing, `<think>...</think>` separation, cooperative
//! cancellation, and automatic HTTP 400 fallback when a model does not accept
//! reasoning/thinking parameters.

use std::io::{self, BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::model::{ChatRole, ThinkingLevel};
use crate::ai_providers::{AiProvider, ProviderKind, resolve_api_key};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatTurnMessage {
    pub role: ChatRole,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct ChatStreamRequest {
    pub provider: AiProvider,
    pub model: String,
    pub thinking: ThinkingLevel,
    pub system_prompt: Option<String>,
    pub messages: Vec<ChatTurnMessage>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
    pub timeout: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    ContentDelta(String),
    ReasoningDelta(String),
    Done,
    Stopped,
    Error(String),
}

pub fn endpoint_url(provider: &AiProvider, model: &str, stream: bool) -> Result<String, String> {
    let base = provider.base_url.trim().trim_end_matches('/');
    if !(base.starts_with("https://") || base.starts_with("http://")) {
        return Err("Invalid API endpoint URL (must start with https:// or http://)".to_owned());
    }
    if provider.full_url {
        return Ok(base.to_owned());
    }
    let trimmed_model = model.trim();
    if trimmed_model.is_empty() {
        return Err("Model name is empty".to_owned());
    }
    Ok(match provider.kind {
        ProviderKind::Anthropic => format!("{base}/messages"),
        ProviderKind::Google => {
            if stream {
                format!("{base}/models/{trimmed_model}:streamGenerateContent?alt=sse")
            } else {
                format!("{base}/models/{trimmed_model}:generateContent")
            }
        },
        ProviderKind::AzureOpenAi => {
            let root = base.strip_suffix("/openai/deployments").unwrap_or(base);
            format!(
                "{root}/openai/deployments/{trimmed_model}/chat/completions?api-version=2024-10-21"
            )
        },
        _ => format!("{base}/chat/completions"),
    })
}

fn build_request_body(request: &ChatStreamRequest, stream: bool, include_thinking: bool) -> Value {
    match request.provider.kind {
        ProviderKind::Anthropic => {
            let messages: Vec<Value> = request
                .messages
                .iter()
                .map(|msg| {
                    let role = match msg.role {
                        ChatRole::User => "user",
                        ChatRole::Assistant => "assistant",
                    };
                    json!({ "role": role, "content": msg.content })
                })
                .collect();
            let thinking_budget =
                if include_thinking { request.thinking.anthropic_budget_tokens() } else { None };
            let base_max = request.max_tokens.unwrap_or(4_096);
            let max_tokens = match thinking_budget {
                Some(budget) => base_max.max(budget.saturating_add(2_048)),
                None => base_max,
            };
            let mut body = json!({
                "model": request.model.trim(),
                "messages": messages,
                "max_tokens": max_tokens,
                "stream": stream,
            });
            if let Some(system) = request.system_prompt.as_deref().filter(|s| !s.trim().is_empty())
            {
                body["system"] = Value::String(system.to_owned());
            }
            if let Some(budget) = thinking_budget {
                body["thinking"] = json!({
                    "type": "enabled",
                    "budget_tokens": budget,
                });
            } else if let Some(temp) = request.temperature {
                body["temperature"] = json!(temp);
            }
            body
        },
        ProviderKind::Google => {
            let contents: Vec<Value> = request
                .messages
                .iter()
                .map(|msg| {
                    let role = match msg.role {
                        ChatRole::User => "user",
                        ChatRole::Assistant => "model",
                    };
                    json!({
                        "role": role,
                        "parts": [{ "text": msg.content }],
                    })
                })
                .collect();
            let mut gen_config = json!({});
            if let Some(max_tokens) = request.max_tokens {
                gen_config["maxOutputTokens"] = json!(max_tokens);
            }
            if let Some(temp) = request.temperature {
                gen_config["temperature"] = json!(temp);
            }
            if include_thinking {
                let budget = request.thinking.gemini_thinking_budget();
                gen_config["thinkingConfig"] = json!({
                    "thinkingBudget": budget,
                    "includeThoughts": budget > 0,
                });
            }
            let mut body = json!({
                "contents": contents,
                "generationConfig": gen_config,
            });
            if let Some(system) = request.system_prompt.as_deref().filter(|s| !s.trim().is_empty())
            {
                body["systemInstruction"] = json!({
                    "parts": [{ "text": system }],
                });
            }
            body
        },
        _ => {
            let mut messages = Vec::with_capacity(request.messages.len() + 1);
            if let Some(system) = request.system_prompt.as_deref().filter(|s| !s.trim().is_empty())
            {
                messages.push(json!({ "role": "system", "content": system }));
            }
            for msg in &request.messages {
                let role = match msg.role {
                    ChatRole::User => "user",
                    ChatRole::Assistant => "assistant",
                };
                messages.push(json!({ "role": role, "content": msg.content }));
            }
            let mut body = json!({
                "model": request.model.trim(),
                "messages": messages,
                "stream": stream,
            });
            if let Some(max_tokens) = request.max_tokens {
                body["max_tokens"] = json!(max_tokens);
            }
            if include_thinking {
                if let Some(effort) = request.thinking.openai_effort() {
                    body["reasoning_effort"] = Value::String(effort.to_owned());
                } else {
                    match request.provider.kind {
                        ProviderKind::Qwen => {
                            body["enable_thinking"] = json!(false);
                        },
                        ProviderKind::Doubao
                        | ProviderKind::Zhipu
                        | ProviderKind::Kimi
                        | ProviderKind::Mimo => {
                            body["thinking"] = json!({ "type": "disabled" });
                        },
                        ProviderKind::Ollama => {
                            body["think"] = json!(false);
                        },
                        ProviderKind::OpenRouter => {
                            body["reasoning"] = json!({ "enabled": false });
                        },
                        ProviderKind::OpenAi | ProviderKind::AzureOpenAi => {
                            body["reasoning_effort"] = json!("none");
                        },
                        _ => {},
                    }
                    if let Some(temp) = request.temperature {
                        body["temperature"] = json!(temp);
                    }
                }
            } else if let Some(temp) = request.temperature {
                body["temperature"] = json!(temp);
            }
            body
        },
    }
}

/// Incremental filter separating leading `<think>...</think>` blocks emitted
/// inside content deltas by reasoning models on OpenAI-compatible servers.
#[derive(Debug, Default)]
struct ThinkTagFilter {
    state: ThinkState,
    buffer: String,
    saw_native_reasoning: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum ThinkState {
    #[default]
    Initial,
    InThink,
    Passthrough,
}

impl ThinkTagFilter {
    fn on_native_reasoning(&mut self) {
        self.saw_native_reasoning = true;
    }

    fn push_content<F>(&mut self, chunk: &str, emit: &mut F)
    where
        F: FnMut(StreamEvent) -> bool,
    {
        if chunk.is_empty() {
            return;
        }
        if self.saw_native_reasoning || self.state == ThinkState::Passthrough {
            self.state = ThinkState::Passthrough;
            let _ = emit(StreamEvent::ContentDelta(chunk.to_owned()));
            return;
        }

        self.buffer.push_str(chunk);
        loop {
            match self.state {
                ThinkState::Initial => {
                    let trimmed = self.buffer.trim_start();
                    if trimmed.is_empty() {
                        return;
                    }
                    if let Some(rest) = trimmed.strip_prefix("<think>") {
                        self.buffer = rest.strip_prefix('\n').unwrap_or(rest).to_owned();
                        self.state = ThinkState::InThink;
                    } else if "<think>".starts_with(trimmed) {
                        return;
                    } else {
                        let out = std::mem::take(&mut self.buffer);
                        self.state = ThinkState::Passthrough;
                        let _ = emit(StreamEvent::ContentDelta(out));
                        return;
                    }
                },
                ThinkState::InThink => {
                    const CLOSE: &str = "</think>";
                    if let Some(pos) = self.buffer.find(CLOSE) {
                        let thought = self.buffer[..pos].to_owned();
                        let after = &self.buffer[pos + CLOSE.len()..];
                        let remainder = after.trim_start_matches(['\r', '\n']).to_owned();
                        self.buffer.clear();
                        self.state = ThinkState::Passthrough;
                        if !thought.is_empty() && !emit(StreamEvent::ReasoningDelta(thought)) {
                            return;
                        }
                        if !remainder.is_empty() {
                            let _ = emit(StreamEvent::ContentDelta(remainder));
                        }
                        return;
                    }
                    // Keep up to `CLOSE.len() - 1` trailing bytes in case `</think>` spans chunks.
                    let safe_keep = CLOSE.len() - 1;
                    if self.buffer.len() > safe_keep {
                        let mut cut = self.buffer.len() - safe_keep;
                        while cut > 0 && !self.buffer.is_char_boundary(cut) {
                            cut -= 1;
                        }
                        if cut > 0 {
                            let thought = self.buffer[..cut].to_owned();
                            self.buffer.drain(..cut);
                            let _ = emit(StreamEvent::ReasoningDelta(thought));
                        }
                    }
                    return;
                },
                ThinkState::Passthrough => return,
            }
        }
    }

    fn finish<F>(&mut self, emit: &mut F)
    where
        F: FnMut(StreamEvent) -> bool,
    {
        if self.buffer.is_empty() {
            return;
        }
        let leftover = std::mem::take(&mut self.buffer);
        match self.state {
            ThinkState::InThink => {
                let _ = emit(StreamEvent::ReasoningDelta(leftover));
            },
            ThinkState::Initial | ThinkState::Passthrough => {
                let _ = emit(StreamEvent::ContentDelta(leftover));
            },
        }
    }
}

fn extract_error_message(status: u16, raw_body: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<Value>(raw_body) {
        if let Some(msg) = parsed
            .pointer("/error/message")
            .and_then(Value::as_str)
            .or_else(|| parsed.get("message").and_then(Value::as_str))
            .or_else(|| parsed.get("detail").and_then(Value::as_str))
        {
            let cleaned: String = msg.chars().take(280).collect();
            if !cleaned.trim().is_empty() {
                return format!("HTTP {status}: {}", cleaned.trim());
            }
        }
    }
    let snippet: String = raw_body.trim().chars().take(180).collect();
    if snippet.is_empty() { format!("HTTP {status}") } else { format!("HTTP {status}: {snippet}") }
}

fn format_transport_error(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => "Request timed out".to_owned(),
        ureq::Error::HostNotFound => "Host not found".to_owned(),
        ureq::Error::ConnectionFailed => "Connection failed".to_owned(),
        ureq::Error::Tls(_) => "TLS handshake failed".to_owned(),
        ureq::Error::Io(io_err) => format!("Network I/O error ({})", io_err.kind()),
        _ => "Network request failed".to_owned(),
    }
}

fn parse_sse_payload<F>(
    kind: ProviderKind,
    payload: &str,
    think_filter: &mut ThinkTagFilter,
    emit: &mut F,
) -> Result<bool, String>
where
    F: FnMut(StreamEvent) -> bool,
{
    if payload == "[DONE]" {
        return Ok(true);
    }
    let Ok(json) = serde_json::from_str::<Value>(payload) else {
        return Ok(false);
    };
    if let Some(err_msg) = json.pointer("/error/message").and_then(Value::as_str) {
        return Err(err_msg.chars().take(280).collect());
    }

    match kind {
        ProviderKind::Anthropic => match json.get("type").and_then(Value::as_str) {
            Some("message_stop") => return Ok(true),
            Some("error") => {
                let msg = json
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("Anthropic stream error");
                return Err(msg.chars().take(280).collect());
            },
            Some("content_block_delta") => {
                if let Some(delta) = json.get("delta") {
                    match delta.get("type").and_then(Value::as_str) {
                        Some("thinking_delta") => {
                            if let Some(thinking) = delta.get("thinking").and_then(Value::as_str) {
                                think_filter.on_native_reasoning();
                                if !thinking.is_empty()
                                    && !emit(StreamEvent::ReasoningDelta(thinking.to_owned()))
                                {
                                    return Ok(true);
                                }
                            }
                        },
                        Some("text_delta") => {
                            if let Some(text) = delta.get("text").and_then(Value::as_str) {
                                think_filter.push_content(text, emit);
                            }
                        },
                        _ => {},
                    }
                }
            },
            _ => {},
        },
        ProviderKind::Google => {
            if let Some(parts) =
                json.pointer("/candidates/0/content/parts").and_then(Value::as_array)
            {
                for part in parts {
                    let is_thought = part.get("thought").and_then(Value::as_bool).unwrap_or(false);
                    if let Some(text) = part.get("text").and_then(Value::as_str) {
                        if is_thought {
                            think_filter.on_native_reasoning();
                            if !text.is_empty()
                                && !emit(StreamEvent::ReasoningDelta(text.to_owned()))
                            {
                                return Ok(true);
                            }
                        } else {
                            think_filter.push_content(text, emit);
                        }
                    }
                }
            }
        },
        _ => {
            if let Some(choice) = json.pointer("/choices/0") {
                if let Some(delta) = choice.get("delta") {
                    if let Some(reasoning) = delta
                        .get("reasoning_content")
                        .and_then(Value::as_str)
                        .or_else(|| delta.get("reasoning").and_then(Value::as_str))
                    {
                        if !reasoning.is_empty() {
                            think_filter.on_native_reasoning();
                            if !emit(StreamEvent::ReasoningDelta(reasoning.to_owned())) {
                                return Ok(true);
                            }
                        }
                    }
                    if let Some(content) = delta.get("content").and_then(Value::as_str) {
                        think_filter.push_content(content, emit);
                    }
                } else if let Some(content) =
                    choice.pointer("/message/content").and_then(Value::as_str)
                {
                    if let Some(reasoning) =
                        choice.pointer("/message/reasoning_content").and_then(Value::as_str)
                    {
                        if !reasoning.is_empty() {
                            think_filter.on_native_reasoning();
                            let _ = emit(StreamEvent::ReasoningDelta(reasoning.to_owned()));
                        }
                    }
                    think_filter.push_content(content, emit);
                }
            }
        },
    }
    Ok(false)
}

fn parse_non_streaming_json<F>(
    kind: ProviderKind,
    raw: &str,
    think_filter: &mut ThinkTagFilter,
    emit: &mut F,
) -> bool
where
    F: FnMut(StreamEvent) -> bool,
{
    let Ok(json) = serde_json::from_str::<Value>(raw) else {
        return false;
    };
    match kind {
        ProviderKind::Anthropic => {
            if let Some(blocks) = json.get("content").and_then(Value::as_array) {
                for block in blocks {
                    match block.get("type").and_then(Value::as_str) {
                        Some("thinking") => {
                            if let Some(thinking) = block.get("thinking").and_then(Value::as_str) {
                                think_filter.on_native_reasoning();
                                let _ = emit(StreamEvent::ReasoningDelta(thinking.to_owned()));
                            }
                        },
                        Some("text") => {
                            if let Some(text) = block.get("text").and_then(Value::as_str) {
                                think_filter.push_content(text, emit);
                            }
                        },
                        _ => {},
                    }
                }
                return true;
            }
            false
        },
        ProviderKind::Google => {
            let _ = parse_sse_payload(kind, raw, think_filter, emit);
            json.get("candidates").is_some()
        },
        _ => {
            let _ = parse_sse_payload(kind, raw, think_filter, emit);
            json.get("choices").is_some()
        },
    }
}

fn send_post(
    agent: &ureq::Agent,
    url: &str,
    kind: ProviderKind,
    key: &str,
    body: &Value,
) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let mut builder = agent.post(url).header("Accept", "text/event-stream, application/json");
    builder = match kind {
        ProviderKind::Anthropic => {
            builder.header("x-api-key", key).header("anthropic-version", "2023-06-01")
        },
        ProviderKind::Google => builder.header("x-goog-api-key", key),
        ProviderKind::AzureOpenAi => builder.header("api-key", key),
        _ if key.is_empty() => builder,
        _ => {
            let bearer = Zeroizing::new(format!("Bearer {key}"));
            builder.header("Authorization", bearer.as_str())
        },
    };
    builder.send_json(body)
}

/// Stream a chat completion synchronously, invoking `on_event` as chunks arrive.
/// Calling threads must run off the UI thread.
pub fn stream_chat<F>(request: &ChatStreamRequest, cancel: &Arc<AtomicBool>, mut on_event: F)
where
    F: FnMut(StreamEvent) -> bool,
{
    if cancel.load(Ordering::Relaxed) {
        let _ = on_event(StreamEvent::Stopped);
        return;
    }

    let url = match endpoint_url(&request.provider, &request.model, true) {
        Ok(url) => url,
        Err(err) => {
            let _ = on_event(StreamEvent::Error(err));
            return;
        },
    };

    let key = match resolve_api_key(&request.provider) {
        Ok(Some(key)) => key,
        Ok(None) => {
            let _ = on_event(StreamEvent::Error(
                "Missing API key for the selected provider".to_owned(),
            ));
            return;
        },
        Err(_) => {
            let _ = on_event(StreamEvent::Error(
                "Failed to read API key from system credential store".to_owned(),
            ));
            return;
        },
    };

    let loopback = url
        .parse::<ureq::http::Uri>()
        .ok()
        .and_then(|uri| uri.host().map(str::to_owned))
        .is_some_and(|host| {
            host.eq_ignore_ascii_case("localhost")
                || host
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
    let proxy = if loopback {
        None
    } else {
        match crate::update_proxy::resolve(&url) {
            Ok(proxy) => proxy,
            Err(err) => {
                let _ = on_event(StreamEvent::Error(format_transport_error(&err)));
                return;
            },
        }
    };
    let config = ureq::config::Config::builder()
        .proxy(proxy)
        .timeout_global(Some(request.timeout))
        .http_status_as_error(false)
        .build();
    let agent: ureq::Agent = config.new_agent();

    let can_fallback_thinking =
        request.thinking != ThinkingLevel::Off || request.provider.kind == ProviderKind::Google;
    let body_primary = build_request_body(request, true, true);
    let mut response = match send_post(&agent, &url, request.provider.kind, &key, &body_primary) {
        Ok(resp) => resp,
        Err(err) => {
            if cancel.load(Ordering::Relaxed) {
                let _ = on_event(StreamEvent::Stopped);
            } else {
                let _ = on_event(StreamEvent::Error(format_transport_error(&err)));
            }
            return;
        },
    };

    if matches!(response.status().as_u16(), 400 | 422)
        && can_fallback_thinking
        && !cancel.load(Ordering::Relaxed)
    {
        let body_fallback = build_request_body(request, true, false);
        if let Ok(retry_resp) = send_post(&agent, &url, request.provider.kind, &key, &body_fallback)
        {
            response = retry_resp;
        }
    }

    let status = response.status().as_u16();
    if !(200..=299).contains(&status) {
        let mut raw_err = String::new();
        let _ = response.into_body().into_reader().take(4_096).read_to_string(&mut raw_err);
        let _ = on_event(StreamEvent::Error(extract_error_message(status, &raw_err)));
        return;
    }

    let mut reader = BufReader::new(response.into_body().into_reader());
    let mut line = String::new();
    let mut non_sse_body = String::new();
    let mut saw_sse_data = false;
    let mut think_filter = ThinkTagFilter::default();

    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = on_event(StreamEvent::Stopped);
            return;
        }
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                if cancel.load(Ordering::Relaxed) {
                    let _ = on_event(StreamEvent::Stopped);
                    return;
                }
                let trimmed = line.trim_end_matches(['\r', '\n']);
                if let Some(rest) = trimmed.strip_prefix("data:") {
                    saw_sse_data = true;
                    let payload = rest.strip_prefix(' ').unwrap_or(rest).trim();
                    if payload.is_empty() {
                        continue;
                    }
                    match parse_sse_payload(
                        request.provider.kind,
                        payload,
                        &mut think_filter,
                        &mut on_event,
                    ) {
                        Ok(true) => break,
                        Ok(false) => {},
                        Err(err) => {
                            let _ = on_event(StreamEvent::Error(err));
                            return;
                        },
                    }
                } else if !saw_sse_data && non_sse_body.len() < 65_536 {
                    non_sse_body.push_str(&line);
                }
            },
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                if cancel.load(Ordering::Relaxed) {
                    let _ = on_event(StreamEvent::Stopped);
                } else {
                    let _ = on_event(StreamEvent::Error("Stream interrupted".to_owned()));
                }
                return;
            },
        }
    }

    if !saw_sse_data && !non_sse_body.trim().is_empty() {
        let _ = parse_non_streaming_json(
            request.provider.kind,
            non_sse_body.trim(),
            &mut think_filter,
            &mut on_event,
        );
    }

    think_filter.finish(&mut on_event);
    if cancel.load(Ordering::Relaxed) {
        let _ = on_event(StreamEvent::Stopped);
    } else {
        let _ = on_event(StreamEvent::Done);
    }
}

/// Convenience one-shot text completion helper (used by terminal command prediction).
pub fn complete_once(
    request: &ChatStreamRequest,
    cancel: &Arc<AtomicBool>,
) -> Result<String, String> {
    let mut output = String::new();
    let mut stream_err = None;
    stream_chat(request, cancel, |event| match event {
        StreamEvent::ContentDelta(chunk) => {
            output.push_str(&chunk);
            output.len() < 4_096 && !cancel.load(Ordering::Relaxed)
        },
        StreamEvent::ReasoningDelta(_) | StreamEvent::Done => !cancel.load(Ordering::Relaxed),
        StreamEvent::Stopped => false,
        StreamEvent::Error(err) => {
            stream_err = Some(err);
            false
        },
    });
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".to_owned());
    }
    if let Some(err) = stream_err {
        return Err(err);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;

    use super::*;

    fn ollama_test_provider(url: String) -> AiProvider {
        let mut provider = AiProvider::preset(ProviderKind::Ollama, "test-ollama");
        provider.base_url = url;
        provider.model = "qwen3".to_owned();
        provider.enabled = true;
        provider
    }

    fn read_full_http_request(sock: &mut std::net::TcpStream) -> String {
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
        String::from_utf8_lossy(&data).into_owned()
    }

    #[test]
    fn streams_sse_reasoning_and_content_and_falls_back_on_http_400() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            // First request has `reasoning_effort` -> return HTTP 400 to verify fallback!
            for attempt in 0..2 {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_full_http_request(&mut sock);
                let (_, body) = req.split_once("\r\n\r\n").expect("http header separator");
                let payload: serde_json::Value = serde_json::from_str(body).expect("json body");
                if attempt == 0 {
                    assert_eq!(payload["reasoning_effort"], "high");
                    let resp = concat!(
                        "HTTP/1.1 400 Bad Request\r\n",
                        "Content-Type: application/json\r\n",
                        "Connection: close\r\n\r\n",
                        "{\"error\":{\"message\":\"Unsupported parameter: reasoning_effort\"}}"
                    );
                    sock.write_all(resp.as_bytes()).unwrap();
                } else {
                    assert!(payload.get("reasoning_effort").is_none());
                    let resp = concat!(
                        "HTTP/1.1 200 OK\r\n",
                        "Content-Type: text/event-stream\r\n",
                        "Connection: close\r\n\r\n",
                        "data: {\"choices\":[{\"delta\":{\"content\":\"<think>plan step\"}}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{\"content\":\" 2</think>\\n```sh\\nls -la\\n```\"}}]}\n\n",
                        "data: [DONE]\n\n"
                    );
                    sock.write_all(resp.as_bytes()).unwrap();
                }
            }
        });

        let req = ChatStreamRequest {
            provider: ollama_test_provider(format!("http://{addr}/v1")),
            model: "qwen3".to_owned(),
            thinking: ThinkingLevel::High,
            system_prompt: None,
            messages: vec![ChatTurnMessage {
                role: ChatRole::User,
                content: "list files".to_owned(),
            }],
            max_tokens: None,
            temperature: None,
            timeout: Duration::from_secs(5),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let mut reasoning = String::new();
        let mut content = String::new();
        let mut finished = false;
        stream_chat(&req, &cancel, |event| {
            match event {
                StreamEvent::ReasoningDelta(delta) => reasoning.push_str(&delta),
                StreamEvent::ContentDelta(delta) => content.push_str(&delta),
                StreamEvent::Done => finished = true,
                other => panic!("unexpected event: {other:?}"),
            }
            true
        });

        server.join().unwrap();
        assert!(finished);
        assert_eq!(reasoning, "plan step 2");
        assert_eq!(content, "```sh\nls -la\n```");
    }

    #[test]
    fn cancellation_stops_stream_cleanly() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let _ = read_full_http_request(&mut sock);
            let head = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream\r\n",
                "Connection: close\r\n\r\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"first \"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"second\"}}]}\n\n"
            );
            let _ = sock.write_all(head.as_bytes());
            let _ = sock.flush();
            let _ = sock.shutdown(std::net::Shutdown::Write);
        });

        let req = ChatStreamRequest {
            provider: ollama_test_provider(format!("http://{addr}/v1")),
            model: "qwen3".to_owned(),
            thinking: ThinkingLevel::Off,
            system_prompt: None,
            messages: vec![ChatTurnMessage { role: ChatRole::User, content: "hi".to_owned() }],
            max_tokens: None,
            temperature: None,
            timeout: Duration::from_secs(5),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_in_cb = Arc::clone(&cancel);
        let mut events = Vec::new();
        stream_chat(&req, &cancel, |event| {
            if matches!(event, StreamEvent::ContentDelta(_)) {
                cancel_in_cb.store(true, Ordering::Relaxed);
            }
            events.push(event);
            true
        });
        server.join().unwrap();
        assert_eq!(events.first(), Some(&StreamEvent::ContentDelta("first ".to_owned())));
        assert_eq!(events.last(), Some(&StreamEvent::Stopped));
    }
}
