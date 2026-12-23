# ADR 0010: The Windows version stands apart

Date: 2026-12-23. Status: accepted.

## Decision

This copy of Cove is for Windows only, on 64-bit Intel and AMD processors. The
Mac app is built from other files. Neither holds code, words, settings or tests
for the other.

## Reasons

- The port first shared every file with the Mac app. Each change had to be right
  on both, and code for one system hid faults in the other.
- What a compiler switches off still has to be read, and is easily taken for
  something that runs.

## Consequences

- An improvement to one is brought to the other by hand, and checked there.
- Every call to Windows is in `prev-windows`, so the other crates hold safe code.
- The drawn icons come from the Mac app, and files made on a Mac must open here as
  anywhere: a photo's color profile, a PDF from Preview, a folder with
  `.DS_Store` in it.
- Setting names and the kinds data has while it is dragged or copied keep the
  names they had. They are data, not leftovers.
