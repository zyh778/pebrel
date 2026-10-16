use super::super::sections::Section;
use super::*;

/// 两个资源分组可分别切换，批量操作保留采样任务、最新帧和其他入口的状态。
#[gpui::test]
fn resource_headers_and_bulk_actions_change_real_content(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    let generation = workspace.read_with(&cx, |view, _| view.details_panel.monitor.generation);
    for (header, body) in [
        ("monitor-section-cpu", "resource-monitor-cpu-history"),
        ("monitor-section-memory", "monitor-memory-details"),
        ("monitor-section-swap", "monitor-swap-details"),
        ("monitor-section-network", "resource-monitor-network-history"),
        ("monitor-section-disks", "monitor-disks-details"),
    ] {
        assert!(cx.debug_bounds(body).is_some(), "expanded {body}");
        let bounds = cx.debug_bounds(header).unwrap();
        assert!(bounds.size.width >= px(32.0) && bounds.size.height >= px(32.0));
        click(&mut cx, header);
        assert!(cx.debug_bounds(body).is_none(), "collapsed {body}");
        click(&mut cx, header);
        assert!(cx.debug_bounds(body).is_some(), "reopened {body}");
    }
    click(&mut cx, "monitor-collapse-all");
    assert!(cx.debug_bounds("resource-monitor-cpu-history").is_none());
    assert!(cx.debug_bounds("resource-monitor-network-history").is_none());
    assert!(cx.debug_bounds("monitor-disks-details").is_none());
    workspace.read_with(&cx, |view, _| {
        let panel = &view.details_panel.monitor;
        assert_eq!(panel.generation, generation);
        assert!(panel.task.is_some() && panel.snapshot.is_some());
        for section in
            [Section::Cpu, Section::Memory, Section::Swap, Section::Network, Section::Disks]
        {
            assert!(panel.section_collapsed(&section));
        }
    });
    // 真实采样更新不应把折叠分组重新打开，摘要和数据仍继续更新。
    workspace.update(&mut cx, |view, cx| {
        let panel = &mut view.details_panel.monitor;
        panel.accept(
            panel.generation,
            &Target::Local,
            Ok(Sample::Resources(Snapshot { cpu_percent: Some(80.0), ..Default::default() })),
        );
        cx.notify();
    });
    draw(&mut cx);
    assert!(cx.debug_bounds("resource-monitor-cpu-history").is_none());
    // 失败与重试只清除数据，不覆盖已经折叠的分组选择。
    workspace.update(&mut cx, |view, cx| {
        let panel = &mut view.details_panel.monitor;
        panel.accept(
            panel.generation,
            &Target::Local,
            Err(Error::Resources(SampleError::Unavailable("fixture".into()))),
        );
        cx.notify();
    });
    draw(&mut cx);
    click(&mut cx, "monitor-retry");
    workspace.update(&mut cx, |view, cx| {
        let panel = &mut view.details_panel.monitor;
        assert!(panel.section_collapsed(&Section::Cpu));
        panel.accept(panel.generation, &Target::Local, Ok(Sample::Resources(Snapshot::default())));
        cx.notify();
    });
    draw(&mut cx);
    assert!(cx.debug_bounds("resource-monitor-cpu-history").is_none());
    click(&mut cx, "monitor-expand-all");
    assert!(cx.debug_bounds("resource-monitor-cpu-history").is_some());
    assert!(cx.debug_bounds("monitor-memory-details").is_some());
    assert!(cx.debug_bounds("monitor-swap-details").is_some());
    assert!(cx.debug_bounds("resource-monitor-network-history").is_some());
    assert!(cx.debug_bounds("monitor-disks-details").is_some());
}

/// 资源标题和批量按钮的键盘路径使用真实焦点链，并在内容变化后继续保留焦点。
#[gpui::test]
fn section_and_bulk_keyboard_activation_preserves_focus(cx: &mut TestAppContext) {
    let (_workspace, mut cx) = open_panel(cx);
    // 空工作区当前焦点位于首个按钮，反向 Tab 到最后一个分组“磁盘”。
    cx.simulate_keystrokes("shift-tab");
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    assert!(cx.debug_bounds("monitor-disks-details").is_none());
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    assert!(cx.debug_bounds("monitor-disks-details").is_some());
    // 磁盘、网络、交换、内存、CPU 之后是固定工具栏的“全部展开”。
    for _ in 0..5 {
        cx.simulate_keystrokes("shift-tab");
        draw(&mut cx);
    }
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    assert!(cx.debug_bounds("monitor-disks-details").is_some());
    cx.simulate_keystrokes("shift-tab");
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    assert!(cx.debug_bounds("monitor-disks-details").is_none());
    assert!(cx.debug_bounds("resource-monitor-cpu-history").is_none());
    cx.simulate_keystrokes("tab");
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    assert!(cx.debug_bounds("resource-monitor-cpu-history").is_some());
    assert!(cx.debug_bounds("resource-monitor-network-history").is_some());
}

/// 多卡夹具只注入已完成快照，绝不访问真实显卡或 SSH 凭据。
fn devices(indices: &[u32]) -> Vec<gpu_probe::Device> {
    indices
        .iter()
        .enumerate()
        .map(|(position, identity)| gpu_probe::Device {
            index: position as u32,
            uuid: format!("GPU-fold-{identity}"),
            name: format!("NVIDIA fixture {identity}"),
            utilization: Some(20.0),
            memory: Some(Usage { used: 4 << 30, total: 8 << 30 }),
            temperature: Some(40.0),
            power: Some(30.0),
            power_limit: Some(200.0),
        })
        .collect()
}

/// 使用生产接收路径更新多卡，检测顺序变化后折叠状态必须仍属于 UUID。
fn show_devices(workspace: &Entity<NebulaWorkspace>, cx: &mut VisualTestContext, ids: &[u32]) {
    workspace.update(cx, |view, cx| {
        view.select_monitor(Kind::Gpu, cx);
        let panel = &mut view.details_panel.monitor;
        assert!(panel.accept(panel.generation, &Target::Local, Ok(Sample::Gpu(devices(ids)))));
        cx.notify();
    });
    draw(cx);
}

/// 单卡折叠、全部展开/收起和设备重排均走实际控件，不能按序号串到另一张卡。
#[gpui::test]
fn gpu_folds_follow_uuid_and_bulk_actions_are_scoped(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    click(&mut cx, "monitor-section-cpu");
    show_devices(&workspace, &mut cx, &[0, 1]);
    click(&mut cx, "monitor-section-gpu-GPU-fold-0");
    assert!(cx.debug_bounds("gpu-details-GPU-fold-0").is_none());
    assert!(cx.debug_bounds("gpu-details-GPU-fold-1").is_some());
    show_devices(&workspace, &mut cx, &[1, 0]);
    assert!(cx.debug_bounds("gpu-details-GPU-fold-0").is_none());
    assert!(cx.debug_bounds("gpu-details-GPU-fold-1").is_some());
    click(&mut cx, "monitor-collapse-all");
    assert!(cx.debug_bounds("gpu-monitor-utilization-history").is_none());
    click(&mut cx, "monitor-expand-all");
    assert!(cx.debug_bounds("gpu-details-GPU-fold-0").is_some());
    assert!(cx.debug_bounds("gpu-details-GPU-fold-1").is_some());
    assert!(
        workspace
            .read_with(&cx, |view, _| view.details_panel.monitor.section_collapsed(&Section::Cpu)),
        "GPU actions must not change resource folds"
    );
    // 热插拔的新卡使用自己的默认展开状态，旧卡的折叠键及时清理。
    click(&mut cx, "monitor-section-gpu-GPU-fold-0");
    show_devices(&workspace, &mut cx, &[1, 2]);
    assert!(cx.debug_bounds("gpu-details-GPU-fold-2").is_some());
    assert!(!workspace.read_with(&cx, |view, _| {
        view.details_panel.monitor.section_collapsed(&Section::Gpu("GPU-fold-0".into()))
    }));
    workspace.update(&mut cx, |view, cx| {
        view.select_monitor(Kind::Resources, cx);
        let panel = &mut view.details_panel.monitor;
        panel.accept(panel.generation, &Target::Local, Ok(Sample::Resources(Snapshot::default())));
        cx.notify();
    });
    draw(&mut cx);
    assert!(
        cx.debug_bounds("resource-monitor-cpu-history").is_none(),
        "switching entries must preserve resource folds"
    );
}

/// 窄窗口仍可访问固定批量按钮，折叠后滚动内容不会越过右栏。
#[gpui::test]
fn fold_controls_fit_narrow_panels_and_stay_above_scrolling_content(cx: &mut TestAppContext) {
    let (_workspace, mut cx) = open_panel(cx);
    cx.simulate_resize(size(px(400.0), px(430.0)));
    draw(&mut cx);
    let frame = cx.debug_bounds("resource-monitor").unwrap();
    let toolbar = cx.debug_bounds("monitor-fold-actions").unwrap();
    let body = cx.debug_bounds("monitor-body").unwrap();
    assert!(toolbar.bottom() <= body.top());
    for id in ["monitor-collapse-all", "monitor-expand-all"] {
        let button = cx.debug_bounds(id).unwrap();
        assert!(
            button.left() >= frame.left() && button.right() <= frame.right(),
            "{id} must fit narrow panels"
        );
    }
    click(&mut cx, "monitor-collapse-all");
    assert!(cx.debug_bounds("resource-monitor-cpu-history").is_none());
    click(&mut cx, "monitor-expand-all");
    assert!(cx.debug_bounds("resource-monitor-cpu-history").is_some());
}

/// 首次加载还没有可折叠内容时，批量按钮须禁用，避免点击后没有可感知结果。
#[gpui::test]
fn bulk_actions_do_nothing_while_resource_data_is_loading(cx: &mut TestAppContext) {
    let (workspace, mut cx) = open_panel(cx);
    workspace.update(&mut cx, |view, cx| {
        view.details_panel.monitor.clear();
        cx.notify();
    });
    draw(&mut cx);
    click(&mut cx, "monitor-collapse-all");
    assert!(
        workspace.read_with(&cx, |view, _| view
            .details_panel
            .monitor
            .collapsed_sections
            .is_empty())
    );
    assert!(cx.debug_bounds("monitor-section-cpu").is_none());
    assert!(workspace.read_with(&cx, |view, _| view.details_panel.monitor.task.is_some()));
}
