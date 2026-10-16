# First resource and GPU sample

## Status

Implemented on 2026-10-16.

## Context

The user clarified that the main delay is obtaining the first useful sample,
rather than the interval between later updates. The initial resource snapshot
establishes CPU/network baselines; its successor previously waited two seconds.
SSH monitoring also re-expanded the original address, profiles and route before
reaching an already authenticated pooled connection.

## Evidence

On the local RTX 4090, six direct read-only queries had a median duration of
22.5 ms; the old product started successive queries about 2028.9 ms apart.
A separate isolated product run returned its first GPU query about 58.9 ms after
the click. These are local query measurements, not remote-host or paint timings.
They do not prove that shortening the regular interval fixes a slow SSH first load.

[Monitor ownership](../../../../../../nebula_app/src/gpui_shell/workspace/details_panel/monitor.rs)
previously waited the full interval after accepting the initial baseline frame.
[General SSH exec](../../../../../../nebula_app/src/ssh_session.rs)
resolves addresses and routes before checking the authenticated pool. Existing
completion metadata already exposes bounded queries on captured connections.

## Decision

Show the initial resource snapshot as soon as it arrives. If it lacks CPU or
network deltas, schedule one follow-up at 250 ms from that query's start. Then
use a one-second nominal start-to-start interval, including query and UI handoff
cost. A slow query remains serial and incurs no additional full-period sleep.
There are no queued catch-up requests.

Add a monitor-specific connected exec entry that reuses the existing unique
connection capture and bounded channel reader. Resource and GPU monitoring use
it instead of address/config/credential resolution. Missing or ambiguous pooled
connections fail without choosing another host or starting authentication.
The general exec path remains available for callers that require connection setup.

Use the GPUI executor clock for deadlines and timers, preserving deterministic
latency tests. Keep existing task cancellation, hidden-window pausing, probe
budgets and bounded history. Resume/retry establishes a new baseline; a host
without comparable network counters receives only one accelerated follow-up.

## Rejected alternatives

- Only lower the regular interval: does not remove SSH setup or promptly prime
  the initial CPU/network rates.
- Preload all hosts or keep polling hidden panels: creates ongoing driver and
  network work independent of what the user is monitoring.
- Fill missing first-frame utilization with zero: would fabricate measurements.
- Overlap timer-driven requests: slow hosts would accumulate queries and stale
  results rather than produce a faster first measurement.
- Introduce another SSH pool or GPU process lifetime: existing authenticated
  capture and the measured local query cost do not justify duplicate owners.

## Consequences

The second resource frame is requested after about 250 ms when possible; actual
transport/driver latency can still dominate. Later normal history spans about
one minute at 60 frames. This is not a universal first-paint or network bound.

Connected exec has the same capture ambiguity policy as metadata queries and
never prompts for credentials. Each failure or cancellation closes only its
owned query channel and leaves the interactive transport available.

## Validation

Controlled-clock GPUI regressions exercise immediate initial request, accelerated
first deltas, normal deadlines that include query time, slow serial queries and
close-during-query cancellation. The cadence tests fail against the old loop.

An owned loopback SSH fixture records an authenticated transport under an address
that cannot be resolved again. Connected monitoring succeeds on that transport,
rejects missing/ambiguous captures and oversized output, and times out a query
while preserving subsequent queries on the same interactive connection.
The connected-query future has a compile-time `Send` assertion: keeping the
cancel callback's concrete type permits the production runtime bridge while
retaining existing single-threaded metadata callers.
Packaged local query timing is retained with build artifacts. No user SSH host
is contacted by the loopback regression.

## Supersedes

Initial sampling and regular cadence in [right-panel monitoring](2026-10-16-monitor-tabs.md).

## Revisit when

Measured remote query cost, slow disk enumeration or a demonstrated sub-second
workflow requires a different collector or staged metric publication.
