use super::*;
use crate::resource_monitor::Usage;
use gpui::{Modifiers, TestAppContext, VisualTestContext};

/// 未到当前目标的晚到结果不得覆盖已经切换的主机。
#[test]
fn stale_generation_and_destination_results_cannot_cross_targets() {
    let first = Target::Remote { pane_id: 1, destination: "one.example".into(), ready: true };
    let second = Target::Remote { pane_id: 2, destination: "two.example".into(), ready: true };
    let mut panel = ResourcePanel::default();
    panel.target = Some(first.clone());
    let old_generation = panel.generation;
    panel.cancel();
    panel.target = Some(second.clone());
    assert!(!panel.accept(old_generation, &first, Ok(Snapshot::default())));
    assert!(!panel.accept(panel.generation, &first, Ok(Snapshot::default())));
    assert!(panel.snapshot.is_none());
    assert!(panel.accept(panel.generation, &second, Ok(Snapshot::default())));
    panel.cancel();
    assert!(!panel.accept(old_generation, &second, Ok(Snapshot::default())));
    assert!(panel.snapshot.is_none());
}

/// 连接等待和可采样远端是不同身份，不能用本机数据冒充它们。
#[test]
fn pending_remote_is_distinct_from_local_and_ready_remote() {
    let pending = Target::Remote { pane_id: 1, destination: "host".into(), ready: false };
    assert_ne!(pending, Target::Local);
    assert_ne!(pending, Target::Remote { pane_id: 1, destination: "host".into(), ready: true });
}

/// 历史严格有界，失败清空旧数值，之后的成功可以恢复监控。
#[test]
fn history_is_bounded_and_failed_probes_clear_stale_metrics() {
    let mut panel = ResourcePanel::default();
    panel.target = Some(Target::Local);
    for index in 0..100 {
        let snapshot = Snapshot { memory: Usage { used: index, total: 100 }, ..Default::default() };
        assert!(panel.accept(panel.generation, &Target::Local, Ok(snapshot)));
    }
    assert_eq!(panel.history.len(), HISTORY_LIMIT);
    assert_eq!(panel.history.front().unwrap().memory.used, 40);
    assert!(panel.accept(panel.generation, &Target::Local, Err(SampleError::Unsupported)));
    assert!(panel.snapshot.is_none());
    assert!(panel.history.is_empty());
    assert_eq!(panel.error, Some(SampleError::Unsupported));
    assert!(panel.accept(panel.generation, &Target::Local, Ok(Snapshot::default())));
    assert!(panel.error.is_none());
}

/// 使用真实工作区和 Root 控件，采集适配器在单测中保持等待，不访问主机或凭据。
fn open_panel(cx: &mut TestAppContext) -> (Entity<NebulaWorkspace>, VisualTestContext) {
    let hub = crate::runtime_api::RuntimeHub::new();
    cx.update(|cx| {
        gpui_component::init(cx);
        cx.set_reduce_motion(true);
        crate::gpui_shell::math_view::register(cx);
        crate::gpui_shell::file_editor::init(cx);
        super::super::init(cx);
        windowing::initialize(cx, hub.clone());
    });
    let mut workspace = None;
    let (_, window) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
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
        view.update(cx, |view, _| {
            view.sidebar_sections.resources.target = Some(Target::Local);
            view.sidebar_sections.resources.accept(
                0,
                &Target::Local,
                Ok(Snapshot {
                    cpu_percent: Some(25.0),
                    memory: Usage { used: 8 << 30, total: 32 << 30 },
                    ..Default::default()
                }),
            );
        });
        workspace = Some(view.clone());
        gpui_component::Root::new(view, window, cx)
    });
    let mut cx = window.clone();
    cx.simulate_resize(size(px(900.0), px(700.0)));
    draw(&mut cx);
    (workspace.unwrap(), cx)
}

/// 重绘并运行当前可就绪任务，不推进等待中的采样时钟。
fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

/// 折叠按钮的真实命中区可点击，折叠会取消采样，重开恢复独立任务。
#[gpui::test]
fn resource_header_click_collapses_and_resumes_sampling(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    assert!(cx.debug_bounds("resource-monitor-body").is_some());
    let header = cx.debug_bounds("resource-monitor-header").expect("resource header");
    let center = gpui::point(
        header.left() + header.size.width * 0.5,
        header.top() + header.size.height * 0.5,
    );
    cx.simulate_mouse_move(center, None, Modifiers::default());
    cx.simulate_click(center, Modifiers::default());
    draw(&mut cx);
    assert!(workspace.read_with(
        &cx,
        |workspace, _| !workspace.sidebar_sections.resources.expanded
            && workspace.sidebar_sections.resources.task.is_none()
    ));
    assert!(cx.debug_bounds("resource-monitor-body").is_none());
    let header = cx.debug_bounds("resource-monitor-header").expect("collapsed header");
    let center = gpui::point(
        header.left() + header.size.width * 0.5,
        header.top() + header.size.height * 0.5,
    );
    cx.simulate_click(center, Modifiers::default());
    draw(&mut cx);
    assert!(workspace.read_with(&cx, |workspace, _| workspace.sidebar_sections.resources.expanded
        && workspace.sidebar_sections.resources.task.is_some()));
    assert!(cx.debug_bounds("resource-monitor-body").is_some());
    // 已聚焦的真实按钮也必须支持 Enter / Space，不能只有鼠标事件。
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    assert!(
        !workspace.read_with(&cx, |workspace, _| workspace.sidebar_sections.resources.expanded)
    );
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    assert!(workspace.read_with(&cx, |workspace, _| workspace.sidebar_sections.resources.expanded));
    let generation = workspace.update(&mut cx, |workspace, cx| {
        let generation = workspace.sidebar_sections.resources.generation;
        workspace.sidebar_sections.resources.accept(
            generation,
            &Target::Local,
            Err(SampleError::Unsupported),
        );
        cx.notify();
        generation
    });
    draw(&mut cx);
    // 从监控标题 Tab 到真实的重试按钮，再用 Enter 激活，不能仅靠鼠标回调。
    cx.simulate_keystrokes("tab");
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    assert!(workspace.read_with(&cx, |workspace, _| {
        workspace.sidebar_sections.resources.error.is_none()
            && workspace.sidebar_sections.resources.generation != generation
            && workspace.sidebar_sections.resources.task.is_some()
    }));
}

/// 短窗口和窄侧栏中监控使用自己的滚动区，图表与标题不能越出侧栏。
#[gpui::test]
fn resource_panel_stays_inside_a_narrow_short_sidebar(cx: &mut TestAppContext) {
    let (_workspace, mut cx) = open_panel(cx);
    cx.simulate_resize(size(px(620.0), px(430.0)));
    draw(&mut cx);
    let frame = cx.debug_bounds("resource-monitor").expect("resource frame");
    let body = cx.debug_bounds("resource-monitor-body").expect("resource body");
    let chart = cx.debug_bounds("resource-monitor-cpu-history").expect("CPU chart");
    assert!(frame.bottom() <= px(430.0));
    assert!(body.size.height < px(300.0));
    assert!(chart.size.height >= px(24.0), "charts must scroll instead of being squeezed away");
    let host = cx.debug_bounds("resource-monitor-host").unwrap();
    assert!(host.size.height > px(10.0), "the monitored host identity must not be squeezed away");
    assert!(
        host.bottom() <= body.top(),
        "the host identity must stay outside the scrolling metrics"
    );
    assert!(chart.left() >= frame.left());
    assert!(chart.right() <= frame.right());
}
