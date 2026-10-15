# X11 resident close and desktop integration

## Status

Proposed by the Ubuntu 22.04 desktop regression fix.

## Context

With `keep_session=1` and `tray=1`, closing a regular window must preserve its
workspace and PTYs. The global quick-terminal shortcut must remain usable while
that window is hidden. GNOME must also associate native windows with the packaged
launcher so an opened window appears under the application's pinned Dock icon.

## Evidence

An isolated Xvfb launch of the installed 2.2.0 binary reproduced exit code 101 on
`WM_DELETE_WINDOW`. The panic was `RefCell already mutably borrowed` in pinned
GPUI's `X11Client::active_window`, reached through `combined_session` from
`keep_session_on_close`. GPUI's X11 client still owns its mutable event-state
borrow while calling the synchronous should-close callback.

The running regular window reports `WM_CLASS = "pebrel", "pebrel"`, while both
packaged desktop entries specified `StartupWMClass=Pebrel`. The settings UI saves
Super as `win`; `global-hotkey` 0.8 accepts `super` but rejects `ctrl+win+t`.
The actual Ubuntu session has an enabled AppIndicator host and a registered Pebrel
StatusNotifierItem; installing another tray host does not address the crash.

## Decision

When combining an explicitly supplied current-window snapshot, select the active
saved workspace from the existing `last_activated` records. This path may run in a
synchronous close callback and must not re-enter native active-window discovery.
Ordinary autosave retains its native query. Keep combined-window ordering and the
existing session format unchanged.

Match both Linux launchers to the regular window's existing `pebrel` class.
Keep the settings storage vocabulary unchanged; translate the `win` modifier at
the shared global shortcut parsing boundary. GPUI, legacy registration/rebinding and the Wayland
portal all consume that parser.

## Rejected alternatives

- Change quit mode or create a hidden keeper window: neither removes the panic.
- Disable session saving on close: would weaken the durability contract.
- Add a second native active-window query or a separate focus tracker: the
  existing registry already records the information persistence needs.
- Rewrite stored shortcuts to `super`: unnecessary settings-format churn and
  inconsistent with the existing capture/display vocabulary.
- Infer tray failure from a DBus connection outside the logged-in desktop session:
  the correct session bus must be selected before drawing that conclusion.

## Consequences

Saving a supplied current-window snapshot relies on the last activation recorded
by the workspace. Ordinary autosave still queries the active native window and
falls back to the same activation record when no regular window is focused.
Explicit runtime close, tray quit, and `keep_session=0` retain their existing
ownership and cleanup rules.

## Validation

`linux_desktop.py` in the conformance suite drives native window classes,
Ctrl+Super+T, `WM_DELETE_WINDOW`, map state, discovery and pane identity. Its
negative case disables residency and requires a clean process exit. Tray
acceptance requires a real StatusNotifierWatcher and is explicitly skipped when
one is absent; `--require-tray` turns that absence into a failure.

The keymap parser regression covers the settings capture vocabulary, whitespace,
case, the existing `super` alias and malformed/empty input. The window-combination
regression checks that the saved active window follows recorded activation order.
On 2026-10-15, the GPUI-only debug product and test targets built with the locked
dependencies. All 35 targeted keymap, window-transfer, persistence, residency and
closing regressions passed. An isolated instance in the actual Ubuntu 22.04 /
GNOME 42 X11 session passed all six native checks, including tray retention while
hidden. The Dock check compares runtime WM_CLASS with the revised repository
launchers; the installed desktop entry was not replaced and visual pinned-icon
acceptance is therefore still separate. The installed 2.2.0 binary fails the same
native-close loop with the recorded RefCell panic.

## Supersedes

None. Extends the desktop adapter and empty-workspace residency decisions without
changing their PTY or settings ownership contracts.

## Revisit when

GPUI releases its X11 client borrow before synchronous close callbacks, or the
window registry's activation tracking and session ownership change.
