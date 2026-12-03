//! SSH 文件菜单：沿用本地弹出层，操作始终绑定打开菜单时的 pane 和目录。

use gpui::{ClipboardItem, Pixels, Point};
use gpui_component::menu::{PopupMenu, PopupMenuItem};

use super::*;

#[derive(Clone, Copy)]
enum RemoteFileAction {
    Open,
    Terminal,
    CopyPath,
    Download,
    Copy,
    Paste,
    Reload,
    Delete,
}

impl NebulaWorkspace {
    /// 右键选中条目，并为当前连接生成可用的菜单操作。
    pub(super) fn open_remote_context_menu(
        &mut self,
        entry: SftpEntry,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(target) = self.current_remote_transfer_target() else { return };
        if entry.is_parent {
            return;
        }
        self.remote_action_selection(&entry);
        let language = crate::gpui_shell::config::ui_language(cx);
        let busy = self.remote_transfer_working();
        let clipboard = self.remote_browser.clipboard.is_some();
        let directory = entry.kind == SftpEntryKind::Directory;
        let owner = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let mut menu = menu.external_link_icon(false);
            for (action, label, icon, disabled) in [
                (RemoteFileAction::Open, Message::CommonOpen, IconName::FolderOpen, false),
                (
                    RemoteFileAction::Terminal,
                    Message::FilesOpenTerminalHere,
                    IconName::SquareTerminal,
                    false,
                ),
                (RemoteFileAction::CopyPath, Message::FilesCopyPath, IconName::Copy, false),
                (RemoteFileAction::Download, Message::RemoteDownload, IconName::ArrowDown, busy),
                (RemoteFileAction::Copy, Message::RemoteCopyItem, IconName::Copy, false),
                (
                    RemoteFileAction::Paste,
                    if directory {
                        Message::RemotePasteIntoFolder
                    } else {
                        Message::RemotePasteHere
                    },
                    IconName::Inbox,
                    busy || !clipboard,
                ),
                (RemoteFileAction::Reload, Message::RemoteReread, IconName::Redo2, false),
                (RemoteFileAction::Delete, Message::CommonDelete, IconName::Delete, busy),
            ] {
                if matches!(action, RemoteFileAction::Terminal) && !directory {
                    continue;
                }
                if matches!(action, RemoteFileAction::Delete) {
                    menu = menu.separator();
                }
                let owner = owner.clone();
                let target = target.clone();
                let entry = entry.clone();
                menu = menu.item(
                    PopupMenuItem::new(language.text(label))
                        .icon(icon)
                        .disabled(disabled)
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |workspace, cx| {
                                workspace.run_remote_file_action(
                                    action,
                                    &target,
                                    entry.clone(),
                                    window,
                                    cx,
                                );
                            });
                        }),
                );
            }
            menu
        });
        self.show_file_context_menu(menu, position, window, cx);
    }

    /// 执行前验证目录世代，避免菜单跨 pane 或连接重绑后操作到另一台服务器。
    fn run_remote_file_action(
        &mut self,
        action: RemoteFileAction,
        target: &RemoteTransferTarget,
        entry: SftpEntry,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.remote_transfer_target_matches(target) {
            return;
        }
        self.remote_action_selection(&entry);
        match action {
            RemoteFileAction::Open => self.remote_activate(entry, true, window, cx),
            RemoteFileAction::Terminal => {
                self.add_ssh_terminal_at(target.destination.clone(), Some(entry.path), window, cx);
            },
            RemoteFileAction::CopyPath => {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    crate::ssh_sftp::remote_shell_path(&entry.path).to_owned(),
                ));
                crate::gpui_shell::toast::toast(
                    window,
                    cx,
                    crate::display::ToastKind::Info,
                    workspace_ui_language().text(Message::RemotePathCopied).to_owned(),
                );
            },
            RemoteFileAction::Download => self.remote_pick_download_directory(window, cx),
            RemoteFileAction::Copy => self.remote_copy_selected(window, cx),
            RemoteFileAction::Paste => {
                if let Some(source) = self.remote_browser.clipboard.clone() {
                    let mut target = target.clone();
                    if entry.kind == SftpEntryKind::Directory {
                        target.path = entry.path;
                    }
                    self.request_remote_transfer_at(
                        PendingRemoteTransfer::Copy(source),
                        target,
                        window,
                        cx,
                    );
                }
            },
            RemoteFileAction::Reload => self.remote_refresh(cx),
            // 删除沿用多选确认与批量回收流程，菜单项只决定作用对象。
            RemoteFileAction::Delete => self.request_remote_deletion(window, cx),
        }
        cx.notify();
    }
}
