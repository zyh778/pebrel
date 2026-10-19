# Monitor resume after native window activation

## Status

Implemented and reproduced on Linux/X11 on 2026-10-19.

## Context

The user reported a local resource panel remaining at “Sampling…” with no
metrics and disabled folding controls. The monitor pauses while the workspace's
explicit `window_hidden` flag is true. App-owned tray/launcher reveal paths clear
that flag, but the window manager can map and activate the retained window
without passing through either path. X11 may also deliver duplicate activation
notifications after an explicit hide; treating every active status as a new
restore can clear hidden state while the window is still unmapped.

## Evidence

A standalone local sampler completed normally on the user's host. A read-only
thread-state snapshot of the running application showed no uninterruptible I/O
wait. Those observations alone did not reproduce the UI failure.

An isolated actual-product X11 test did reproduce it: open local monitoring,
send `WM_DELETE_WINDOW` with residency enabled, then directly map and focus the
same window. Before this change, the remapped window displayed “Sampling…”
indefinitely; the initial scene had live metrics. The stored hidden flag was
cleared only by app-owned reveal paths, while the existing activation observer
updated only spinner and resize state.

Both resource and GPU controlled-clock GPUI regressions failed against that
observer at the stale hidden flag assertion, and pass after the change. The
same native X11 reproduction now restores the local metrics. An additional
regression rejects duplicate active notifications while explicitly hidden;
without that guard the native launcher-reopen regression fails reproducibly.

## Decision

Handle workspace activation in the existing residency owner. On X11, an active
notification for an explicitly hidden window starts a background query of the
window's actual map state. Clear the flag and redraw only when that window is
viewable and still active. Duplicate active notifications are also confirmed
against map state, since a map/focus sequence need not change the cached focus
boolean. Backends without an X11 handle accept a new inactive-to-active change.

Use a short owned task and the existing `x11rb` dependency. The platform adapter
opens a separate query connection on a background executor; it does not block
the UI or read GPUI's event connection. A newer activation replaces the prior
check; deactivation, explicit resident hide and workspace destruction cancel its
UI task, preventing a late result from restoring background sampling.

Reuse the existing activation subscription, preserving spinner clock behavior
and subscription lifetime. The unchanged monitor reconciliation restarts the
selected sampler and first-frame baseline after the visibility correction.
There is no added persistent setting or background polling service. The same
flag also controls notification focus and runtime window snapshots.

## Rejected alternatives

- Lower the sampling interval: a sampler gated by a stale hidden flag would
  remain paused regardless of its interval.
- Always sample hidden windows: would conceal the state error while breaking
  residency's pause contract and consuming background resources.
- Treat every FocusIn as visible: a real X11 regression observed FocusIn while
  the window was unmapped, which also broke the launcher's conditional reveal.
- Clear hidden state on every render: hidden windows can still render; a real
  activation notification is the evidence that the user has restored the window.
- Change disk collection or add a timeout based only on the loading label: the
  controlled reproduction identifies a lifecycle problem, not blocked system I/O.

## Consequences

Windows restored through system controls resume monitoring even when the app's
tray/launcher callbacks are bypassed. Background hidden windows remain paused.
Sampler cancellation, host ownership, cadence and folding choices are unchanged.
This does not claim to diagnose every possible driver, filesystem or SSH delay.

## Validation

The committed GPUI tests drive the actual activation observer for both resource
and GPU panels: complete a frame, deactivate and mark hidden, confirm sampling
stays paused, then activate natively and require a new completed frame. A third
regression verifies that duplicate activation while hidden does not change
visibility; launcher reopen is also checked against actual X11 mapping.

An owned Xvfb/DBus product fixture repeats native closure, remapping and focus,
checking that the monitor leaves loading and saving before/after screenshots.
Artifacts and package hashes are retained with the local distribution.

## Supersedes

None. This repairs native restoration without changing the monitoring design in
[monitor ownership](../details_panel/2026-10-16-monitor-tabs.md).

## Revisit when

The platform exposes an authoritative nonblocking visibility signal covering
map-without-focus transitions, or residency changes to destroy/recreate windows.
