//! 终端网格的自定义 GPUI Element。
//!
//! 热路径约定：paint 内只对 `Term` 加一次锁，通过渲染合同
//! （`nebula_terminal::render::RenderSnapshot`）把可见网格快照成纯数据后立刻
//! 放锁；颜色解析（调色板 + OSC 覆盖表）与绘制都在锁外进行。
//!
//! 定位合同：字形落在 `列号 × cell_width`，不使用 `force_width` 的
//! 1px 吸附容差。关闭连字时逐格塑形；开启时，同样式的相邻 ASCII 格
//! 共同塑形，再由 `ligatures` 把字形簇映射回固定列号。其余字符逐格
//! 绘制，组合字符跟随基字；编辑、光标和选区不能改变无关格的原点。

use gpui::{
    App, Bounds, ContentMask, Corners, CursorStyle, DispatchPhase, Element, ElementId,
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId, MouseButton,
    MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Rgba, SharedString, Style, TextRun,
    UnderlineStyle, Window, fill, outline, point, px, relative, size,
};
use gpui_component::ActiveTheme as _;
use nebula_terminal::grid::Dimensions as _;
use nebula_terminal::render::{RenderSnapshot, SnapshotConfig, boxdraw};
use nebula_terminal::term::TermMode;
use nebula_terminal::term::color::Colors;
use nebula_terminal::vte::ansi::{Color, CursorShape, NamedColor};

use super::colors::Palette;
use super::cursor_painter::{CursorPaint, paint_box_glyph};
use super::view::TerminalView;
use super::view::cursor::CursorGeometry;

#[cfg(test)]
#[path = "element/color_tests.rs"]
mod color_tests;
mod reading;
mod snapshot;
#[cfg(all(test, feature = "gpui-test-support"))]
pub(in crate::gpui_shell) mod snapshot_probe;

#[path = "element/app_colors.rs"]
mod app_colors;
use app_colors::{resolve_app_colors_into, resolve_text_foreground};

/// 单格文本的塑形与落笔（含 emoji/全宽 fallback 的超宽缩进），网格主路径、
/// ghost 与补全弹窗共用。
mod cell_text;
use cell_text::{grid_text, shape_cell_text};

pub struct TerminalElement {
    view: gpui::Entity<TerminalView>,
}

impl TerminalElement {
    pub fn new(view: gpui::Entity<TerminalView>) -> Self {
        Self { view }
    }

    fn capture_pointer_drag(&self, window: &mut Window) {
        // Register even before a press: input can arrive between paint frames.
        // The owning view decides whether to consume the gesture at dispatch.
        let view = self.view.downgrade();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture
                && view
                    .update(cx, |view, cx| {
                        view.move_application_mouse(event)
                            || view.move_completion_popup_scrollbar(event, cx)
                    })
                    .unwrap_or(false)
            {
                cx.stop_propagation();
            }
        });
        let view = self.view.downgrade();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture
                && event.button == MouseButton::Left
                && view
                    .update(cx, |view, cx| {
                        view.finish_application_mouse(Some(event))
                            || view.finish_completion_popup_scrollbar(event.position, cx)
                    })
                    .unwrap_or(false)
            {
                cx.stop_propagation();
            }
        });
    }
}

pub struct TermLayout {
    cell_width: Pixels,
    line_height: Pixels,
    rows: usize,
    cols: usize,
    hitbox: Hitbox,
}

impl TerminalElement {
    /// 把**应用写死的**颜色按当前主题矫正，直接写回快照。
    ///
    /// 用的是旧壳那一个 `TerminalColorResolver`（`display::terminal_color`）：最低
    /// 对比度 + 旧主题表面重映射，判据、缓存语义、`is_terminal_graphic` 白名单全
    /// 部同源。没有这一步，codex/cc 用 truecolor 写死的配色在切主题后原样留在屏
    /// 幕上——它们只在启动那一刻用 OSC 11 问过一次底色。
    ///
    /// Palette entries stay unchanged. Ordinary text, including ANSI gray/white,
    /// is checked against its actual cell background; readable pairs are preserved.
    ///
    /// 三个实现选择：
    /// - **写回 `Color::Spec` 而不是另开一张色表**：下游 `theme.resolve` 对 `Spec`
    ///   原样透传，整条绘制路径一行都不用改。
    /// - **一帧一次 `view.update`**：`resolve_foreground` 要 `&mut`（结果缓存），
    ///   逐格去借实体比整帧借一次贵得多。
    /// - **底色按 run 矫正，不带 `is_terminal_graphic` 守卫**（前景带）。旧壳对
    ///   底色也上了那道守卫，于是一个框线字符的底不跟着搬、邻居跟着搬，浅色主题
    ///   上会留一道缝。要逐字符复刻就得按字符切碎 bg run，代价远大于那点一致性，
    ///   所以这里刻意不跟——前景才是那条注释真正在讲的东西。
    fn resolve_app_colors(
        &self,
        snap: &mut RenderSnapshot,
        links: &mut super::osc_links::LinkCells,
        theme: &Palette,
        overrides: &Colors,
        cx: &mut App,
    ) {
        self.view.update(cx, |view, _| {
            resolve_app_colors_into(snap, theme, overrides, &mut view.color_resolver);
            for cell in links.values_mut() {
                if let Some(fg) = resolve_text_foreground(
                    cell.fg,
                    cell.bg,
                    cell.bold,
                    cell.dim,
                    cell.bg_dim,
                    theme,
                    overrides,
                    &mut view.color_resolver,
                ) {
                    cell.fg = fg;
                    cell.dim = false;
                }
            }
        });
    }
}

impl gpui::IntoElement for TerminalElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = TermLayout;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let (font, font_size) = {
            let view = self.view.read(cx);
            (view.font.clone(), view.font_size)
        };
        let sample = window.text_system().shape_line(
            SharedString::new_static("M"),
            font_size,
            &[TextRun {
                len: 1,
                font,
                color: Hsla::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );
        let scale = window.scale_factor();
        let view = self.view.read(cx);
        let cell_width = view.cell_width_for_advance(sample.width.as_f32(), scale);
        let line_height =
            view.line_height_for_metrics(sample.ascent.as_f32() + sample.descent.as_f32(), scale);

        // 网格裁定（floor、最小网格、resize 合流）全部由渲染合同的
        // ViewportTracker 在 view 内完成；元素只上报内容矩形与度量。
        self.view.update(cx, |view, cx| {
            view.set_layout(bounds.origin, cell_width, line_height, bounds.size, scale, cx);
        });

        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);

        let view = self.view.read(cx);
        // Bounded, opt-in evidence that a real layout reached this pane. PTY
        // resize traces alone cannot distinguish missing prepaint from a
        // viewport which still matches the spawn grid.
        static TRACE_ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        static TRACE_SAMPLES: std::sync::atomic::AtomicUsize =
            std::sync::atomic::AtomicUsize::new(0);
        if *TRACE_ENABLED.get_or_init(|| std::env::var_os("NEBULA_RESIZE_TRACE").is_some())
            && TRACE_SAMPLES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 256
        {
            crate::gpui_shell::try_write_stderr(format_args!(
                "[nebula:resize-trace] prepaint pane={} origin=({:.2},{:.2}) content={:.2}x{:.2} cell={:.2}x{:.2} scale={:.2} viewport={}x{}",
                view.pane_id,
                bounds.origin.x.as_f32(),
                bounds.origin.y.as_f32(),
                bounds.size.width.as_f32(),
                bounds.size.height.as_f32(),
                cell_width.as_f32(),
                line_height.as_f32(),
                scale,
                view.grid_cols(),
                view.grid_rows(),
            ));
        }
        TermLayout {
            cell_width,
            line_height,
            rows: view.grid_rows(),
            cols: view.grid_cols(),
            hitbox,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        layout: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.capture_pointer_drag(window);
        let theme = self.view.read(cx).palette.clone();
        // 元素不画底色：卡容器统一负责"卡底色（带窗口透明度）→ 壁纸"
        // 两层（旧壳 draw_window_backdrop 同模型），元素只画单元格背景、
        // 文字与光标——默认背景的格子保持透明，让模糊/壁纸透进来。

        let focus_handle = self.view.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            gpui::ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );

        let focused = focus_handle.is_focused(window);
        // 旧壳只让光标本身参与闪烁；ghost、弹窗补齐和 IME 仍复用同一个坐标锚点。
        let cursor_visible = self.view.read(cx).cursor_visible();
        let Some(snapshot::FrameSnapshot {
            mut snap,
            mut art_source,
            prompt_line,
            history,
            mut dashed,
            viewport_top_abs,
            mode,
            reading_epoch,
        }) = self.snapshot(layout.rows, layout.cols, cx)
        else {
            return;
        };
        let alternate_screen = mode.contains(TermMode::ALT_SCREEN);
        #[cfg(all(test, feature = "gpui-test-support"))]
        snapshot_probe::record(&self.view, &snap, bounds, layout, cx);
        let suggest_anchor =
            snap.cursor.as_ref().map(|cursor| (cursor.row as usize, cursor.col as usize));
        self.view.update(cx, |view, cx| {
            view.refresh_suggestion_from_snapshot(prompt_line, suggest_anchor, cx);
            // 补齐只会**登记**要问哪个来宾/远端目录（按键路径上不做 IO），
            // 真正的往返在这里派出去。
            view.drive_pending_remote_dir(cx);
        });
        let overrides = snap.color_overrides;
        self.resolve_app_colors(&mut snap, &mut dashed, &theme, &overrides, cx);
        if let Some((_, source)) = &mut art_source {
            self.resolve_app_colors(source, &mut Default::default(), &theme, &overrides, cx);
        }
        let (theme_anchor, theme_is_light) = themed_anchor(&theme, cx);
        let host_cursor_follows_theme = is_default_host_cursor(&theme);
        let app_cursor = snap.cursor.as_ref().filter(|cursor| {
            cursor.shape == CursorShape::Hidden
                && crate::display::content::is_application_cursor_glyph(
                    cursor.cell_ch,
                    cursor.cell_flags,
                    crate::display::content::cell_background_is_fixed(cursor.cell_bg, &overrides),
                )
        });

        // 公式覆盖层：与本帧快照同一份网格状态（term 锁内扫描 + 计划），
        // 探测/fit/几何合同全部由共享的 display::terminal_math 裁定。
        let scale_factor = window.scale_factor();
        let math_pixels_per_point = crate::math::pixels_per_point(scale_factor);
        let pending_math_frame = {
            let cell_w = layout.cell_width.as_f32();
            let line_h = layout.line_height.as_f32();
            let font_px = f32::from(self.view.read(cx).font_size);
            let fg = self.view.read(cx).palette.foreground;
            let foreground = crate::display::color::Rgb::new(
                (fg.r * 255.0).round() as u8,
                (fg.g * 255.0).round() as u8,
                (fg.b * 255.0).round() as u8,
            );
            self.view.update(cx, |view, cx| {
                view.math.bind_resources(cx);
                let vertical = view.native_results.projection.borrow();
                let size_info = super::math_overlay::grid_size_info(
                    layout.cols,
                    vertical.source_rows(layout.rows),
                    cell_w,
                    line_h,
                );
                if view.reading.panel.is_some() {
                    return view.math.clear_frame(&size_info, math_pixels_per_point);
                }
                // CLI identity must not disable grid math. The answer reader
                // replaces TerminalElement in TerminalView::render only while
                // actually open; merely detecting Codex/Claude is not a handoff.
                let Some(term) = view.session.as_ref().map(|session| session.term.clone()) else {
                    return view.math.clear_frame(&size_info, math_pixels_per_point);
                };
                let term = term.lock();
                view.math.plan_frame(
                    &term,
                    &size_info,
                    foreground,
                    font_px,
                    math_pixels_per_point,
                    |row| !vertical.covers(row),
                )
            })
        };
        // 位图预检必须在格子绘制之前、term 锁之外：合成不出位图的公式不能进
        // 覆盖掩码，否则源格被藏掉而公式又没画出来，屏幕上就是一片空白。旧壳
        // 的 draw_overlays 靠失败后补画 fallback 达到同一保证。
        let math_frame = self
            .view
            .update(cx, |view, cx| view.math.finalize_frame(pending_math_frame, scale_factor, cx));

        let vertical = self.view.read(cx).native_results.projection.borrow().clone();
        let art = self.view.update(cx, |view, _| {
            let screen =
                view.session.as_ref().map_or(0, |s| std::sync::Arc::as_ptr(&s.term) as usize);
            let (offset, source) =
                art_source.as_ref().map_or((0, &snap), |(offset, source)| (*offset, source));
            view.character_art.update(
                source,
                (screen, reading_epoch, alternate_screen, snap.cols),
                viewport_top_abs + offset,
                layout.cell_width.as_f32(),
                layout.line_height.as_f32(),
                mode.contains(TermMode::VI),
                |row| vertical.row(row + offset as f32),
                |row, col| {
                    let row = row as i64 + offset;
                    !vertical.covers_source_row(row)
                        && (row < 0
                            || (!math_frame.covers(row as usize, col)
                                && math_frame.project_cell(row as usize, col, layout.cols)
                                    == Some(col)))
                },
            );
            view.character_art.frame.shift_source(offset);
            view.character_art.frame.clone()
        });
        let row_y = |row: f32| layout.line_height * vertical.row(row);
        let cell_rect = |row: usize, start: usize, count: usize| -> Bounds<Pixels> {
            Bounds::new(
                point(
                    bounds.origin.x + layout.cell_width * start as f32,
                    bounds.origin.y + row_y(row as f32),
                ),
                size(layout.cell_width * count as f32, layout.line_height),
            )
        };
        let visual_column = |row: u16, source_column: u16| {
            math_frame.visual_column(row as usize, source_column as usize, layout.cols)
        };

        let target_col =
            snap.cursor.as_ref().map_or(0, |cursor| visual_column(cursor.row, cursor.col));
        let cursor_geometry = CursorGeometry {
            screen: (
                self.view
                    .read(cx)
                    .session
                    .as_ref()
                    .map_or(0, |s| std::sync::Arc::as_ptr(&s.term) as usize),
                alternate_screen,
                viewport_top_abs,
            ),
            grid: (layout.cols, layout.rows),
            metrics: (layout.cell_width.as_f32(), layout.line_height.as_f32(), scale_factor),
            projection_shift: snap
                .cursor
                .as_ref()
                .map_or(0, |c| target_col as i32 - i32::from(c.col)),
            row_projection_shift: snap
                .cursor
                .as_ref()
                .map_or(0.0, |c| vertical.row(c.row as f32) - c.row as f32),
            shape: snap.cursor.as_ref().map_or(CursorShape::Hidden, |c| c.shape),
        };
        let visual = self.view.update(cx, |view, cx| {
            view.visual_cursor(
                snap.cursor.as_ref(),
                target_col,
                cursor_geometry,
                vertical.scroll_state().map_or(snap.display_offset == 0, |(offset, _)| offset == 0),
                window,
                cx,
            )
        });
        let cursor_paint = visual.zip(snap.cursor.as_ref()).map(|(visual, cursor)| {
            let block_alpha = if theme_is_light {
                crate::display::ui::tokens::terminal_feedback::BLOCK_CURSOR_ALPHA_LIGHT
            } else {
                crate::display::ui::tokens::terminal_feedback::BLOCK_CURSOR_ALPHA_DARK
            };
            let stroke_alpha = if theme_is_light {
                crate::display::ui::tokens::terminal_feedback::STROKE_CURSOR_ALPHA_LIGHT
            } else {
                crate::display::ui::tokens::terminal_feedback::STROKE_CURSOR_ALPHA_DARK
            };
            CursorPaint {
                rect: Bounds::new(
                    point(
                        bounds.origin.x + layout.cell_width * visual.col as f32,
                        bounds.origin.y + layout.line_height * visual.row as f32,
                    ),
                    size(
                        layout.cell_width * if cursor.wide { 2.0 } else { 1.0 },
                        layout.line_height,
                    ),
                ),
                shape: cursor.shape,
                focused,
                visible: cursor_visible,
                block_color: if host_cursor_follows_theme {
                    rgba_rgb(theme_anchor, block_alpha)
                } else {
                    theme.cursor
                },
                stroke: if host_cursor_follows_theme {
                    rgba_rgb(theme_anchor, stroke_alpha)
                } else {
                    match cursor.shape {
                        CursorShape::Beam | CursorShape::Underline => {
                            theme.cursor_stroke.unwrap_or(theme.cursor)
                        },
                        _ => theme.cursor,
                    }
                },
                text_color: (!host_cursor_follows_theme)
                    .then(|| theme.cursor_text.unwrap_or(theme.background).into()),
            }
        });

        for run in &snap.bg_runs {
            let mut paint = |start: u16, end: u16, color: Color| {
                if start >= end {
                    return;
                }
                let color = theme.resolve_styled(color, &overrides, false, run.dim);
                for visual in math_frame.projected_runs(
                    run.row as usize,
                    start as usize..end as usize,
                    layout.cols,
                    true,
                ) {
                    window.paint_quad(fill(
                        cell_rect(run.row as usize, visual.start, visual.len()),
                        color,
                    ));
                }
            };
            if let Some(cursor) = app_cursor {
                if run.row == cursor.row {
                    let skip_end = cursor.col.saturating_add(if cursor.wide { 2 } else { 1 });
                    if run.start < skip_end && cursor.col < run.end {
                        paint(run.start, cursor.col, run.color);
                        paint(skip_end, run.end, run.color);
                        continue;
                    }
                }
            }
            paint(run.start, run.end, run.color);
        }
        let selection_fill = if is_default_selection(&theme) {
            let alpha = if theme_is_light {
                crate::display::ui::tokens::terminal_feedback::SELECTION_ALPHA_LIGHT
            } else {
                crate::display::ui::tokens::terminal_feedback::SELECTION_ALPHA_DARK
            };
            rgba_rgb(theme_anchor, alpha)
        } else {
            theme.selection
        };
        for run in &snap.selection_runs {
            for visual in math_frame.projected_runs(
                run.row as usize,
                run.start as usize..run.end as usize,
                layout.cols,
                false,
            ) {
                art.spans(
                    i64::from(run.row),
                    visual,
                    vertical.row(f32::from(run.row)),
                    |columns, y, h| {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(
                                    bounds.origin.x + layout.cell_width * columns.start as f32,
                                    bounds.origin.y + layout.line_height * y,
                                ),
                                size(
                                    layout.cell_width * columns.len() as f32,
                                    layout.line_height * h,
                                ),
                            ),
                            selection_fill,
                        ));
                    },
                );
            }
        }
        self.paint_reading_highlight(bounds, layout, viewport_top_abs, window, cx);
        let selection_foreground = theme.selection_foreground;
        let selected_foreground = |row: u16, col: u16| -> Option<Rgba> {
            let foreground = selection_foreground?;
            snap.selection_runs
                .iter()
                .any(|run| run.row == row && run.start <= col && col < run.end)
                .then_some(foreground)
        };

        if let Some(cursor) = &cursor_paint {
            cursor.paint_background(window);
        }
        // CC/Codex：DECSCUSR Hidden 后自己画反色空格。旧壳把那格从反色黑
        // 改成叠在主题底上的 theme_anchor；块元素则只换前景，保留字形。
        let app_cursor_color = app_cursor.map(|cursor| {
            let alpha = if theme_is_light {
                crate::display::ui::tokens::terminal_feedback::BLOCK_CURSOR_ALPHA_LIGHT
            } else {
                crate::display::ui::tokens::terminal_feedback::BLOCK_CURSOR_ALPHA_DARK
            };
            let base = if cursor.cell_ch == ' ' {
                rgb_from_rgba(theme.background)
            } else {
                rgb_from_rgba(theme.resolve(cursor.cell_bg, &overrides, false))
            };
            let (color, _) =
                crate::display::content::composite_overlay(theme_anchor, alpha, base, 1.0);
            rgba_rgb(color, 1.0)
        });
        if let Some(cursor) = app_cursor {
            if cursor.cell_ch == ' ' {
                if let Some(color) = app_cursor_color {
                    let width = if cursor.wide { 2 } else { 1 };
                    window.paint_quad(fill(
                        cell_rect(
                            cursor.row as usize,
                            visual_column(cursor.row, cursor.col),
                            width,
                        ),
                        color,
                    ));
                }
            }
        }

        let (font, bold_font, italic_font, bold_italic_font, font_size, ligatures) = {
            let view = self.view.read(cx);
            (
                view.font.clone(),
                view.font_bold.clone(),
                view.font_italic.clone(),
                view.font_bold_italic.clone(),
                view.font_size,
                view.ligatures,
            )
        };
        // 全宽（CJK 等）bold run 的字形策略（设置 `cjk_bold_regular`，默认
        // 开）：bold 只提亮颜色（resolve 已做），字形保持 Regular——旧壳
        // `wide_bold_use_regular` 的同义移植。CJK 假粗体在小字号糊成一团，
        // 这是旧壳早已裁定过的取舍。
        let cjk_bold_regular = cx
            .try_global::<crate::gpui_shell::config::Settings>()
            .map(|settings| settings.cjk_bold_regular)
            .unwrap_or(true);
        let cjk_fonts = cx
            .try_global::<crate::gpui_shell::config::Settings>()
            .and_then(|settings| settings.font_cjk.clone());
        let pick_font = |bold: bool, italic: bool, wide: bool| {
            let bold = bold && !(wide && cjk_bold_regular);
            if let Some(fonts) = cjk_fonts.as_ref().filter(|_| wide) {
                return fonts[usize::from(bold) + 2 * usize::from(italic)].clone();
            }
            match (bold, italic) {
                (false, false) => font.clone(),
                (true, false) => bold_font.clone(),
                (false, true) => italic_font.clone(),
                (true, true) => bold_italic_font.clone(),
            }
        };
        // 内建几何字形（框线/块元素/Powerline）：不走字体，直接以图元填充。
        // 几何由渲染合同裁定（含设备像素吸附），保证盖满单元格、相邻无缝
        // —— CJK 字体下的框线错位就此根治。
        let scale = window.scale_factor();
        for glyph in &snap.box_glyphs {
            if math_frame.covers(glyph.row as usize, glyph.col as usize) {
                continue;
            }
            let Some(visual_col) =
                math_frame.project_cell(glyph.row as usize, glyph.col as usize, layout.cols)
            else {
                continue;
            };
            let fg = if app_cursor
                .is_some_and(|cursor| cursor.row == glyph.row && cursor.col == glyph.col)
            {
                app_cursor_color.unwrap_or_else(|| {
                    theme.resolve_styled(glyph.fg, &overrides, glyph.bold, glyph.dim)
                })
            } else if let Some(foreground) = selected_foreground(glyph.row, glyph.col) {
                foreground
            } else {
                theme.resolve_styled(glyph.fg, &overrides, glyph.bold, glyph.dim)
            };
            let span = if glyph.wide { 2.0 } else { 1.0 };
            let (glyph_row, glyph_height) = art.cell(
                usize::from(glyph.row),
                usize::from(glyph.col),
                vertical.row(f32::from(glyph.row)),
            );
            let Some(prims) = boxdraw::primitives(
                glyph.ch,
                layout.cell_width.as_f32() * span,
                layout.line_height.as_f32() * glyph_height,
                scale,
            ) else {
                continue;
            };
            let origin = point(
                snap_to_device(bounds.origin.x + layout.cell_width * visual_col as f32, scale),
                snap_to_device(bounds.origin.y + layout.line_height * glyph_row, scale),
            );
            paint_box_glyph(window, &prims, origin, fg);
            if let Some(cursor) = &cursor_paint {
                let cell_bounds =
                    Bounds::new(origin, size(layout.cell_width * span, layout.line_height));
                if let Some(color) = cursor.inverted_color(cell_bounds) {
                    window.with_content_mask(Some(ContentMask { bounds: cursor.rect }), |window| {
                        paint_box_glyph(window, &prims, origin, color.into());
                    });
                }
            }
        }

        // 连字仅合并同一行内同样式的窄 ASCII 格，光标、选区和公式
        // 投影边界仍逐格裁定。字形簇的原点始终由固定网格决定。
        for seg in &snap.segments {
            let mut cells = seg.cells.as_slice();
            while let Some(cell) = cells.first() {
                let remaining = cells;
                cells = &cells[1..];
                // 被公式覆盖的源格不画原文（公式直接落在卡底上，与旧壳
                // CoverageMask 合同一致；计划失败的公式不进掩码、原文保留）。
                if math_frame.covers(seg.row as usize, cell.col as usize) {
                    continue;
                }
                let Some(visual_col) =
                    math_frame.project_cell(seg.row as usize, cell.col as usize, layout.cols)
                else {
                    continue;
                };
                let fg: Hsla = if let Some(foreground) = selected_foreground(seg.row, cell.col) {
                    foreground.into()
                } else {
                    theme.resolve_styled(cell.fg, &overrides, cell.bold, cell.dim).into()
                };
                let dashed_link = dashed.contains_key(&(seg.row, cell.col));
                let underline = (cell.underline && !dashed_link).then(|| UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(fg),
                    wavy: false,
                });
                let strikethrough = cell
                    .strikethrough
                    .then(|| gpui::StrikethroughStyle { thickness: px(1.0), color: Some(fg) });
                let run = TextRun {
                    len: cell.text.len(),
                    font: pick_font(cell.bold, cell.italic, seg.wide),
                    color: fg,
                    background_color: None,
                    underline,
                    strikethrough,
                };
                let (text_row, text_height) = art.cell(
                    usize::from(seg.row),
                    usize::from(cell.col),
                    vertical.row(f32::from(seg.row)),
                );
                let text_line_height = layout.line_height * text_height;
                let origin = point(
                    bounds.origin.x + layout.cell_width * visual_col as f32,
                    bounds.origin.y + layout.line_height * text_row,
                );
                let count = if ligatures && !seg.wide && !dashed_link && text_height == 1.0 {
                    super::ligatures::span_len(remaining, |next, offset| {
                        !math_frame.covers(seg.row as usize, next.col as usize)
                            && art.same_region(
                                seg.row as usize,
                                cell.col as usize,
                                next.col as usize,
                            )
                            && math_frame.project_cell(
                                seg.row as usize,
                                next.col as usize,
                                layout.cols,
                            ) == Some(visual_col + offset)
                            && selected_foreground(seg.row, next.col)
                                == selected_foreground(seg.row, cell.col)
                            && !dashed.contains_key(&(seg.row, next.col))
                    })
                } else {
                    1
                };
                if count > 1 {
                    let text: String =
                        remaining[..count].iter().map(|cell| cell.text.as_str()).collect();
                    let shaped = super::ligatures::shape_ascii_span(
                        window.text_system(),
                        text.into(),
                        font_size,
                        run.clone(),
                        layout.cell_width,
                    );
                    let _ = shaped.paint(
                        origin,
                        text_line_height,
                        gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    if let Some(cursor) = &cursor_paint {
                        cursor.paint_inverted_text(
                            &shaped,
                            run,
                            origin,
                            text_line_height,
                            window,
                            cx,
                        );
                    }
                    cells = &remaining[count..];
                } else {
                    let shaped = shape_cell_text(
                        window.text_system(),
                        &cell.text,
                        font_size,
                        &run,
                        // 宽字符首格占两列；其余格逐列。
                        layout.cell_width * if seg.wide { 2.0 } else { 1.0 },
                        seg.wide,
                    );
                    let _ = shaped.paint(
                        origin,
                        text_line_height,
                        gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    if let Some(cursor) = &cursor_paint {
                        cursor.paint_inverted_text(
                            &shaped,
                            run,
                            origin,
                            text_line_height,
                            window,
                            cx,
                        );
                    }
                }
            }
        }

        if let Some((offset, source)) = &art_source {
            super::character_art::paint_overflow(
                &art,
                source,
                *offset,
                snap.rows,
                bounds.origin,
                (layout.cell_width, layout.line_height),
                &theme,
                &overrides,
                selection_fill,
                selection_foreground,
                font_size,
                &pick_font,
                window,
                cx,
            );
        }

        // Link decoration follows grid columns, including wide-character spacer
        // cells and spaces omitted by text shaping. Every cell shares one dash
        // phase, so font fallback and ASCII/CJK boundaries cannot restart it.
        for (&(row, col), cell) in &dashed {
            if math_frame.covers(row as usize, col as usize) {
                continue;
            }
            let Some(visual_col) = math_frame.project_cell(row as usize, col as usize, layout.cols)
            else {
                continue;
            };
            let color = if let Some(foreground) = selected_foreground(row, col) {
                foreground
            } else {
                theme.resolve_styled(cell.fg, &overrides, cell.bold, cell.dim)
            };
            let (y, h) = art.cell(row as usize, col as usize, vertical.row(f32::from(row)));
            let rect = Bounds::new(
                point(
                    bounds.origin.x + layout.cell_width * visual_col as f32,
                    bounds.origin.y + layout.line_height * y,
                ),
                size(layout.cell_width, layout.line_height * h),
            );
            super::link_underline::paint(window, rect, bounds.origin.x, color.into());
            if let Some(cursor) = &cursor_paint {
                if let Some(color) = cursor.inverted_color(rect) {
                    window.with_content_mask(Some(ContentMask { bounds: cursor.rect }), |window| {
                        super::link_underline::paint(window, rect, bounds.origin.x, color);
                    });
                }
            }
        }

        // 公式位图画在格子文本之后、装饰（ghost/光标/滚动条）之前，
        // 与旧壳 draw_rects → draw_overlays 的次序一致。
        if !math_frame.is_empty() {
            super::math_overlay::paint_frame(
                &math_frame,
                bounds.origin,
                (layout.cell_width.as_f32(), layout.line_height.as_f32()),
                math_pixels_per_point,
                Rgba { a: 1.0, ..selection_fill },
                &|y| row_y(y / layout.line_height.as_f32()).as_f32(),
                window,
                cx,
            );
        }

        super::molecule_overlay::paint(
            &self.view,
            &snap,
            bounds,
            layout.cell_width,
            layout.line_height,
            !theme_is_light,
            window,
            cx,
        );

        let inline_images = self.view.update(cx, |view, _| view.inline_images.frame_images());
        let image_runs = math_frame.project_image_runs(&snap.image_runs, layout.cols);
        super::inline_image::paint(
            &inline_images,
            &image_runs,
            bounds,
            layout.cell_width,
            layout.line_height,
            &row_y,
            window,
        );

        if snap.cursor.is_none() {
            super::effects::paint(
                &self.view, bounds, &theme, &overrides, None, focused, window, cx,
            );
        }

        if let Some(cursor) = &snap.cursor {
            let cursor_visual_col = visual_column(cursor.row, cursor.col);
            // 内联 ghost 余量与弹窗补全：结果由 view 在本帧 render 时算好
            // （引擎与旧壳共享），元素只负责画。IME 组合中让位给 preedit，
            // 与旧壳同一抑制条件；窗口失焦不灭（对齐旧壳 draw_pane）。
            let (ghost_text, popup_items, popup_selected, popup_offset, popup_hovered) = {
                let view = self.view.read(cx);
                let ime_active = view.marked_text.as_deref().is_some_and(|m| !m.is_empty());
                let same_frame =
                    view.suggest_anchor == Some((cursor.row as usize, cursor.col as usize));
                if ime_active || !same_frame {
                    (None, Vec::new(), None, 0, None)
                } else {
                    (
                        (!view.suggest.suggestion.is_empty())
                            .then(|| view.suggest.suggestion.clone()),
                        view.suggest.completion_items.clone(),
                        view.suggest.completion_selected,
                        view.completion_viewport.offset,
                        view.completion_viewport.hovered,
                    )
                }
            };
            if ghost_text.is_some() || !popup_items.is_empty() {
                let colors = crate::gpui_shell::theme::completion_colors(cx, theme.background);
                if let Some(ghost) = &ghost_text {
                    let avail = layout.cols.saturating_sub(cursor_visual_col);
                    if avail > 0 {
                        grid_text(
                            window,
                            cx,
                            ghost,
                            &font,
                            font_size,
                            colors.ghost,
                            point(
                                bounds.origin.x + layout.cell_width * cursor_visual_col as f32,
                                bounds.origin.y + row_y(cursor.row as f32),
                            ),
                            layout.cell_width,
                            layout.line_height,
                            avail,
                        );
                    }
                }
            }

            // Stroke shapes stay above completion ghost text; the IME anchor below is logical.
            if let Some(cursor) = &cursor_paint {
                cursor.paint_foreground(window);
            }

            // IME 组合文本锚点与预编辑串：跟随光标单元格。
            // 后处理位于真实终端与光标之后，补齐菜单和预编辑串之前。

            super::effects::paint(
                &self.view,
                bounds,
                &theme,
                &overrides,
                cursor_paint.as_ref(),
                focused,
                window,
                cx,
            );
            let colors = crate::gpui_shell::theme::completion_colors(cx, theme.background);
            if !popup_items.is_empty() {
                paint_completion_popup(
                    window,
                    cx,
                    &popup_items,
                    popup_selected,
                    popup_offset,
                    popup_hovered,
                    vertical.row(cursor.row as f32).max(0.0) as usize,
                    cursor_visual_col,
                    layout,
                    &bounds,
                    &colors,
                    &font,
                    font_size,
                );
            }

            let anchor = cell_rect(cursor.row as usize, cursor_visual_col, 1);
            let marked = self.view.read(cx).marked_text.clone();
            self.view.update(cx, |view, _| view.ime_bounds = anchor);
            if let Some(marked) = marked.filter(|m| !m.is_empty()) {
                let marked = crate::text_preview::single_line_label(&marked).into_owned();
                let run = TextRun {
                    len: marked.len(),
                    font: font.clone(),
                    color: theme.foreground.into(),
                    background_color: None,
                    underline: Some(UnderlineStyle {
                        thickness: px(1.0),
                        color: Some(theme.foreground.into()),
                        wavy: false,
                    }),
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(
                    SharedString::from(marked),
                    font_size,
                    &[run],
                    None,
                );
                let bg = Bounds::new(anchor.origin, size(shaped.width, layout.line_height));
                window.paint_quad(fill(bg, theme.background));
                let _ = shaped.paint(
                    anchor.origin,
                    layout.line_height,
                    gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }

        // Overlay 滚动条：贴着底部时拇指为 None 不画，滚进历史才浮在网格右缘。
        // 几何来自 view 的单一真值源——命中测试拿的是同一个矩形（旧壳
        // `draw_scrollbar` / `scrollbar_grab` 共用 `scrollbar_geometry` 同构）。
        let (dragging, thumb) = {
            let view = self.view.read(cx);
            (view.scrollbar_dragging(), view.scrollbar_thumb(snap.display_offset, history))
        };
        if let Some(thumb) = thumb {
            let color = if dragging {
                cx.theme().scrollbar_thumb_hover
            } else {
                cx.theme().scrollbar_thumb
            };
            let radius = thumb.size.width / 2.0;
            window.paint_quad(fill(thumb, color).corner_radii(radius));
        }

        let (bell_flash, link_hover) = {
            let view = self.view.read(cx);
            (view.bell_flash, view.link_hover.clone())
        };
        if bell_flash {
            let mut flash = theme.foreground;
            flash.a = 0.12;
            window.paint_quad(fill(bounds, flash));
        }
        if let Some(hover) = link_hover {
            window.set_cursor_style(CursorStyle::PointingHand, &layout.hitbox);
            let anchor_col = math_frame.visual_column(
                hover.anchor_row as usize,
                hover.anchor_col as usize,
                layout.cols,
            );
            paint_link_preview(
                window,
                cx,
                &hover.preview,
                vertical.row(hover.anchor_row as f32).max(0.0) as usize,
                anchor_col,
                layout,
                &bounds,
                &font,
                font_size,
            );
        }
    }
}

/// Align geometry-only terminal primitives to the device pixel grid. Cell
/// widths/heights are already measured in device pixels and converted back to
/// logical units, but a pane origin can still be fractional after a split or
/// DPI-scaled layout. Rounding the absolute origin keeps box-drawing fills and
/// polygon edges on the same physical pixels as their neighbouring cells.
pub(super) fn snap_to_device(value: Pixels, scale: f32) -> Pixels {
    let scale = scale.max(0.5);
    px((value.as_f32() * scale).round() / scale)
}

#[allow(clippy::too_many_arguments)]
fn paint_link_preview(
    window: &mut Window,
    cx: &mut App,
    preview: &str,
    anchor_row: usize,
    anchor_col: usize,
    layout: &TermLayout,
    bounds: &Bounds<Pixels>,
    font: &gpui::Font,
    font_size: Pixels,
) {
    let preview = crate::text_preview::single_line_label(preview);
    let line =
        if anchor_row + 1 < layout.rows { anchor_row + 1 } else { anchor_row.saturating_sub(1) };
    let label_size = px(font_size.as_f32() * 0.85);
    let run = TextRun {
        len: preview.len(),
        font: font.clone(),
        color: cx.theme().popover_foreground,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window.text_system().shape_line(
        SharedString::from(preview.into_owned()),
        label_size,
        &[run],
        None,
    );
    let pad = px(8.0);
    let bubble_w = shaped.width + pad * 2.0;
    let bubble_h = layout.line_height * 0.85 + pad;
    let max_x = (bounds.origin.x + bounds.size.width - bubble_w).max(bounds.origin.x);
    let x = (bounds.origin.x + layout.cell_width * anchor_col as f32).min(max_x);
    let y =
        bounds.origin.y + layout.line_height * line as f32 + (layout.line_height - bubble_h) * 0.5;
    let bubble = Bounds::new(point(x, y), size(bubble_w, bubble_h));
    window.paint_quad(fill(bubble, cx.theme().popover).corner_radii(px(6.0)));
    window.paint_quad(
        outline(bubble, cx.theme().border, gpui::BorderStyle::Solid).corner_radii(px(6.0)),
    );
    let _ = shaped.paint(
        point(x + pad, y + (bubble_h - layout.line_height * 0.85) * 0.5),
        layout.line_height * 0.85,
        gpui::TextAlign::Left,
        None,
        window,
        cx,
    );
}

#[path = "element/completion_popup.rs"]
mod completion_popup;
use completion_popup::paint_completion_popup;
pub(super) use completion_popup::{CompletionPopupLayout, completion_popup_layout};

fn rgba_channels(color: Rgba) -> (u8, u8, u8) {
    (
        (color.r * 255.0).round() as u8,
        (color.g * 255.0).round() as u8,
        (color.b * 255.0).round() as u8,
    )
}

fn is_default_host_cursor(palette: &super::colors::Palette) -> bool {
    rgba_channels(palette.cursor) == default_cursor_rgb()
}

fn is_default_selection(palette: &super::colors::Palette) -> bool {
    rgba_channels(palette.selection) == default_cursor_rgb()
        && (palette.selection.a - 0.60).abs() < 0.05
}

fn default_cursor_rgb() -> (u8, u8, u8) {
    match crate::config::color::NEBULA_DEFAULT_CURSOR.background {
        crate::display::color::CellRgb::Rgb(rgb) => (rgb.r, rgb.g, rgb.b),
        _ => (0x49, 0x4d, 0x72),
    }
}

pub(super) fn rgb_from_rgba(color: Rgba) -> crate::display::color::Rgb {
    let (r, g, b) = rgba_channels(color);
    crate::display::color::Rgb::new(r, g, b)
}

pub(super) fn rgba_rgb(color: crate::display::color::Rgb, alpha: f32) -> Rgba {
    Rgba {
        r: f32::from(color.r) / 255.0,
        g: f32::from(color.g) / 255.0,
        b: f32::from(color.b) / 255.0,
        a: alpha,
    }
}

fn themed_anchor(palette: &super::colors::Palette, cx: &App) -> (crate::display::color::Rgb, bool) {
    let sk = crate::gpui_shell::theme::resolved_skin(cx);
    // ANSI magenta = index 5；旧壳 `display.colors[NamedColor::Magenta]`。
    let magenta = rgb_from_rgba(palette.ansi[5]);
    let mix = if sk.is_light {
        crate::display::ui::tokens::terminal_feedback::ANCHOR_NEUTRAL_MIX_LIGHT
    } else {
        crate::display::ui::tokens::terminal_feedback::ANCHOR_NEUTRAL_MIX_DARK
    };
    (crate::display::content::mix_rgb(magenta, sk.ink_dim, mix), sk.is_light)
}

#[cfg(test)]
mod tests {
    use super::{completion_popup_layout, snap_to_device};
    use crate::display::{NebulaCompletionItem, NebulaCompletionKind};

    mod app_color_resolution {
        use nebula_terminal::render::{RenderSnapshot, SnapshotConfig};
        use nebula_terminal::term::color::Colors;
        use nebula_terminal::term::test::TermSize;
        use nebula_terminal::term::{Config, Term};
        use nebula_terminal::vte::ansi::{self, Color, NamedColor};

        use super::super::{Palette, resolve_app_colors_into, rgb_from_rgba};
        use crate::display::terminal_color::TerminalColorResolver;
        use crate::display::ui::tokens::terminal_feedback::FIXED_TEXT_MIN_CONTRAST;

        /// 把一串字节喂进真终端再截快照——`RenderSnapshot` 只能这么造，顺带把
        /// 「SGR 落到哪个 `Color` 变体」这段也一起钉住。
        fn snapshot_of(bytes: &[u8]) -> RenderSnapshot {
            let size = TermSize::new(40, 2);
            let mut term =
                Term::new(Config::default(), &size, nebula_terminal::event::VoidListener);
            let mut parser: ansi::Processor = ansi::Processor::new();
            parser.advance(&mut term, bytes);
            RenderSnapshot::capture(&term, &SnapshotConfig { rows: 2, cols: 40 })
        }

        fn first_cell_fg(snap: &RenderSnapshot) -> Color {
            snap.segments.first().expect("应有一段文字").cells.first().expect("应有一格").fg
        }

        fn resolved(bytes: &[u8]) -> (Color, Palette) {
            let theme = Palette::default();
            let mut snap = snapshot_of(bytes);
            let mut resolver = TerminalColorResolver::default();
            resolve_app_colors_into(&mut snap, &theme, &Colors::default(), &mut resolver);
            (first_cell_fg(&snap), theme)
        }

        /// 应用写死的 truecolor 在当前底色上读不出来，就得被拉到最低对比度。
        /// 这是「深色主题下 codex 挑的配色、切成浅色主题后一片糊」的那条路。
        #[test]
        fn unreadable_truecolor_foreground_is_pulled_to_the_minimum_contrast() {
            // #1a1d3a 压在默认底 #080a18 上，对比度远不到 4.5。
            let (fg, theme) = resolved(b"\x1b[38;2;26;29;58mnearly invisible");
            let Color::Spec(rgb) = fg else {
                panic!("写死色必须被矫正成具体色，实得 {fg:?}")
            };
            let bg = rgb_from_rgba(theme.background);
            assert!(
                rgb.contrast(*bg) >= FIXED_TEXT_MIN_CONTRAST,
                "矫正后仍不可读：{rgb:?} on {bg:?}"
            );
        }

        /// Readable ANSI text keeps its original color identity.
        #[test]
        fn theme_owned_ansi_colors_are_left_alone() {
            let (fg, _) = resolved(b"\x1b[31mred text");
            assert_eq!(fg, Color::Named(NamedColor::Red));
        }

        #[test]
        fn ansi_input_and_osc_foreground_are_readable_on_light_surfaces() {
            let mut theme = Palette::default();
            theme.background = gpui::rgb(0xfcfbf9);
            theme.foreground = gpui::rgb(0x1a1a1a);
            theme.ansi[7] = gpui::rgb(0xdddddd);
            theme.ansi[15] = gpui::rgb(0xffffff);
            for bytes in [b"\x1b[37m/seagull".as_slice(), b"\x1b[97mURL", b"\x1b[38;5;7mtext"] {
                let mut snap = snapshot_of(bytes);
                let mut resolver = TerminalColorResolver::default();
                resolve_app_colors_into(&mut snap, &theme, &Colors::default(), &mut resolver);
                let fg =
                    rgb_from_rgba(theme.resolve(first_cell_fg(&snap), &Colors::default(), false));
                assert!(fg.contrast(*rgb_from_rgba(theme.background)) >= FIXED_TEXT_MIN_CONTRAST);
            }
            let mut overrides = Colors::default();
            overrides[NamedColor::Foreground] = Some(ansi::Rgb { r: 238, g: 238, b: 238 });
            let mut snap = snapshot_of("你好".as_bytes());
            let mut resolver = TerminalColorResolver::default();
            resolve_app_colors_into(&mut snap, &theme, &overrides, &mut resolver);
            let fg = rgb_from_rgba(theme.resolve(first_cell_fg(&snap), &overrides, false));
            assert!(fg.contrast(*rgb_from_rgba(theme.background)) >= FIXED_TEXT_MIN_CONTRAST);
        }

        /// 图形字符（Nerd Font 私用区、emoji）的颜色表达图形本身。哪怕它写死了
        /// 一个在当前底色上很淡的色，也不能矫正——图标被改色就是另一张图了。
        #[test]
        fn graphic_glyphs_keep_their_own_color() {
            let mut bytes = b"\x1b[38;2;26;29;58m".to_vec();
            // U+F256 nf-fa-hand_paper_o，落在 is_terminal_graphic 的 PUA 区间。
            bytes.extend("\u{f256}".as_bytes());
            let (fg, _) = resolved(&bytes);
            assert!(
                matches!(fg, Color::Spec(rgb) if (rgb.r, rgb.g, rgb.b) == (26, 29, 58)),
                "图形字符的写死色必须原样保留，实得 {fg:?}"
            );
        }
    }

    #[test]
    fn popup_keeps_a_single_short_exact_command_visible() {
        let items = [NebulaCompletionItem {
            replace_chars: 0,
            replace_after_chars: 0,
            label: "cat".to_owned(),
            insert: " ".to_owned(),
            kind: NebulaCompletionKind::Command,
        }];

        let popup = completion_popup_layout(
            &items,
            Some(0),
            0,
            2,
            7,
            24,
            80,
            gpui::px(8.0),
            gpui::px(21.0),
        )
        .expect("短命令的精确候选也必须形成可见面板");
        assert_eq!(popup.rows, 1);
        assert!(popup.label_width >= 3);
    }

    #[test]
    fn popup_layout_preserves_the_unselected_state() {
        let items = [NebulaCompletionItem {
            replace_chars: 0,
            replace_after_chars: 0,
            label: "git pull upstream".to_owned(),
            insert: " upstream".to_owned(),
            kind: NebulaCompletionKind::History,
        }];

        let popup =
            completion_popup_layout(&items, None, 0, 2, 7, 24, 80, gpui::px(8.0), gpui::px(21.0))
                .expect("空选中态仍应显示候选面板");
        assert_eq!(popup.selected, None);
        assert_eq!(popup.offset, 0);
    }

    #[test]
    fn scrolling_is_independent_of_selection_and_popup_position() {
        let items = (0..30)
            .map(|index| NebulaCompletionItem {
                replace_chars: 0,
                replace_after_chars: 0,
                label: format!("command-{index}"),
                insert: format!("{index}"),
                kind: NebulaCompletionKind::Command,
            })
            .collect::<Vec<_>>();
        for cursor_row in [2, 22] {
            let popup = completion_popup_layout(
                &items,
                Some(0),
                10,
                cursor_row,
                7,
                24,
                80,
                gpui::px(8.0),
                gpui::px(21.0),
            )
            .unwrap();
            assert_eq!(popup.offset, 10);
            assert_eq!(popup.selected, Some(0));
            let (track, thumb) = popup
                .scrollbar_bounds(gpui::point(gpui::px(0.0), gpui::px(0.0)), items.len())
                .unwrap();
            assert!(thumb.origin.y >= track.origin.y);
            assert!(thumb.bottom() <= track.bottom());
        }
    }

    #[test]
    fn popup_flips_above_the_cursor_near_the_bottom_edge() {
        let items = [NebulaCompletionItem {
            replace_chars: 0,
            replace_after_chars: 0,
            label: "completion.rs".to_owned(),
            insert: "ompletion.rs".to_owned(),
            kind: NebulaCompletionKind::File,
        }];

        let line_height = gpui::px(21.0);
        let cursor_row = 22;
        let popup = completion_popup_layout(
            &items,
            None,
            0,
            cursor_row,
            7,
            24,
            80,
            gpui::px(8.0),
            line_height,
        )
        .expect("底部空间不足时仍应在光标上方显示候选");
        let cursor_top = line_height * cursor_row;
        assert!(popup.content_y + popup.row_height < cursor_top);
    }

    #[test]
    fn boxdraw_origin_snaps_in_absolute_device_pixels() {
        let snapped = snap_to_device(gpui::px(10.2), 2.0);
        assert!((snapped.as_f32() - 10.0).abs() < 1e-5);

        let snapped = snap_to_device(gpui::px(10.25), 1.5);
        assert!((snapped.as_f32() - 10.0).abs() < 1e-5);
    }
}
