use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::time::Duration;

use gpui::{ClipboardItem, Modifiers, TestAppContext, px};

use super::*;
use crate::ai_providers::{AiProvider, ProviderKind, ProviderStore};
use crate::gpui_shell::copy_feedback::COPY_FEEDBACK_TTL;

#[test]
fn streaming_fence_stabilizer_closes_open_code_blocks_without_mutating_closed_ones() {
    let partial = "Here is code:\n```rust\nfn main() {\n    let x = 1;";
    assert_eq!(
        markdown::close_unterminated_fence(partial),
        "Here is code:\n```rust\nfn main() {\n    let x = 1;\n```"
    );

    let complete = "```sh\necho ok\n```\nDone.";
    assert_eq!(markdown::close_unterminated_fence(complete), complete);
}

#[gpui::test]
fn ai_chat_streams_markdown_copies_raw_code_and_manages_history(cx: &mut TestAppContext) {
    // Allow waker notifications from the loopback SSE worker thread while keeping
    // run_until_parked / advance_clock non-blocking.
    cx.executor().allow_parking();
    cx.executor().forbid_parking();

    let temp = tempfile::tempdir().unwrap();
    let store_path = temp.path().join("ai_chats.json");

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
        let request_text = String::from_utf8_lossy(&data);
        let (_, body) = request_text.split_once("\r\n\r\n").expect("http header separator");
        let payload: serde_json::Value = serde_json::from_str(body).expect("json body");
        assert_eq!(payload["reasoning_effort"], "high");
        let resp = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n\r\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Analyzing command...\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Run this:\\n\\n```sh\\ncargo test --workspace\\n```\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        sock.write_all(resp.as_bytes()).unwrap();
    });

    let mut ollama = AiProvider::preset(ProviderKind::Ollama, "preset-ollama");
    ollama.base_url = format!("http://{addr}/v1");
    ollama.model = "qwen3".to_owned();
    ollama.models = vec!["deepseek-r1".to_owned()];
    ollama.enabled = true;
    let provider_store = ProviderStore {
        active_id: "preset-ollama".to_owned(),
        providers: vec![ollama],
        ..ProviderStore::default()
    };

    cx.update(|cx| {
        gpui_component::init(cx);
        cx.set_global(crate::gpui_shell::config::Settings::load(nebula_settings::ThemeName::Nord));
    });

    let mut panel_out = None;
    let store_path_for_view = store_path.clone();
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            AiChatPanel::with_stores(
                store_path_for_view,
                ChatStore::default(),
                provider_store,
                window,
                cx,
            )
        });
        panel_out = Some(view.clone());
        gpui_component::Root::new(view, window, cx)
    });
    let panel = panel_out.unwrap();
    cx.simulate_resize(gpui::size(px(420.0), px(820.0)));
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });

    // Switch thinking level to High via the real rendered control.
    let high_bounds = cx.debug_bounds("ai-chat-thinking-high").expect("high thinking pill");
    cx.simulate_click(high_bounds.center(), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(panel.read_with(cx, |p, _| p.thinking), ThinkingLevel::High);

    // Focus composer, draw key context, type prompt, and send with Enter.
    cx.update(|window, cx| {
        panel.update(cx, |p, cx| p.focus_composer(window, cx));
        let _ = window.draw(cx);
    });
    cx.simulate_input("How do I run workspace tests?");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    server.join().unwrap();
    // Allow background channel delivery to complete.
    for _ in 0..40 {
        cx.run_until_parked();
        if panel.read_with(cx, |p, _| p.streaming.is_none()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    // Verify response was streamed and saved to disk.
    let reloaded = ChatStore::load_from(&store_path);
    assert_eq!(reloaded.sessions.len(), 1);
    assert_eq!(reloaded.sessions[0].messages.len(), 2);
    assert_eq!(reloaded.sessions[0].messages[1].reasoning, "Analyzing command...");
    assert!(reloaded.sessions[0].messages[1].content.contains("cargo test --workspace"));

    // Verify fenced code block rendered and its Copy button copies ONLY raw code (no ```sh fences).
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    let copy_bounds = cx.debug_bounds("ai-chat-copy-code").expect("rendered code copy button");
    cx.simulate_mouse_move(copy_bounds.center(), None, Modifiers::default());
    cx.simulate_click(copy_bounds.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("cargo test --workspace".to_owned())
    );
    assert!(cx.debug_bounds("ai-chat-copy-code-copied").is_some());

    // Advance controlled clock past COPY_FEEDBACK_TTL and confirm checked state resets.
    cx.executor().advance_clock(COPY_FEEDBACK_TTL + Duration::from_millis(10));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(cx.debug_bounds("ai-chat-copy-code-copied").is_none());

    // Create a new conversation and verify history lists both sessions.
    let new_bounds = cx.debug_bounds("ai-chat-new").expect("new chat button");
    cx.simulate_click(new_bounds.center(), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(panel.read_with(cx, |p, _| p.store.sessions.len()), 2);

    let hist_bounds = cx.debug_bounds("ai-chat-history-toggle").expect("history toggle");
    cx.simulate_click(hist_bounds.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(panel.read_with(cx, |p, _| p.show_history));
}
