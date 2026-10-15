//! 转交驻留实例后，显式结束 X11 桌面启动通知。

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ClientMessageEvent, ConnectionExt, CreateWindowAux, EventMask, WindowClass,
};

/// 二次启动没有自己的窗口，不能等待窗口管理器替新 PID 完成启动通知。
pub(crate) fn complete_desktop_startup() {
    let Ok(startup_id) = std::env::var("DESKTOP_STARTUP_ID") else { return };
    if startup_id.is_empty() {
        return;
    }
    if let Err(error) = send_completion(&startup_id) {
        log::warn!("Could not complete desktop startup notification: {error}");
    }
}

/// 使用独立的短连接发送协议分片，不接管驻留实例的 X11 连接或事件循环。
fn send_completion(startup_id: &str) -> Result<(), Box<dyn std::error::Error>> {
    let (connection, screen) = x11rb::connect(None)?;
    let root = connection.setup().roots[screen].root;
    let source = connection.generate_id()?;
    connection.create_window(
        0,
        source,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::new(),
    )?;
    let begin = connection.intern_atom(false, b"_NET_STARTUP_INFO_BEGIN")?.reply()?.atom;
    let continuation = connection.intern_atom(false, b"_NET_STARTUP_INFO")?.reply()?.atom;
    let escaped = startup_id.replace('\\', "\\\\").replace('"', "\\\"");
    let message = format!("remove: ID=\"{escaped}\"\0");
    for (index, fragment) in message.as_bytes().chunks(20).enumerate() {
        let mut data = [0; 20];
        data[..fragment.len()].copy_from_slice(fragment);
        let atom = if index == 0 { begin } else { continuation };
        connection.send_event(
            false,
            root,
            EventMask::STRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE,
            ClientMessageEvent::new(8, source, atom, data),
        )?;
    }
    connection.destroy_window(source)?;
    // 等待服务器处理完发送队列，再释放连接，避免短命启动进程丢失完成消息。
    connection.get_input_focus()?.reply()?;
    Ok(())
}
