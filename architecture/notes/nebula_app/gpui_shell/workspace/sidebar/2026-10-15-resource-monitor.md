# Resource monitoring in the left sidebar

## Status

Proposed with the resource-monitor sidebar feature.

## Context

The terminal needs a compact view of host resources while preserving the tab
list and interactive terminal. MeatShell's CPU, capacity, network and filesystem
sections are the visual reference. Its inspected revision is
`9668248b38cfef935926c101c2e6348228a80d97`; no UI assets or source are copied.

## Evidence

Pebrel already owns pooled SSH exec channels and a cancellable runtime bridge in
`workspace/remote_files.rs`. Ready SSH identity differs from a connecting or
exited SSH pane; treating both as a missing destination would silently show local
metrics for a remote terminal. The locked dependency graph already includes
`sysinfo` 0.31.4. CPU and network usage require consecutive observations, and
interface removal or counter reset makes aggregate-counter subtraction unsafe.

## Decision

Add a collapsible section below the left tab list. Retain its width and scrolling
contracts, and give monitoring an independent bounded scroll area. Sidebar section
state, including the existing tab-section fold flag, belongs to `SidebarSections`
in the sidebar module. The workspace keeps one composition field rather than
adding monitoring internals to its already oversized state definition. The workspace
owns its poll task, target identity, generation and at most 60 history entries.
A collapsed sidebar, hidden window, reader focus, settings surface or top-tab
layout does not perform sampling. Switching remote pane/host or collapsing cancels the
owned task and invalidates old results. Native hiding is also checked by the
sampling loop because it need not cause a render.

Keep metrics and differencing in `resource_monitor`, without GPUI dependencies.
Use the existing locked sysinfo version directly for local CPU, memory, swap,
network and disk data; do not refresh processes. Execute all system I/O away from
the UI thread. Remote sampling uses a fixed read-only Linux script over the
existing authenticated SSH capability, with a three-second total budget. It
never writes to the interactive PTY or interpolates host names or paths into a
shell command. Unsupported hosts get an explicit unavailable state.

Network rates use actual elapsed time and per-interface counter differences.
New or reset interfaces establish a new baseline. The initial CPU/network sample
remains missing, not an invented zero. Capacity uses binary units. Failures clear
old metrics and retry without claiming healthy usage. Ordinary UI text uses typed
messages and the existing language fallback.

## Rejected alternatives

- Send `top` or other probes into the terminal: disrupts interactive applications.
- Create another SSH connection/authentication stack or persistent agent: the
  existing pooled exec capability already provides the required ownership.
- Poll from render or scan the process table: adds unrelated I/O and work.
- Persist each reading or category: these are transient observations.
- Show local data while SSH is connecting: misidentifies the monitored host.

## Consequences

Each expanded visible workspace has one serial sampling task with a nominal
two-second delay and a bounded chart history. A task awaits its current poll before
starting the next one. Non-interruptible system reads may finish after cancellation,
but cannot publish against a different generation.
Monitoring the sum of non-loopback interfaces can include virtual interfaces;
this is aggregate host traffic rather than a claim of physical-link bandwidth.
The initial implementation follows the existing left-sidebar layout; it does not
introduce a second left rail in top-tab mode. Remote monitoring is Linux-only;
local platform support is supplied by sysinfo and validated on Ubuntu here.

## Validation

Model tests cover real local sampling, the real Linux probe script, missing and
malformed fields, overflow, guest CPU accounting, zero swap, interface changes,
and counter reset. The network caption is explicitly named “Network total” to
avoid changing the existing inline-migration lookup for “Network”; the prior
French fallback contract remains passing. UI state tests cover late results, bounded history and error
recovery. Real GPUI controls exercise expansion/cancellation, keyboard operation
and narrow layout. View unit tests use a waiting I/O adapter so synthetic SSH
panes never access host credentials; actual product captures exercise the live
local adapter. The shared SSH bridge retains its cancellation regression.

## Supersedes

None.

## Revisit when

The product needs per-interface selection, GPU/process views, or resource
monitoring independent of the left-sidebar layout. Those are separate workflows,
not implicit additions to the base monitoring panel.

Superseded by [right-panel monitor ownership](../details_panel/2026-10-16-monitor-tabs.md) for placement and UI task ownership.
