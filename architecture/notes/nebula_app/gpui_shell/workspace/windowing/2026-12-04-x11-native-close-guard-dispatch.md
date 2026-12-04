# Dispatch the X11 close guard after the native event

## Status

Implemented. The native lifecycle fixture passes locally on X11 and Wayland.

## Context

Pebrel uses system window controls on X11 displays without client-side decorations. The Linux release fixture always clicked a position in the application toolbar, where those displays have no close button.

## Evidence

The Linux job in [run 47066378059](https://github.com/zyh778/pebrel/actions/runs/47066378059/job/144114631878) failed its workspace retention assertion. The same fixture failed locally under bare Xvfb. Sending `WM_DELETE_WINDOW` instead reached the close guard and reproduced a `RefCell` panic in `X11Client::displays`, called while capturing the current window's geometry. GPUI holds the X11 client state for the duration of its synchronous close callback.

## Decision

Intercept the X11 close request synchronously and schedule the existing close guard on the foreground executor. Remove the window if the guard authorizes it and the window still exists. The fixture sends `WM_DELETE_WINDOW` when X11 uses system decorations and clicks the application close button when the window uses client decorations.

## Rejected alternatives

- Click the same toolbar coordinate on both decoration paths. This cannot reach a system-provided close control.
- Omit geometry from the checkpoint. That would discard window placement and leave other close paths exposed to the same borrow.

## Consequences

X11 processes the close after GPUI returns from the native callback. The guard still handles workspace persistence, session residency, and confirmation dialogs.

## Validation

The existing fixture covers silent startup, window restoration, close and restoration of the same terminal views. X11 also checks the mapped state around each transition. The Wayland run checks its surface commit and activation trace. An isolated application run confirmed that X11 then keeps the same process and panes with residency enabled, and exits with status 0 when residency is disabled.

## Supersedes

Extends the [X11 resident close decision](../2026-10-15-x11-resident-close.md) to cover display queries during geometry capture.

## Revisit when

GPUI releases the X11 client borrow before invoking the native close callback.
