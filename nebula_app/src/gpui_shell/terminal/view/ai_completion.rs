//! Trailing-edge debounced AI command prediction integration for `TerminalView`.
//!
//! Runs strictly after fast local completion without blocking keystrokes:
//! - Waits `AI_PREDICTION_DEBOUNCE` on the background timer before opening any
//!   network connection; typing another character drops the previous `Pending`
//!   guard and cancels its `Cancellation` token immediately.
//! - Re-validates the full `QueryContext` (`key`, `cwd`, `env`, `mode`, `style`,
//!   `revision`, `ghost_enabled`, `ai_completion_enabled`) before applying any
//!   candidate to `view.suggest`.
//! - In `Inline` style, fills `suggestion` only when local deterministic history
//!   or path completion produced no hint.
//! - In `Popup` style, appends deduplicated `NebulaCompletionKind::Ai` items
//!   without altering the user's current `completion_selected` item.

use std::sync::Arc;
use std::time::Duration;

use gpui::Context;

use super::{TerminalView, suggest};
use crate::display::CompletionStyle;

const AI_PREDICTION_DEBOUNCE: Duration = Duration::from_millis(180);

impl TerminalView {
    pub(super) fn schedule_ai_prediction(
        &mut self,
        key: String,
        context: Arc<suggest::QueryContext>,
        cx: &mut Context<Self>,
    ) {
        self.ai_suggestion_task = None;
        if !self.ghost_enabled || !self.ai_completion_enabled || self.exited.is_some() {
            return;
        }
        // In inline ghost mode, deterministic local suggestions already have priority.
        if context.style == CompletionStyle::Inline && !self.suggest.suggestion.is_empty() {
            return;
        }
        let Some(request) = self.completion_session.ai_request(
            &context.cwd,
            &context.env,
            &context.line,
            context.cursor,
            self.exec_context.as_ref(),
        ) else {
            return;
        };

        let cancellation = suggest::Cancellation::default();
        let worker_cancel = cancellation.clone();
        let expected = context.clone();
        let timer = cx.background_executor().timer(AI_PREDICTION_DEBOUNCE);

        let task = cx.spawn(async move |this, cx| {
            timer.await;
            if worker_cancel.is_cancelled() {
                return;
            }
            let (tx, rx) = futures::channel::oneshot::channel();
            let thread_cancel = worker_cancel.clone();
            if std::thread::Builder::new()
                .name("pebrel-ai-predict".into())
                .spawn(move || {
                    let items = request.predict(&thread_cancel);
                    let _ = tx.send(items);
                })
                .is_err()
            {
                return;
            }
            let Ok(items) = rx.await else {
                return;
            };
            if items.is_empty() || worker_cancel.is_cancelled() {
                return;
            }
            let _ = this.update(cx, |view, cx| {
                if !view.suggest.completion_query_matches(&key)
                    || view.suggest.cwd != expected.cwd
                    || view.suggest.suggest_env != expected.env
                    || view.completion_style != expected.mode
                    || expected.mode.active_style(view.suggest.completion_popup_requested)
                        != expected.style
                    || !view.ghost_enabled
                    || !view.ai_completion_enabled
                    || view.completion_editor.revision() != expected.revision
                    || view.exited.is_some()
                {
                    return;
                }
                let permitted: Vec<_> = items
                    .into_iter()
                    .filter(|item| view.completion_editor.permits_insert(&item.insert))
                    .collect();
                if permitted.is_empty() {
                    return;
                }
                match expected.style {
                    CompletionStyle::Inline => {
                        if view.suggest.suggestion.is_empty() {
                            view.suggest.suggestion = permitted[0].insert.clone();
                            view.suggest.suggestion_edit = None;
                            cx.notify();
                        }
                    },
                    CompletionStyle::Popup => {
                        let mut changed = false;
                        if view.suggest.suggestion.is_empty() {
                            view.suggest.suggestion = permitted[0].insert.clone();
                            view.suggest.suggestion_edit = None;
                            changed = true;
                        }
                        for candidate in permitted {
                            let duplicate = view
                                .suggest
                                .completion_items
                                .iter()
                                .any(|existing| existing.label == candidate.label);
                            if !duplicate {
                                view.suggest.completion_items.push(candidate);
                                changed = true;
                            }
                        }
                        if changed {
                            if view.suggest.completion_selected.is_none()
                                && view.suggest.completion_popup_requested
                                && !view.suggest.completion_items.is_empty()
                            {
                                view.suggest.completion_selected = Some(0);
                            }
                            view.completion_viewport.update_query(
                                &view.suggest.screen_line,
                                view.suggest.completion_items.len(),
                            );
                            cx.notify();
                        }
                    },
                    CompletionStyle::Hybrid => {},
                }
            });
        });

        self.ai_suggestion_task = Some(suggest::Pending::new(task, cancellation, context));
    }
}
