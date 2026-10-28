# Remote Markdown shares the reader without sharing the local filesystem

## Status

Implemented in the working tree. Validation is recorded below; the running desktop
must be restarted separately to use a rebuilt executable.

## Context

The shared text editor recognized Markdown only when the source was local. Remote
Markdown therefore had no rendered reader or source toggle. The original guard
prevented remote image paths from being interpreted as local filesystem paths.

## Evidence

The regression `remote_markdown_opens_in_reader_mode` failed on the installed
source revision before the change: remote Markdown did not enable rendering.
The actual open remote document was ready, so content delivery was not the cause.
A keyboard regression also reproduced an out-of-bounds panic when shortening
source and returning to preview before the existing parse debounce completed.

## Decision

Use the same language detection and reader for local and remote Markdown. Build
shared view state separately from initiating I/O, so deterministic GPUI tests can
exercise the same state with a snapshot read through the real SFTP codec.

Remote outlines parse source without the local GIF/WebP rewrite pass. The
existing document-owned image cache routes filesystem paths through an image
source holding the already authenticated document session. It never resolves the
host alias again and never falls back to the local filesystem. HTTP images keep
their existing loader. Relative paths use the document directory.

The SFTP image source reads regular files only, with a 16 MiB transfer limit and
15-second deadline. Dropping the UI receiver cancels its network task. Existing
cache concurrency, decoded-size limits, suspension and generation checks apply.
Animation flattening occurs on the background executor and writes no local
remote-content cache files. Source buffers and conditional-save semantics are
unchanged.

Check source range bounds before invoking Ropey's character-boundary check while
a newer outline is pending; keep the existing asynchronous parse debounce.

## Rejected alternatives

- Removing the remote guard alone: local preprocessing and image decoding could
  read a same-named file on the desktop.
- A second Markdown renderer or save implementation: duplicates existing behavior.
- Reconnecting per image by SSH alias: could redirect resources after profile edits.
- Downloading the document to a local editor: loses its remote source and save scope.

## Consequences

Missing, oversized or disconnected remote images use the existing image failure
presentation. Remote GIF/WebP previews display a still frame, like local previews.
Remote filesystem images currently support raster formats. SVG is rejected because
the generic SVG renderer can resolve external local resources; it needs a scoped
resource resolver before being enabled here. Original documents and source offsets
are retained. No new dependency or setting is introduced.

## Validation

The initial remote-reader regression failed before the fix. After the change,
all 7 focused remote-Markdown cases, 100 document-reader tests and 10 remote-document
tests passed. The remote tests exercise the real SFTP codec using an in-memory
peer; the UI test paints actual layout, sends keyboard commands, edits a loaded
remote snapshot and verifies the re-rendered heading. Architecture checks and 54
architecture-policy tests passed. Desktop acceptance against a live remote host
remains separate from these deterministic tests.

## Supersedes

The source-only rendering restriction accompanying ADR-0006; its authenticated
connection and conditional-save boundaries remain in place.

## Revisit when

The shared image renderer gains a source-aware asynchronous provider that can
replace this adapter without weakening cancellation or source identity.
