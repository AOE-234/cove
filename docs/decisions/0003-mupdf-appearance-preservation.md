# ADR 0003: Keeping the original look of a markup

Date: 2026-12-21, recording a choice made on 2026-12-07. Status: accepted.

## Decision

When part of a highlight, underline or strikeout is erased, Cove keeps the
drawing the file came with and clips it. It does not let MuPDF draw it anew.

- `annot.update()` is called to clear MuPDF's "needs drawing" flag, and what
  it drew is then replaced. Without the call MuPDF would draw over the kept
  appearance later.
- Undo puts back the original `/QuadPoints`, `/Rect` and `/AP`.
- Pieces that were not touched keep their original numbers from the file.
  Taking them through the page matrix and back shifts them slightly, most
  visibly on cropped pages.
- The appearance stream is dropped before a change because another annotation
  may share it.

## Consequence

The call looks redundant because its drawing is discarded. It is not: do not
remove it.

## Where

`prev-pdf/src/mupdf_annotations/write.rs`.
