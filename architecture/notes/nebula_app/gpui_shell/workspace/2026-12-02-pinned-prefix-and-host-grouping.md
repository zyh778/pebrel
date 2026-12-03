# Pinned prefix inside sidebar grouping and host projection

## Status

Implemented in the GPUI workspace.

## Context

Merging upstream sidebar tab projection (`SidebarGrouping` + `SidebarOrder` +
group collapse + live dividers) with pinned terminal tabs (`TabMeta.pinned`) and
adding host grouping (`SidebarGrouping::Host`) creates two competing row rules:

1. [`2026-10-21-pinned-terminal-tabs.md`](2026-10-21-pinned-terminal-tabs.md)
   keeps pinned terminals as a contiguous storage prefix (`0..pinned_tab_count()`)
   protected from closure, unpinned drag reordering, and cross-window docking.
2. [`2026-11-11-sidebar-tab-groups.md`](2026-11-11-sidebar-tab-groups.md) and
   [`2026-11-12-sidebar-tab-menu-order.md`](2026-11-12-sidebar-tab-menu-order.md)
   project sidebar rows by directory or shell, sort groups by creation/recency,
   and collapse group members without mutating stored tab order.

Without an explicit boundary between the pinned prefix and projected groups,
collapsing a group or sorting by recency would hide or reorder pinned tabs, and
vertical drags could cross between pinned rows and grouped unpinned rows.

## Evidence

- [`tab_order.rs`](../../../../../nebula_app/src/gpui_shell/workspace/tab_order.rs)
  enforces that `0..pinned_tab_count()` holds every `TabMeta { pinned: true, .. }`
  entry and clamps unpinned insertions/reorders to `pinned_tab_count()..len`.
- [`sidebar_groups.rs`](../../../../../nebula_app/src/gpui_shell/workspace/sidebar_groups.rs)
  owns `SidebarTabRows` for visible row layout, scroll reveal, and drag slot
  bounds (`drag_tab_slot`).
- [`hibernation.rs`](../../../../../nebula_app/src/gpui_shell/workspace/hibernation.rs)
  converts inactive local terminals into `WorkspaceTab::Sleeping`, which still
  carry `TabMeta.pinned` and saved `TabLaunch` metadata.

## Decision

1. Keep `0..pinned_tab_count()` as an ungrouped, uncollapsible leading section in
   [`SidebarTabRows`](../../../../../nebula_app/src/gpui_shell/workspace/sidebar_groups.rs)
   across every `SidebarGrouping` (`None`, `Project`, `Shell`, `Host`) and every
   `SidebarOrder` (`Manual`, `Created`, `Recent`). Pinned rows emit in chronological
   pin order with optional user dividers (`SidebarTabRow::Divider`), never under a
   group heading.
2. Partition only the unpinned suffix (`pinned_tab_count()..tabs.len()`) into
   `TabGroup` buckets (`Project`, `Shell`, `Host` / `LocalHost`, `Files`).
3. Bound vertical sidebar drags separately: pinned tabs drag strictly within
   `0..pinned_slots` (and only when `Manual` order is active without interleaved
   dividers), while unpinned tabs drag within `(heading + 1)..next_heading` (never
   above `pinned_slots`).
4. Add `SidebarGrouping::Host` (`Message::ChromeTabGroupingHost`) to the sidebar
   grouping menu: remote SSH terminals group under `TabGroup::Host(label)` via
   `tab_remote_host`, local/WSL terminals group under `TabGroup::LocalHost`
   (`Message::WorkspaceLocalHost`), and document tabs stay under `TabGroup::Files`.
5. Allow sleeping terminal tabs (`WorkspaceTab::Sleeping`) to toggle `Pin`/`Unpin`
   and preserve `TabSession.pinned` from `TabMeta.pinned` during hibernation and
   session snapshots.

## Rejected alternatives

- Grouping pinned tabs inside `Project`/`Shell`/`Host` buckets: collapsing a
  group or sorting by `Recent` would hide or displace pinned tabs from the top
  of the sidebar, violating the pinned-tab visibility contract.
- Maintaining a separate host-grouped sidebar widget outside `SidebarGrouping`:
  duplicates row virtualization, collapse state, dividers, and drag hit-testing.

## Consequences

Pinned tabs remain anchored at the top of both the top tab bar and the sidebar
regardless of grouping, sorting, or group collapse. Switching among `None`,
`Project`, `Shell`, and `Host` leaves workspace indices, numbered shortcuts, and
session persistence unchanged.

## Validation

Unit and GPUI interaction tests in
[`sidebar_groups.rs`](../../../../../nebula_app/src/gpui_shell/workspace/sidebar_groups.rs)
and [`tab_order/tests.rs`](../../../../../nebula_app/src/gpui_shell/workspace/tab_order/tests.rs)
cover `SidebarGrouping::Host` classification, pinned prefix immunity to group
collapse and recency sorting, pinned/unpinned drag boundaries, and `sidebar-close-tab-*`
disablement.

## Supersedes

None. Extends [`2026-10-21-pinned-terminal-tabs.md`](2026-10-21-pinned-terminal-tabs.md),
[`2026-11-11-sidebar-tab-groups.md`](2026-11-11-sidebar-tab-groups.md), and
[`2026-11-12-sidebar-tab-menu-order.md`](2026-11-12-sidebar-tab-menu-order.md).

## Revisit when

Pinned tabs gain per-group pinning semantics or sidebar grouping preferences
become part of persisted session state.
