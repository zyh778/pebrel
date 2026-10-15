"""Observe completion of one owned desktop launch without a window manager."""
from __future__ import annotations

import ctypes as c


class _Data(c.Union):
    _fields_ = [("longs", c.c_long * 5), ("bytes", c.c_char * 20)]


class _ClientMessage(c.Structure):
    _fields_ = [
        ("type", c.c_int), ("serial", c.c_ulong), ("sent", c.c_int),
        ("display", c.c_void_p), ("window", c.c_ulong),
        ("message_type", c.c_ulong), ("format", c.c_int), ("data", _Data),
    ]


class _Event(c.Union):
    _fields_ = [("message", _ClientMessage), ("padding", c.c_long * 24)]


class StartupCompletion:
    """只断言测试启动 ID 的完成消息，不依赖 GNOME 的超时兜底。"""

    def __init__(self, startup_id: str) -> None:
        """在启动子进程之前订阅根窗口的启动通知。"""
        self._lib = c.CDLL("libX11.so.6")
        signatures = [
            ("XOpenDisplay", [c.c_char_p], c.c_void_p),
            ("XDefaultRootWindow", [c.c_void_p], c.c_ulong),
            ("XInternAtom", [c.c_void_p, c.c_char_p, c.c_int], c.c_ulong),
            ("XSelectInput", [c.c_void_p, c.c_ulong, c.c_long], c.c_int),
            ("XSync", [c.c_void_p, c.c_int], c.c_int),
            ("XPending", [c.c_void_p], c.c_int),
            ("XNextEvent", [c.c_void_p, c.POINTER(_Event)], c.c_int),
            ("XCloseDisplay", [c.c_void_p], c.c_int),
        ]
        for name, args, result in signatures:
            function = getattr(self._lib, name)
            function.argtypes, function.restype = args, result
        self._display = self._lib.XOpenDisplay(None)
        if not self._display:
            raise RuntimeError("X11 display unavailable for startup notification acceptance")
        self._begin, self._info = [
            self._lib.XInternAtom(self._display, name, 0)
            for name in (b"_NET_STARTUP_INFO_BEGIN", b"_NET_STARTUP_INFO")
        ]
        self._lib.XSelectInput(
            self._display, self._lib.XDefaultRootWindow(self._display), (1 << 17) | (1 << 22)
        )
        self._lib.XSync(self._display, 0)
        self._expected = f'ID="{startup_id}"'.encode()
        self._buffers: dict[int, bytes] = {}
        self._completed = False

    def completed(self) -> bool:
        """合并最多 20 字节的协议分片，只接受本次启动的 remove 消息。"""
        while self._lib.XPending(self._display):
            event = _Event()
            self._lib.XNextEvent(self._display, c.byref(event))
            message = event.message
            if message.type != 33 or message.message_type not in (self._begin, self._info):
                continue
            if message.message_type == self._begin:
                self._buffers[message.window] = b""
            fragment = c.string_at(c.addressof(message.data), 20)
            data = self._buffers.get(message.window, b"") + fragment
            if b"\0" in fragment:
                self._buffers.pop(message.window, None)
                self._completed |= data.startswith(b"remove:") and self._expected in data
            elif len(data) <= 8192:
                self._buffers[message.window] = data
            else:
                self._buffers.pop(message.window, None)
        return self._completed

    def __enter__(self):
        """让观察连接与一次重开验收共享生命周期。"""
        return self

    def __exit__(self, *_):
        """停止观察时只关闭本工具创建的 X11 连接。"""
        self._lib.XCloseDisplay(self._display)
