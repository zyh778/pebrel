//! 主线程窗口显隐适配；窗口实体和 PTY 始终由现有工作区持有。
use gpui::Window;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(target_os = "linux")]
pub(crate) fn is_wayland(window: &Window) -> bool {
    HasWindowHandle::window_handle(window)
        .is_ok_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Wayland(_)))
}

/// 仅提取窗口标识，不在 UI 线程等待 X11 服务器。
pub(crate) fn x11_window_id(window: &Window) -> Option<u32> {
    #[cfg(target_os = "linux")]
    if let Ok(handle) = HasWindowHandle::window_handle(window)
        && let RawWindowHandle::Xcb(handle) = handle.as_raw()
    {
        return Some(handle.window.get());
    }
    let _ = window;
    None
}

/// 后台线程用独立连接读取映射状态，不窃取 GPUI 的事件或复用其连接指针。
pub(crate) fn x11_is_viewable(xid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        use x11rb::protocol::xproto::{ConnectionExt as _, MapState};
        let Ok((connection, _)) = x11rb::connect(None) else { return false };
        let Ok(request) = connection.get_window_attributes(xid) else { return false };
        return request.reply().is_ok_and(|attributes| attributes.map_state == MapState::VIEWABLE);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = xid;
        false
    }
}

pub(crate) const fn supports_native_window_icon() -> bool {
    cfg!(windows)
}

pub(crate) fn set_native_window_icon(window: &Window) {
    #[cfg(windows)]
    {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let hwnd = handle.hwnd.get() as *mut core::ffi::c_void;
        crate::app_icon::windows::set_window(hwnd, crate::app_icon::selected());
    }
    #[cfg(not(windows))]
    let _ = window;
}

pub(crate) fn refresh_pinned_icon(variant: nebula_settings::AppIconName) {
    #[cfg(windows)]
    crate::app_icon::windows::refresh_pinned(variant);
    #[cfg(not(windows))]
    let _ = variant;
}

pub(crate) fn set_visible(window: &Window, visible: bool) -> bool {
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return false };
    match handle.as_raw() {
        #[cfg(windows)]
        RawWindowHandle::Win32(handle) => {
            let hwnd = handle.hwnd.get() as *mut core::ffi::c_void;
            let cmd = if visible {
                windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE
            } else {
                windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE
            };
            // SAFETY: hwnd 来自当前 GPUI 窗口；ShowWindow 对无效句柄安全失败。
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, cmd);
            }
            true
        },
        #[cfg(target_os = "macos")]
        RawWindowHandle::AppKit(handle) => {
            // GPUI 的借用保证 NSView 在当前主线程调用期间存活。
            let view = unsafe { &*handle.ns_view.as_ptr().cast::<objc2_app_kit::NSView>() };
            let Some(native) = view.window() else { return false };
            if visible {
                native.orderFront(None);
            } else {
                native.orderOut(None);
            }
            true
        },
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xcb(handle) => xcb_visible(window, handle.window.get(), visible),
        #[cfg(target_os = "linux")]
        RawWindowHandle::Wayland(_) => {
            // xdg-shell 不提供任意隐藏或定位；让合成器管理最小化，避免破坏 surface 生命周期。
            if visible {
                window.activate_window();
            } else {
                window.minimize_window();
            }
            true
        },
        _ => false,
    }
}

#[cfg(target_os = "linux")]
fn xcb_visible(window: &Window, xid: u32, visible: bool) -> bool {
    use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
    #[repr(C)]
    struct Cookie {
        sequence: u32,
    }
    #[link(name = "xcb")]
    unsafe extern "C" {
        fn xcb_map_window(connection: *mut std::ffi::c_void, window: u32) -> Cookie;
        fn xcb_unmap_window(connection: *mut std::ffi::c_void, window: u32) -> Cookie;
        fn xcb_flush(connection: *mut std::ffi::c_void) -> i32;
    }
    let Ok(display) = window.display_handle() else { return false };
    let RawDisplayHandle::Xcb(display) = display.as_raw() else { return false };
    let Some(connection) = display.connection else { return false };
    // 借用 GPUI 的同一连接，仅排队请求，不读取或窃取事件，也不关闭连接。
    unsafe {
        if visible {
            xcb_map_window(connection.as_ptr(), xid);
        } else {
            xcb_unmap_window(connection.as_ptr(), xid);
        }
        xcb_flush(connection.as_ptr()) > 0
    }
}
