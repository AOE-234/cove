<p align="center">
  <img src="docs/screenshots/cove-icon.png" alt="Cove app icon" width="112" height="112" />
</p>

<h1 align="center">Cove</h1>

<p align="center">
  <strong>A calm, open-source Mac app for reading long PDFs, viewing photos and Markdown, and marking up assignments.</strong>
</p>

<p align="center">
  <a href="https://github.com/AOE-234/cove/releases/latest">Download for Apple Silicon Mac (.dmg)</a> ·
  <a href="#features">Features</a> ·
  <a href="#known-limitations">Known Limitations</a> ·
  <a href="#build-from-source">Build from Source</a> ·
  <a href="#support-cove">Support</a>
</p>

---

Cove is a standalone macOS viewer and lightweight PDF markup app built in Rust on top of [prev](https://github.com/scrambletoolsllc/prev) and [MuPDF](https://mupdf.com). It focuses on comfortable long-form reading, smooth trackpad panning and pinch-to-zoom, crisp neutral stone and graphite surfaces with restrained terracotta accents in light and dark modes, and safe, predictable saving for everyday reading, form filling, and grading.

<p align="center">
  <img src="docs/screenshots/cove-reading-bar-hero.png" alt="Cove reading bar and page thumbnails in light mode" width="840" />
</p>

<p align="center">
  <img src="docs/screenshots/bar-windowed-900-light.png" alt="Cove reading bar and table of contents in light mode" width="840" />
</p>

<p align="center">
  <img src="docs/screenshots/bar-fullscreen-1512-dark.png" alt="Cove full-screen reading bar in dark mode" width="840" />
</p>

## Download & Install (macOS Apple Silicon)

1. Download **`Cove-0.9.0-arm64.dmg`** from the [latest GitHub Release](https://github.com/AOE-234/cove/releases/latest).
2. Open the disk image and drag **Cove.app** into **Applications**.
3. **First launch:** This build is ad-hoc signed. It has no Apple notarization ticket. On first launch, macOS Gatekeeper may show a warning:
   - Open **System Settings → Privacy & Security**, scroll to the message about **Cove**, and click **Open Anyway**, or
   - Run `xattr -dr com.apple.quarantine /Applications/Cove.app` in Terminal.

Cove bundles a self-contained, decode-only `libheif` for HEIC and AVIF photos (see `Contents/Resources/licenses/` inside the app bundle) and loads macOS system toolbar icons live from AppKit at runtime.

## New in Cove 0.9

- **Redesigned Neutral Stone & Graphite Color System.** Clean neutral-stone Light mode and macOS Sequoia graphite Dark mode with neutral active states, restrained terracotta punctuation, classic Preview-style yellow search highlights, neutral scrollbars, subtle Light-mode thumbnail borders, and WCAG AA contrast across PDF, Start, Markup, Markdown, Photos, and SVG.
- **Full Menu Bar & Right-Click Overhaul.** Dynamic per-view Menu Bar item states, Settings-open mutation protection, `File → Save (⌘S)`, `File → Rename…`, `File → Show in Finder`, `View → Customize Toolbar…`, `Go → First/Last Page`, `Help → Cove Tips`, macOS Control-click support, and richer PDF, thumbnail, note, redaction, Markdown code-block, and photo filmstrip right-click menus.
- **Remember Where You Stopped Reading.** PDFs reopen at the exact page, scroll position, zoom, and layout you left off on (stored cleanly outside your PDFs, and cleared alongside **Clear Menu**).
- **Sharper Search, Links & Batch Opening.** **Back (`⌘[`)** returns to where you were before a search, **Escape** clears active search highlights, **Shift-Return** steps to the previous match, clicking a link inside selected text follows it in one click, batch-opened files stream into tabs and filmstrips without waiting on a slow file, and page commands after **Delete Page** wait for the updated page list.

<p align="center">
  <img src="docs/screenshots/markup-strip-dark.png" alt="Cove 0.9 graphite Dark mode markup bar with balanced note swatches" width="840" />
</p>

## New in Cove 0.8

- **Built-in Markdown Reader Overhaul.** A calm, matching reading bar for Markdown with an inline text-size stepper (`− 16 pt +`), Focused/Full reading width, Outline sidebar, live search with match counter, syntax-highlighted code blocks with one-click Copy, clickable links, and full keyboard scrolling (`Space`, `Page Up/Down`, arrows, `Home`/`End`).
- **Upgraded Photo Viewer & Safe Editing.** Mixed-format filmstrip across HEIC, PNG, JPEG, WebP, RAW, and SVGs; two-step Crop with live dimensions and full Undo/Redo; Inspector with XMP descriptions/keywords, one-click GPS location removal, and Version Revert (always keeping a backup of your current photo first); external-replacement protection on both pixel and metadata saves; and non-destructive Share copies for marked-up photos.
- **Dedicated SVG Backdrop Switcher.** Inspect light, dark, or transparent vector graphics cleanly with a 4-swatch Warm, Light, Dark, and Checkerboard backdrop switcher.

<p align="center">
  <img src="docs/screenshots/markdown-light.png" alt="Cove 0.8 Markdown reader with Outline, live search and inline text-size stepper" width="415" />
  <img src="docs/screenshots/photo-filmstrip-light.png" alt="Cove 0.8 Photo viewer with mixed filmstrip and Fit/Rotate controls" width="415" />
</p>

## New in Cove 0.7

- **Pro Markup Overhaul & Per-Tool Popovers.** Pen, Eraser, Highlight, Text, Note, and Redact each remember their own warm color palette, stroke thickness, highlight style, and options in crisp Cream Coral popovers without shifting the toolbar.
- **Circle Eraser with Partial Ink Splitting.** Switch between **Object** (delete whole strokes) and **Circle** (trim parts of a pen stroke like a pencil eraser) with full `⌘Z` Undo/Redo and zero impact on highlights, notes, or text boxes.
- **Customizable Markup Toolbar & Docked Setting Capsules.** Open `⋯ → Customize Markup Toolbar…` to drag tools and live setting capsules (color dots, eraser mode, thickness, text size, redaction fill) directly onto the bar, docked beside their parent tool.
- **Color-Coded Notes & Redaction Fill Choices.** Sticky notes write their chosen color into standard PDF `/C` and `/AP` appearances so pins match across readers, while permanent redactions support Black, Charcoal, or White fills.
- **Warm Cream Coral Markup More Menu & Layered-PDF Safety.** Replaced legacy dropdowns with Cove's warm grouped popover and ensured hidden PDF layers (such as hidden answer keys) stay hidden when viewing worksheets with older sticky notes.

<p align="center">
  <img src="docs/screenshots/markup-strip-light.png" alt="Cove 0.7 Pro Markup bar with Pen color and thickness popover" width="840" />
</p>

## New in Cove 0.6

- **Redesigned Start page & real previews.** Browse recent PDFs, photos, and Markdown in Grid or List view with real page/photo previews ON by default, type filters, `⌘F` search, and a warm welcome desk.
- **Document tabs & drop-anywhere opening.** Keep multiple PDFs in one Cove window and drop PDFs anywhere on an open document to open a new tab — or onto the thumbnail sidebar to insert pages.
- **Matching Espresso Dark Mode & Light/Dark App Icon.** Warm Cream Coral surfaces across Light and Dark modes (plus System Accent and Custom color choices in Settings) and a native macOS Light/Dark Dock icon.
- **Better Notes, Bookmarks & Mini Note Folders.** Full wrapped Bookmark cards, optional wrapped note titles, quick Edit/Delete buttons, Clear All with one-step `⌘Z` Undo, and mini folders stored safely outside your PDFs.
- **Custom Share apps & native right-click menus.** Add favorite Mac apps (like ChatGPT, Chrome, or web apps) to Cove's Share menu with save-first protection, plus right-click menus across pages, notes, bookmarks, thumbnails, and toolbars.
- **Floating page-drag stack & crisp focused page jump.** Dragging thumbnails shows a floating page stack with count badge, and clicking `Page X of Y` frames the editable number clearly.

<p align="center">
  <img src="docs/screenshots/start-recents-light.png" alt="Cove Start page recent files grid in light mode" width="415" />
  <img src="docs/screenshots/start-recents-dark.png" alt="Cove Start page recent files grid in dark mode" width="415" />
</p>

## Features

### Comfortable Reading & Navigation
- **Warm paper & espresso themes** with subtle, accessible contrast and a single-row 54 pt reading bar in both windowed and full-screen views.
- **Smooth Mac trackpad navigation:** steady hand-panning, pinch-to-zoom centered on the pointer, Back / Forward jump history, and scrollable **One page** / **Two pages** layouts under **More (`…`)**.
- **Clean full-screen reading:** auto-hiding macOS menu bar and toolbar so Cove's reading bar stays visible, with wide search and full toolbar controls on wide displays.
- **Recent files start screen & native `File → Share`** (AirDrop, Mail, Messages, and macOS share extensions).
- **Quick macOS Look Up:** middle-click any word (or right-click → Look Up) to open Apple's native dictionary popover without leaving the page.
- **Visual-order text selection:** copy cleanly from PDFs with overlaid symbols or multi-column tables without accidentally dragging selected text into a new note box.

<p align="center">
  <img src="docs/screenshots/markup-strip-light.png" alt="Cove PDF markup tools" width="840" />
</p>

### Grading, Forms & Markup
- **PDF annotations & forms:** freehand pen, highlighter, text notes, shapes, sticky notes, typed or drawn signatures, permanent redaction, and interactive PDF form fields.
- **Page management:** thumbnails, table of contents, bookmarks, notes sidebar, page rotation, cropping, reordering, and page export.
- **Intentional page deletion:** `⌘⌫` removes selected thumbnail pages while plain Backspace edits text or deletes a selected markup annotation, preventing accidental page loss when searching.
- **Photo viewing & markup:** PNG, JPEG, HEIC, AVIF, GIF, TIFF, WebP, SVG, and camera RAW viewing, fast macOS ImageIO preview loading, rotation, color/size adjustments, and non-destructive markup export.
- **Markdown viewer:** clean formatted Markdown reading with links and keyboard scrolling.

### Built-In File Safety
- **Safe replacement checks:** if another app replaces or overwrites an open PDF on disk, Cove refuses to overwrite the newer file, keeps the window open, and lets you recover all of your own edits with **Export a Copy**.
- **Validated atomic saves:** PDFs are serialized, re-opened, and verified for readability, password consistency, and page count before replacing the original file.
- **Mac metadata preserved:** Finder tags and original **Date Created** timestamps survive saves.
- **Version history:** originals are backed up before edits and photo self-exports so you can revert safely.
- **Close & Quit waits:** closing a window waits for its pending edits. Cove also handles macOS quit requests so pending edits can finish across open windows.

<p align="center">
  <img src="docs/screenshots/welcome-light.png" alt="Cove start screen in light mode" width="415" />
  <img src="docs/screenshots/welcome-dark.png" alt="Cove start screen in dark mode" width="415" />
</p>

## Known Limitations

Cove is an early open-source release. Version 0.9 has a few current limitations.
- **Not notarized yet:** macOS requires one-time Gatekeeper approval on first launch (see installation steps above).
- **Narrow rename race window:** Cove checks file identity both before starting a save and immediately before renaming the new file into place, leaving only the brief OS-level atomic rename window.
- **Apple Silicon binaries only:** pre-built releases target Apple Silicon (`arm64`) Macs. Intel Macs can build from source.
- **Physical device variations:** mouse middle-click Look Up and multi-display full-screen transitions have been verified in automated headless checks and are undergoing ongoing testing across mice and displays.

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

Internal crate names and the bundled executable name remain `prev`. Release builds store settings and versions in `~/Library/Application Support/Cove`. Development builds use `~/Library/Application Support/Cove-dev`.

## Support Cove

Cove is 100% free and open source with no paywalls, accounts, or subscriptions. If Cove helps with your reading, research, or grading, optional support helps cover the **US$99/year Apple Developer membership** for signed & notarized Mac downloads:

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
