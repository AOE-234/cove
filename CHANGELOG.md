# Changelog

All notable changes to **Cove** are documented here. Cove builds upon the open-source foundation of [prev](https://github.com/scrambletoolsllc/prev) (v2.4.2).

## 0.1.0 (2026-12-05)

Initial standalone macOS release of **Cove**.

### Interface & Reading Experience
- Renamed the Mac application, menus, welcome screen, Settings, and default-app migration to **Cove** (`io.github.aoe234.cove`) with a custom Cream Coral icon and plain version numbers (`Cove 0.1 (Build 1)`).
- Redesigned the single-row 54 pt reading bar with warm coral/cream light and dark themes, steady native macOS unified toolbar buttons during resize, wider full-screen Search with coral focus ring, and edge-to-edge segmented pills.
- Loaded all macOS reading-bar and markup SF Symbols dynamically from AppKit at Light weight (zero extracted Apple symbol assets in the repository).
- Simplified **More (`…`) → Page layout** to equal-width scrollable **One page** / **Two pages** modes.
- Added a **Recent files** start screen, Back / Forward reading history buttons, PDF right-click context menu, native macOS **File → Share**, and **Middle-click Look Up**.
- Fixed macOS full-screen toolbar auto-hiding and immediate windowed-mode restoration on leaving full screen.
- Improved PDF text selection in visual reading order and prevented selected text from accidentally dragging out as a new text box.
- Improved trackpad panning, pointer-anchored pinch-to-zoom, tile caching, and fast ImageIO early photo previews with a `"Preparing…"` cue.

### File Safety & Reliability
- Protected open PDFs from overwriting files replaced or rewritten in place by other programs, keeping the window open for full note recovery via **Export a Copy**.
- Refused File → Share handoff if an open PDF was replaced on disk by another program.
- Preserved macOS Finder tags and **Date Created** timestamps across atomic saves.
- Validated serialized PDFs (readability, password consistency, and exact page count) before replacing the original file.
- Ensured multi-window `⌘Q` re-checks all open windows before exiting so late edits are never dropped.
- Cleared thumbnail selection on Find (`⌘F` or clicking Search) and required `⌘⌫` for thumbnail page deletion so plain Backspace never accidentally removes a page.
- Saved version-history backups before photo self-exports and ensured rotated-photo marked exports survive closing the window.
- Kept page actions (Rotate, Delete, Copy, Export) pinned to visible pages or explicitly selected thumbnails.
