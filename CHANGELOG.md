# Changelog

All notable changes to **Cove** are documented here. Cove builds upon the open-source foundation of [prev](https://github.com/scrambletoolsllc/prev) (v2.4.2).

## 0.10.0 (2026-12-06)

### Color System, Start Screen & Everyday Polish
- **Warm Cream Coral & Espresso Dark default theme + System Accent & Custom colors:** Tuned Light (`#F9F7F4` warm paper) and Dark (`#1D1B1A` warm espresso) surfaces with WCAG AA/AAA contrast, plus **System Accent** and **Custom** seed colors in Settings that propagate uniformly across every format and toolbar.
- **Unified Start screen & durable Recents:** Centered search bar, live previews, and a prominent bottom **Open…** button on both the welcome and Recents views, plus a persistent Recents mirror so your recent files survive every app update.
- **Cross-format optical polish:** Consistent 54 pt top bars, centered rows and popovers, streamlined click-to-rename popovers (`Return` saves), **Settings…** in every `⋯` More menu, wider single-column **Cove Tips** card, high-contrast search text selection, and a subtle clear (`×`) button that appears only while typing.

### Markdown Reading, Live Split Editing, Diagrams & Math
- **Built-in Markdown Edit mode (`Source` / `Split` / `Preview`):** Edit Markdown side-by-side with live formatted preview and atomic external-change-safe saving.
- **Offline Mermaid diagrams & LaTeX math:** Renders fenced `mermaid` blocks and `$$…$$` display equations offline in Rust, styles inline math with STIX Two and lowered serif subscripts while leaving currency amounts (`$5–$10`) and shell variables (`$HOME`) literal, and shows clear inline diagnostics for malformed diagrams.
- **Comfortable Markdown reading:** Paired **Cursor | Hand** segmented toggle, clean `16 pt` font stepper spacing, drag-to-select text, Back/Forward link history, subtle external-link hover tooltips, centered code-block Copy button, and single-word right-click actions.

### Pro Markup, Reading & Precision Input
- **Pro Markup overhaul & floating Customize panel:** Sticky markup tools, side-by-side split option menus, Apple Pencil-style **Pixel** and **Object** Circle Eraser, compact Apple Pencil 5-color strip with a continuous thickness lever (plus full color picker, hue slider, native macOS eyedropper, and customizable swatches on click), floating **Customize Markup Toolbar** sheet showing all tools and live setting capsules, inline note color editing, `⌘Y` Redo, and progressive-disclosure More & Share customization.
- **Reading-side Notability-style Laser Pointer (`L`):** Toggle from the reading toolbar, `⋯` More menu, `View → Laser Pointer`, or press `L` to point with a smooth fading trail or dot in 7 glowing colors — lives strictly on the reading side and never modifies the PDF.
- **On-device Apple Vision Live Text OCR & scan-aware Find:** Automatically recognizes scanned PDF pages (including 90°/180°/270° rotated pages with properly oriented highlight quads) without modifying PDFs on disk, plus context-menu controls to re-run OCR or switch back to native text.
- **Precision zoom & momentum protection:** `⌘ + Scroll` zooms right onto the exact point under your mouse cursor across PDF, Photo, and SVG, while trackpad scroll momentum never accidentally triggers zoom if you press `⌘` right after scrolling.
- **One-click word menu & accurate Look Up:** Right-clicking a single word on a PDF page highlights it and shows focused word actions (`Copy`, `Look Up`, `Highlight`, `Underline`, `Strikethrough`); middle-click, Force Click, and `⌃⌘D` open macOS Dictionary anchored directly on the word across all four PDF page rotations and in Markdown.

### Combining, Drag-and-Drop, Photos & SVGs
- **Combine Files sheet (`File → Combine Files…`), Two-Card Drop & Page-Gap Insert:** Combine PDFs and images (including live unsaved form entries from open tabs) into a brand-new validated PDF without overwriting inputs; drag files onto a PDF canvas to **Open in New Tab** or **Add to This PDF** (single-step `⌘Z` Undo), or hover near the left edge to auto-reveal the Pages sidebar and drop a PDF directly between specific pages.
- **Non-invasive Floating Selection Pill & per-folder zoom memory:** Floats in the empty margin beside highlighted text in PDFs and Markdown (fading to 25% click-through while holding `Shift`); new files inherit the last zoom used in their folder.
- **Instant folder photo browsing:** Opening a single photo quietly discovers sibling images in the same folder and pre-loads screen-fitted GPU textures in the direction of travel for crisp, zero-flash Left/Right arrow navigation.
- **Crisp viewport-tiled SVG viewer & quick export:** Deep SVG zoom renders Retina viewport tiles, auto-selects a dark backdrop for bright-ink SVGs, toggles a pixel grid (`G`) at 600%+, copies loaded SVG source cleanly, and exports PNG, JPEG, or WebP at 1×/2×/3× or custom pixel dimensions without overwriting the original `.svg`.

## 0.9.0 (2026-12-06)

- Redesigned neutral stone Light mode and macOS graphite Dark mode with WCAG AA contrast, restrained terracotta accents, classic yellow search highlights, and neutral scrollbars.
- Overhauled the dynamic Mac Menu Bar and right-click context menus across PDFs, thumbnails, notes, redactions, Markdown, and photos.
- Added external reading-place memory (page, scroll, zoom, layout), `⌘[` Back after Search, `Escape` highlight clearing, and streaming batch opening.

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
