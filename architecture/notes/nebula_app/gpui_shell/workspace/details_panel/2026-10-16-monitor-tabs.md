# Right-panel resource and GPU monitoring

## Status

Implemented for local validation on 2026-10-16.

## Context

The user needs NVIDIA GPU utilization next to the right-panel Git entry and
asked to move the existing left-side resource monitor to the same header.
Both views describe the focused terminal's host rather than the file browser's
last destination. A hidden window must not keep probing a GPU or SSH endpoint.

## Evidence

- [Panel selection](../../../../../../nebula_app/src/gpui_shell/workspace/details_panel.rs)
  owns document, file, Git, resource and GPU entries in one resizable slot.
- [Monitor ownership](../../../../../../nebula_app/src/gpui_shell/workspace/details_panel/monitor.rs)
  unifies the selected kind, focused host, generation, task and 60-frame history.
- [GPU adapter](../../../../../../nebula_app/src/resource_monitor/gpu.rs)
  uses one fixed read-only `nvidia-smi` CSV query locally or over independent SSH exec.
  NVIDIA's [query documentation](https://docs.nvidia.com/deploy/nvidia-smi/index.html)
  defines selective fields, unsupported values and the need to prefer stable UUIDs
  over device enumeration for identity.
- A real host query returned utilization, memory, temperature and power for an
  RTX 4090. The sandbox could not access the driver; the host query was successful.

## Decision

Move resource presentation and its task into the right-panel owner. Add a GPU
kind to the same owner so switching entries cannot leave two sampling loops.
Keep system resource collection in its existing capability and implement GPU
collection next to it, without adding a dependency or persisted setting.

Poll about every two seconds after the previous query completes. A GPU query
has a three-second total budget and a 64 KiB accepted payload. Local collection
bounds reads before waiting and explicitly terminates and reaps cancelled child
processes on the existing runtime. Remote collection shares authenticated SSH
exec and its close-on-drop channel ownership; it never writes to the terminal PTY.

Clear measurements on host/kind changes and errors. Accept results only for the
current generation and host while the panel is visible. SSH connection waiting,
missing query tool, no NVIDIA devices, unsupported sensors and failures remain
distinct. GPU history matches UUIDs, preserving gaps for absent devices.

## Rejected alternatives

- Retain a second resource section on the left: contradicts the requested move
  and creates two owners for the same monitoring workflow.
- Run resource and GPU collection continuously together: creates avoidable
  driver/network work when only one entry can be visible.
- Write commands into the active SSH terminal: interferes with commands and
  terminal history, and cannot reliably delimit measurements.
- Add NVML bindings now: introduces library discovery and a maintained native
  dependency for a read-only panel. The explicit CSV parser rejects malformed or
  changed schemas rather than guessing values; NVML can replace this adapter.
- Show missing sensors or failed probes as zero: misrepresents measurement data.

## Consequences

The resource entry also works with top tabs or a collapsed left sidebar. New
header entries retain 32-pixel hit targets; an overflowing document-tab strip
scrolls while its close control stays visible. Header and retry controls share
mouse and keyboard activation paths. Animating the entire button under a changing
transition key recreated its focus state on selection; a deterministic Tab/Enter
regression reproduced the loss. Only the label now owns the transition animation,
so the button keeps a stable identity and focus across selections.

The GPU adapter supports NVIDIA hosts with `nvidia-smi`; it does not claim AMD,
Intel or Apple GPU coverage. Remote GPU probing requires a POSIX shell. The
existing system resource adapter retains its Linux `/proc` remote requirement.
A remote timeout closes the owned SSH channel; it is not a claim that the client
can forcibly reap a process on a disconnected server.

## Validation

The domain tests cover multi-GPU CSV, MiB conversion, missing fields, real zero,
identity duplicates, malformed and excessive output, tool absence, scripted SSH
probe exit codes, local timeouts and cancellation cleanup. Real GPUI controls
cover right-header ordering, switching, closure/reopening, keyboard activation,
focused-pane ownership, visibility, narrow layout and multi-card scrolling.
Native UI and package validation evidence is kept with local build artifacts;
no user SSH endpoint is contacted by synthetic tests.

## Supersedes

[Left-sidebar placement and ownership](../sidebar/2026-10-15-resource-monitor.md).
The existing CPU/network/disk collection protocol remains authoritative.

## Revisit when

A second vendor is required, driver CSV compatibility becomes inadequate, or
monitoring needs an independent always-visible surface.

Superseded by [first monitoring sample](2026-10-16-monitor-first-sample.md) for initial sampling and refresh timing.
