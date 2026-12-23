# ADR 0007: Cove's own right-click menu

Date: 2026-12-21, recording choices made on 2026-12-14 and 2026-12-15.
Status: accepted.

## Decision

Right-click menus are drawn by Cove, not by Windows.

## Reasons

- The system's own menu holds the whole program until a command is chosen. Cove's
  stays open as ordinary window state.
- Because the app keeps running, the document can change under an open menu.
  The menu records what it was opened on: document, page numbering, edits,
  selection, chosen pages and view. It checks them again when a command is
  chosen. If anything moved, the menu closes and nothing runs.

## Details that look odd but are meant

- **Menu aim.** While the pointer travels toward an open submenu, the rows it
  crosses neither take the hover nor close the submenu. A
  rest of 300 ms ends that. Clicks and scrolling always reach the row beneath.
- **No extra hover margin on right-click rows.** They touch, so a margin would
  take the hover from the row above.
- **Look Up, Search and Ask come closest to the pointer**, because the owner
  uses them most (15 December 2026).

## Where

`prev-pdf-ui/src/pdf/window/context_menu.rs`,
`prev-pdf-ui/src/pdf/context/entries.rs`,
`prev-chrome/src/ui/reading/popover.rs` and `popover/overlay.rs`.
