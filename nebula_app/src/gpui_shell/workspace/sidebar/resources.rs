//! 左侧资源监控的目标绑定、采样任务与展示；系统指标归独立应用能力所有。

#[cfg(all(test, feature = "gpui-test-support"))]
mod tests;
mod view;

use std::collections::VecDeque;
use std::time::Duration;

use super::*;
use crate::resource_monitor::{LocalSampler, RemoteSampler, SampleError, Snapshot};

const INTERVAL: Duration = Duration::from_secs(2);
const HISTORY_LIMIT: usize = 60;

/// 未就绪 SSH 仍保留远端身份，绝不回落显示本机资源。
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    Local,
    Remote { pane_id: u64, destination: String, ready: bool },
}

/// 每个工作区拥有一个任务；折叠与切换目标都会取消旧任务并废弃其结果。
pub(super) struct ResourcePanel {
    expanded: bool,
    target: Option<Target>,
    generation: u64,
    snapshot: Option<Snapshot>,
    error: Option<SampleError>,
    history: VecDeque<Snapshot>,
    task: Option<gpui::Task<()>>,
    scroll: gpui::ScrollHandle,
}

impl Default for ResourcePanel {
    /// 默认展开，使新功能在现有左侧栏中可发现。
    fn default() -> Self {
        Self {
            expanded: true,
            target: None,
            generation: 0,
            snapshot: None,
            error: None,
            history: VecDeque::new(),
            task: None,
            scroll: gpui::ScrollHandle::new(),
        }
    }
}

impl ResourcePanel {
    /// 统一取消、清空与世代递增，旧异步结果不能重新填回当前面板。
    fn cancel(&mut self) {
        self.task = None;
        self.generation = self.generation.wrapping_add(1);
        self.snapshot = None;
        self.error = None;
        self.history.clear();
    }

    /// 目标与世代必须同时匹配；历史有固定上限，错误不显示为零占用。
    fn accept(
        &mut self,
        generation: u64,
        target: &Target,
        result: Result<Snapshot, SampleError>,
    ) -> bool {
        if generation != self.generation || self.target.as_ref() != Some(target) {
            return false;
        }
        match result {
            Ok(snapshot) => {
                self.error = None;
                if self.history.len() == HISTORY_LIMIT {
                    self.history.pop_front();
                }
                self.history.push_back(snapshot.clone());
                self.snapshot = Some(snapshot);
            },
            Err(error) => {
                self.snapshot = None;
                self.history.clear();
                self.error = Some(error);
            },
        }
        true
    }
}

/// 采样器随任务移动到后台并复用；暂停后丢弃基线，恢复时重新开始求差。
enum Sampler {
    Local(LocalSampler),
    Remote(RemoteSampler),
}

impl NebulaWorkspace {
    /// 鼠标和键盘共享一次折叠操作，立即取消旧任务并清空过期图表。
    fn toggle_resource_monitor(&mut self, cx: &mut Context<Self>) {
        self.sidebar_sections.resources.expanded = !self.sidebar_sections.resources.expanded;
        self.sidebar_sections.resources.cancel();
        cx.notify();
    }

    /// 从当前聚焦终端确定资源归属，不借用文件浏览器上次选中的远端主机。
    fn resource_target(&self, cx: &App) -> Target {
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

    /// 原生关窗也可能不产生重绘，采样循环同样检查可见性以暂停后台 I/O。
    fn resource_monitor_visible(&self, cx: &App) -> bool {
        self.sidebar_sections.resources.expanded
            && !self.sidebar_collapsed
            && !self.window_hidden
            && !self.settings_open
            && self.tabs_position != nebula_settings::TabsPositionName::Top
            && !self.reader_focus_active(cx)
    }

    /// 渲染只负责对齐目标并启动任务；系统与 SSH I/O 均在后台执行。
    pub(in crate::gpui_shell::workspace) fn sync_resource_monitor(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let target = self.resource_target(cx);
        if self.sidebar_sections.resources.target.as_ref() != Some(&target) {
            self.sidebar_sections.resources.cancel();
            self.sidebar_sections.resources.target = Some(target.clone());
        }
        if !self.resource_monitor_visible(cx) {
            if self.sidebar_sections.resources.task.is_some() {
                self.sidebar_sections.resources.cancel();
            }
            return;
        }
        if matches!(target, Target::Remote { ready: false, .. })
            || self.sidebar_sections.resources.task.is_some()
        {
            return;
        }
        let generation = self.sidebar_sections.resources.generation;
        let executor = cx.background_executor().clone();
        self.sidebar_sections.resources.task = Some(cx.spawn(async move |this, cx| {
            let mut sampler = None;
            loop {
                let visible = this
                    .update(cx, |workspace, cx| {
                        workspace.sidebar_sections.resources.generation == generation
                            && workspace.resource_target(cx) == target
                            && workspace.resource_monitor_visible(cx)
                    })
                    .unwrap_or(false);
                if !visible {
                    if sampler.take().is_some() {
                        let _ = this.update(cx, |workspace, _| {
                            if workspace.sidebar_sections.resources.generation == generation {
                                workspace.sidebar_sections.resources.snapshot = None;
                                workspace.sidebar_sections.resources.error = None;
                                workspace.sidebar_sections.resources.history.clear();
                            }
                        });
                    }
                    // 隐藏期间保留轻量定时器以感知原生恢复，但不执行任何采集。
                    executor.timer(INTERVAL).await;
                    continue;
                }
                let sampled = next_sample(&target, sampler, &executor).await;
                let Some((next, result)) = sampled else { break };
                sampler = if result.is_ok() { Some(next) } else { None };
                let accepted = this
                    .update(cx, |workspace, cx| {
                        if workspace.resource_target(cx) != target {
                            return false;
                        }
                        let accepted = workspace
                            .sidebar_sections
                            .resources
                            .accept(generation, &target, result);
                        if accepted {
                            cx.notify();
                        }
                        accepted
                    })
                    .unwrap_or(false);
                if !accepted {
                    break;
                }
                executor.timer(INTERVAL).await;
            }
        }));
    }
}

/// 视图单测不访问真实主机或凭据；实际采集由领域测试与原生产物验收覆盖。
#[cfg(test)]
async fn next_sample(
    _target: &Target,
    _sampler: Option<Sampler>,
    _executor: &gpui::BackgroundExecutor,
) -> Option<(Sampler, Result<Snapshot, SampleError>)> {
    std::future::pending().await
}

/// 本机走后台线程，远端复用已有的可取消 SSH runtime 桥接，不创建第二个运行时。
#[cfg(not(test))]
async fn next_sample(
    target: &Target,
    sampler: Option<Sampler>,
    executor: &gpui::BackgroundExecutor,
) -> Option<(Sampler, Result<Snapshot, SampleError>)> {
    match target {
        Target::Local => Some(
            executor
                .spawn(async move {
                    let mut local = match sampler {
                        Some(Sampler::Local(local)) => local,
                        _ => LocalSampler::new(),
                    };
                    let snapshot = local.sample();
                    (Sampler::Local(local), Ok(snapshot))
                })
                .await,
        ),
        Target::Remote { destination, ready: true, .. } => {
            let destination = destination.clone();
            super::remote_files::remote_call(move || async move {
                let mut remote = match sampler {
                    Some(Sampler::Remote(remote)) => remote,
                    _ => RemoteSampler::default(),
                };
                let result = match crate::resource_monitor::sample_remote(&destination).await {
                    Ok(text) => remote.sample(&text, std::time::Instant::now()),
                    Err(error) => Err(error),
                };
                (Sampler::Remote(remote), result)
            })
            .await
            .or_else(|| {
                Some((
                    Sampler::Remote(RemoteSampler::default()),
                    Err(SampleError::Unavailable("SSH runtime unavailable".into())),
                ))
            })
        },
        Target::Remote { ready: false, .. } => None,
    }
}
