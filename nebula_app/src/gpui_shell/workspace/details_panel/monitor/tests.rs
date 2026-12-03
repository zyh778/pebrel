mod folding;

use super::*;
use crate::gpui_shell::terminal::view::TerminalLaunch;
use crate::resource_monitor::Usage;
use gpui::{Modifiers, TestAppContext, VisualTestContext};

/// 未到当前目标的晚到结果不得覆盖已经切换的主机或监控入口。
#[test]
fn stale_results_cannot_cross_targets_or_monitor_kinds() {
    let first = Target::Remote { pane_id: 1, destination: "one.example".into(), ready: true };
    let second = Target::Remote { pane_id: 2, destination: "two.example".into(), ready: true };
    let mut panel = MonitorPanel::default();
    panel.select(Some(Kind::Resources));
    panel.target = Some(first.clone());
    let old_generation = panel.generation;
    panel.cancel();
    panel.target = Some(second.clone());
    assert!(!panel.accept(old_generation, &first, Ok(Sample::Resources(Snapshot::default()))));
    assert!(!panel.accept(panel.generation, &first, Ok(Sample::Resources(Snapshot::default()))));
    assert!(panel.accept(panel.generation, &second, Ok(Sample::Resources(Snapshot::default()))));
    panel.select(Some(Kind::Gpu));
    assert!(panel.snapshot.is_none());
    assert!(!panel.accept(old_generation, &second, Ok(Sample::Resources(Snapshot::default()))));
    assert!(!panel.accept(panel.generation, &second, Ok(Sample::Resources(Snapshot::default()))));
    assert!(panel.accept(panel.generation, &second, Ok(Sample::Gpu(vec![]))));
}

/// 连接等待和可采样远端是不同身份，不能用本机数据冒充它们。
#[test]
fn pending_remote_is_distinct_from_local_and_ready_remote() {
    let pending = Target::Remote { pane_id: 1, destination: "host".into(), ready: false };
    assert_ne!(pending, Target::Local);
    assert_ne!(pending, Target::Remote { pane_id: 1, destination: "host".into(), ready: true });
}

/// 历史严格有界，失败清空旧数值，之后成功可以恢复监控。
#[test]
fn history_is_bounded_and_failed_probes_clear_stale_metrics() {
    let mut panel = MonitorPanel::default();
    panel.select(Some(Kind::Resources));
    panel.target = Some(Target::Local);
    for index in 0..100 {
        let snapshot = Snapshot { memory: Usage { used: index, total: 100 }, ..Default::default() };
        assert!(panel.accept(panel.generation, &Target::Local, Ok(Sample::Resources(snapshot))));
    }
    assert_eq!(panel.history.len(), HISTORY_LIMIT);
    assert_eq!(panel.history.front().unwrap().resources().unwrap().memory.used, 40);
    let error = Error::Resources(SampleError::Unsupported);
    assert!(panel.accept(panel.generation, &Target::Local, Err(error.clone())));
    assert!(panel.snapshot.is_none());
    assert!(panel.history.is_empty());
    assert_eq!(panel.error, Some(error));
    assert!(panel.accept(
        panel.generation,
        &Target::Local,
        Ok(Sample::Resources(Snapshot::default()))
    ));
    assert!(panel.error.is_none());
}

/// 真实工作区只使用等待中的采样适配器，不访问主机或 SSH 凭据。
fn open_panel(cx: &mut TestAppContext) -> (Entity<NebulaWorkspace>, VisualTestContext) {
    let hub = crate::runtime_api::RuntimeHub::new();
    cx.update(|cx| {
        gpui_component::init(cx);
        cx.set_reduce_motion(true);
        crate::gpui_shell::math_view::register(cx);
        crate::gpui_shell::file_editor::init(cx);
        crate::gpui_shell::workspace::init(cx);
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
        view.update(cx, |view, cx| {
            view.side_panel.open = true;
            view.side_panel.view = PanelView::Git;
            view.select_monitor(Kind::Resources, cx);
            let panel = &mut view.details_panel.monitor;
            panel.target = Some(Target::Local);
            panel.accept(
                panel.generation,
                &Target::Local,
                Ok(Sample::Resources(Snapshot {
                    cpu_percent: Some(25.0),
                    memory: Usage { used: 8 << 30, total: 32 << 30 },
                    ..Default::default()
                })),
            );
        });
        workspace = Some(view.clone());
        gpui_component::Root::new(view, window, cx)
    });
    let mut cx = window.clone();
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(900.0), px(700.0)));
    draw(&mut cx);
    // 空工作区没有终端默认焦点，先进入真实按钮焦点链再测试 Tab 导航。
    cx.update(|window, cx| window.focus_next(cx));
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

/// 点击真实控件的留白区域，确保整块标签可点击。
fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
    let point = gpui::point(bounds.left() + px(3.0), bounds.top() + px(3.0));
    cx.simulate_mouse_move(point, None, Modifiers::default());
    cx.simulate_click(point, Modifiers::default());
    draw(cx);
}

/// 新入口在 Git 右侧，切换/关闭会取消任务，重新打开可以恢复。
#[gpui::test]
fn right_header_switches_resources_gpu_files_and_closes(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    let git = cx.debug_bounds("side-panel-git").unwrap();
    let resources = cx.debug_bounds("side-panel-resources").unwrap();
    let gpu = cx.debug_bounds("side-panel-gpu").unwrap();
    assert!(git.right() <= resources.left() && resources.right() <= gpu.left());
    assert!(resources.size.width >= px(32.0) && gpu.size.width >= px(32.0));
    assert!(
        cx.debug_bounds("resource-monitor-header").is_none(),
        "left-side monitor must be removed"
    );
    click(&mut cx, "side-panel-gpu");
    workspace.read_with(&cx, |view, _| {
        assert_eq!(view.details_panel.monitor.kind, Some(Kind::Gpu));
        assert!(view.details_panel.monitor.snapshot.is_none());
        assert!(view.details_panel.monitor.task.is_some());
    });
    click(&mut cx, "side-panel-files");
    workspace.read_with(&cx, |view, _| {
        assert!(view.side_panel.open);
        assert_eq!(view.details_panel.monitor.kind, None);
        assert!(view.details_panel.monitor.task.is_none());
    });
    click(&mut cx, "side-panel-resources");
    click(&mut cx, "toggle-right-sidebar");
    assert!(workspace.read_with(&cx, |view, _| !view.side_panel.open
        && view.details_panel.monitor.task.is_none()));
    workspace.update(&mut cx, |view, cx| view.toggle_side_panel(view.side_panel.view, cx));
    draw(&mut cx);
    assert!(workspace.read_with(&cx, |view, _| view.details_panel.monitor.task.is_some()));
    // 旧文件/Git 快捷键也必须能从监控切换回来。
    workspace.update(&mut cx, |view, cx| view.toggle_git_tree(cx));
    draw(&mut cx);
    assert!(workspace.read_with(&cx, |view, _| view.details_panel.monitor.kind.is_none()
        && view.side_panel.view == PanelView::Git));
}

/// 原生隐藏与设置页暂停，顶部标签布局和左栏收起仍可使用右侧监控。
#[gpui::test]
fn monitor_visibility_follows_right_panel_not_left_layout(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    workspace.update(&mut cx, |view, cx| {
        view.sidebar_collapsed = true;
        view.tabs_position = nebula_settings::TabsPositionName::Top;
        assert!(view.monitor_visible(cx));
        view.window_hidden = true;
        view.sync_monitor(cx);
        assert!(view.details_panel.monitor.task.is_none());
        view.window_hidden = false;
        view.sync_monitor(cx);
        assert!(view.details_panel.monitor.task.is_some());
        view.settings_open = true;
        view.sync_monitor(cx);
        assert!(view.details_panel.monitor.task.is_none());
    });
}

/// 缺驱动与加载状态均在当前主机下显示，重试按钮可用键盘触发。
#[gpui::test]
fn keyboard_switch_and_retry_do_not_keep_stale_gpu_values(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    click(&mut cx, "side-panel-resources");
    workspace.update(&mut cx, |view, cx| view.select_monitor(Kind::Gpu, cx));
    draw(&mut cx);
    click(&mut cx, "side-panel-gpu");
    // 测试重新打开后沿现有控件焦点链使用 Tab 导航。
    workspace.update(&mut cx, |view, cx| {
        view.toggle_side_panel(view.side_panel.view, cx);
        let panel = &mut view.details_panel.monitor;
        panel.accept(
            panel.generation,
            &Target::Local,
            Err(Error::Gpu(gpu_probe::Error::MissingTool)),
        );
        cx.notify();
    });
    draw(&mut cx);
    assert!(cx.debug_bounds("monitor-retry").is_some());
    let generation = workspace.read_with(&cx, |view, _| view.details_panel.monitor.generation);
    click(&mut cx, "monitor-retry");
    assert!(workspace.read_with(&cx, |view, _| view.details_panel.monitor.error.is_none()
        && view.details_panel.monitor.generation != generation));
    // 沿真实焦点链用 Tab / Enter 激活右栏控件，再对保持焦点的当前标签按 Enter 关闭右栏。
    let mut keyboard_reached = false;
    let mut visited_resources = false;
    let mut visited_gpu = false;
    for _ in 0..16 {
        cx.simulate_keystrokes("tab");
        draw(&mut cx);
        cx.simulate_keystrokes("enter");
        draw(&mut cx);
        workspace.read_with(&cx, |view, _| {
            visited_resources |= view.details_panel.monitor.kind == Some(Kind::Resources);
            visited_gpu |= view.details_panel.monitor.kind == Some(Kind::Gpu);
        });
        if visited_resources && visited_gpu {
            cx.simulate_keystrokes("enter");
            draw(&mut cx);
            keyboard_reached = workspace.read_with(&cx, |view, _| !view.side_panel.open);
            break;
        }
    }
    assert!(
        keyboard_reached && visited_resources && visited_gpu,
        "right panel controls must retain keyboard focus across selection"
    );
}

/// 短窗口和窄右栏中图表独立滚动，主机与关闭按钮不会被挤出边界。
#[gpui::test]
fn resource_panel_stays_inside_a_narrow_short_sidebar(cx: &mut TestAppContext) {
    let (_workspace, mut cx) = open_panel(cx);
    cx.simulate_resize(size(px(620.0), px(430.0)));
    draw(&mut cx);
    let frame = cx.debug_bounds("resource-monitor").unwrap();
    let body = cx.debug_bounds("monitor-body").unwrap();
    let chart = cx.debug_bounds("resource-monitor-cpu-history").unwrap();
    let host = cx.debug_bounds("resource-monitor-host").unwrap();
    let close = cx.debug_bounds("toggle-right-sidebar").unwrap();
    assert!(frame.bottom() <= px(430.0));
    assert!(body.size.height < px(400.0));
    assert!(chart.size.height >= px(24.0));
    assert!(host.size.height > px(10.0) && host.bottom() <= body.top());
    assert!(chart.left() >= frame.left() && chart.right() <= frame.right());
    assert!(close.right() <= px(620.0));
}

/// 聚焦不同 pane 后重新绑定真实终端身份，待连接远端绝不显示本机数据。
#[gpui::test]
fn focused_ssh_pane_rebinds_monitor_and_discards_local_history(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    cx.update(|window, cx| {
        workspace.update(cx, |view, cx| {
            let pane = view.new_pane(
                (80, 24),
                TerminalLaunch::Local {
                    cwd: None,
                    shell: Some(nebula_terminal::tty::Shell::new(
                        "pebrel-test-missing-shell-executable".into(),
                        vec![],
                    )),
                    shell_name: None,
                },
                None,
                window,
                cx,
            );
            pane.view.update(cx, |terminal, _| {
                terminal.ssh_destination = Some("fixture@host.invalid".into())
            });
            let id = pane.id;
            view.tabs.push(WorkspaceTab::Terminal {
                panes: vec![pane],
                tree: nebula_split::SplitTree::Leaf(id),
                focused: id,
                zoomed: false,
                broadcast: false,
            });
            view.active = view.tabs.len() - 1;
            view.sync_monitor(cx);
            let panel = &view.details_panel.monitor;
            assert_eq!(
                panel.target,
                Some(Target::Remote {
                    pane_id: id,
                    destination: "fixture@host.invalid".into(),
                    ready: false
                })
            );
            assert!(panel.snapshot.is_none() && panel.history.is_empty() && panel.task.is_none());
            // 恢复本机 pane 时应创建新任务，不能复用远端的旧帧或基线。
            view.tabs.clear();
            view.active = 0;
            view.sync_monitor(cx);
            assert_eq!(view.details_panel.monitor.target, Some(Target::Local));
            assert!(view.details_panel.monitor.task.is_some());
        })
    });
}

/// 多卡在窄窗中独立成卡片并保留滚动，缺测传感器不产生虚假零值。
#[gpui::test]
fn multiple_gpu_cards_have_scrollable_metrics(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    workspace.update(&mut cx, |view, cx| {
        view.select_monitor(Kind::Gpu, cx);
        let devices = (0..3)
            .map(|index| gpu_probe::Device {
                index,
                uuid: format!("GPU-{index}"),
                name: format!("NVIDIA test {index}"),
                utilization: (index != 1).then_some(25.0),
                memory: Some(Usage { used: 8 << 30, total: 24 << 30 }),
                temperature: Some(40.0),
                power: None,
                power_limit: None,
            })
            .collect();
        let panel = &mut view.details_panel.monitor;
        panel.accept(panel.generation, &Target::Local, Ok(Sample::Gpu(devices)));
        cx.notify();
    });
    cx.simulate_resize(size(px(620.0), px(430.0)));
    draw(&mut cx);
    let chart = cx.debug_bounds("gpu-monitor-utilization-history").unwrap();
    assert!(chart.size.width > px(100.0) && chart.size.height >= px(24.0));
    let height =
        workspace.read_with(&cx, |view, _| view.details_panel.monitor.scroll.max_offset().y);
    assert!(height > px(0.0), "multiple GPU cards must scroll instead of shrinking to fit");
}

thread_local! {
    // 默认仍保持 pending；仅节奏回归启用可控耗时，不访问实际系统或 SSH。
    static TIMED_PROBE: std::cell::Cell<Option<(Duration, usize, bool)>> = const { std::cell::Cell::new(None) };
}

/// 记录真实采样循环发起查询的次数，延迟由 GPUI 的同一测试时钟驱动。
pub(super) fn probe_latency() -> Option<Duration> {
    TIMED_PROBE.with(|probe| {
        let (latency, starts, baseline) = probe.get()?;
        probe.set(Some((latency, starts + 1, baseline)));
        Some(latency)
    })
}

/// 模拟只有首个资源帧缺少差分基线，后续帧提供可用速率。
pub(super) fn probe_snapshot() -> Snapshot {
    let missing = TIMED_PROBE
        .with(|probe| probe.get().is_some_and(|(_, starts, baseline)| baseline && starts == 1));
    if missing {
        Snapshot::default()
    } else {
        Snapshot {
            cpu_percent: Some(10.0),
            network: Some(crate::resource_monitor::NetworkRate::default()),
            ..Default::default()
        }
    }
}

/// 夹具关闭或断言失败时恢复默认适配器，避免影响其他控件测试。
struct TimedProbe;

impl TimedProbe {
    /// 启用一个测试专属的查询耗时并重启已有工作区的真实采样任务。
    fn start(
        latency: Duration,
        workspace: &Entity<NebulaWorkspace>,
        cx: &mut VisualTestContext,
    ) -> Self {
        TIMED_PROBE.with(|probe| assert!(probe.replace(Some((latency, 0, false))).is_none()));
        workspace.update(cx, |view, cx| {
            view.details_panel.monitor.cancel();
            view.sync_monitor(cx);
        });
        draw(cx);
        Self
    }

    /// 查询次数用于断言请求间隔和无重叠，不能只检查定时常量本身。
    fn starts(&self) -> usize {
        TIMED_PROBE.with(|probe| probe.get().unwrap().1)
    }
}

impl Drop for TimedProbe {
    /// 每个测试独立恢复等待适配器，保留既有测试不碰主机的合同。
    fn drop(&mut self) {
        TIMED_PROBE.with(|probe| probe.set(None));
    }
}

/// 200ms 的查询耗时应计入 1 秒周期，不能再额外等待完整周期。
#[gpui::test]
fn poll_cadence_includes_query_time(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    let probe = TimedProbe::start(Duration::from_millis(200), &workspace, &mut cx);
    assert_eq!(probe.starts(), 1, "opening monitoring starts its first query immediately");
    cx.executor().advance_clock(Duration::from_millis(200));
    draw(&mut cx);
    assert_eq!(workspace.read_with(&cx, |view, _| view.details_panel.monitor.history.len()), 1);
    cx.executor().advance_clock(Duration::from_millis(799));
    draw(&mut cx);
    assert_eq!(probe.starts(), 1, "normal queries must not overlap or poll early");
    cx.executor().advance_clock(Duration::from_millis(1));
    draw(&mut cx);
    assert_eq!(
        probe.starts(),
        2,
        "the second query starts at 1000ms rather than after a full extra delay"
    );
    cx.executor().advance_clock(Duration::from_millis(200));
    draw(&mut cx);
    assert_eq!(workspace.read_with(&cx, |view, _| view.details_panel.monitor.history.len()), 2);
}

/// 慢查询保持串行；超过周期后立即开始下一次，关面板仍能取消正在进行的查询。
#[gpui::test]
fn slow_queries_do_not_overlap_or_add_another_poll_delay(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    let probe = TimedProbe::start(Duration::from_millis(1500), &workspace, &mut cx);
    cx.executor().advance_clock(Duration::from_secs(1));
    draw(&mut cx);
    assert_eq!(probe.starts(), 1, "slow requests must not accumulate concurrently");
    cx.executor().advance_clock(Duration::from_millis(500));
    draw(&mut cx);
    assert_eq!(probe.starts(), 2, "a completed slow request must not incur another sleep");
    assert_eq!(workspace.read_with(&cx, |view, _| view.details_panel.monitor.history.len()), 1);
    workspace.update(&mut cx, |view, cx| view.toggle_side_panel(view.side_panel.view, cx));
    draw(&mut cx);
    cx.executor().advance_clock(Duration::from_secs(3));
    draw(&mut cx);
    assert_eq!(probe.starts(), 2, "closed monitoring must not start more requests");
    assert!(workspace.read_with(&cx, |view, _| view.details_panel.monitor.snapshot.is_none()
        && view.details_panel.monitor.task.is_none()));
}

/// 首帧容量立刻显示，CPU/网速无需等完整刷新周期才能得到第一组差分值。
#[gpui::test]
fn first_resource_rates_are_primed_without_waiting_a_full_poll(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    let probe = TimedProbe::start(Duration::from_millis(20), &workspace, &mut cx);
    TIMED_PROBE.with(|state| {
        let (latency, starts, _) = state.get().unwrap();
        state.set(Some((latency, starts, true)));
    });
    cx.executor().advance_clock(Duration::from_millis(20));
    draw(&mut cx);
    assert!(workspace.read_with(&cx, |view, _| {
        view.details_panel
            .monitor
            .snapshot
            .as_ref()
            .unwrap()
            .resources()
            .unwrap()
            .cpu_percent
            .is_none()
    }));
    cx.executor().advance_clock(Duration::from_millis(229));
    draw(&mut cx);
    assert_eq!(probe.starts(), 1);
    cx.executor().advance_clock(Duration::from_millis(1));
    draw(&mut cx);
    assert_eq!(probe.starts(), 2, "bootstrap must not wait a full one-second polling interval");
    cx.executor().advance_clock(Duration::from_millis(20));
    draw(&mut cx);
    assert!(workspace.read_with(&cx, |view, _| {
        view.details_panel
            .monitor
            .snapshot
            .as_ref()
            .unwrap()
            .resources()
            .unwrap()
            .cpu_percent
            .is_some()
    }));
    cx.executor().advance_clock(Duration::from_millis(979));
    draw(&mut cx);
    assert_eq!(
        probe.starts(),
        2,
        "after priming, normal polling resumes rather than staying at 250ms"
    );
    cx.executor().advance_clock(Duration::from_millis(1));
    draw(&mut cx);
    assert_eq!(probe.starts(), 3);
}

/// 通过真实原生激活通知恢复隐藏窗口，不能依赖应用自己的托盘/启动器回调。
fn assert_native_activation_resumes_monitor(kind: Kind, cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    workspace.update(&mut cx, |view, cx| view.select_monitor(kind, cx));
    draw(&mut cx);
    let probe = TimedProbe::start(Duration::from_millis(20), &workspace, &mut cx);
    cx.executor().advance_clock(Duration::from_millis(20));
    draw(&mut cx);
    assert!(workspace.read_with(&cx, |view, _| view.details_panel.monitor.snapshot.is_some()));
    cx.deactivate_window();
    workspace.update(&mut cx, |view, cx| {
        view.window_hidden = true;
        view.sync_monitor(cx);
        assert!(view.details_panel.monitor.snapshot.is_none());
        assert!(view.details_panel.monitor.task.is_none());
    });
    draw(&mut cx);
    let starts = probe.starts();
    cx.executor().advance_clock(Duration::from_secs(3));
    draw(&mut cx);
    assert_eq!(
        probe.starts(),
        starts,
        "a resident hidden window must not resume sampling before activation"
    );
    assert!(workspace.read_with(&cx, |view, _| view.window_hidden));
    // 系统直接恢复/聚焦窗口，不触发 reveal_session，也不点击托盘。
    cx.update(|window, _| window.activate_window());
    draw(&mut cx);
    assert!(
        !workspace.read_with(&cx, |view, _| view.window_hidden),
        "native activation must clear the stale hidden flag"
    );
    cx.executor().advance_clock(Duration::from_millis(20));
    draw(&mut cx);
    workspace.read_with(&cx, |view, cx| {
        assert!(view.monitor_visible(cx));
        assert!(view.details_panel.monitor.task.is_some());
        let snapshot = view
            .details_panel
            .monitor
            .snapshot
            .as_ref()
            .expect("native restore must leave Sampling and display a completed frame");
        assert_eq!(matches!(snapshot, Sample::Gpu(_)), kind == Kind::Gpu);
        assert!(view.details_panel.monitor.error.is_none());
    });
    assert!(probe.starts() > starts, "native restore must restart the actual sampling loop");
}

/// 资源监控在原生恢复后应重新获得首帧，不能永久显示“正在采样”。
#[gpui::test]
fn native_activation_restores_resources_after_resident_hide(cx: &mut TestAppContext) {
    assert_native_activation_resumes_monitor(Kind::Resources, cx);
}

/// GPU 共用同一可见性状态，系统恢复后也须重新采样。
#[gpui::test]
fn native_activation_restores_gpu_after_resident_hide(cx: &mut TestAppContext) {
    assert_native_activation_resumes_monitor(Kind::Gpu, cx);
}

/// 隐藏操作后可能收到重复激活通知，状态没有变化时不能把它误认为系统恢复。
#[gpui::test]
fn duplicate_activation_does_not_clear_explicit_residency(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    cx.update(|window, cx| {
        assert!(window.is_window_active());
        workspace.update(cx, |view, cx| {
            assert!(view.spinner_window_active);
            view.window_hidden = true;
            view.native_visibility_task = Some(cx.spawn(async |_, _| std::future::pending().await));
            view.native_window_activation(window, cx);
            assert!(
                view.native_visibility_task.is_some(),
                "duplicate notification must not cancel a pending visibility check"
            );
            assert!(
                view.window_hidden,
                "an unchanged active status is not evidence of native restoration"
            );
        });
    });
    cx.deactivate_window();
    assert!(
        workspace.read_with(&cx, |view, _| view.native_visibility_task.is_none()),
        "deactivation must cancel the owned visibility check"
    );
}
