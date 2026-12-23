# ADR 0008: Redraw only the windows a drag touches

Date: 2026-12-21, recording a choice made on 2026-12-11. Status: accepted.

## Decision

A message can name the windows it changes. When every message in a batch does,
only those windows are rebuilt and redrawn. During a window drag, a widget
that wants another frame waits up to 14 ms for the drag's next step to redraw
the window, and draws by itself only if none comes.

## Reasons

At 120 Hz a frame has 8.3 ms. Each extra draw can hold the thread that runs the
windows for up to a whole frame. With every window redrawing, and widgets asking for
frames of their own, the steps of a drag came 17 to 25 ms apart instead of
8.3 ms.

## Consequences

- One message without a scope makes the whole batch redraw every window, so a
  forgotten scope costs speed but never shows stale content.
- A scope that leaves out a window it changes would show stale content. Name
  every window the message affects.
- Motion inside a document keeps its own frame clock (`scope_document`); only
  drag steps from outside set the pace for others.

## Where

`prev-frame-timing/src/lib.rs`.
