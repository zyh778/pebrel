//! 右侧资源/GPU 监控共享目标与任务生命周期；每次只运行当前入口的采样。

mod gpu;
mod sections;
#[cfg(all(test, feature = "gpui-test-support"))]
mod tests;
mod view;

use std::collections::{BTreeSet, VecDeque};
use std::time::Duration;

use super::*;
use crate::resource_monitor::gpu as gpu_probe;
use crate::resource_monitor::{LocalSampler, RemoteSampler, SampleError, Snapshot};

const INTERVAL: Duration = Duration::from_secs(1);
const HISTORY_LIMIT: usize = 60;
// CPU/网速必须做差分；只在首帧缺基线时尽快补一帧，随后恢复正常周期。
const BASELINE_INTERVAL: Duration = Duration::from_millis(250);

/// 两个入口共享任务所有者，切换内容必须同时取消旧采样。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Resources,
    Gpu,
}

/// 未就绪 SSH 仍保留远端身份，绝不回落显示本机资源。
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    Local,
    Remote { pane_id: u64, destination: String, ready: bool },
}

#[derive(Clone, Debug)]
enum Sample {
    Resources(Snapshot),
    Gpu(Vec<gpu_probe::Device>),
}

impl Sample {
    /// 渲染仅借用当前资源帧，GPU 帧不能被误读为系统资源。
    fn resources(&self) -> Option<&Snapshot> {
        match self {
            Self::Resources(snapshot) => Some(snapshot),
            _ => None,
        }
    }

    /// 多卡历史按 UUID 匹配，不依赖返回行的顺序。
    fn devices(&self) -> Option<&[gpu_probe::Device]> {
        match self {
            Self::Gpu(devices) => Some(devices),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Error {
    Resources(SampleError),
    Gpu(gpu_probe::Error),
}

/// 一个工作区持有一个可取消任务；面板关闭、切入口和切目标均废弃旧结果。
#[derive(Default)]
pub(super) struct MonitorPanel {
    pub(super) kind: Option<Kind>,
    target: Option<Target>,
    generation: u64,
    snapshot: Option<Sample>,
    error: Option<Error>,
    history: VecDeque<Sample>,
    task: Option<gpui::Task<()>>,
    scroll: gpui::ScrollHandle,
    // 折叠只影响呈现；刷新、重试和入口切换均不清除用户的分组选择。
    collapsed_sections: BTreeSet<sections::Section>,
}

impl MonitorPanel {
    /// 清除显示值与历史，但不改变当前选中的入口或采样任务。
    fn clear(&mut self) {
        self.snapshot = None;
        self.error = None;
        self.history.clear();
    }

    /// 取消和世代递增是一项操作，旧异步结果不能重新填回当前面板。
    fn cancel(&mut self) {
        self.task = None;
        self.generation = self.generation.wrapping_add(1);
        self.clear();
    }

    /// 面板选择归右侧栏所有，不增加持久化配置或另一个窗口级状态。
    pub(super) fn select(&mut self, kind: Option<Kind>) {
        if self.kind != kind {
            self.cancel();
            self.kind = kind;
            self.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        }
    }

    /// 入口、目标和世代必须匹配；历史有固定上限，错误不显示为零占用。
    fn accept(&mut self, generation: u64, target: &Target, result: Result<Sample, Error>) -> bool {
        if generation != self.generation || self.target.as_ref() != Some(target) {
            return false;
        }
        match result {
            Ok(snapshot) => {
                let kind = match snapshot {
                    Sample::Resources(_) => Kind::Resources,
                    Sample::Gpu(_) => Kind::Gpu,
                };
                if self.kind != Some(kind) {
                    return false;
                }
                // 只保留当前设备的折叠键，热插拔和切换主机不会积累失效显卡状态。
                if let Sample::Gpu(devices) = &snapshot {
                    self.collapsed_sections.retain(|section| match section {
                        sections::Section::Gpu(uuid) => {
                            devices.iter().any(|device| &device.uuid == uuid)
                        },
                        _ => true,
                    });
                }
                self.error = None;
                if self.history.len() == HISTORY_LIMIT {
                    self.history.pop_front();
                }
                self.history.push_back(snapshot.clone());
                self.snapshot = Some(snapshot);
            },
            Err(error) => {
                self.clear();
                self.error = Some(error);
            },
        }
        true
    }
}

/// 系统资源的差分基线随任务移动；暂停后丢弃，恢复时重新开始求差。
enum Sampler {
    Local(LocalSampler),
    Remote(RemoteSampler),
    RemoteGpu(gpu_probe::RemoteSampler),
}

impl NebulaWorkspace {
    /// 从当前聚焦终端确定归属，不借用文件浏览器上次选中的远端主机。
    fn monitor_target(&self, cx: &App) -> Target {
        if let Some(view) = self.tabs.get(self.active).and_then(WorkspaceTab::focused_view) {
            let view = view.read(cx);
            if let Some(destination) = view.ssh_destination.as_ref() {
                return Target::Remote {
                    pane_id: view.pane_id,
                    destination: destination.clone(),
                    ready: view.ready_ssh_destination().is_some(),
                };
            }
        }
        Target::Local
    }

    /// 右栏不依赖左栏布局；原生关窗可能不重绘，因此循环也要检查可见性。
    fn monitor_visible(&self, cx: &App) -> bool {
        self.details_panel.monitor.kind.is_some()
            && self.side_panel.open
            && !self.window_hidden
            && !self.settings_open
            && !self.reader_focus_active(cx)
    }

    /// 渲染只对齐任务身份；系统、子进程和 SSH I/O 均在后台执行。
    pub(in crate::gpui_shell::workspace) fn sync_monitor(&mut self, cx: &mut Context<Self>) {
        let target = self.monitor_target(cx);
        if self.details_panel.monitor.target.as_ref() != Some(&target) {
            self.details_panel.monitor.cancel();
            self.details_panel.monitor.target = Some(target.clone());
            self.details_panel.monitor.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        }
        if !self.monitor_visible(cx) {
            if self.details_panel.monitor.task.is_some() {
                self.details_panel.monitor.cancel();
            }
            return;
        }
        if matches!(target, Target::Remote { ready: false, .. })
            || self.details_panel.monitor.task.is_some()
        {
            return;
        }
        let kind = self.details_panel.monitor.kind.unwrap();
        let generation = self.details_panel.monitor.generation;
        let executor = cx.background_executor().clone();
        self.details_panel.monitor.task = Some(cx.spawn(async move |this, cx| {
            let mut sampler = None;
            let mut baseline_pending = true;
            loop {
                let visible =
                    this.update(cx, |workspace, cx| workspace.monitor_visible(cx)).unwrap_or(false);
                if !visible {
                    sampler = None;
                    baseline_pending = true;
                    let _ = this.update(cx, |workspace, _| {
                        if workspace.details_panel.monitor.generation == generation {
                            workspace.details_panel.monitor.clear();
                        }
                    });
                    // 隐藏期间只保留轻量计时器，以感知没有重绘的原生恢复。
                    executor.timer(INTERVAL).await;
                    continue;
                }
                // 查询、主线程回填均计入周期；慢请求串行完成后继续，不补发积压采样。
                let started = executor.now();
                let (next, result) = next_sample(kind, &target, sampler, &executor).await;
                let interval = match &result {
                    Ok(Sample::Resources(snapshot))
                        if baseline_pending
                            && (snapshot.cpu_percent.is_none() || snapshot.network.is_none()) =>
                    {
                        BASELINE_INTERVAL
                    },
                    _ => INTERVAL,
                };
                let next_poll = started + interval;
                baseline_pending = result.is_err();
                sampler = if result.is_ok() { next } else { None };
                let accepted = this
                    .update(cx, |workspace, cx| {
                        if workspace.monitor_target(cx) != target
                            || workspace.details_panel.monitor.generation != generation
                        {
                            return false;
                        }
                        if !workspace.monitor_visible(cx) {
                            workspace.details_panel.monitor.clear();
                            return true;
                        }
                        let accepted =
                            workspace.details_panel.monitor.accept(generation, &target, result);
                        if accepted {
                            cx.notify();
                        }
                        accepted
                    })
                    .unwrap_or(false);
                if !accepted {
                    break;
                }
                executor.timer(next_poll.saturating_duration_since(executor.now())).await;
            }
        }));
    }
}

/// 控件测试不访问真实主机或凭据；实际采集由领域测试与原生产物验收覆盖。
#[cfg(test)]
async fn next_sample(
    _kind: Kind,
    _target: &Target,
    _sampler: Option<Sampler>,
    _executor: &gpui::BackgroundExecutor,
) -> (Option<Sampler>, Result<Sample, Error>) {
    #[cfg(feature = "gpui-test-support")]
    if let Some(latency) = tests::probe_latency() {
        _executor.timer(latency).await;
        let sample = match _kind {
            Kind::Resources => Sample::Resources(tests::probe_snapshot()),
            Kind::Gpu => Sample::Gpu(Vec::new()),
        };
        return (None, Ok(sample));
    }
    std::future::pending().await
}

/// 系统资源复用后台采样器，GPU 与 SSH 复用可取消的既有 runtime 桥接。
#[cfg(not(test))]
async fn next_sample(
    kind: Kind,
    target: &Target,
    sampler: Option<Sampler>,
    executor: &gpui::BackgroundExecutor,
) -> (Option<Sampler>, Result<Sample, Error>) {
    if kind == Kind::Gpu {
        let target = target.clone();
        return super::super::remote_files::remote_call(move || async move {
            let (sampler, result) = match target {
                Target::Local => (None, gpu_probe::sample_local().await),
                Target::Remote { destination, .. } => {
                    let mut remote = match sampler {
                        Some(Sampler::RemoteGpu(remote)) => remote,
                        _ => gpu_probe::RemoteSampler::default(),
                    };
                    let result = remote.read(&destination).await;
                    (Some(Sampler::RemoteGpu(remote)), result)
                },
            };
            (sampler, result.map(Sample::Gpu).map_err(Error::Gpu))
        })
        .await
        .unwrap_or((None, Err(Error::Gpu(gpu_probe::Error::Unavailable))));
    }
    match target {
        Target::Local => {
            executor
                .spawn(async move {
                    let mut local = match sampler {
                        Some(Sampler::Local(local)) => local,
                        _ => LocalSampler::new(),
                    };
                    let snapshot = local.sample();
                    (Some(Sampler::Local(local)), Ok(Sample::Resources(snapshot)))
                })
                .await
        },
        Target::Remote { destination, .. } => {
            let destination = destination.clone();
            super::super::remote_files::remote_call(move || async move {
                let mut remote = match sampler {
                    Some(Sampler::Remote(remote)) => remote,
                    _ => RemoteSampler::default(),
                };
                let result = remote.read(&destination).await;
                (
                    Some(Sampler::Remote(remote)),
                    result.map(Sample::Resources).map_err(Error::Resources),
                )
            })
            .await
            .unwrap_or((
                None,
                Err(Error::Resources(SampleError::Unavailable("SSH runtime unavailable".into()))),
            ))
        },
    }
}
