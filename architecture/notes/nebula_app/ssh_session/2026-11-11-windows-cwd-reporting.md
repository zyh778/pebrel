# Windows SSH working-directory reporting

## Status

Implemented in the working tree. Windows native and loopback validation is local;
this is not a release or an acceptance claim for a user's remote server.

## Context

SSH Files already follows each pane's own OSC/title reports. Its directory adapter
accepted only POSIX paths, and shell startup used POSIX quoting even for a Windows
endpoint. A Windows client accepting local drive paths did not fix either remote
boundary. A remote shell also needs to produce reports before the browser can
follow an interactive `cd`.

## Evidence

The pre-fix GPUI regression stayed at the previous listing after a `C:\Users\…`
report. The authenticated loopback startup test received a POSIX `cd '/C:/…'`
instead of a Windows integration command. See `remote_files/follow_tests.rs` and
`ssh_session/lifecycle/tests.rs` for the production paths used by these tests.

## Decision

An authenticated, per-startup exec probe reads Windows OpenSSH's selected shell.
It has a three-second total budget, closes its channel through the existing exec
owner, and falls back to the existing Unix integration when unavailable. It runs
independently of the AI hook setting. Unsupported shell names retain ordinary SSH
startup; there is no new persisted preference or remote profile installation.

For PowerShell and pwsh, an encoded launcher starts the selected executable with
its usual profile, then wraps the existing prompt to emit OSC 7 and OSC 133. The
wrapper preserves visible user output and the previous command's status inputs.
The PowerShell login command invokes that executable directly, without another
resident PowerShell dispatcher. When PSReadLine exists, its existing reader
remains responsible for editing and restores the wrapper after a venv replaces
the prompt.

For CMD, a PowerShell dispatcher sets a process-local PROMPT prefix and uses `/D /Q /K`.
Disabling AutoRun ensures it cannot replace that prefix. The title carries the
literal path, avoiding URI decoding of percent signs in CMD paths. The existing
user PROMPT text remains after the prefix. The dispatcher remains alive while CMD
runs; this extra process is the cost of setting literal initial directories and
PROMPT values without interpolating them into CMD commands. No startup file is written.

UTF-16LE Base64 commands carry PowerShell source across the SSH login shell's
quoting boundary. Initial directories use `Set-Location -LiteralPath`. Supported
Windows shells never receive the POSIX `cd` stream, including after integration failure.
The SFTP adapter owns conversion of drive paths to `/C:/…` and preserves `/C:/`
as an absolute drive root. Terminal views do not test remote paths against the
client's filesystem or operating-system-specific path parser.

## Rejected alternatives

- A connection-wide cwd query cannot distinguish pooled interactive panes.
- Inferring cwd from the text of a `cd` command follows failed commands and misses
  profile functions, aliases and directory changes made by other commands.
- Reusing the host's `Path::is_absolute` rejects Windows paths on a Unix client.
- Writing a remote PowerShell profile would introduce persistent side effects
  and would couple cwd reporting to installation policy.
- Replacing the configured Windows shell unconditionally would discard the user's
  CMD/pwsh selection.

## Consequences

Each shell startup adds one bounded exec probe. Existing pane ownership, navigation
generation checks, cancellation and manual-browsing behavior remain authoritative.
Ordinary fallback and unsupported shells do not gain automatic directory reports.
This work does not add Windows remote AI provider hook installation or prove UNC
support by a Windows SFTP server.

## Validation

The GPUI tests exercise actual row hit areas, keyboard menu selection, clipboard,
dismissal, folder navigation, stale pane targets and drive-path cwd events against
owned SFTP peers. Startup tests use an authenticated loopback SSH server. Native
Windows tests execute Windows PowerShell, an explicitly supplied pwsh, and CMD;
they verify directory changes, special characters, literal initial directories,
the user prompt, exit status and command markers. None authenticates to a user's
server or replaces native visual acceptance on another OS.

## Supersedes

Extends the fallback boundary in
`gpui_shell/workspace/remote_files/2026-10-10-pane-cwd-following.md`; pane-local
following and navigation ownership decisions are unchanged.

## Revisit when

SSH provides authenticated per-PTY shell capabilities, another supported Windows
shell needs integration, or the remote shell reports cwd without a startup adapter.
