# Linux resident launch completion

## Status

Proposed with the Ubuntu Dock relaunch regression fix.

## Context

A launcher process that transfers its request to a resident process does not map
its own window. Linux desktop entries enable startup notification. The launcher
must complete its startup ID after the resident accepts the request, rather than
relying on a new window from the launcher's PID or the desktop's timeout.

## Evidence

The native regression closes a live window with `WM_DELETE_WINDOW`, retains its
process and PTYs, and launches the same executable with a desktop startup ID.
Before this change, the window became visible and the launcher exited with code
zero, but no completion message arrived within two seconds. This reproduces the
missing notification independently of window-manager heuristics.

Ordinary relaunch measurements on the Ubuntu 22.04 X11 session restored and
focused windows in under half a second. Those measurements alone could not detect
a desktop that was still waiting for startup completion; the regression now
checks visibility, launcher exit and notification completion together. They do
not establish a cause for every possible slow desktop launch.

## Decision

Share the existing early resident handover with Linux GPUI launches, before tray
and other shell services are initialized. Preserve the configured window policy,
working directory, shell selection and explicit-command isolation.

Complete `DESKTOP_STARTUP_ID` after a successful early handover and after the
existing concurrent-start fallback succeeds. Send the standard X11 remove message
from a temporary input-only window, using a short-lived connection owned by the
launcher. Flush through a round trip before exiting. Notification failure is
logged without undoing an accepted handover.

Use `x11rb`, already present in the locked GPUI dependency graph, as a direct
Linux dependency for the typed protocol operations. No new service, event loop or
persistent format is introduced, and the resident's display connection is never
borrowed by the launcher.

## Rejected alternatives

- Disable desktop startup notifications: hides the incomplete-launch symptom
  without completing the desktop protocol.
- Wait for a new window from the launcher PID: handover intentionally creates no
  such window.
- Rework X11 window withdrawal: real-session checks already reported the closed
  window as withdrawn and absent from the managed-client list.
- Treat a successful map or IPC callback as full acceptance: neither proves that
  the desktop's startup sequence has ended.

## Consequences

Linux relaunches can finish before initializing another set of shell services.
Concurrent startup retains its existing owner-lock and fallback policy. Cold
startup and explicit `-e` invocations keep their existing ownership behavior.
The notification adapter is scoped to X11; this change does not claim equivalent
Wayland activation-token coverage.

## Validation

The desktop conformance test requires restoration of the same native window,
continued ownership by the original process, launcher exit zero and the matching
startup completion within two seconds. It runs without a window manager and can
also run in GNOME, where tray acceptance is separately available. Existing
resident-close, global-shortcut and nonresident-exit checks remain in the suite.

## Supersedes

None. Extends the resident-close integration without changing its persistence or
PTY ownership contract.

## Revisit when

GPUI provides a maintained cross-process startup-completion API or the resident
protocol carries Wayland activation tokens.
