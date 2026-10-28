# Pinned terminal tabs

## Status

Implemented locally; pending review.

## Context

Terminal tabs need protection against accidental closure and a stable leading
position. Pinning order is chronological: the earliest pinned tab stays first.
Both top and sidebar layouts, keyboard commands and runtime close requests must
observe the same rule.

## Evidence

- [`tab_order.rs`](../../../../../nebula_app/src/gpui_shell/workspace/tab_order.rs)
  owns paired tab/metadata insertion, removal and reordering. Previously these
  operations lived in the workspace facade and drag adapter.
- [`closing.rs`](../../../../../nebula_app/src/gpui_shell/workspace/closing.rs)
  handles interactive confirmation, while terminal exit events also reach
  `close_pane` directly. Protecting only the close button misses that path.
- [`session.rs`](../../../../../nebula_app/src/session.rs) already persists tab
  order, so an additional timestamp or persistent tab identity is unnecessary.

## Decision

Keep pinned terminal tabs as a contiguous prefix in the existing tab collection.
A new pin appends to this prefix; unpinning moves to the first ordinary slot.
Insertions return their effective index so active-tab selection remains correct
when an insertion requested inside the prefix is clamped to its boundary.
Ordinary moves and drag previews remain within the unpinned suffix. Pending close
confirmations resolve stable tab/pane identities after a reorder and retain modal
keyboard focus.

Store a `pinned` boolean in tab metadata and the shared session schema, with a
Serde default of `false` for older snapshots. Saved collection order preserves pin
order. A duplicated or forked terminal starts unpinned. Non-terminal tabs cannot
enter the pinned prefix.

Protect terminal-tab removal at both the interactive request and final removal
boundaries, including runtime requests and the last pane's exit. A pinned tab may
still close individual split panes while another pane remains. Disable moving a
pinned tab into another tab or window because detaching or docking would discard
its protected tab identity. Explicit window/app exit retains existing behavior.

## Rejected alternatives

- Only disable the close button: middle click, keyboard, runtime and exit events
  would still remove the tab.
- Add a timestamp or monotonic counter: collection order already holds the exact
  ordering contract without clock ties, counter state or migration logic.
- Sort only the rendered rows: shortcuts, runtime indices and stored sessions
  would disagree with the visible order.

## Consequences

Both layouts show the same pin icon and disable closing. No new dependency,
setting, background task or process is introduced. Legacy-shell snapshots emit
`pinned: false`; the product implementation remains in the GPUI workspace.

## Validation

Workspace regressions cover pin/unpin order, active identity, move/drag bounds,
insertion, duplication, closure, terminal exit, snapshot restore and real menu,
keyboard, middle-click and close-button routing in both layouts. Session tests
cover serialization and older snapshots without the new field. Native visual
acceptance remains separate from simulated GPUI interaction tests.

## Supersedes

None.

## Revisit when

Pinned tabs can move across windows or docks while retaining their tab identity,
or the shared session format no longer preserves collection order.
