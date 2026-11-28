# Windows resource and NVIDIA queries over SSH

## Status

Implemented for local validation in the working tree; pending maintainer review.
This is not acceptance of a user's remote Windows server or a public release.

## Context

Remote resource collection used Linux `/proc` and both monitor kinds ran `sh -s`.
An ordinary Windows OpenSSH installation does not provide those interfaces.
The generic unavailable state concealed this compatibility boundary. The Windows
SSH service's PATH may also omit the NVIDIA tool even when its driver is installed.

## Evidence

Authenticated loopback regressions that reject `sh` failed both resource and GPU
collection before the change. The interactive Windows shell startup regression
continued to pass, separating these probes from terminal cwd integration.
Production ownership is in the [shared exec adapter](../../../../nebula_app/src/resource_monitor/remote_probe.rs),
[Windows decoder](../../../../nebula_app/src/resource_monitor/windows.rs) and
[GPU collector](../../../../nebula_app/src/resource_monitor/gpu.rs).
The [SSH regressions](../../../../nebula_app/src/ssh_session/lifecycle/tests.rs)
exercise authenticated channel selection and cancellation.

A real Windows PowerShell/CIM cold query took about 11.8 seconds, exceeding the
previous three-second deadline. Subsequent native Windows runs returned in about
1.0–1.3 seconds. An ordinary-user run of the final collectors returned resources
in about 2.0 seconds and one NVIDIA device in about 0.5 seconds. These observations
are specific to this host, not latency or permission guarantees for other servers.

## Decision

Keep collection in `resource_monitor`, with UI owning only the current task,
target, history and sampler lifetime. Both remote collectors share a small exec
adapter that first tries the existing POSIX command and falls back to fixed
PowerShell source encoded as UTF-16LE. A successful execution strategy belongs to
the sampler, not a global cache. Failed transport queries allow rediscovery.
Changing target/kind or cancelling the task drops this state with the sampler.

Healthy Linux samples still issue exactly one exec and retain a three-second
budget. Unknown resource endpoints have a total initial budget of 15 seconds to
allow Windows CIM initialization; known Windows resource queries use five seconds.
GPU collection retains a three-second total budget. Queries stay serial and use
the existing authenticated connected-exec capture, output caps and close-on-drop
channel owner. None writes into the interactive PTY or starts another login.

Windows resources use CIM CPU percentages, physical memory and pagefile usage.
CPU percentages are distinct from Linux cumulative ticks, so protocol changes
cannot create a false CPU baseline. .NET reads local fixed-drive capacity and
non-loopback network-interface cumulative bytes. Network differences remain
client-monotonic and per interface; initial/missing data is not fabricated as zero.
The bounded JSON frame is versioned and rejects invalid capacities, duplicate
interfaces/disks, missing fields, control characters and trailing diagnostics.

Windows NVIDIA collection searches the executable PATH and standard driver paths.
It uses a short-lived owned process with redirected output and explicit timeout
cleanup. NVIDIA exit codes 4, 9, 12 and 13 identify permission or driver/NVML errors;
code 6 retains the no-device state. Local and remote decoders share that mapping.
See NVIDIA's [return values](https://docs.nvidia.com/deploy/nvidia-smi/index.html).
PowerShell and CSV output use explicit encoding/culture settings.

PowerShell command encoding is shared with SSH shell startup, rather than copying
another quoting implementation. The resource template originally produced a
9218-character encoded command, which failed through real CMD before PowerShell
could start. The monitor transport removes comment-only/blank lines and indentation
from its two fixed templates while retaining code newlines. The resource command
then stays below CMD's 8191-character limit. This is not a general PowerShell
minifier and is not applied to arbitrary scripts or shell-startup source.
No dependency, setting, service, scheduled task,
remote file or profile installation is introduced.

## Rejected alternatives

- Merely raising the old timeout cannot make `/proc` or `sh` available on Windows.
- Using the client's OS chooses the wrong collector for mixed local/SSH hosts.
- Retrying POSIX before every Windows sample adds needless SSH round trips.
- A persistent remote agent requires installation and a new process lifetime.
- Localized performance-counter paths make scripts depend on the server language.
- Treating missing driver sensors or collection errors as zero would mislead charts.
- Using Windows commit limits as pagefile capacity changes the meaning of Swap.

## Consequences

Windows collection uses one short-lived PowerShell process per active sample.
Initial unsupported probes can require two exec requests. Hidden/closed panels
retain the existing cancellation rules. Client timeout closes the query channel;
it is not a guarantee that a disconnected server has reaped every provider call.
Fixed disks and aggregate active-interface traffic retain explicit scope.
GPU support remains NVIDIA-only, and restricted CIM/driver access remains a real
capability limitation with distinct translated UI states.

## Validation

Resource tests cover Windows JSON/CRLF/BOM, genuine zero, capacity and CPU bounds,
duplicate IDs, invalid frames and unchanged difference baselines. Native Windows
PowerShell and supplied pwsh execute the production collector. Native GPU coverage
removes command discovery to exercise standard-path fallback against the installed
driver. A restricted/ordinary-user launch runs both real scripts.
Native CMD tests also execute the production commands, including a template with
long source comments, to protect the login-shell command-length boundary.

Owned SSH peers cover Windows fallback, cached strategy, cold/warm budgets,
retry after failure, cancellation without losing authentication, and one exec per
healthy Linux sample. Existing GPUI tests cover visibility, stale target results,
retry controls, cadence and cancellation; production feature compilation also
checks the actual sampler handoff.

## Supersedes

The Linux-only/POSIX-only remote boundary and uniform remote resource budget in
`gpui_shell/workspace/details_panel/2026-10-16-monitor-tabs.md` and
`gpui_shell/workspace/details_panel/2026-10-16-monitor-first-sample.md`.
Their UI owner, history, visibility and cadence decisions remain authoritative.

## Revisit when

A non-NVIDIA GPU is required, measured query cost justifies a persistent collector,
or Windows environments without CIM need a separately verified native adapter.
