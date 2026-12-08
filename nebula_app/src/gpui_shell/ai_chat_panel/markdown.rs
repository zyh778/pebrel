//! Markdown & code-block presentation for sidebar AI chat messages.
//!
//! Enforces three UI/security invariants:
//! 1. Remote/HTML media nodes in untrusted model output are rendered as literal
//!    source blocks rather than auto-fetched over the network.
//! 2. Fenced code blocks render with syntax highlighting, horizontal scroll,
//!    language header, and a header Copy button backed by [`CopyFeedback`]
//!    that copies raw code without fences or language tags.
//! 3. Incomplete fenced code blocks during live token streaming receive a
//!    temporary closing fence in the view buffer so highlighting and copying
//!    work while the response is still arriving.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, Styled as _, Subscription, Window, div, px,
};
use gpui_component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_component::text::{
    MarkdownExtensions, MarkdownNode, TextView, TextViewState, TextViewStyle, markdown_ast,
};
use gpui_component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};

use crate::gpui_shell::copy_feedback::CopyFeedback;
use crate::i18n::Message;

const LITERAL_MEDIA_BLOCK: &str = "pebrel-chat-literal-media";
const CHAT_CODE_BLOCK: &str = "pebrel-chat-code-block";

#[derive(Clone)]
struct ChatCodeSpec {
    source: SharedString,
    language: Option<SharedString>,
    start_offset: usize,
}

struct ChatCodeBlockState {
    content: Entity<TextViewState>,
    rendered_markdown: String,
    copy_feedback: Entity<CopyFeedback>,
    _copy_subscription: Subscription,
}

/// Cached per-message GPUI state so unchanged historical messages never
/// rebuild `MarkdownExtensions` or re-parse Markdown during streaming frames.
pub(super) struct MessageViewCache {
    pub text: Entity<TextViewState>,
    pub extensions: MarkdownExtensions,
    pub rendered_markdown: String,
    pub reply_copy_feedback: Entity<CopyFeedback>,
    pub reasoning_expanded: bool,
    _copy_subscription: Subscription,
}

impl MessageViewCache {
    pub fn new(
        message_id: &str,
        initial_content: &str,
        is_streaming: bool,
        panel: gpui::WeakEntity<super::AiChatPanel>,
        cx: &mut Context<super::AiChatPanel>,
    ) -> Self {
        let prepared = prepare_display_markdown(initial_content, is_streaming);
        let text = cx.new(|cx| TextViewState::markdown(&prepared, cx));
        let reply_copy_feedback = cx.new(|_| CopyFeedback::new());
        let copy_sub = cx.observe(&reply_copy_feedback, |_, _, cx| cx.notify());
        Self {
            text,
            extensions: build_chat_markdown_extensions(
                SharedString::from(message_id.to_owned()),
                panel,
            ),
            rendered_markdown: prepared,
            reply_copy_feedback,
            reasoning_expanded: false,
            _copy_subscription: copy_sub,
        }
    }

    pub fn sync<V: 'static>(&mut self, raw_content: &str, is_streaming: bool, cx: &mut Context<V>) {
        let prepared = prepare_display_markdown(raw_content, is_streaming);
        if self.rendered_markdown != prepared {
            self.text.update(cx, |state, cx| state.set_text(&prepared, cx));
            self.rendered_markdown = prepared;
        }
    }
}

pub(super) fn prepare_display_markdown(raw: &str, is_streaming: bool) -> String {
    let stabilized = if is_streaming { close_unterminated_fence(raw) } else { raw.to_owned() };
    // Normalize `\[...\]` and `\(...\)` delimiters via the shared reader helper
    // while keeping standard Markdown structures intact.
    crate::assistant_answer::document::prepare(&stabilized).markdown
}

/// Close an open fenced code block in the transient display string while tokens
/// are streaming so partial code renders as a highlighted code block immediately.
pub(super) fn close_unterminated_fence(raw: &str) -> String {
    let mut open_fence: Option<(char, usize)> = None;
    for line in raw.lines() {
        let trimmed_start = line
            .strip_prefix("   ")
            .or_else(|| line.strip_prefix("  "))
            .or_else(|| line.strip_prefix(' '))
            .unwrap_or(line);
        let first = trimmed_start.chars().next();
        if let Some(ch @ ('`' | '~')) = first {
            let run = trimmed_start.chars().take_while(|c| *c == ch).count();
            if run >= 3 {
                if let Some((open_ch, open_len)) = open_fence {
                    let rest = &trimmed_start[run * ch.len_utf8()..];
                    if ch == open_ch && run >= open_len && rest.trim().is_empty() {
                        open_fence = None;
                    }
                } else {
                    let info = &trimmed_start[run * ch.len_utf8()..];
                    if ch != '`' || !info.contains('`') {
                        open_fence = Some((ch, run));
                    }
                }
            }
        }
    }
    if let Some((ch, len)) = open_fence {
        let mut out = String::with_capacity(raw.len() + len + 2);
        out.push_str(raw);
        if !out.ends_with('\n') {
            out.push('\n');
        }
        for _ in 0..len {
            out.push(ch);
        }
        out
    } else {
        raw.to_owned()
    }
}

fn contains_uncontrolled_media(node: &markdown_ast::Node) -> bool {
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        if matches!(
            current,
            markdown_ast::Node::Image(_)
                | markdown_ast::Node::ImageReference(_)
                | markdown_ast::Node::Html(_)
        ) {
            return true;
        }
        if let Some(children) = current.children() {
            stack.extend(children);
        }
    }
    false
}

fn standalone_fence_markdown(source: &str, language: Option<&str>) -> String {
    let mut longest_backticks = 0usize;
    let mut current_run = 0usize;
    for ch in source.chars() {
        if ch == '`' {
            current_run += 1;
            longest_backticks = longest_backticks.max(current_run);
        } else {
            current_run = 0;
        }
    }
    let fence: String =
        std::iter::repeat_n('`', longest_backticks.saturating_add(1).max(3)).collect();
    let lang = language.unwrap_or("").trim();
    if source.ends_with('\n') {
        format!("{fence}{lang}\n{source}{fence}")
    } else {
        format!("{fence}{lang}\n{source}\n{fence}")
    }
}

pub(super) fn build_chat_markdown_extensions(
    message_id: SharedString,
    panel: gpui::WeakEntity<super::AiChatPanel>,
) -> MarkdownExtensions {
    let render_msg_id = message_id.clone();
    crate::gpui_shell::molecule_view::markdown_extensions()
        .block_parser(|node, parse| {
            if contains_uncontrolled_media(node) {
                let source = parse.node_source(node)?.to_owned();
                return Some(
                    MarkdownNode::new(LITERAL_MEDIA_BLOCK, ())
                        .text(source.clone())
                        .markdown(source),
                );
            }
            let markdown::mdast::Node::Code(code) = node else { return None };
            if matches!(
                code.lang.as_deref(),
                Some("math" | "latex" | "tex" | "nebula-answer-image")
            ) {
                return None;
            }
            if crate::chemistry::STRUCTURE_RENDERING_ENABLED
                && code.lang.as_deref().is_some_and(|lang| lang.eq_ignore_ascii_case("smiles"))
            {
                return None;
            }
            let start_offset =
                node.position().map_or(0, |pos| pos.start.offset.saturating_add(parse.offset()));
            let spec = ChatCodeSpec {
                source: code.value.clone().into(),
                language: code.lang.clone().filter(|s| !s.trim().is_empty()).map(Into::into),
                start_offset,
            };
            Some(
                MarkdownNode::new(CHAT_CODE_BLOCK, spec)
                    .text(code.value.clone())
                    .markdown(parse.node_source(node).unwrap_or_default().to_owned()),
            )
        })
        .block_renderer(LITERAL_MEDIA_BLOCK, |node, _, cx| {
            div()
                .w_full()
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(cx.theme().muted)
                .text_xs()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(cx.theme().muted_foreground)
                .child(node.as_text().to_owned())
                .into_any_element()
        })
        .block_renderer(CHAT_CODE_BLOCK, move |node, window, cx| {
            let Some(spec) = node.data::<ChatCodeSpec>().cloned() else {
                return div().into_any_element();
            };
            render_chat_code_block(render_msg_id.clone(), spec, panel.clone(), window, cx)
        })
}

fn render_chat_code_block(
    message_id: SharedString,
    spec: ChatCodeSpec,
    panel: gpui::WeakEntity<super::AiChatPanel>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let ui_language = crate::gpui_shell::config::ui_language(cx);
    let fence_markdown = standalone_fence_markdown(&spec.source, spec.language.as_deref());
    let state_key = SharedString::from(format!("chat-code-{message_id}-{}", spec.start_offset));

    let state = window.use_keyed_state(state_key, cx, |window, cx| {
        let initial = fence_markdown.clone();
        let content = cx.new(|cx| TextViewState::markdown(&initial, cx));
        let copy_feedback = cx.new(|_| CopyFeedback::new());
        let sub = cx.observe_in(&copy_feedback, window, |_, _, _, cx| cx.notify());
        ChatCodeBlockState {
            content,
            rendered_markdown: initial,
            copy_feedback,
            _copy_subscription: sub,
        }
    });

    state.update(cx, |block_state, cx| {
        if block_state.rendered_markdown != fence_markdown {
            block_state.content.update(cx, |tv, cx| tv.set_text(&fence_markdown, cx));
            block_state.rendered_markdown = fence_markdown;
        }
    });

    let content = state.read(cx).content.clone();
    let copy_feedback = state.read(cx).copy_feedback.clone();
    let copied = copy_feedback.read(cx).is_copied();
    let raw_code = spec.source.clone();

    let code_bg = crate::gpui_shell::theme::code_block_background(cx);
    let code_fg = crate::gpui_shell::theme::code_block_foreground(cx);
    let border_color = cx.theme().border;
    let hover_bg = cx.theme().list_hover;
    let muted_fg = cx.theme().muted_foreground;
    let lang_badge = spec
        .language
        .clone()
        .unwrap_or_else(|| SharedString::from(ui_language.text(Message::MarkdownPlainText)));

    let mut code_surface = div()
        .px(px(12.0))
        .py(px(10.0))
        .bg(code_bg)
        .text_color(code_fg)
        .text_size(px(12.5))
        .line_height(gpui::relative(1.65))
        .whitespace_nowrap();
    let mut code_block = code_surface.style().clone();
    code_block.overflow.x = Some(gpui::Overflow::Scroll);
    let tv_style = TextViewStyle {
        code_block,
        highlight_theme: cx.theme().highlight_theme.clone(),
        is_dark: cx.theme().is_dark(),
        ..TextViewStyle::default()
    };

    let terminal_btn_id =
        SharedString::from(format!("chat-terminal-code-{message_id}-{}", spec.start_offset));
    let terminal_code = raw_code.clone();
    let terminal_panel = panel.clone();
    let terminal_button = Button::new(terminal_btn_id)
        .debug_selector(|| "ai-chat-send-code-to-terminal".to_owned())
        .custom(ButtonCustomVariant::new(cx).hover(hover_bg).active(hover_bg))
        .size(px(26.0))
        .icon(Icon::new(IconName::SquareTerminal).size(px(13.0)))
        .tooltip(ui_language.text(Message::AiChatSendToTerminal))
        .on_click(move |_, _, cx| {
            let _ = terminal_panel.update(cx, |chat, cx| {
                chat.emit_send_code_to_terminal(terminal_code.to_string(), cx);
            });
        });

    let add_cmd_btn_id =
        SharedString::from(format!("chat-add-cmd-code-{message_id}-{}", spec.start_offset));
    let add_cmd_code = raw_code.clone();
    let add_cmd_panel = panel;
    let add_cmd_button = Button::new(add_cmd_btn_id)
        .debug_selector(|| "ai-chat-add-code-to-commands".to_owned())
        .custom(ButtonCustomVariant::new(cx).hover(hover_bg).active(hover_bg))
        .size(px(26.0))
        .icon(Icon::new(IconName::Plus).size(px(13.0)))
        .tooltip(ui_language.text(Message::AiChatAddToCommands))
        .on_click(move |_, window, cx| {
            let _ = add_cmd_panel.update(cx, |chat, cx| {
                chat.quick_add_code_to_commands(add_cmd_code.to_string(), window, cx);
            });
        });

    let copy_btn_id =
        SharedString::from(format!("chat-copy-code-{message_id}-{}", spec.start_offset));
    let feedback = copy_feedback;
    let copy_button = Button::new(copy_btn_id)
        .debug_selector(|| "ai-chat-copy-code".to_owned())
        .custom(ButtonCustomVariant::new(cx).hover(hover_bg).active(hover_bg))
        .size(px(26.0))
        .icon(Icon::new(if copied { IconName::Check } else { IconName::Copy }).size(px(13.0)))
        .tooltip(if copied {
            ui_language.text(Message::AiChatCopied)
        } else {
            ui_language.text(Message::EditorCopyCode)
        })
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(raw_code.to_string()));
            feedback.update(cx, |fb, cx| fb.mark_copied(cx));
        });

    v_flex()
        .w_full()
        .min_w_0()
        .my_1()
        .rounded_md()
        .border_1()
        .border_color(border_color)
        .bg(code_bg)
        .overflow_hidden()
        .debug_selector(|| "ai-chat-code-block".to_owned())
        .child(
            h_flex()
                .w_full()
                .h(px(30.0))
                .pl_3()
                .pr_1p5()
                .items_center()
                .justify_between()
                .gap_2()
                .border_b_1()
                .border_color(border_color.opacity(0.55))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(muted_fg)
                        .truncate()
                        .child(lang_badge),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(2.0))
                        .child(terminal_button)
                        .child(add_cmd_button)
                        .child(
                            div()
                                .flex_shrink_0()
                                .when(copied, |el| {
                                    el.debug_selector(|| "ai-chat-copy-code-copied".to_owned())
                                })
                                .child(copy_button),
                        ),
                ),
        )
        .child(
            div().w_full().min_w_0().child(
                TextView::new(&content)
                    .w_full()
                    .min_w_0()
                    .max_w_full()
                    .selectable(true)
                    .scrollable(false)
                    .style(tv_style),
            ),
        )
        .into_any_element()
}

pub(super) fn render_message_markdown(cache: &MessageViewCache, cx: &App) -> impl IntoElement {
    TextView::new(&cache.text)
        .w_full()
        .min_w_0()
        .max_w_full()
        .selectable(true)
        .scrollable(false)
        .markdown_extensions(cache.extensions.clone())
        .on_link_click(|url, _, window, cx| {
            if url.starts_with('#') {
                return;
            }
            let language = crate::gpui_shell::config::ui_language(cx);
            let url = url.to_owned();
            let task = cx.background_executor().spawn(async move {
                let result = crate::file_uri::try_open_local_link_with_cwd(&url, None);
                (url, result)
            });
            window
                .spawn(cx, async move |cx| {
                    let (url, result) = task.await;
                    let _ = cx.update(|window, cx| {
                        let message = match result {
                            Some(Ok(())) => return,
                            Some(Err(error)) => error.localized_message(language),
                            None if crate::file_uri::is_web_or_protocol_uri(&url) => {
                                cx.open_url(&url);
                                return;
                            },
                            None => language
                                .format(Message::CommonLinkUnrecognized, &[("target", &url)]),
                        };
                        crate::gpui_shell::toast::toast(
                            window,
                            cx,
                            crate::display::ToastKind::Warning,
                            message,
                        );
                    });
                })
                .detach();
        })
        .style(TextViewStyle {
            highlight_theme: cx.theme().highlight_theme.clone(),
            is_dark: cx.theme().is_dark(),
            ..TextViewStyle::default()
        })
}
