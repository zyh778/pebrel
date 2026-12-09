//! 终端滚动历史上一条指令常驻置顶（Sticky Scroll）：
//! 当命令输出把提示行顶出当前视口顶部时，将该指令固定显示在终端最上方一行，点击即可立即跳转到该指令处。
use super::*;
use gpui::{MouseButton, px};
use gpui_component::ActiveTheme as _;

impl TerminalView {
    pub(in crate::gpui_shell::terminal) fn scroll_to_abs_line(
        &mut self,
        target_abs_line: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = &self.session else {
            return;
        };
        let mut term = session.term.lock();
        let floor = term.grid().scrolled_out().saturating_add(term.history_size());
        let desired_offset = floor.saturating_sub(target_abs_line).min(term.history_size());
        let current_offset = term.grid().display_offset();
        let delta = desired_offset as i32 - current_offset as i32;
        if delta != 0 {
            term.scroll_display(nebula_terminal::grid::Scroll::Delta(delta));
        }
        drop(term);
        self.reconcile_output_hover(cx);
        cx.notify();
    }

    pub(in crate::gpui_shell::terminal) fn sticky_command_chrome(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if !self.output_visible
            || self.rows == 0
            || self.cols == 0
            || self.answer_reader.is_some()
            || self.reading.panel.is_some()
        {
            return div().into_any_element();
        }
        let Some(session) = &self.session else {
            return div().into_any_element();
        };
        let sticky = {
            let term = session.term.lock();
            if term.mode().intersects(TermMode::ALT_SCREEN) {
                None
            } else {
                let floor = term.grid().scrolled_out().saturating_add(term.history_size()) as i64;
                let viewport_top = floor + i64::from(term.viewport_origin_for(self.rows).0);
                if viewport_top <= 0 {
                    None
                } else {
                    term.sticky_command_for_viewport(viewport_top as usize)
                }
            }
        };
        let Some(sticky) = sticky else {
            return div().into_any_element();
        };
        let language = crate::gpui_shell::config::ui_language(cx);
        let prompt_line = sticky.prompt_line;
        let prompt_text = sticky.prompt_text;
        let bg = cx.theme().background.opacity(0.94);
        let hover_bg = cx.theme().secondary.opacity(0.96);
        let border = cx.theme().border.opacity(0.7);
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let font_family = cx.theme().mono_font_family.clone();
        let bar_height = (self.line_height + px(6.0)).max(px(24.0));

        let mut bar = div()
            .id("terminal-sticky-command")
            .debug_selector(|| "terminal-sticky-command".to_owned())
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(bar_height)
            .px(px(10.0))
            .occlude()
            .flex()
            .items_center()
            .gap(px(8.0))
            .bg(bg)
            .border_b_1()
            .border_color(border)
            .shadow_xs()
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(
                    language.text(Message::TerminalReadingStickyJump),
                )
                .build(window, cx)
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(font_family)
                    .text_size(px(12.5))
                    .text_color(fg)
                    .child(prompt_text),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child("↑"),
            )
            .on_click(cx.listener(move |view, _, window, cx| {
                cx.stop_propagation();
                window.focus(&view.focus_handle, cx);
                cx.emit(TerminalViewEvent::FocusRequested);
                view.scroll_to_abs_line(prompt_line, cx);
            }));

        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            bar = bar
                .on_mouse_down(button, |_, _, cx| cx.stop_propagation())
                .on_mouse_up(button, |_, _, cx| cx.stop_propagation());
        }
        bar.on_mouse_move(|_, _, cx| cx.stop_propagation())
            .into_any_element()
    }
}
