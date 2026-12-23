# ADR 0006: Scroll thumb contrast

Date: 2026-12-21, recording a choice made on 2026-12-08. Status: accepted.

## Decision

The light theme's scroll thumb keeps its warm coral (#B77663 on Cove's rail)
at rest, widened and dragged. Against its own faint rail it measures 2.7:1,
below the 3:1 that WCAG asks of a control's shape.

## Reasons

- An earlier version darkened the widened thumb to reach 3:1. The thumb turned
  brown under the pointer, and the owner asked for that to be undone.
- The other way to reach 3:1 is a rail about a third as strong (#EFEAE4),
  which is no longer the approved track.
- The thumb does reach 3:1 against the chrome and the reading surface on
  either side of the bar and, in dark mode, against white paper under it. The
  code picks the first strength that does.

## Consequence

The ratio against the rail is a known exception. Do not raise it without a new
decision about the look.

## Where

`prev-chrome/src/ui/reading/reading_scroll.rs`.
