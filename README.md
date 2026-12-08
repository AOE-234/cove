<p align="center">
  <img src="docs/screenshots/cove-icon.png" alt="Cove app icon" width="112" height="112" />
</p>

<h1 align="center">Cove</h1>

<p align="center">
  <strong>A calm, open-source Mac app for reading long PDFs, viewing photos and SVGs, reading and editing Markdown, and marking up documents.</strong>
</p>

<p align="center">
  <a href="https://github.com/AOE-234/cove/releases/latest">Download for Apple Silicon Mac (.dmg)</a> ·
  <a href="https://aoe-234.github.io/cove/">Website</a> ·
  <a href="#features">Features</a> ·
  <a href="#known-limitations">Known Limitations</a> ·
  <a href="#build-from-source">Build from Source</a> ·
  <a href="#support-cove">Support</a>
</p>

---

Cove is a standalone macOS viewer, Markdown reader/editor, and lightweight PDF markup app built in Rust on top of [prev](https://github.com/scrambletoolsllc/prev) and [MuPDF](https://mupdf.com). It focuses on comfortable long-form reading, smooth trackpad panning and pointer-anchored zoom, warm Cream Coral and Espresso Dark surfaces (plus System Accent and Custom color themes), and safe, predictable saving for everyday reading, form filling, and grading.

<p align="center">
  <img src="docs/screenshots/cove-reading-bar-hero.png" alt="Cove reading bar and page thumbnails in warm light mode" width="840" />
</p>

<p align="center">
  <img src="docs/screenshots/bar-windowed-900-light.png" alt="Cove reading bar and Bookmarks sidebar in light mode" width="840" />
</p>

<p align="center">
  <img src="docs/screenshots/split-view-dark.png" alt="Cove Split View showing two pages side by side in warm Espresso dark mode" width="840" />
</p>

## Download & Install (macOS Apple Silicon)

1. Download **`Cove-0.11.0-arm64.dmg`** from the [latest GitHub Release](https://github.com/AOE-234/cove/releases/latest).
2. Open the disk image and drag **Cove.app** into **Applications**.
3. **First launch:** This build is ad-hoc signed. It has no Apple notarization ticket. On first launch, macOS Gatekeeper may show a warning:
   - Open **System Settings → Privacy & Security**, scroll to the message about **Cove**, and click **Open Anyway**, or
   - Run `xattr -dr com.apple.quarantine /Applications/Cove.app` in Terminal.

Cove bundles a self-contained, decode-only `libheif` for HEIC and AVIF photos (see `Contents/Resources/licenses/` inside the app bundle) and loads macOS system toolbar icons live from AppKit at runtime.

## New in Cove 0.11

- **120 Hz GPU Laser Pointer with Size Control (`Small` / `Medium` / `Large`).** Rebuilt the reading-side Laser Pointer on a single-draw-call smooth curve mesh with twist-free turns, matching software rendering, automatic cursor hiding across PDF, Markdown, Photo, and SVG, clean cursor recovery when switching back from other windows, and a persisted **Size** selector right inside the top-bar Laser Options menu.
- **Refined Slim Inset Coral Scrollbar & Snappy Retraction.** Restored the calm slim rounded-capsule scrollbar floating cleanly inside its subtle rail across PDF and Markdown with verified WCAG contrast, smooth 2× hover expansion, and crisp retraction the moment your pointer leaves the rail or window.
- **Full-Screen Toolbar Customization & Clean Top Edge.** Customize your wide full-screen reading bar independently from your windowed bar (`View → Customize Toolbar…`, `⋯` menu, or right-click), and enjoy full-screen reading without the blank white strip beneath the macOS menu bar.
- **Quick-Access Add Note & Smarter Narrow Markup Bar.** Keep **Add Note (`N`)** always within reach in the PDF reading bar, markup bar, and `⋯` More menu, while narrow windows tuck less-frequent markup tools away before hiding Note or Pen.
- **Clean File Open & Per-File Sidebar Memory.** Brand-new PDFs and Markdown files open with the sidebar closed so you get maximum reading space immediately, while each file remembers its own open sidebar tab (with accurate post-resize Fit Width zoom and without changing sibling PDFs' folder zoom).
- **Split View & Separate Circle / Stroke Erasers.** Compare two independently scrollable views side by side or stacked, and switch cleanly between **Circle Eraser (`E`)** and **Stroke Eraser (`X`)**.
- **Background Focus Safety.** Background Cove windows no longer intercept Force Click, Look Up, or Link Preview while another app is in front, and switching tabs in the background keeps window focus synchronized across every tab.

## New in Cove 0.10

- **Warm Cream Coral & Espresso Dark Palette + System Accent & Custom Themes.** Calibrated warm paper Light mode and warm Espresso Dark mode (with WCAG AA/AAA contrast checks across every surface), plus **System Accent** and **Custom** seed colors in Settings.
- **Built-In Markdown Reader & Live Split Editor (`Source` / `Split` / `Preview`).** Edit Markdown right inside Cove with side-by-side live preview, atomic external-change-safe saving, offline Mermaid diagrams, LaTeX display and inline math (with STIX Two and literal currency/shell guards), drag-to-select text, paired **Cursor | Hand** toggle, clean `16 pt` font stepper, and Back/Forward history.
- **Pro Markup, Apple Pencil Colors, Thickness Lever & Floating Customize Panel.** Sticky markup tools, clean split option menus, Apple Pencil-style **Pixel** and **Object** Circle Eraser, compact Apple Notes 5-color strip with continuous thickness lever (plus full spectrum, native macOS eyedropper, hex input, and customizable swatches on click), a floating **Customize Markup Toolbar** sheet showing every tool and live capsule, inline note color editing, and `⌘Y` Redo.
- **Reading-Side Laser Pointer (`L`).** Point during lectures or reviews with a silky glowing red trail (or dot-only mode) in 7 luminous colors, toggled from the reading toolbar, More menu, `View` menu, or `L`. Lives strictly on the reading side and never touches or dirties the PDF.
- **Drag-and-Drop PDFs, Auto-Reveal Page-Gap Insert & Combine Files.** Drag PDFs onto a PDF canvas to choose **Open in New Tab** or **Add to This PDF** (single-step `⌘Z` Undo), hover near the left edge to auto-reveal the Pages sidebar and drop a PDF cleanly between specific pages, or arrange PDFs and images (including unsaved form edits from open tabs) in `File → Combine Files…`.
- **Precision Pointer-Anchored Zoom & Scroll-Momentum Protection.** `⌘ + Scroll` zooms straight into the exact point under your cursor across PDF, Photo, and SVG, while trackpad scroll momentum never accidentally triggers zoom when pressing `⌘` right after scrolling.
- **Single-Word Right-Click Menu & Accurate Dictionary Look Up.** Right-click any word on a PDF page to highlight it and get focused word actions (`Copy`, `Look Up`, `Highlight`, `Underline`, `Strikethrough`); middle-click, Force Click, or press `⌃⌘D` to pop open Apple Dictionary anchored right on the word across all four page rotations and in Markdown.
- **Unified Start Screen, Durable Recents & Polished Search/Tips.** Centered search bar and bottom **Open…** button on the Start screen, persistent Recents that survive every app update, a wider single-column **Cove Tips** card, high-contrast search selection highlight, and a subtle `×` clear button that only appears while typing.
- **On-Device Apple Vision Live Text OCR, Non-Invasive Selection Pill, Instant Folder Photos & Tiled SVG Viewer.** Automatic on-device OCR for scanned and rotated PDFs, a margin-rail Selection Pill (fade click-through with `Shift`), zero-flash Left/Right folder photo browsing, and deep Retina-tiled SVG zoom with pixel grid (`G`) and PNG/JPEG/WebP export.

<p align="center">
  <img src="docs/screenshots/laser-pointer-light.png" alt="Cove reading-side Laser Pointer with smooth red trail and top-bar Laser Options menu" width="415" />
  <img src="docs/screenshots/markup-strip-dark.png" alt="Cove Pro Markup strip with Circle Eraser and Stroke Eraser in warm dark mode" width="415" />
</p>

<p align="center">
  <img src="docs/screenshots/markdown-edit-split-light.png" alt="Cove 0.10 Markdown Live Split Editor in warm light mode" width="415" />
  <img src="docs/screenshots/pen-dropdown-light.png" alt="Cove 0.10 compact Apple Pencil Pen dropdown with continuous thickness lever" width="415" />
</p>

<p align="center">
  <img src="docs/screenshots/markdown-mermaid-math-light.png" alt="Cove 0.10 offline Mermaid diagrams and LaTeX math in Markdown" width="415" />
  <img src="docs/screenshots/two-card-drop-dark.png" alt="Cove 0.10 Two-Card Drop Overlay in dark mode" width="415" />
</p>

## New in Cove 0.9

- **Full Menu Bar & Right-Click Overhaul.** Dynamic per-view Menu Bar item states, Settings-open mutation protection, `File → Save (⌘S)`, `File → Rename…`, `File → Show in Finder`, `View → Customize Toolbar…`, `Go → First/Last Page`, `Help → Cove Tips`, macOS Control-click support, and richer PDF, thumbnail, note, redaction, Markdown code-block, and photo filmstrip right-click menus.
- **Remember Where You Stopped Reading.** PDFs reopen at the exact page, scroll position, zoom, and layout you left off on (stored cleanly outside your PDFs, and cleared alongside **Clear Menu**).
- **Sharper Search, Links & Batch Opening.** **Back (`⌘[`)** returns to where you were before a search, **Escape** clears active search highlights, **Shift-Return** steps to the previous match, clicking a link inside selected text follows it in one click, batch-opened files stream into tabs and filmstrips without waiting on a slow file, and page commands after **Delete Page** wait for the updated page list.

<p align="center">
  <img src="docs/screenshots/markup-strip-dark.png" alt="Cove 0.10 Espresso Dark mode markup bar with split menus and color swatches" width="840" />
</p>

## New in Cove 0.8

- **Built-in Markdown Reader Overhaul.** A calm, matching reading bar for Markdown with an inline text-size stepper (`− 16 pt +`), Focused/Full reading width, Outline sidebar, live search with match counter, syntax-highlighted code blocks with one-click Copy, clickable links, and full keyboard scrolling (`Space`, `Page Up/Down`, arrows, `Home`/`End`).
- **Upgraded Photo Viewer & Safe Editing.** Mixed-format filmstrip across HEIC, PNG, JPEG, WebP, RAW, and SVGs; two-step Crop with live dimensions and full Undo/Redo; Inspector with XMP descriptions/keywords, one-click GPS location removal, and Version Revert (always keeping a backup of your current photo first); external-replacement protection on both pixel and metadata saves; and non-destructive Share copies for marked-up photos.
- **Dedicated SVG Backdrop Switcher.** Inspect light, dark, or transparent vector graphics cleanly with a 4-swatch Warm, Light, Dark, and Checkerboard backdrop switcher.

<p align="center">
  <img src="docs/screenshots/markdown-edit-split-light.png" alt="Cove Markdown live split editor showing Source and Preview side by side" width="415" />
  <img src="docs/screenshots/photo-filmstrip-light.png" alt="Cove Photo viewer with mixed filmstrip and Fit/Rotate controls" width="415" />
</p>

## New in Cove 0.7 & 0.6

- **Circle Eraser with Partial Ink Splitting & Customizable Markup Bar.** Switch between **Object** (delete whole strokes) and **Circle / Pixel** (trim parts of a pen stroke like a pencil eraser) with full Undo/Redo; drag tools and live setting capsules onto your bar via `⋯ → Customize Markup Toolbar…`.
- **Document Tabs, Smart Bookmarks & Mini Note Folders.** Keep multiple PDFs in one Cove window, rename bookmarks inline, add optional wrapped note titles, use quick Edit/Delete buttons and one-step Clear All Undo, and organize notes in mini folders stored safely outside your PDFs.
- **Custom Share Apps & Safe Page Management.** Pin favorite Mac apps (like Notes, Chrome, or Mail) directly to Cove's Share menu with save-first protection, drag thumbnails sideways out of the sidebar to create a new PDF, and click `Page X of Y` to jump straight to any page.

<p align="center">
  <img src="docs/screenshots/start-recents-light.png" alt="Cove Start page recent files grid in light mode" width="415" />
  <img src="docs/screenshots/start-recents-dark.png" alt="Cove Start page recent files grid in dark mode" width="415" />
</p>

## Features

### Comfortable Reading & Navigation
- **Warm Cream Coral & Espresso Dark themes** (plus System Accent and Custom colors) with verified WCAG AA/AAA contrast and a single-row 54 pt reading bar in both windowed and full-screen views.
- **Smooth Mac trackpad & mouse navigation:** steady hand-panning, pointer-anchored `⌘ + Scroll` and pinch-to-zoom, scroll-momentum protection, Back / Forward jump history, and scrollable **One page** / **Two pages** layouts under **More (`⋯`)**.
- **Clean full-screen reading:** auto-hiding macOS menu bar and toolbar so Cove's reading bar stays visible, with wide search and full toolbar controls on wide displays.
- **Unified Start screen & durable Recents** plus native `File → Share` (AirDrop, Mail, Messages, and pinned Mac apps).
- **Quick macOS Look Up:** middle-click, Force Click, or press `⌃⌘D` on any word (or right-click a single word) to open Apple's native dictionary popover anchored right on the word.
- **Visual-order text selection:** copy cleanly from PDFs with overlaid symbols or multi-column tables without accidentally dragging selected text into a new note box.

<p align="center">
  <img src="docs/screenshots/markup-strip-light.png" alt="Cove PDF markup tools" width="840" />
</p>

### Grading, Forms, Markup & Markdown
- **PDF annotations & forms:** freehand pen, pixel/object circle eraser, highlighter, text notes, shapes, sticky notes with inline color editing, typed or drawn signatures, permanent redaction, universal color picker with Mac eyedropper, and interactive PDF form fields.
- **Page management:** thumbnails with drag-between-pages insertion, table of contents, bookmarks, notes sidebar, page rotation, cropping, reordering, Combine Files, and drag-out page export.
- **Intentional page deletion:** `⌘⌫` removes selected thumbnail pages while plain Backspace edits text or deletes a selected markup annotation, preventing accidental page loss when searching.
- **Photo & SVG viewing and safe editing:** PNG, JPEG, HEIC, AVIF, GIF, TIFF, WebP, SVG, and camera RAW viewing, instant arrow-key folder browsing, two-step Crop, GPS EXIF removal, Version Revert, and deep Retina-tiled SVG zoom with quick export.
- **Markdown reader & live editor:** formatted Markdown reading with Mermaid diagrams, LaTeX math, Outline, search, pan hand, and live `Source` / `Split` / `Preview` editing.

### Built-In File Safety
- **Safe replacement checks:** if another app replaces or overwrites an open PDF, photo, or Markdown file on disk, Cove refuses to overwrite the newer file, keeps the window open, and lets you recover all of your own edits with **Export a Copy** / **Save as Copy**.
- **Validated atomic saves:** PDFs are serialized, re-opened, and verified for readability, password consistency, and page count before replacing the original file.
- **Mac metadata preserved:** Finder tags and original **Date Created** timestamps survive saves.
- **Version history:** originals are backed up before edits and photo self-exports so you can revert safely.
- **Close & Quit waits:** closing a window waits for its pending edits. Cove also handles macOS quit requests so pending edits can finish across open windows.

## Known Limitations

Cove is an early open-source release. Version 0.11 has a few current limitations.
- **Not notarized yet:** macOS requires one-time Gatekeeper approval on first launch (see installation steps above).
- **Narrow rename race window:** Cove checks file identity both before starting a save and immediately before renaming the new file into place, leaving only the brief OS-level atomic rename window.
- **Apple Silicon binaries only:** pre-built releases target Apple Silicon (`arm64`) Macs. Intel Macs can build from source.
- **Physical device variations:** mouse middle-click Look Up, trackpad momentum filtering, and multi-display full-screen transitions have been verified in automated headless checks and are undergoing ongoing testing across mice and displays.

## Build from Source

Requirements on macOS:
- Rust toolchain (stable) and Xcode Command Line Tools (`xcode-select --install`)
- For the self-contained disk image: CMake and Ninja. Intel libheif builds also require NASM.

```bash
# Run the test suite
cargo test --workspace --locked

# Build a release binary
cargo build --release --locked -p prev

# Build a self-contained Apple Silicon Cove.app and .dmg
packaging/macos/build-libheif.sh --arch arm64
PREV_PRODUCTION=1 packaging/macos/bundle.sh --arch arm64 --dmg
```

Internal crate names and the bundled executable name remain `prev`. Release builds store settings and versions in `~/Library/Application Support/prev`. Development builds use `~/Library/Application Support/prev-dev`.

## Support Cove

Cove is 100% free and open source with no paywalls, accounts, or subscriptions. If Cove helps with your reading, research, or grading, optional support helps cover the **US$99/year Apple Developer membership** for signed & notarized Mac downloads:

- **One-time tip on Ko-fi:** [ko-fi.com/aoe234](https://ko-fi.com/aoe234)
- **GitHub Sponsors (0% platform fee):** [github.com/sponsors/AOE-234](https://github.com/sponsors/AOE-234)

Bug reports, reproducible test cases, and pull requests are equally welcome!

## Credits & License

Cove stands on the shoulders of generous open-source work:

- **[prev](https://github.com/scrambletoolsllc/prev)** by **Scramble Tools LLC** — Cove began as a personal macOS-focused fork of `prev` and owes its core document architecture, viewer foundation, and original SVG icon assets to the `prev` authors.
- **[MuPDF](https://mupdf.com)** by **Artifex Software** — PDF rendering, text extraction, and annotation engine (AGPL-3.0-or-later).
- **[iced](https://iced.rs)** & **[scramble-ui](https://github.com/scrambletools/scramble-ui)** — cross-platform Rust GUI framework and Material Design 3 component library.
- **Fonts & Icons:** [Roboto Flex](https://github.com/googlefonts/roboto-flex) (OFL-1.1), [Dancing Script](https://github.com/googlefonts/DancingScript) (OFL-1.1), and [Material Symbols Rounded](https://github.com/google/material-design-icons) (Apache-2.0). macOS toolbar icons are loaded dynamically from AppKit at runtime; see [`crates/prev/src/ui/reading_icons/PROVENANCE.txt`](crates/prev/src/ui/reading_icons/PROVENANCE.txt).

Full third-party notices and crate licenses are listed in [`docs/THIRD-PARTY.md`](docs/THIRD-PARTY.md).

Cove is licensed under the **GNU Affero General Public License v3.0 or later** ([`LICENSE`](LICENSE)).
