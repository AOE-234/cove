# ADR 0009: Markdown editing and the selection pill

Date: 2026-12-21, recording choices made on 2026-12-06. Status: accepted.

## Markdown

- Editing offers Source, Split and Preview. The editor's text is kept after
  Done, with any unsaved changes and the selection.
- Saving uses the identity check of ADR 0002. If the file changed on disk while
  there are unsaved edits, the text is left alone and a banner offers
  the version on disk or to keep editing.
- As the window narrows, tools leave the bar one at a time, down to 420 pt.
  Back and Forward leave together. The Laser is on the bar only while in use.
- Pan mode, or holding Ctrl, drags the page to scroll.
- Hovering a link shows its address in a floating tip, so no text moves.

## Selection pill

The pill must not cover the text being read or be clicked by accident.

1. With at least 40 pt of empty margin, and the selection within 160 pt of the
   column's right edge, it is a 28 pt wide rail in the margin. The second
   condition keeps it near the left column of a two-column page.
2. Otherwise it is a 28 pt tall bar 6 pt above the first line.
3. If there is no room above, it goes below the last line.

It then moves sideways if it would land within 8 pt of the pointer. Holding
Shift fades it to 25 % and lets clicks through, so a selection can be extended
underneath it.

## Where

`prev-markdown/src/{chrome,edit,links,update,viewer_blocks}.rs`,
`prev-chrome/src/ui/selection_pill.rs`.
