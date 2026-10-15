# Built-in command category navigation

## Status

Proposed with the algorithm and system-monitoring catalog expansion.

## Context

The built-in folder previously displayed a short flat list. Algorithm development,
Conda management and host diagnostics need distinct groups without overwriting
user-created folders, explicit command moves or deletion records.

## Evidence

`SavedCommands::group_for` treats the built-in root as the default membership and
stores explicit overrides. Existing move, clear and restore operations act on
stable command IDs across platforms. Persisting category IDs as ordinary folders
would mix navigation metadata with these user choices.

The command manager also uses its filtered command list for bulk selection.
Changing the built-in root to folders must not leave hidden descendants in that
list, or selecting visible rows could select commands that are not displayed.

## Decision

Keep one static category authority in `saved_commands/builtins/catalog.rs`.
Retain existing built-in IDs and add reviewed templates with automatic Enter off.
Provide native monitoring recipes for each existing target-platform branch;
NVIDIA tools do not appear on macOS, and Linux-only sampling stays on Linux.

Use seven virtual folders beneath the existing built-in folder. These IDs exist
only in command-manager navigation. Keep `SavedCommands` membership and its
serialized format unchanged. Explicit user moves and deleted IDs remain
independent of category classification. Restore clears deletion records without
resetting membership overrides.

Virtual category folders cannot be deleted or accept command drops. Adding a
custom command from a category saves it in the real built-in root and returns
there, so the new item remains visible without persisting a virtual ID.
Search at the root can still find nested commands; a category query stays within
that category. Mouse back, Escape and empty-input back navigation share the same
parent transition. Bulk selection uses actual visible command rows.

Category and recipe names use typed message IDs, with English and Simplified
Chinese catalog entries and the existing fallback for other languages.

## Rejected alternatives

- Seed persistent folders on every load: risks changing user organization during
  upgrades or restoring folders users intentionally changed.
- Categorize only by visible name prefixes: does not provide navigable folders.
- Keep hidden recipes in the filtered list: violates visible-selection scope.
- Execute diagnostics immediately: tools, environments and example paths need
  user review before a command is submitted.

## Consequences

Built-in browsing gains one navigation level. Existing custom folders and
command deletion behavior remain authoritative. Templates do not install their
target tools merely by appearing in the catalog. Example environment names and
training-script paths remain editable before execution.

## Validation

Model tests cover unique IDs, category coverage, native command branches and
insert-only behavior. Real control tests cover folder entry, search, keyboard
and mouse return, explicit moves, deletion/restore, visible selection and adding
a custom command through the save dialog. Independent i18n contracts cover
fallback and zero-allocation translation lookup.

## Supersedes

None.

## Revisit when

Users need editable category membership or a different persisted navigation
model. Such a change needs an explicit storage compatibility decision.
