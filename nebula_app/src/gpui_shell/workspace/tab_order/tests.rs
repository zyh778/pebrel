use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext};

/// 真实工作区与终端视图，替换为内存会话以避免启动用户 shell 或外部进程。
fn open_workspace(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, Entity<NebulaWorkspace>, VisualTestContext) {
    let directory = tempfile::tempdir().unwrap();
    let hub = crate::runtime_api::RuntimeHub::new();
    cx.update(|cx| {
        gpui_component::init(cx);
        cx.set_global(crate::gpui_shell::config::Settings::load(nebula_settings::ThemeName::Nord));
        crate::gpui_shell::math_view::register(cx);
        crate::gpui_shell::file_editor::init(cx);
        init(cx);
        windowing::initialize(cx, hub.clone());
        cx.set_reduce_motion(true);
    });
    let mut workspace_out = None;
    let (_, window) = cx.add_window_view(|window, cx| {
        let workspace = cx.new(|cx| {
            NebulaWorkspace::new(
                window,
                None,
                None,
                1,
                hub,
                windowing::WorkspaceStartup::Empty,
                windowing::WindowRole::Regular,
                cx,
            )
        });
        workspace.update(cx, |workspace, cx| {
            for name in ["A", "B", "C", "D"] {
                let mut saved = crate::session::TabSession::single(
                    directory.path().to_string_lossy().into_owned(),
                    Some(name.into()),
                    None,
                );
                saved.launch = Some(crate::session::LaunchSession::Shell {
                    name: "fixture".into(),
                    program: "pebrel-test-missing-shell-executable".into(),
                    args: Vec::new(),
                });
                assert!(workspace.restore_tab(&saved, false, window, cx));
                workspace.tabs.last().unwrap().focused_view().unwrap().update(cx, |view, _| {
                    let _ = view.install_completion_test_session();
                });
            }
            workspace.focus_active(window, cx);
        });
        workspace_out = Some(workspace.clone());
        Root::new(workspace, window, cx)
    });
    window.simulate_resize(gpui::size(px(1280.0), px(900.0)));
    window.run_until_parked();
    (directory, workspace_out.unwrap(), window.clone())
}

/// 标签名随元数据一起搬运，测试同时检查固定前缀与 tabs/meta 的同下标合同。
fn names(workspace: &NebulaWorkspace) -> Vec<&str> {
    assert_eq!(workspace.tabs.len(), workspace.tab_meta.len());
    workspace.tab_meta.iter().map(|meta| meta.custom_name.as_deref().unwrap_or("new")).collect()
}

/// 固定先后顺序无需时间戳；重复固定不变，取消后再固定成为固定区末位。
#[gpui::test]
fn pinning_order_and_unpinning_keep_active_identity(cx: &mut TestAppContext) {
    let (_directory, workspace, mut cx) = open_workspace(cx);
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.active = 1;
            let active_id = workspace.tab_meta[1].runtime_id.clone();
            workspace.set_tab_pinned(2, true, window, cx);
            workspace.set_tab_pinned(3, true, window, cx);
            workspace.set_tab_pinned(2, true, window, cx);
            assert_eq!(names(workspace), ["C", "D", "A", "B"]);
            assert_eq!(workspace.pinned_tab_count(), 3);
            assert_eq!(workspace.tab_meta[workspace.active].runtime_id, active_id);

            workspace.set_tab_pinned(0, true, window, cx);
            assert_eq!(names(workspace), ["C", "D", "A", "B"]);
            workspace.set_tab_pinned(1, false, window, cx);
            assert_eq!(names(workspace), ["C", "A", "D", "B"]);
            assert_eq!(workspace.pinned_tab_count(), 2);
            workspace.set_tab_pinned(2, true, window, cx);
            assert_eq!(names(workspace), ["C", "A", "D", "B"]);
            assert_eq!(workspace.pinned_tab_count(), 3);
            assert_eq!(workspace.tab_meta[workspace.active].runtime_id, active_id);
        });
    });
}

/// 拖拽、快捷键、新标签和复制都不得打乱固定前缀，复制不继承固定状态。
#[gpui::test]
fn moving_inserting_and_duplicating_preserve_the_pinned_prefix(cx: &mut TestAppContext) {
    let (_directory, workspace, mut cx) = open_workspace(cx);
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_tab_pinned(2, true, window, cx);
            workspace.set_tab_pinned(3, true, window, cx);
            workspace.move_tab(0, 3, window, cx);
            workspace.move_tab(2, 0, window, cx);
            assert_eq!(names(workspace), ["C", "D", "A", "B"]);
            workspace.move_tab(3, 0, window, cx);
            assert_eq!(names(workspace), ["C", "D", "B", "A"]);
            workspace.active = 2;
            workspace.move_active_tab(false, window, cx);
            assert_eq!(names(workspace), ["C", "D", "B", "A"]);

            let drag = TabDrag {
                source: 3,
                cross_window: None,
                cross_window_target: None,
                press_x: 0.0,
                press_y: 0.0,
                axis: TabDragAxis::Vertical,
                pitch: 32.0,
                offset: -1000.0,
                active: true,
                force_tear_out: false,
                dock: None,
            };
            assert_eq!(workspace.drag_slot(&drag, workspace.tabs.len()), 2);
            workspace.active = 0;
            workspace.duplicate_tab(0, window, cx);
            assert_eq!(workspace.pinned_tab_count(), 2);
            assert!(workspace.active >= 2);
            assert!(!workspace.is_tab_pinned(workspace.active));
            assert_eq!(workspace.meta(workspace.active).custom_name.as_deref(), Some("C"));

            // 直接走恢复插入口，覆盖显式请求插到第 0 位的非固定新标签。
            let mut saved =
                crate::session::TabSession::single(String::new(), Some("new".into()), None);
            saved.launch = Some(crate::session::LaunchSession::Shell {
                name: "fixture".into(),
                program: "pebrel-test-missing-shell-executable".into(),
                args: Vec::new(),
            });
            assert!(workspace.restore_tab_at(&saved, false, 0, window, cx));
            assert_eq!(&names(workspace)[..3], ["C", "D", "new"]);
        });
    });
}

/// 所有终端关闭路径（包括退出事件）都保留固定标签；取消固定后可立即关闭。
#[gpui::test]
fn pinned_terminal_rejects_close_until_unpinned(cx: &mut TestAppContext) {
    let (_directory, workspace, mut cx) = open_workspace(cx);
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_tab_pinned(0, true, window, cx);
            let pane = workspace.tabs[0].focused_view().unwrap().clone();
            let pane_id = pane.read(cx).pane_id;
            workspace.close_top_tab(0, window, cx);
            workspace.close_active(window, cx);
            workspace.close_pane(0, pane_id, window, cx);
            workspace.request_close_pane(0, pane_id, window, cx);
            workspace.on_terminal_event(&pane, &TerminalViewEvent::Exited, window, cx);
            workspace.finish_close_tab(0, window, cx);
            assert_eq!(workspace.tabs.len(), 4);
            assert_eq!(workspace.tab_of_pane(pane_id), Some(0));
            assert!(workspace.cross_window_drag_payload(0, cx).is_none());
            let error = workspace.close_runtime_tab(0, window, cx).unwrap_err();
            assert_eq!(error.code, "tab_pinned");
            for command in [
                crate::runtime_api::RuntimeCommand::ClosePane { window_id: None, pane_id },
                crate::runtime_api::RuntimeCommand::MoveTab {
                    window_id: None,
                    tab_index: 0,
                    to_index: 2,
                },
                crate::runtime_api::RuntimeCommand::MoveTab {
                    window_id: None,
                    tab_index: 2,
                    to_index: 0,
                },
            ] {
                assert_eq!(
                    workspace.execute_runtime_command(&command, window, cx).unwrap_err().code,
                    "tab_pinned"
                );
            }
            // 允许关闭分屏中的一个 pane，剩余最后一个 pane 仍受固定保护。
            let second_pane =
                workspace.split_focused(SplitDirection::LeftRight, window, cx).unwrap();
            assert!(!workspace.pane_close_removes_pinned_tab(0));
            workspace.close_pane(0, second_pane, window, cx);
            assert!(workspace.pane_close_removes_pinned_tab(0));
            workspace.request_close_pane(0, pane_id, window, cx);
            assert_eq!(workspace.tabs.len(), 4);
            workspace.set_tab_pinned(0, false, window, cx);
            workspace.request_close_tab(0, window, cx);
            assert_eq!(names(workspace), ["B", "C", "D"]);
        });
    });
}

/// 确认框弹出后固定其它标签，不得把旧下标对应的另一标签误关。
#[gpui::test]
fn close_confirmation_tracks_the_original_tab_after_pinning(cx: &mut TestAppContext) {
    let (_directory, workspace, mut cx) = open_workspace(cx);
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.tabs[2].focused_view().unwrap().update(cx, |view, _| {
                view.running_program = Some("vim".into());
            });
            assert_eq!(workspace.busy_process_in_tab(2, None, cx).as_deref(), Some("vim"));
            workspace.request_close_tab(2, window, cx);
            workspace.set_tab_pinned(3, true, window, cx);
            assert_eq!(names(workspace), ["D", "A", "B", "C"]);
        });
    });
    draw(&mut cx);
    let confirm = cx.debug_bounds("confirm-dialog-ok").expect("close confirmation");
    cx.simulate_click(confirm.center(), Modifiers::default());
    draw(&mut cx);
    workspace.read_with(&cx, |workspace, _| {
        assert_eq!(names(workspace), ["D", "A", "B"]);
        assert!(workspace.is_tab_pinned(0));
    });
}

/// 快照保存固定区及其顺序，冷恢复后重新生成运行时身份但保留固定语义。
#[gpui::test]
fn session_restore_keeps_pins_and_their_order(cx: &mut TestAppContext) {
    let (_directory, workspace, mut cx) = open_workspace(cx);
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_tab_pinned(3, true, window, cx);
            workspace.set_tab_pinned(2, true, window, cx);
            workspace.active = 1;
            let snapshot = workspace.snapshot_session(cx);
            assert_eq!(
                snapshot.tabs.iter().map(|tab| tab.pinned).collect::<Vec<_>>(),
                [true, true, false, false]
            );
            assert_eq!(names(workspace), ["D", "B", "A", "C"]);
            let old_ids =
                workspace.tab_meta.iter().map(|meta| meta.runtime_id.clone()).collect::<Vec<_>>();
            while workspace.remove_tab_at(0).is_some() {}
            assert!(workspace.restore_update_session(&snapshot, false, window, cx));
            assert_eq!(names(workspace), ["D", "B", "A", "C"]);
            assert_eq!(workspace.pinned_tab_count(), 2);
            assert_eq!(workspace.active, 1);
            assert!(workspace.tab_meta.iter().all(|meta| !old_ids.contains(&meta.runtime_id)));
        });
    });
}

/// 真实标签行右键、菜单键盘确认、中键关闭与 hover 关闭控件均覆盖两种布局。
#[gpui::test]
fn real_tab_menu_pin_and_unpin_work_in_both_layouts(cx: &mut TestAppContext) {
    let (_directory, workspace, mut cx) = open_workspace(cx);
    for (position, selector, close_selector) in [
        (nebula_settings::TabsPositionName::Sidebar, "sidebar-tab-2", "sidebar-close-tab-0"),
        (nebula_settings::TabsPositionName::Top, "top-tab-2", "top-close-tab-0"),
    ] {
        workspace.update(&mut cx, |workspace, cx| {
            workspace.tabs_position = position;
            cx.notify();
        });
        draw(&mut cx);
        let bounds = cx.debug_bounds(selector).expect("visible terminal tab");
        cx.simulate_mouse_down(bounds.center(), MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(bounds.center(), MouseButton::Right, Modifiers::default());
        draw(&mut cx);
        assert!(workspace.read_with(&cx, |workspace, _| workspace.tab_menu.is_some()));
        // 首项为复制工作目录；第二个可选项是固定/取消固定。
        cx.simulate_keystrokes("down down enter");
        draw(&mut cx);
        workspace.read_with(&cx, |workspace, _| {
            assert_eq!(workspace.pinned_tab_count(), 1);
            assert_eq!(workspace.active, 0);
        });
        let pinned_selector = if position == nebula_settings::TabsPositionName::Top {
            "top-tab-0"
        } else {
            "sidebar-tab-0"
        };
        let bounds = cx.debug_bounds(pinned_selector).unwrap();
        cx.simulate_mouse_down(bounds.center(), MouseButton::Middle, Modifiers::default());
        cx.simulate_mouse_up(bounds.center(), MouseButton::Middle, Modifiers::default());
        cx.simulate_keystrokes("ctrl-shift-w");
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        draw(&mut cx);
        let close = cx.debug_bounds(close_selector).expect("hover close control");
        cx.simulate_click(close.center(), Modifiers::default());
        assert_eq!(workspace.read_with(&cx, |workspace, _| workspace.tabs.len()), 4);

        cx.simulate_mouse_down(bounds.center(), MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(bounds.center(), MouseButton::Right, Modifiers::default());
        draw(&mut cx);
        cx.simulate_keystrokes("down down enter");
        draw(&mut cx);
        assert_eq!(workspace.read_with(&cx, |workspace, _| workspace.pinned_tab_count()), 0);
    }
    cx.simulate_keystrokes("ctrl-shift-w");
    draw(&mut cx);
    assert_eq!(workspace.read_with(&cx, |workspace, _| workspace.tabs.len()), 3);
}

/// 「按主机分组」并入分组菜单后，不同主机各自成组，点击组标题折叠，且固定标签保留在最顶部。
#[gpui::test]
fn sidebar_groups_tabs_by_host_while_keeping_pinned_tabs_at_the_top(cx: &mut TestAppContext) {
    use super::sidebar_groups::{SidebarGrouping, SidebarTabRow, TabGroup};
    let (_directory, workspace, mut cx) = open_workspace(cx);
    workspace.update(&mut cx, |workspace, cx| {
        workspace.tabs_position = nebula_settings::TabsPositionName::Sidebar;
        workspace.sidebar_tab_layout.grouping = SidebarGrouping::Host;
        workspace.tab_meta[0].launch = Some(crate::session::LaunchSession::Default);
        workspace.tab_meta[1].launch =
            Some(crate::session::LaunchSession::Ssh { host: "alpha@example.test".into() });
        workspace.tab_meta[2].launch =
            Some(crate::session::LaunchSession::Ssh { host: "alpha@example.test".into() });
        workspace.tab_meta[3].launch =
            Some(crate::session::LaunchSession::Ssh { host: "beta@example.test".into() });
        cx.notify();
    });
    draw(&mut cx);

    let local_group = cx.debug_bounds("sidebar-tab-group-0").expect("local host group");
    assert!(local_group.size.height > px(0.0));
    let beta_group = cx.debug_bounds("sidebar-tab-group-5").expect("beta host group");
    cx.simulate_click(beta_group.center(), Modifiers::default());
    draw(&mut cx);
    workspace.read_with(&cx, |workspace, cx| {
        assert!(
            workspace
                .sidebar_tab_layout
                .collapsed
                .contains(&TabGroup::Host("beta@example.test".into()))
        );
        let rows = workspace.sidebar_tab_rows(cx);
        assert_eq!(rows.index_of(1), Some(3));
        assert_eq!(rows.index_of(3), None);
    });

    // 固定 beta 标签后，它从折叠组提升到顶部固定前缀并始终可见。
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_tab_pinned(3, true, window, cx);
        });
    });
    draw(&mut cx);
    assert!(cx.debug_bounds("sidebar-tab-0").is_some());
    workspace.read_with(&cx, |workspace, cx| {
        let rows = workspace.sidebar_tab_rows(cx);
        assert_eq!(rows.row(0), Some(SidebarTabRow::Tab(0)));
        assert!(workspace.is_tab_pinned(0));
    });
}

/// 显式绘制真实布局，确保命中测试使用当前帧的标签几何。
fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}
