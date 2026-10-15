# Silent cold startup completion

## Status

Proposed as a follow-up to resident launch completion.

## Context

With silent startup and the tray enabled, the first regular window is requested
with `show=false`. A desktop startup ID can remain pending even before the first
resident handover. Finishing only the second launch does not cover that first ID.

## Evidence

The native regression now supplies a startup ID to a plain cold launch with
`silent_start=1`. The 6956b8a6 product reaches Runtime readiness but fails the
matching completion check after two seconds. The previous handover checks passed
because their initial process was launched without a desktop startup ID.

## Decision

Complete the desktop startup ID after the initial GPUI workspace is opened, using
the same X11 completion adapter as handover. Keep silent-window visibility and the
existing tray, PTY and process ownership rules unchanged.

## Rejected alternatives

- Turn off silent startup: changes the user's preference instead of completing
  the startup transaction.
- Complete only after a visible map: a silent initial window intentionally does
  not provide that event.

## Consequences

Both cold initialization and successful handovers finish their own startup IDs.
Cold startup without an ID keeps the existing no-op path. No new connection type,
thread, persistence format or dependency is introduced.

## Validation

Native acceptance requires cold completion and successful activation of that
same window before the existing close, tray, repeat-activation, shortcut and
nonresident-exit checks run. In the private display, this GPUI backend mapped the
initial window despite `show=false`; the test records no guarantee of cold-window
hiding and does not alter that existing behavior. The later native close must
still unmap the window and preserve its process and panes.

## Supersedes

None. Extends [resident launch completion](2026-10-15-linux-resident-launch-completion.md)
to the initial workspace.

## Revisit when

GPUI owns startup notification completion for both visible and silent windows.
