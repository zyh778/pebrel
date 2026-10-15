#!/usr/bin/env python3
"""Exercise X11 Dock identity, global shortcuts and native window closure.

Run in a private display/session:
  xvfb-run -a dbus-run-session -- python3 scripts/conformance/linux_desktop.py \
    --app target/debug/pebrel --output /tmp/pebrel-desktop.json
Use --require-tray in a desktop session with a StatusNotifierWatcher.
"""
from __future__ import annotations

import argparse
import ctypes as c
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from conformance.harness import ConformanceContext, ResolvedApp, require


def native(*args: str) -> str:
    """原生命令限制超时，不输出 Runtime token 或用户终端内容。"""
    result = subprocess.run(args, capture_output=True, text=True, timeout=5)
    require(result.returncode == 0, f"{args[0]} failed: {result.stderr.strip()}")
    return result.stdout


def wait_for(check, message: str, timeout: float = 5.0):
    """按实际状态完成等待，避免固定长 sleep 掩盖失败。"""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.05)
    raise AssertionError(message)


def close_native(window: str) -> None:
    """发送 WM_DELETE_WINDOW；xdotool windowclose 会销毁窗口，不能用于此回归。"""
    class Data(c.Union):
        _fields_ = [("longs", c.c_long * 5), ("bytes", c.c_char * 20)]

    class ClientMessage(c.Structure):
        _fields_ = [
            ("type", c.c_int), ("serial", c.c_ulong), ("sent", c.c_int),
            ("display", c.c_void_p), ("window", c.c_ulong),
            ("message_type", c.c_ulong), ("format", c.c_int), ("data", Data),
        ]

    class Event(c.Union):
        _fields_ = [("message", ClientMessage), ("padding", c.c_long * 24)]

    lib = c.CDLL("libX11.so.6")
    lib.XOpenDisplay.argtypes = [c.c_char_p]
    lib.XOpenDisplay.restype = c.c_void_p
    lib.XInternAtom.argtypes = [c.c_void_p, c.c_char_p, c.c_int]
    lib.XInternAtom.restype = c.c_ulong
    lib.XSendEvent.argtypes = [c.c_void_p, c.c_ulong, c.c_int, c.c_long, c.POINTER(Event)]
    lib.XFlush.argtypes = [c.c_void_p]
    lib.XCloseDisplay.argtypes = [c.c_void_p]
    display = lib.XOpenDisplay(None)
    require(bool(display), "X11 display unavailable")
    try:
        event = Event()
        event.message.type = 33
        event.message.display = display
        event.message.window = int(window)
        event.message.message_type = lib.XInternAtom(display, b"WM_PROTOCOLS", 0)
        event.message.format = 32
        event.message.data.longs[0] = lib.XInternAtom(display, b"WM_DELETE_WINDOW", 0)
        require(lib.XSendEvent(display, int(window), 0, 0, c.byref(event)) != 0,
                "WM_DELETE_WINDOW was not accepted")
        lib.XFlush(display)
    finally:
        lib.XCloseDisplay(display)


def run(app: ResolvedApp, root: Path, require_tray: bool) -> dict:
    """独立配置与现有进程组所有权合同保证只关闭验收实例。"""
    ctx = ConformanceContext(app, "linux-x11", root / "config", root / "work", root / "artifacts")
    ctx.prepare()
    settings = ctx.config_dir / "pebrel_settings.txt"
    text = settings.read_text().replace("keep_session=0", "keep_session=1").replace("tray=0", "tray=1")
    text += "silent_start=0\nquick_terminal_hotkey=ctrl+win+t\nquick_terminal_mode=existing\n"
    settings.write_text(text)
    report = {}
    try:
        ctx.start()
        assert ctx.process is not None
        pid = ctx.process.pid

        def windows():
            # xdotool 在窗口尚未创建时返回 1；等待阶段将其视为尚未就绪。
            result = subprocess.run(["xdotool", "search", "--pid", str(pid)],
                                    capture_output=True, text=True, timeout=5)
            require(result.returncode in (0, 1), "X11 window lookup failed")
            return result.stdout.split()

        original = wait_for(windows, "No native Pebrel window")[0]
        desktop_root = Path(__file__).resolve().parents[2] / "packaging/linux"
        wmclass = native("xprop", "-id", original, "WM_CLASS")
        classes = re.findall(r'"([^"]*)"', wmclass)
        for desktop in sorted(desktop_root.glob("*.desktop")):
            expected = next(line.split("=", 1)[1] for line in desktop.read_text().splitlines()
                            if line.startswith("StartupWMClass="))
            require(expected in classes, f"{desktop.name}: StartupWMClass does not match {wmclass.strip()}")
        report["dock_identity"] = "passed"

        # 原生关窗必须只隐藏普通窗口，保持进程、发现记录和原 pane。
        before = ctx.snapshot()
        close_native(original)
        wait_for(lambda: "Map State: IsUnMapped" in native("xwininfo", "-id", original),
                 "Resident close did not hide the window")
        require(ctx._poll_process() is None, "Resident close terminated the process")
        require(ctx.port_file.exists(), "Resident close removed discovery")
        after = ctx.snapshot()
        before_ids = [pane["id"] for tab in before["windows"][0]["tabs"] for pane in tab["panes"]]
        after_ids = [pane["id"] for tab in after["windows"][0]["tabs"] for pane in tab["panes"]]
        require(before_ids == after_ids, "Resident close replaced the live panes")
        report["resident_close"] = "passed"

        # 有托盘宿主时，关闭窗口后仍必须保留同一 PID 的 StatusNotifier 项。
        names = native("gdbus", "call", "--session", "--dest", "org.freedesktop.DBus",
                       "--object-path", "/org/freedesktop/DBus", "--method", "org.freedesktop.DBus.ListNames")
        if "org.kde.StatusNotifierWatcher" in names:
            wait_for(
                lambda: f"-{pid}-" in native(
                    "gdbus", "call", "--session", "--dest", "org.kde.StatusNotifierWatcher",
                    "--object-path", "/StatusNotifierWatcher", "--method",
                    "org.freedesktop.DBus.Properties.Get", "org.kde.StatusNotifierWatcher",
                    "RegisteredStatusNotifierItems"),
                "Resident tray item disappeared")
            report["resident_tray"] = "passed"
        else:
            require(not require_tray, "StatusNotifierWatcher is required for tray acceptance")
            report["resident_tray"] = "skipped: no StatusNotifierWatcher in this session"

        # 快捷键恢复同一个隐藏窗口，不额外生成工作区。
        native("xdotool", "key", "--clearmodifiers", "ctrl+super+t")
        wait_for(lambda: "Map State: IsViewable" in native("xwininfo", "-id", original),
                 "Global shortcut did not restore the hidden window")
        require(windows() == [original], "Restore created another native window")
        report["configured_hotkey_restore"] = "passed"

        # 关闭保活设置后的负例保证没有把所有关窗操作都吞掉。
        settings.write_text(text.replace("keep_session=1", "keep_session=0"))
        close_native(original)
        wait_for(lambda: ctx._poll_process() is not None, "Nonresident close did not exit")
        exit_code = ctx._poll_process()
        require(exit_code == 0, f"Nonresident close crashed: {exit_code}")
        report["nonresident_close"] = "passed"
        ctx.stop(force=True)

        # 独立重启验证默认的专用终端模式；它不进入普通窗口 Runtime 清单。
        settings.write_text(text.replace("quick_terminal_mode=existing", "quick_terminal_mode=dedicated"))
        ctx.start()
        assert ctx.process is not None
        pid = ctx.process.pid
        original = wait_for(windows, "No native Pebrel window after restart")[0]
        native("xdotool", "key", "--clearmodifiers", "ctrl+super+t")
        quick = wait_for(lambda: next((wid for wid in windows() if wid != original), None),
                         "Ctrl+Super+T did not create the dedicated terminal")
        wait_for(lambda: "Map State: IsViewable" in native("xwininfo", "-id", quick),
                 "Dedicated terminal did not become visible")
        report["dedicated_hotkey"] = "passed"
        return report
    finally:
        ctx.stop(force=True)


def main() -> int:
    """保存可复核的结果与日志；失败返回非零，不把跳过托盘当作验收通过。"""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--require-tray", action="store_true")
    args = parser.parse_args()
    require(bool(os.environ.get("DISPLAY")), "Run under X11 or xvfb-run")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="pebrel-desktop-", dir=args.output.parent))
    app = ResolvedApp(args.app)
    try:
        report = {"status": "passed", "checks": run(app, root, args.require_tray), "artifacts": str(root)}
    except Exception as error:
        report = {"status": "failed", "error": str(error), "artifacts": str(root)}
    finally:
        app.close()
    args.output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps(report, ensure_ascii=False))
    return int(report["status"] != "passed")


if __name__ == "__main__":
    raise SystemExit(main())
