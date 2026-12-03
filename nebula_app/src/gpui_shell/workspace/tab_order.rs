//! 标签集合的唯一增删与排序入口；固定先后由列表中的固定前缀保存。

use super::*;

impl NebulaWorkspace {
    /// 所有新建标签共用同一个插入口，避免本地/SSH/设置各自解释配置。
    pub(super) fn insert_new_tab(&mut self, tab: WorkspaceTab, cx: &App) {
        let position = nebula_settings::RuntimeSettings::load().new_tab_position;
        let at = new_tab_insert_index(position, self.active, self.tabs.len());
        let at = self.insert_tab_at(at, tab, TabMeta::default());
        self.active = at;
        self.reveal_active_tab(cx);
    }

    /// `tabs` + `tab_meta` 的唯一插入口（见 [`TabMeta`] 的同下标合同）。
    pub(super) fn insert_tab_at(
        &mut self,
        at: usize,
        tab: WorkspaceTab,
        mut meta: TabMeta,
    ) -> usize {
        meta.sidebar_created.get_or_insert_with(std::time::Instant::now);
        // 固定区只接纳终端（含休眠终端）；追加即为最新固定，普通标签不得插到固定区内部。
        meta.pinned &= tab.is_terminal();
        let first_unpinned = self.pinned_tab_count();
        let at =
            if meta.pinned { first_unpinned } else { at.max(first_unpinned).min(self.tabs.len()) };
        self.tabs.insert(at, tab);
        self.tab_meta.insert(at, meta);
        at
    }

    /// `tabs` + `tab_meta` 的唯一移除口；返回被摘的 tab 供调用方回收会话。
    pub(super) fn remove_tab_at(&mut self, ix: usize) -> Option<(WorkspaceTab, TabMeta)> {
        if ix >= self.tabs.len() {
            return None;
        }
        if self.pane_rename.as_ref().is_some_and(|edit| self.tab_of_pane(edit.pane_id) == Some(ix))
        {
            self.pane_rename = None;
        }
        let tab = self.tabs.remove(ix);
        // 长度不齐时（理论上不会）宁可给默认元数据，也不要 panic。
        let meta =
            if ix < self.tab_meta.len() { self.tab_meta.remove(ix) } else { TabMeta::default() };
        Some((tab, meta))
    }

    /// 当前标签的元数据（下标越界时给一份默认值，读取点因此不必各自判空）。
    pub(super) fn meta(&self, ix: usize) -> TabMeta {
        self.tab_meta.get(ix).cloned().unwrap_or_default()
    }

    /// 固定标签始终构成列表前缀，顺序就是固定的先后顺序。
    pub(super) fn pinned_tab_count(&self) -> usize {
        self.tab_meta.iter().take_while(|meta| meta.pinned).count()
    }

    /// 不克隆其余元数据，供关闭、拖拽和运行时入口共享同一条保护规则。
    pub(super) fn is_tab_pinned(&self, ix: usize) -> bool {
        self.tab_meta.get(ix).is_some_and(|meta| meta.pinned)
    }

    /// 分屏可以关闭一个 pane，但不能借关闭最后一个 pane 移除固定标签。
    pub(super) fn pane_close_removes_pinned_tab(&self, ix: usize) -> bool {
        self.is_tab_pinned(ix)
            && match self.tabs.get(ix) {
                Some(WorkspaceTab::Sleeping(_)) => true,
                Some(WorkspaceTab::Terminal { tree, .. }) => tree.is_leaf(),
                _ => false,
            }
    }

    /// 固定追加到固定区末尾，取消固定回到普通区首位；重复设置保持原顺序。
    pub(super) fn set_tab_pinned(
        &mut self,
        ix: usize,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tabs.get(ix).is_some_and(WorkspaceTab::is_terminal)
            || self.is_tab_pinned(ix) == pinned
        {
            return;
        }
        let to = self.pinned_tab_count().saturating_sub(usize::from(!pinned));
        self.tab_meta[ix].pinned = pinned;
        if let Some(drag) = self.tab_drag.take() {
            windowing::clear_cross_window_drag_target(drag.cross_window_target, cx);
        }
        self.reorder_tab(ix, to, window, cx);
        self.reveal_active_tab(cx);
    }

    /// 普通拖拽与移动快捷键只允许重排未固定区。
    pub(super) fn move_tab(
        &mut self,
        from: usize,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_tab_pinned(from) || from >= self.tabs.len() || to >= self.tabs.len() {
            return;
        }
        let to = to.max(self.pinned_tab_count());
        if from != to {
            self.reorder_tab(from, to, window, cx);
        }
    }

    /// 搬运标签和元数据，并保持活动标签的身份；固定/取消固定也复用此路径。
    fn reorder_tab(&mut self, from: usize, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((tab, meta)) = self.remove_tab_at(from) else { return };
        let to = self.insert_tab_at(to, tab, meta);
        // 菜单、重命名和分屏几何捕获旧下标，重排后必须重新建立。
        self.tab_menu = None;
        self.tab_rename = None;
        self.split_bounds.borrow_mut().clear();
        self.split_drag = None;
        self.pane_drag = None;
        self.active = if self.active == from {
            to
        } else {
            let mut ix = self.active;
            if ix > from {
                ix -= 1;
            }
            if ix >= to {
                ix += 1;
            }
            ix
        };
        // 外部排序可以发生在确认框等待期间，保留模态框的键盘焦点。
        if !window.has_active_dialog(cx) {
            self.focus_active(window, cx);
        }
        cx.notify();
    }
}

#[cfg(all(test, feature = "gpui-test-support"))]
mod tests;
