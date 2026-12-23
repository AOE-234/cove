# ADR 0002: Atomic saves and file identity

Date: 2026-12-23, for Windows; the choices were made from 2026-11 on. Status:
accepted.

## Decision

A save writes a file of its own beside the document, syncs it, reads it back, and
only then takes the document's place. Before that it checks that the file on the
drive is still the revision the edits were made from.

- `FileIdentity` (volume, file number, length and modification time) names a
  revision. A path alone does not: another program can put a different file there.
- A stick with FAT32 or exFAT does not number its files. There a file is known by
  its length, its dates and what it holds, which is read whole before Cove writes
  it, moves it or hands it on.
- A document is replaced with `ReplaceFileW`, which sets the file that was there
  aside under another name in the same step. It is checked once more: if it was
  not the expected one, Cove puts it back.
- Where a drive cannot do that in one step, two moves do it, and the old file goes
  back when the second fails. If even that fails, it stays where it is and the
  message gives its path. Cleaning it up unseen could delete the only copy.
- A new file gets its name with `MoveFileExW`, which refuses a name that is taken.
- A rename checks the file before and after, and passes through a temporary name.
- A virus scanner or a preview can hold a file for a moment, so a refused step is
  tried again shortly. When another program keeps it open, Cove says so and saves
  by itself once the file is let go.
- A saved PDF is reopened first. It must open without repair, with the same
  password, page count, notes and form values.
- After a failed PDF save no later save of that document writes. MuPDF already
  counts the save as made, so its next output would refer to bytes the file never
  received.

## Alternatives rejected

- Moving over the old file after a check: a file that arrives in between is lost
  without a trace.
- Writing in place: a crash leaves half a file.

## Where

`prev-store/src/atomic.rs`, `prev-windows/src/files.rs`,
`prev-chrome/src/rename_system.rs`, `prev-pdf/src/worker/save_checked.rs`.
