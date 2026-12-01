//! Terminal completion popup geometry, icons, and painting (including `AI` candidates).

use gpui::{App, Bounds, Hsla, PathBuilder, Pixels, Window, fill, outline, point, px, size};

use super::{TermLayout, grid_text};

const COMPLETION_PANEL_WIDTH: f32 = 520.0;
const COMPLETION_PANEL_PAD: f32 = 4.0;
const COMPLETION_PANEL_GAP: f32 = 6.0;
const COMPLETION_ROW_HEIGHT: f32 = 36.0;
const COMPLETION_ROW_LEFT_PAD: f32 = 8.0;
const COMPLETION_ROW_RIGHT_PAD: f32 = 9.0;
const COMPLETION_ICON_WIDTH: f32 = 22.0;
const COMPLETION_ICON_SIZE: f32 = 17.0;
const COMPLETION_COLUMN_GAP: f32 = 8.0;
const COMPLETION_TAG_WIDTH: f32 = 46.0;

#[derive(Clone, Copy)]
enum CompletionVisualKind {
    History,
    Command,
    Directory,
    Rust,
    Toml,
    Markdown,
    File,
    Ai,
}

fn completion_visual_kind(item: &crate::display::NebulaCompletionItem) -> CompletionVisualKind {
    use crate::display::NebulaCompletionKind;

    match item.kind {
        NebulaCompletionKind::History => CompletionVisualKind::History,
        NebulaCompletionKind::Command => CompletionVisualKind::Command,
        NebulaCompletionKind::Dir => CompletionVisualKind::Directory,
        NebulaCompletionKind::Ai => CompletionVisualKind::Ai,
        NebulaCompletionKind::File => {
            // 候选 label 保留真实扩展名；先按 Path 解析，避免把目录名中间的点
            // 或命令参数误认成文件类型。引号只可能包住整段显示文本。
            let label = item.label.trim_matches(|c| c == '"' || c == '\'');
            match std::path::Path::new(label).extension().and_then(|ext| ext.to_str()) {
                Some(ext) if ext.eq_ignore_ascii_case("rs") => CompletionVisualKind::Rust,
                Some(ext) if ext.eq_ignore_ascii_case("toml") => CompletionVisualKind::Toml,
                Some(ext)
                    if ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown") =>
                {
                    CompletionVisualKind::Markdown
                },
                _ => CompletionVisualKind::File,
            }
        },
    }
}

fn completion_tag(kind: CompletionVisualKind) -> &'static str {
    match kind {
        CompletionVisualKind::History => "HIS",
        CompletionVisualKind::Command => "CMD",
        CompletionVisualKind::Directory => "DIR",
        CompletionVisualKind::Rust => "RS",
        CompletionVisualKind::Toml => "TOML",
        CompletionVisualKind::Markdown => "MD",
        CompletionVisualKind::File => "FILE",
        CompletionVisualKind::Ai => "AI",
    }
}

fn completion_kind_color(
    colors: &crate::gpui_shell::theme::CompletionColors,
    kind: CompletionVisualKind,
) -> Hsla {
    match kind {
        CompletionVisualKind::History => colors.history,
        CompletionVisualKind::Command => colors.command,
        CompletionVisualKind::Directory => colors.directory,
        CompletionVisualKind::Rust => colors.rust_file,
        CompletionVisualKind::Toml => colors.toml,
        CompletionVisualKind::Markdown => colors.markdown,
        CompletionVisualKind::File => colors.file,
        CompletionVisualKind::Ai => colors.command,
    }
}

fn completion_cells(text: &str) -> usize {
    use unicode_width::UnicodeWidthChar as _;

    text.chars().map(|c| c.width().unwrap_or(0)).sum()
}

fn completion_label_parts(item: &crate::display::NebulaCompletionItem) -> (&str, &str) {
    if !item.insert.is_empty() && item.label.ends_with(&item.insert) {
        item.label.split_at(item.label.len() - item.insert.len())
    } else {
        ("", &item.label)
    }
}

/// 绘制与命中共用的像素几何。这里刻意不再用终端 cell 拼凑 UI 列：
/// 22px 图标槽、两段 8px 间距和 46px 标签槽必须与 HTML 原型一一对应。
#[derive(Clone, Copy)]
pub(in crate::gpui_shell::terminal) struct CompletionPopupLayout {
    pub(super) content_x: Pixels,
    pub(super) content_y: Pixels,
    pub(super) content_width: Pixels,
    pub row_height: Pixels,
    pub offset: usize,
    pub rows: usize,
    pub label_width: usize,
    pub selected: Option<usize>,
}

impl CompletionPopupLayout {
    pub(in crate::gpui_shell::terminal) fn content_bounds(
        self,
        origin: gpui::Point<Pixels>,
    ) -> Bounds<Pixels> {
        Bounds::new(
            point(origin.x + self.content_x, origin.y + self.content_y),
            size(self.content_width, self.row_height * self.rows),
        )
    }

    pub(in crate::gpui_shell::terminal) fn panel_bounds(
        self,
        origin: gpui::Point<Pixels>,
    ) -> Bounds<Pixels> {
        let content = self.content_bounds(origin);
        let pad = px(COMPLETION_PANEL_PAD);
        Bounds::new(
            point(content.origin.x - pad, content.origin.y - pad),
            size(content.size.width + pad * 2.0, content.size.height + pad * 2.0),
        )
    }

    fn row_bounds(self, origin: gpui::Point<Pixels>, row: usize) -> Bounds<Pixels> {
        let content = self.content_bounds(origin);
        Bounds::new(
            point(content.origin.x, content.origin.y + self.row_height * row),
            size(content.size.width, self.row_height),
        )
    }

    pub(in crate::gpui_shell::terminal) fn scrollbar_bounds(
        self,
        origin: gpui::Point<Pixels>,
        count: usize,
    ) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        if count <= self.rows {
            return None;
        }
        let content = self.content_bounds(origin);
        let track_height = content.size.height - px(4.0);
        let track = Bounds::new(
            point(content.right() + px(1.0), content.origin.y + px(2.0)),
            size(px(2.0), track_height),
        );
        let thumb_height =
            (track_height * (self.rows as f32 / count as f32)).max(px(14.0)).min(track_height);
        let progress = self.offset.min(count - self.rows) as f32 / (count - self.rows) as f32;
        let thumb = Bounds::new(
            point(track.origin.x, track.origin.y + (track_height - thumb_height) * progress),
            size(track.size.width, thumb_height),
        );
        Some((track, thumb))
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::gpui_shell::terminal) fn completion_popup_layout(
    items: &[crate::display::NebulaCompletionItem],
    selected: Option<usize>,
    offset: usize,
    cursor_row: usize,
    cursor_col: usize,
    screen_lines: usize,
    columns: usize,
    cell_width: Pixels,
    line_height: Pixels,
) -> Option<CompletionPopupLayout> {
    if columns < 12 || screen_lines < 2 || items.is_empty() {
        return None;
    }

    let cell_width = cell_width.as_f32();
    let line_height = line_height.as_f32();
    if cell_width <= 0.0 || line_height <= 0.0 {
        return None;
    }

    let viewport_width = cell_width * columns as f32;
    let viewport_height = line_height * screen_lines as f32;
    let panel_width = COMPLETION_PANEL_WIDTH.min(viewport_width);
    let content_width = panel_width - COMPLETION_PANEL_PAD * 2.0;
    let fixed_columns = COMPLETION_ROW_LEFT_PAD
        + COMPLETION_ICON_WIDTH
        + COMPLETION_COLUMN_GAP * 2.0
        + COMPLETION_TAG_WIDTH
        + COMPLETION_ROW_RIGHT_PAD;
    let label_width = ((content_width - fixed_columns) / cell_width).floor() as isize;
    if label_width <= 0 {
        return None;
    }

    let cursor_row = cursor_row.min(screen_lines - 1);
    let cursor_col = cursor_col.min(columns - 1);
    let cursor_top = line_height * cursor_row as f32;
    let cursor_bottom = cursor_top + line_height;
    let below_space = (viewport_height - cursor_bottom - COMPLETION_PANEL_GAP).max(0.0);
    let above_space = (cursor_top - COMPLETION_PANEL_GAP).max(0.0);
    let rows_that_fit = |space: f32| {
        ((space - COMPLETION_PANEL_PAD * 2.0).max(0.0) / COMPLETION_ROW_HEIGHT).floor() as usize
    };
    let below = rows_that_fit(below_space);
    let above = rows_that_fit(above_space);
    let want = items.len().min(8);
    let place_below = below >= want || below >= above;
    let rows = want.min(if place_below { below } else { above });
    if rows == 0 {
        return None;
    }

    let panel_height = COMPLETION_ROW_HEIGHT * rows as f32 + COMPLETION_PANEL_PAD * 2.0;
    let panel_y = if place_below {
        cursor_bottom + COMPLETION_PANEL_GAP
    } else {
        (cursor_top - COMPLETION_PANEL_GAP - panel_height).max(0.0)
    };

    // 光标处优先对齐列表内容；若 520px 面板越过右边界，整块向左滑，
    // 而不是压缩图标/标签列，窄窗里只牺牲中间文字宽度。
    let desired_panel_x = cell_width * cursor_col as f32 - COMPLETION_PANEL_PAD;
    let max_panel_x = (viewport_width - panel_width).max(0.0);
    let panel_x = desired_panel_x.clamp(0.0, max_panel_x);

    let selected = selected.filter(|index| *index < items.len());
    let offset = offset.min(items.len().saturating_sub(rows));
    Some(CompletionPopupLayout {
        content_x: px(panel_x + COMPLETION_PANEL_PAD),
        content_y: px(panel_y + COMPLETION_PANEL_PAD),
        content_width: px(content_width),
        row_height: px(COMPLETION_ROW_HEIGHT),
        offset,
        rows,
        label_width: label_width as usize,
        selected,
    })
}

fn completion_icon_point(
    origin: gpui::Point<Pixels>,
    scale: f32,
    x: f32,
    y: f32,
) -> gpui::Point<Pixels> {
    point(origin.x + px(x * scale), origin.y + px(y * scale))
}

fn add_file_outline(path: &mut PathBuilder, origin: gpui::Point<Pixels>, scale: f32) {
    let at = |x, y| completion_icon_point(origin, scale, x, y);
    path.move_to(at(14.5, 2.0));
    path.line_to(at(6.0, 2.0));
    path.curve_to(at(4.0, 4.0), at(4.0, 2.0));
    path.line_to(at(4.0, 20.0));
    path.curve_to(at(6.0, 22.0), at(4.0, 22.0));
    path.line_to(at(18.0, 22.0));
    path.curve_to(at(20.0, 20.0), at(20.0, 22.0));
    path.line_to(at(20.0, 7.5));
    path.line_to(at(14.5, 2.0));
    path.move_to(at(14.0, 2.0));
    path.line_to(at(14.0, 8.0));
    path.line_to(at(20.0, 8.0));
}

/// HTML 原型使用的 Lucide 线框被直接转换为 GPUI stroke path；不再用
/// ↶、›、/、· 这些字符假装图标，字体变化也不会破坏列间距。
fn paint_completion_icon(
    window: &mut Window,
    kind: CompletionVisualKind,
    bounds: Bounds<Pixels>,
    color: Hsla,
) {
    let scale = COMPLETION_ICON_SIZE / 24.0;
    let origin = point(
        bounds.origin.x + (bounds.size.width - px(COMPLETION_ICON_SIZE)) * 0.5,
        bounds.origin.y + (bounds.size.height - px(COMPLETION_ICON_SIZE)) * 0.5,
    );
    let at = |x, y| completion_icon_point(origin, scale, x, y);
    let mut path = PathBuilder::stroke(px(1.35));

    match kind {
        CompletionVisualKind::History => {
            path.move_to(at(3.0, 12.0));
            path.arc_to(
                point(px(9.0 * scale), px(9.0 * scale)),
                px(0.0),
                true,
                false,
                at(6.0, 5.3),
            );
            path.line_to(at(3.0, 8.0));
            path.move_to(at(3.0, 3.0));
            path.line_to(at(3.0, 8.0));
            path.line_to(at(8.0, 8.0));
            path.move_to(at(12.0, 7.0));
            path.line_to(at(12.0, 12.0));
            path.line_to(at(15.0, 14.0));
        },
        CompletionVisualKind::Command => {
            path.move_to(at(5.0, 4.0));
            path.line_to(at(19.0, 4.0));
            path.curve_to(at(21.0, 6.0), at(21.0, 4.0));
            path.line_to(at(21.0, 18.0));
            path.curve_to(at(19.0, 20.0), at(21.0, 20.0));
            path.line_to(at(5.0, 20.0));
            path.curve_to(at(3.0, 18.0), at(3.0, 20.0));
            path.line_to(at(3.0, 6.0));
            path.curve_to(at(5.0, 4.0), at(3.0, 4.0));
            path.move_to(at(7.0, 9.0));
            path.line_to(at(10.0, 12.0));
            path.line_to(at(7.0, 15.0));
            path.move_to(at(13.0, 15.0));
            path.line_to(at(17.0, 15.0));
        },
        CompletionVisualKind::Directory => {
            path.move_to(at(4.0, 3.0));
            path.line_to(at(7.9, 3.0));
            path.curve_to(at(9.6, 3.9), at(9.0, 3.0));
            path.line_to(at(10.4, 5.1));
            path.curve_to(at(12.1, 6.0), at(11.0, 6.0));
            path.line_to(at(20.0, 6.0));
            path.curve_to(at(22.0, 8.0), at(22.0, 6.0));
            path.line_to(at(22.0, 18.0));
            path.curve_to(at(20.0, 20.0), at(22.0, 20.0));
            path.line_to(at(4.0, 20.0));
            path.curve_to(at(2.0, 18.0), at(2.0, 20.0));
            path.line_to(at(2.0, 5.0));
            path.curve_to(at(4.0, 3.0), at(2.0, 3.0));
        },
        CompletionVisualKind::Rust => {
            add_file_outline(&mut path, origin, scale);
            path.move_to(at(10.0, 13.0));
            path.line_to(at(8.0, 15.0));
            path.line_to(at(10.0, 17.0));
            path.move_to(at(14.0, 17.0));
            path.line_to(at(16.0, 15.0));
            path.line_to(at(14.0, 13.0));
        },
        CompletionVisualKind::Toml => {
            add_file_outline(&mut path, origin, scale);
            path.move_to(at(10.0, 13.0));
            path.curve_to(at(9.0, 14.5), at(9.0, 13.0));
            path.curve_to(at(7.0, 16.0), at(9.0, 16.0));
            path.move_to(at(14.0, 13.0));
            path.curve_to(at(15.0, 14.5), at(15.0, 13.0));
            path.curve_to(at(17.0, 16.0), at(15.0, 16.0));
        },
        CompletionVisualKind::Markdown => {
            add_file_outline(&mut path, origin, scale);
            path.move_to(at(8.0, 13.0));
            path.line_to(at(16.0, 13.0));
            path.move_to(at(8.0, 17.0));
            path.line_to(at(14.0, 17.0));
        },
        CompletionVisualKind::File => {
            add_file_outline(&mut path, origin, scale);
            path.move_to(at(8.0, 15.0));
            path.line_to(at(16.0, 15.0));
        },
        CompletionVisualKind::Ai => {
            // Four-point sparkle wireframe matching Lucide Sparkles geometry.
            path.move_to(at(12.0, 3.0));
            path.line_to(at(14.3, 9.7));
            path.line_to(at(21.0, 12.0));
            path.line_to(at(14.3, 14.3));
            path.line_to(at(12.0, 21.0));
            path.line_to(at(9.7, 14.3));
            path.line_to(at(3.0, 12.0));
            path.line_to(at(9.7, 9.7));
            path.line_to(at(12.0, 3.0));
            path.move_to(at(19.0, 3.0));
            path.line_to(at(19.0, 7.0));
            path.move_to(at(17.0, 5.0));
            path.line_to(at(21.0, 5.0));
        },
    }

    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// 弹窗补全列表严格复用 HTML 原型的三列间距；底部空间容不下时整体翻到
/// 光标上方。选中态没有箭头光标，只在行左侧画候选语义色的 2px 竖线。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_completion_popup(
    window: &mut Window,
    cx: &mut App,
    items: &[crate::display::NebulaCompletionItem],
    selected: Option<usize>,
    offset: usize,
    hovered: Option<usize>,
    cursor_row: usize,
    cursor_col: usize,
    layout: &TermLayout,
    bounds: &Bounds<Pixels>,
    colors: &crate::gpui_shell::theme::CompletionColors,
    font: &gpui::Font,
    font_size: Pixels,
) {
    let Some(popup) = completion_popup_layout(
        items,
        selected,
        offset,
        cursor_row,
        cursor_col,
        layout.rows,
        layout.cols,
        layout.cell_width,
        layout.line_height,
    ) else {
        return;
    };
    let visible = &items[popup.offset..(popup.offset + popup.rows).min(items.len())];
    let panel_bounds = popup.panel_bounds(bounds.origin);
    let panel_radius = px(6.0);
    window.paint_drop_shadows(
        panel_bounds,
        panel_radius.into(),
        &[
            gpui::BoxShadow {
                color: colors.panel_shadow,
                offset: point(px(0.0), px(20.0)),
                blur_radius: px(45.0),
                spread_radius: px(0.0),
                inset: false,
            },
            gpui::BoxShadow {
                color: colors.panel_shadow.opacity(0.62),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(12.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ],
    );
    window.paint_quad(fill(panel_bounds, colors.panel_bg).corner_radii(panel_radius));
    window.paint_quad(
        outline(panel_bounds, colors.panel_border, gpui::BorderStyle::Solid)
            .corner_radii(panel_radius),
    );

    for (row, item) in visible.iter().enumerate() {
        let row_bounds = popup.row_bounds(bounds.origin, row);
        let is_selected = Some(popup.offset + row) == popup.selected;
        let is_hovered = Some(popup.offset + row) == hovered;
        let visual_kind = completion_visual_kind(item);
        let semantic = completion_kind_color(colors, visual_kind);
        let row_radius = if is_selected || is_hovered { px(4.0) } else { px(0.0) };
        let background = if is_selected {
            colors.selected_bg
        } else if is_hovered {
            colors.selected_bg.opacity(0.45)
        } else {
            colors.row_bg
        };
        window.paint_quad(fill(row_bounds, background).corner_radii(row_radius));
        if is_selected {
            window.paint_quad(fill(
                Bounds::new(row_bounds.origin, size(px(2.0), row_bounds.size.height)),
                semantic,
            ));
        }

        let icon_slot = Bounds::new(
            point(row_bounds.origin.x + px(COMPLETION_ROW_LEFT_PAD), row_bounds.origin.y),
            size(px(COMPLETION_ICON_WIDTH), row_bounds.size.height),
        );
        paint_completion_icon(window, visual_kind, icon_slot, semantic);

        let label_origin = point(
            row_bounds.origin.x
                + px(COMPLETION_ROW_LEFT_PAD + COMPLETION_ICON_WIDTH + COMPLETION_COLUMN_GAP),
            row_bounds.origin.y,
        );
        let (matched, remainder) = completion_label_parts(item);
        let used = grid_text(
            window,
            cx,
            matched,
            font,
            font_size,
            colors.match_fg,
            label_origin,
            layout.cell_width,
            popup.row_height,
            popup.label_width,
        );
        grid_text(
            window,
            cx,
            remainder,
            font,
            font_size,
            if is_selected { colors.selected_fg } else { colors.row_fg },
            point(label_origin.x + layout.cell_width * used, label_origin.y),
            layout.cell_width,
            popup.row_height,
            popup.label_width.saturating_sub(used),
        );

        let tag = completion_tag(visual_kind);
        let tag_font_size = font_size * 0.75;
        let tag_cell_width = layout.cell_width * 0.75;
        let tag_cells = completion_cells(tag);
        let tag_right = row_bounds.origin.x + row_bounds.size.width - px(COMPLETION_ROW_RIGHT_PAD);
        let tag_origin = point(tag_right - tag_cell_width * tag_cells, row_bounds.origin.y);
        grid_text(
            window,
            cx,
            tag,
            font,
            tag_font_size,
            semantic,
            tag_origin,
            tag_cell_width,
            popup.row_height,
            tag_cells,
        );
    }

    if let Some((track, thumb)) = popup.scrollbar_bounds(bounds.origin, items.len()) {
        window.paint_quad(fill(track, colors.scroll_track).corner_radii(px(1.0)));
        window.paint_quad(fill(thumb, colors.scroll_thumb).corner_radii(px(1.0)));
    }
}
