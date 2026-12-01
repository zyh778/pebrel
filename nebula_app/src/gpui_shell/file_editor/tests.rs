use super::*;
use gpui::{TestAppContext, VisualTestContext};
use gpui_component::Root;

pub(super) fn open(
    path: PathBuf,
    cx: &mut TestAppContext,
) -> (Entity<TextFileView>, VisualTestContext) {
    open_with_mode(path, false, cx)
}

/// Existing live-editor regressions opt in explicitly; the product opens in reader mode.
pub(super) fn open_live(
    path: PathBuf,
    cx: &mut TestAppContext,
) -> (Entity<TextFileView>, VisualTestContext) {
    open_with_mode(path, true, cx)
}

fn open_with_mode(
    path: PathBuf,
    live_mode: bool,
    cx: &mut TestAppContext,
) -> (Entity<TextFileView>, VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        super::super::math_view::register(cx);
        init(cx);
    });
    let mut file = None;
    let (_, window) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut view = TextFileView::new(path, window, cx);
            if live_mode {
                view.live_mode = true;
            }
            view
        });
        file = Some(view.clone());
        Root::new(view, window, cx)
    });
    window.run_until_parked();
    (file.unwrap(), window.clone())
}

/// 远程 Markdown 应与本地文档一样默认进入阅读视图，并提供源码切换。
#[gpui::test]
fn remote_markdown_opens_in_reader_mode(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        super::super::math_view::register(cx);
        init(cx);
    });
    cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            TextFileView::new_with_source(
                DocumentSource::Remote(RemoteLocation {
                    destination: "markdown-preview-test.invalid".into(),
                    path: "/remote/中文目录/README.md".into(),
                }),
                window,
                cx,
            )
        });
        // 构造阶段即可判定视图模式，不需要连接测试主机。
        assert!(view.read(cx).markdown, "远程 Markdown 必须启用文档渲染");
        assert!(view.read(cx).preview, "远程 Markdown 必须默认显示预览");
        view.update(cx, |view, cx| {
            view.toggle_preview(window, cx);
            assert!(!view.preview, "必须可以切换到源码");
            view.toggle_preview(window, cx);
            assert!(view.preview, "必须可以返回渲染视图");
        });
        Root::new(view, window, cx)
    });
}

#[gpui::test]
fn default_reader_blocks_edits_but_keeps_selection_and_code_copy(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("reader.md");
    let source = "# Title\n\nText to select\n\n- [ ] Task\n\n```rust\nlet x = 42;\n```\n";
    std::fs::write(&path, source).unwrap();
    let (file, mut cx) = open(path.clone(), cx);
    cx.simulate_resize(gpui::size(px(1100.0), px(1000.0)));
    for selector in ["markdown-preview-block-1", "markdown-task-box-2", "pebrel-code-text"] {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(bounds.center(), gpui::Modifiers::default());
        cx.simulate_input("must not edit");
        cx.simulate_keystrokes("backspace");
        cx.run_until_parked();
        file.read_with(&cx, |view, cx| {
            assert!(view.preview && !view.live_mode && view.live_edit.is_none());
            assert_eq!(view.draft(cx), source);
            assert!(!view.dirty);
        });
    }
    assert!(cx.debug_bounds("markdown-language-picker").is_some());
    // Read-only applies to commands too, not just the visible controls.
    cx.update(|window, cx| {
        file.update(cx, |view, cx| {
            view.commit_structure_edit(0..1, "changed", None, window, cx);
            view.focus.focus(window, cx);
        })
    });
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    cx.run_until_parked();
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), source);
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    let code = cx.debug_bounds("pebrel-code-block").unwrap();
    cx.simulate_mouse_move(code.center(), None, gpui::Modifiers::default());
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    let copy = cx.debug_bounds("markdown-copy-code").unwrap();
    cx.simulate_click(copy.center(), gpui::Modifiers::default());
    cx.run_until_parked();
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap().trim_end(), "let x = 42;");
    assert!(!file.read_with(&cx, |view, _| view.dirty));
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

#[gpui::test]
fn returning_to_reader_keeps_source_edits_and_blocks_undo_until_source_is_open(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("source-edit.md");
    let source = "Original";
    std::fs::write(&path, source).unwrap();
    let (file, mut cx) = open(path, cx);
    cx.update(|window, cx| file.read(cx).focus.clone().focus(window, cx));
    let modifier = match crate::platform::Platform::current() {
        crate::platform::Platform::MacOS => "cmd",
        _ => "ctrl",
    };
    cx.simulate_keystrokes(&format!("{modifier}-/ {modifier}-a"));
    cx.simulate_input("Updated");
    cx.run_until_parked();
    cx.simulate_keystrokes(&format!("{modifier}-/ {modifier}-z"));
    cx.run_until_parked();
    file.read_with(&cx, |view, cx| {
        assert!(view.preview && !view.live_mode);
        assert_eq!(view.draft(cx), "Updated");
        assert!(view.dirty);
    });
    cx.simulate_keystrokes(&format!("{modifier}-/ {modifier}-z"));
    cx.run_until_parked();
    assert_eq!(file.read_with(&cx, |view, cx| view.draft(cx)), source);
}

#[gpui::test]
fn source_mode_releases_preview_views_without_changing_the_document(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("preview.md");
    let source = "# Title\n\n$x^2$\n";
    std::fs::write(&path, source).unwrap();
    let (file, mut cx) = open(path, cx);
    cx.update(|window, cx| {
        file.update(cx, |view, cx| {
            assert!(view.preview && !view.loading);
            let block = cx.new(|cx| TextViewState::markdown("cached preview", cx));
            view.blocks.borrow_mut()[0] = Some(block);
            view.all_selected = true;
            view.preview_selection_scroll_active = true;
            let count = view.outline.blocks.len();
            view.toggle_preview(window, cx);
            assert!(!view.preview && !view.all_selected);
            assert!(!view.preview_selection_scroll_active);
            assert!(view.blocks.borrow().iter().all(Option::is_none));
            assert_eq!(view.input.read(cx).value().as_ref(), source);
            assert_eq!(view.outline.blocks.len(), count);
            assert!(!view.dirty);
            view.toggle_preview(window, cx);
            assert!(view.preview);
            assert!(view.blocks.borrow().iter().all(Option::is_none));
        });
    });
}

#[gpui::test]
fn keyboard_save_writes_the_file_and_conflicts_preserve_the_draft(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("code.rs");
    std::fs::write(&path, "fn original() {}\n").unwrap();
    let (file, mut cx) = open(path.clone(), cx);
    cx.update(|window, cx| {
        file.update(cx, |view, cx| {
            assert!(!view.loading);
            view.input.update(cx, |input, cx| {
                input.replace_all("fn edited() {}\n", window, cx);
                input.focus(window, cx);
            });
        })
    });
    cx.run_until_parked();
    assert!(file.read_with(&cx, |file, _| file.is_dirty()));
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "fn edited() {}\n");
    assert!(!file.read_with(&cx, |file, _| file.is_dirty()));

    cx.update(|window, cx| {
        file.update(cx, |view, cx| {
            view.input.update(cx, |input, cx| input.replace_all("my draft", window, cx));
        })
    });
    cx.run_until_parked();
    std::fs::write(&path, "external change").unwrap();
    cx.update(|window, cx| file.update(cx, |view, cx| view.reload(window, cx)));
    assert_eq!(file.read_with(&cx, |view, cx| view.input.read(cx).value().to_string()), "my draft");
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "external change");
    assert!(file.read_with(&cx, |view, _| view.is_dirty()
        && matches!(view.notice, Some((Message::EditorConflict, _)))));
}

#[gpui::test]
fn outline_arrow_folds_without_navigating_or_rewriting_the_document(cx: &mut TestAppContext) {
    use gpui::Modifiers;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("tree.md");
    let text = "# Root\n\n## Child\n\n### Leaf\n\n## Sibling\n";
    std::fs::write(&path, text).unwrap();
    let (file, mut cx) = open(path.clone(), cx);
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    let arrow = cx.debug_bounds("outline-fold-0").unwrap().center();
    cx.simulate_mouse_down(arrow, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(arrow, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(file.read_with(&cx, |view, _| view.collapsed_headings.contains(&0)));
    assert_eq!(file.read_with(&cx, |view, _| view.selected_heading), None);
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    assert_eq!(file.read_with(&cx, |view, cx| view.input.read(cx).value().to_string()), text);
}

#[gpui::test]
fn document_opens_read_only_and_source_shortcut_preserves_draft_and_details(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("chrome.md");
    let source = "# Title\n\nOriginal text\n";
    std::fs::write(&path, source).unwrap();
    let (file, mut cx) = open(path, cx);
    assert!(file.read_with(&cx, |view, _| view.preview && !view.live_mode));
    cx.update(|window, cx| file.read(cx).focus.clone().focus(window, cx));
    for preview in [false, true, false, true] {
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        assert!(cx.debug_bounds("file-mode-read").is_none());
        assert!(cx.debug_bounds("file-mode-live").is_none());
        cx.simulate_keystrokes("ctrl-/");
        cx.run_until_parked();
        assert_eq!(file.read_with(&cx, |view, _| view.preview), preview);
        assert_eq!(file.read_with(&cx, |view, cx| view.input.read(cx).value().to_string()), source);
        assert!(!file.read_with(&cx, |view, _| view.dirty));
    }
    for (selector, info) in
        [("file-info", true), ("file-info", true), ("file-toggle-outline", false)]
    {
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let bounds = cx.debug_bounds(selector).unwrap();
        assert!(bounds.size.height >= px(reader_presentation::PANEL_HEADER_HEIGHT - 1.0));
        assert!(bounds.size.width >= px(48.0));
        // Click the padding above the text, not only the label center.
        let point = gpui::point(bounds.center().x, bounds.origin.y + px(4.0));
        cx.simulate_mouse_down(point, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(point, MouseButton::Left, gpui::Modifiers::default());
        cx.run_until_parked();
        assert!(file.read_with(&cx, |view, _| view.show_details));
        assert_eq!(file.read_with(&cx, |view, _| view.info), info);
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        assert_eq!(cx.debug_bounds("file-details-indicator").unwrap().size.height, px(2.0));
        if info {
            for action in ["info-copy-path", "info-copy-name", "info-reveal", "info-open"] {
                assert!(cx.debug_bounds(action).unwrap().size.height >= px(32.0));
            }
        }
    }
}

#[gpui::test]
fn code_actions_copy_raw_source_and_search_languages(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("code.md");
    let source = "```text\nlet x = 42;\n```\n";
    std::fs::write(&path, source).unwrap();
    let (file, mut cx) = open_live(path, cx);
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    let block = cx.debug_bounds("markdown-preview-block-0").unwrap();
    let surface = cx.debug_bounds("pebrel-code-block").unwrap();
    let text = cx.debug_bounds("pebrel-code-text").unwrap();
    let language = cx.debug_bounds("markdown-language-picker").unwrap();
    assert_eq!(
        surface.size.height,
        text.size.height + px(28.0),
        "copy must not reserve a layout row"
    );
    assert!(language.origin.y >= text.bottom(), "language belongs below the code");
    assert!(f32::from(surface.right() - language.right()).abs() < 1.0, "language aligns right");
    cx.simulate_mouse_move(block.center(), None, gpui::Modifiers::default());
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    let copy = cx.debug_bounds("markdown-copy-code").unwrap().center();
    cx.simulate_mouse_move(copy, None, gpui::Modifiers::default());
    cx.simulate_mouse_down(copy, MouseButton::Left, gpui::Modifiers::default());
    cx.simulate_mouse_up(copy, MouseButton::Left, gpui::Modifiers::default());
    cx.run_until_parked();
    let copied = cx.read_from_clipboard().unwrap().text().unwrap();
    assert_eq!(copied.trim_end_matches('\n'), "let x = 42;");
    let picker = cx.debug_bounds("markdown-language-picker").unwrap().center();
    cx.simulate_mouse_down(picker, MouseButton::Left, gpui::Modifiers::default());
    cx.simulate_mouse_up(picker, MouseButton::Left, gpui::Modifiers::default());
    cx.run_until_parked();
    cx.simulate_input("rust");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(file.read_with(&cx, |view, _| view.outline.block_source(0).starts_with("```rust")));
    assert_eq!(
        file.read_with(&cx, |view, cx| view.input.read(cx).value().to_string()),
        source.replacen("```text", "```rust", 1)
    );
    assert!(file.read_with(&cx, |view, _| view.dirty));
}

#[gpui::test]
fn long_code_line_does_not_expand_the_reader_or_reserve_a_toolbar(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("long-code.md");
    std::fs::write(&path, format!("```text\n{}\n```\n", "x".repeat(2000))).unwrap();
    let (_, mut cx) = open(path, cx);
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    let surface = cx.debug_bounds("pebrel-code-block").unwrap();
    let viewport = cx.debug_bounds("markdown-preview-viewport").unwrap();
    assert!(surface.size.width <= px(reader_presentation::PAGE_WIDTH));
    assert!(surface.right() <= viewport.right());
    assert!(
        surface.size.height < px(120.0),
        "one logical code line must scroll horizontally, not grow into a wrapped wall"
    );
}

#[gpui::test]
fn editing_during_a_save_stays_dirty_and_markdown_jumps_to_source(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("notes.md");
    std::fs::write(&path, "# First\n\n## Second\ntext\n").unwrap();
    let (file, mut cx) = open(path.clone(), cx);
    cx.update(|window, cx| {
        file.update(cx, |view, cx| {
            assert_eq!(view.outline.headings.len(), 2);
            view.preview = false;
            view.jump_to_heading(1, window, cx);
            assert_eq!(view.input.read(cx).cursor_position().line, 2);
            view.input.update(cx, |input, cx| input.replace_all("saved snapshot", window, cx));
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        file.update(cx, |view, cx| {
            view.save(cx).detach();
            view.input.update(cx, |input, cx| input.replace_all("next draft", window, cx));
        })
    });
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "saved snapshot");
    assert!(file.read_with(&cx, |view, _| view.is_dirty()));
    assert_eq!(
        file.read_with(&cx, |view, cx| view.input.read(cx).value().to_string()),
        "next draft"
    );
}

#[gpui::test]
fn markdown_preview_and_outline_keep_visible_scrollbar_hosts(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("outline.md");
    std::fs::write(
        &path,
        (0..40).map(|index| format!("## Heading {index}\n\nBody {index}\n\n")).collect::<String>(),
    )
    .unwrap();
    let (_, mut cx) = open(path, cx);
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });

    assert_eq!(cx.debug_bounds("markdown-preview-scrollbar").unwrap().size.width, px(16.0));
    assert_eq!(cx.debug_bounds("markdown-outline-scrollbar").unwrap().size.width, px(16.0));
}

/// 用真实布局和快捷键检查远程正文渲染，并验证源码修改返回阅读器后仍保留。
#[gpui::test]
fn remote_markdown_renders_and_switches_source_without_losing_text(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        super::super::math_view::register(cx);
        init(cx);
    });
    let text = "# 云端文档\n\n**正文** 和 `代码`。\n\n```rust\nlet value = 1;\n```\n";
    let location =
        RemoteLocation { destination: "preview.invalid".into(), path: "/remote/README.md".into() };
    let document =
        crate::ssh_sftp::document::RemoteDocument::preview_fixture(location.clone(), text);
    let mut file = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut view =
                TextFileView::new_with_source(DocumentSource::Remote(location), window, cx);
            // 注入真实 SFTP 快照，避免把外部网络线程接入 GPUI 的确定性调度器。
            view.document = Some(LoadedDocument::Remote(document));
            view.input.update(cx, |input, cx| input.set_value(text, window, cx));
            view.history.reset(text);
            view.apply_outline(view.source.prepare_outline(text), cx);
            view.focus.focus(window, cx);
            view
        });
        file = Some(view.clone());
        Root::new(view, window, cx)
    });
    let file = file.unwrap();
    cx.simulate_resize(gpui::size(px(1100.0), px(1000.0)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("markdown-preview-block-0").is_some());
    assert!(cx.debug_bounds("pebrel-code-text").is_some());
    cx.simulate_keystrokes("ctrl-/");
    cx.run_until_parked();
    assert!(!file.read_with(cx, |view, _| view.preview));
    // First prepend multi-byte UTF-8 text without SelectAll and draw immediately in preview
    // mode before the 250ms debounce fires to verify stale outline ranges never panic.
    cx.simulate_input("# 已编辑\n\n云端修改\n");
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-/");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.simulate_keystrokes("ctrl-/");
    cx.run_until_parked();
    cx.simulate_keystrokes(match crate::platform::Platform::current() {
        crate::platform::Platform::MacOS => "cmd-a",
        _ => "ctrl-a",
    });
    cx.simulate_input("# 已编辑\n\n云端修改\n");
    cx.run_until_parked();
    // 立即切换必须安全；随后推进已有的 250ms 防抖刷新，验证新内容渲染完成。
    cx.simulate_keystrokes("ctrl-/");
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
    file.read_with(cx, |view, cx| {
        assert!(view.preview);
        assert_eq!(view.draft(cx), "# 已编辑\n\n云端修改\n");
        assert_eq!(view.outline.headings[0].label, "已编辑");
    });
}

/// 远程图片即使与本机文件同名，也不能经过本地 GIF 预处理。
#[test]
fn remote_markdown_outline_does_not_rewrite_local_images() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("private.gif");
    image::codecs::gif::GifEncoder::new(std::fs::File::create(&path).unwrap())
        .encode_frame(image::Frame::new(image::RgbaImage::from_pixel(
            2,
            2,
            image::Rgba([1, 2, 3, 255]),
        )))
        .unwrap();
    let source = DocumentSource::Remote(RemoteLocation {
        destination: "preview.invalid".into(),
        path: directory.path().join("README.md").to_string_lossy().into_owned(),
    });
    for image in ["private.gif".to_owned(), path.to_string_lossy().into_owned()] {
        let text = format!("![private]({image})");
        let outline = source.prepare_outline(&text);
        assert_eq!(outline.block_source(0), text);
    }
}
