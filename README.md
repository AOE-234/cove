<p align="center">
  <img src="docs/screenshots/cove-icon.png" alt="Cove app icon" width="112" height="112" />
</p>

<h1 align="center">Cove</h1>

<p align="center">
  Cove is a free, open-source Mac app for reading and marking up long PDFs, comparing documents in Split View, filling out forms, reading and editing Markdown, and viewing photos and SVGs.
</p>

<p align="center">
  <strong><a href="https://github.com/AOE-234/cove/releases/latest">Download Cove for Apple Silicon Mac (.dmg)</a></strong><br />
  <sub>v0.14.0 · Apple Silicon (M1 or newer) · macOS 15 or later</sub><br />
  <sub>Built by GitHub from the public source, with a signed provenance record and SHA-256 checksum.</sub>
</p>

<p align="center">
  <a href="https://aoe-234.github.io/cove/">Website</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="#how-cove-differs-from-preview-skim-and-pdf-expert">Compare</a> ·
  <a href="#known-limitations">Known Limitations</a> ·
  <a href="#build-from-source">Build from Source</a> ·
  <a href="#license-and-credits">License</a>
</p>

---

### First launch (macOS Gatekeeper)

macOS blocks Cove on first launch because it is not notarized yet (there is no $99 Apple Developer ID for the project yet). Apple removed the Control-click override in macOS Sequoia 15, and Tahoe follows the same rule.

1. Drag **Cove.app** into **Applications** and try opening that copy once, then dismiss the warning.
2. Within about an hour, open **Apple menu → System Settings → Privacy & Security**, scroll to **Security**, and click **Open Anyway** (or **Open → Open Anyway** on newer macOS dialogs) beside Cove.
3. Confirm with **Open** (or enter your login password and click **OK**). After that, macOS remembers your choice for Cove. *(Managed Macs may restrict this option.)*

If you prefer Terminal, you can clear quarantine directly:

```bash
xattr -dr com.apple.quarantine /Applications/Cove.app
```

**Homebrew (coming soon):** A personal Homebrew tap is not live yet. The official Homebrew cask list is not possible until Cove is notarized, and macOS first-launch approval still applies.

### Verifying your download

Starting with `v0.12.1`, releases are built by GitHub from the public source, with a signed provenance record and a matching `.sha256` file. *(The earlier `v0.11.0` download was built locally and does not exactly match its public tag.)*

```bash
# Check the SHA-256 checksum
shasum -a 256 -c Cove-0.14.0-arm64.dmg.sha256

# Verify the GitHub build-provenance attestation
gh attestation verify Cove-0.14.0-arm64.dmg -R AOE-234/cove
```

### Privacy

Cove reads and edits files locally on your Mac with no built-in analytics, crash uploader, or automatic update check. It contacts the network only when you trigger a feature that uses it, such as setting up or chatting with the optional Assistant, or dropping a web image or PDF link.

In detail: Cove reads and edits local documents on your Mac and includes no built-in analytics, no crash uploader, and no automatic update check. Opening the optional Assistant settings can contact a local or remote model server before a model is saved (for example, checking a local server or listing available models), and chatting sends the chosen provider the file name, selected text, and other document content. Dropping a web image or PDF link can download that file from its host. Links and web searches open in your default browser or app, and macOS handles printing, sharing, and Look Up. Local MCP control uses a per-user Unix socket and opens no network port.

---

## What's new in 0.14.0

- **Custom shortcuts for 105 actions:** Open **Settings ▸ Shortcuts** to assign single-letter or `⌘` shortcuts across Markup & Grading Tools, Reading & Navigation, View & Split View, and Document & Window, with search filtering, click-to-record chips, conflict warnings, per-row reset, **Restore All Defaults**, and live updates to tooltips and Mac menus. Bare letters stay out of global Mac menu shortcuts so they never interrupt typing in forms, notes, or search.
- **4× super-resolved PDF diagram sharpening and photo sharpen:** Right-click any blurry embedded PDF diagram or figure (including faint transparent diagrams, clicking anywhere inside the figure's bounds) to sharpen color and alpha masks separately at up to 4× resolution (**Sharpen Image** or **Sharpen More**) without touching the original file. Revert in one click (**Restore Original Image** or **Clear All Sharpened Images**), or choose **Save Enhanced Copy…** to write a validated new PDF copy that preserves text, links, forms, annotations, bookmarks, and shared-image isolation. Right-clicking a photo adds an undoable sharpness step, and undoing back to the saved state leaves the original file untouched on close.
- **Contextual Search Results sidebar:** Default `⌘F` stays compact and fast. Click the match count or press `⇧⌘F` (**Edit ▸ Find ▸ Show All Results**) to open a side panel grouped by page, starting at your current reading page, with bold matched phrases, `"From scan"` tags on OCR hits, click-to-jump, and automatic restoration of your prior sidebar when search closes. (Slideshow moves to `⌥⌘P`, keeping custom shortcuts.)
- **Simpler Split View with independent linked scroll speeds:** **Side by Side** and **Top & Bottom** sit cleanly in the Split View menu, and dragging a file, tab, or window to the side produces the same clean layout with no extra secondary top bar and only a quiet corner close button. Turning on Split View (`⌘\`) keeps your first document right where you were reading (never jumping back to page 1) and opens a clean `+` second pane with **Open Tabs**, **This Document Again** (starting right on your current page), **Recent Files**, **Open File…**, and drag-and-drop. Linked scrolling offers **Same Distance** or **Keep Pages Aligned**, with independent per-pane scroll speeds from `0.5×` to `2×` (for example, scrolling a long reference at `1.5×` while shorter notes move at `0.5×`), alongside faster drag animations and the **Add to This PDF** / **Open in New Tab** drop cards.
- **Consistent sideways `⋯` menus, delayed hover help, Settings, and Reading Locks:** Every submenu in the `⋯` More menu opens sideways consistently to the left, keeping the top-level menu calm and compact across PDF, Markdown, and Photo alongside a unified Mac Menu Bar (`Page Layout`, `Paper`, `Split View`, `Reading Locks`, and format tools). Hovering slightly longer (~700 ms) over menu options shows a brief plain-English explanation card without crowding the menu. Settings is reorganized into **General · Reading · Appearance · Shortcuts · Assistant · Storage**, with **Scroll Speed** (`Slow`, `Normal`, `Fast`), **PDF Page Margins** (`Edge to Edge`, `Small`, `Wide`), and per-document **Reading Locks** (`Lock Zoom`, `Lock Horizontal Scroll`, `Lock Vertical Scroll`) showing a quick-unlock badge and blocked-gesture notice.
- **Smoother live pen drawing and reliable Pages sidebar dragging:** Pen strokes draw smoothly with low latency and clip cleanly at the page edge in real time while drawing. Dragging a PDF or tab onto the Pages thumbnail sidebar provides steady insertion-line feedback, smooth edge auto-scroll, and exact page placement.
- **Night & Hearth PDF paper, closed-tab recovery, and markup favorites:** Read PDFs on **Night** or **Hearth** paper without modifying the file (keeping dark chart captions and links legible), reopen closed tabs (`⇧⌘T`), optionally restore windows after a clean quit, and save shared toolbar layouts and named markup favorites.
- **Smoother Laser Pointer and reading history:** Gentle bottom-edge exits settle calmly, fast bounces roll smoothly to rest, **Edge Bounce** can be turned off in Laser Options or **Settings ▸ Reading** (respecting Reduce Motion), and the pointer stays hidden over both Split View PDF panes while staying visible over scrollbars, dividers, badges, and menus. Back and Forward remember exact reading positions, hovering shortened filenames reveals the full name, Start shows cleaner previews with folder names on matching tabs, and rapid navigation and Find are faster with fewer blank pages during quick jumps.

## How Cove differs from Preview, Skim, and PDF Expert

### Compared to Apple Preview
- **Tabs and Split View:** Open multiple documents as tabs in one window, or press `⌘\` for clean Side by Side or Top & Bottom Split View that keeps your reading position and supports independent `0.5×` to `2×` linked scroll speeds.
- **Custom shortcuts and Search Results sidebar:** Customize 105 keyboard shortcuts in **Settings ▸ Shortcuts**, and press `⇧⌘F` to browse every search match grouped by page starting from your current page.
- **Zoom without trackpad drift:** `⌘ + Scroll` keeps a PDF page centered while it fits the reading area, then follows your pointer once the page fills it. If you press `⌘` right after a trackpad swipe, leftover scroll momentum will not accidentally zoom the page.
- **Markdown and SVG support:** Opens `.md` files with an outline sidebar, live `Source` / `Split` / `Preview` editing, offline Mermaid diagrams, and LaTeX math. Opens `.svg` files with Retina-sharp tiled zoom, four background choices (Warm, White, Dark, Checkerboard), a pixel grid at 600%+, and PNG/JPEG/WebP export.
- **Safer saving and page deletion:** Every PDF save is re-opened and checked for readability, encryption consistency, and page count before replacing the original. If another program overwrites an open PDF, photo, or Markdown file on disk, Cove stops saving to that path so you can keep your edits via **Export a Copy** without overwriting the newer file. Deleting pages requires `⌘⌫` on selected thumbnails; plain Backspace only removes text or a selected annotation.
- **Everyday reading details:** Right-click blurry PDF diagrams to sharpen them at up to 4× resolution on the spot (or save a validated enhanced copy). Middle-click, Force Click, or press `⌃⌘D` on a word to open macOS Dictionary directly over that word (including rotated PDF pages and Markdown). Drag a PDF onto an open window to either open it in a new tab or append its pages, or drop it between thumbnails in the Pages sidebar with steady insertion-line feedback and smooth edge auto-scroll. Draw low-latency pen strokes that clip cleanly at the page edge in real time, use the Circle Eraser (`E`) to trim part of a pen stroke without removing the whole line, or turn on the reading-side Laser Pointer (`L`) to point during a talk without modifying the file.

### Compared to Skim
- **Standard embedded PDF annotations:** By default, Skim saves notes and filled form data in macOS extended attributes (with an optional `.skim` backup file) rather than inside the PDF itself, unless you export a copy with embedded notes. Cove writes highlights, notes, ink, shapes, and filled form fields directly into the PDF, so recipients on Windows, iPad, or Apple Preview see them as soon as you send the file back.
- **Forms, redaction, and other formats:** Handles interactive PDF form fields, typed or drawn signatures, permanent redaction, Markdown, photos, and SVGs in one app.

### Compared to PDF Expert
- **Free and open source (AGPL-3.0-or-later):** No account, subscription, or locked tools for markup, forms, signatures, redaction, or combining PDFs.
- **What PDF Expert does that Cove does not:** Cove does not edit existing PDF body text or reflow paragraphs in place. It is for reading, annotating, filling forms, redacting, and organizing pages.

## What else is included

- **PDF markup & forms:** Low-latency Pen with real-time page-edge clipping, Circle Eraser (`E`), Stroke Eraser (`X`), Highlight/Underline/Strikethrough, sticky notes with optional titles and sidebar folders, text boxes, shapes, signatures, named markup favorites, permanent redaction, interactive form fields, and `File → Combine Files…`.
- **On-device OCR for scanned PDFs:** Uses macOS Vision to make scanned and rotated PDF pages searchable and selectable without modifying the PDF on disk (automatic language detection is enabled on macOS 13 and later).
- **Photos:** Views PNG, JPEG, HEIC, AVIF, GIF, TIFF, WebP, and camera RAW. Arrow keys move through neighboring images in the same folder. Includes two-step Crop, Rotate/Flip, Adjust Color, Resize, right-click undoable Sharpen (undoing back to the saved state leaves the original file untouched on close), Inspector metadata (XMP keywords/descriptions and one-click GPS removal), and Version Revert.
- **Appearances & reading comfort:** Light and Dark themes (Cove's warm paper/dark palette, macOS System Accent, or a custom color), Night and Hearth PDF paper modes, shared toolbar layouts, customizable shortcuts, and per-file reading-place memory stored outside your PDFs.

## Known Limitations

- **Not notarized yet:** Requires one-time Gatekeeper approval on first launch (see above).
- **Apple Silicon builds only:** Pre-built `.dmg` releases target Apple Silicon (`arm64`). Intel Macs need to build from source.
- **No in-place PDF text editing or image overwriting:** Cove annotates, redacts, fills forms, and rearranges pages, but does not rewrite existing PDF body text. Right-click PDF image sharpening is reversible and view-only unless you choose **Save Enhanced Copy…** to write a validated new PDF.
- **No VoiceOver support yet:** Cove's interface is built with `iced` and is not yet exposed to macOS VoiceOver or assistive automation tools.
- **Brief OS rename window on external file changes:** Cove checks file identity before starting a save and again right before replacing the file, leaving only the narrow OS-level atomic rename window if another program replaces the file at the exact same instant.
- **Hardware testing in progress:** Middle-click Look Up, trackpad momentum filtering, and multi-display full-screen transitions are still being tested across different mice and external monitors.

## Changelog

See [`CHANGELOG.md`](CHANGELOG.md) for the 0.14.0 release notes, or browse [GitHub Releases](https://github.com/AOE-234/cove/releases) for earlier versions.

## Funding Goal

Cove is free and open source. The only funding goal is **$99 for an Apple Developer ID so macOS stops blocking Cove**.

[Support the $99 Developer ID goal](https://ko-fi.com/aoe234)

Bug reports, sample PDFs that render poorly, and pull requests are welcome on [GitHub Issues](https://github.com/AOE-234/cove/issues).

## Build from Source

Requirements on macOS:
- Rust toolchain (stable; workspace `rust-version` is declared as `1.99` in `Cargo.toml`, tested with Rust `1.100.1`)
- Xcode Command Line Tools (`xcode-select --install`)
- For the test suite, install qpdf, Poppler, libheif and PDFtk (`brew install qpdf poppler libheif pdftk-java`).
- For the self-contained `.dmg`: CMake and Ninja (plus NASM on Intel Macs for `libheif`). Clone into a folder path without spaces before running `packaging/macos/bundle.sh`.

```bash
# Run the test suite
cargo test --workspace --locked

# Build a release binary
cargo build --release --locked -p prev

# Build a self-contained Apple Silicon Cove.app and .dmg
packaging/macos/build-libheif.sh --arch arm64
PREV_PRODUCTION=1 packaging/macos/bundle.sh --arch arm64 --dmg
```

Internal crate names and the bundled executable name remain `prev`. Release builds store settings and version backups in `~/Library/Application Support/prev`; development builds use `~/Library/Application Support/prev-dev`.

## License and Credits

Cove is licensed under the **GNU Affero General Public License v3.0 or later** ([`LICENSE`](LICENSE)).

Cove is built on:
- **[prev](https://github.com/scrambletoolsllc/prev)** by **Scramble Tools LLC**: Cove is a macOS-focused fork of `prev` and builds on its document architecture, viewer core, and original SVG icon assets.
- **[MuPDF](https://mupdf.com)** by **Artifex Software**: PDF rendering, text extraction, and annotation engine (AGPL-3.0-or-later).
- **[iced](https://iced.rs)** and **[scramble-ui](https://github.com/scrambletools/scramble-ui)**: Rust GUI framework and component library.
- **decode-only [libheif](https://github.com/strukturag/libheif)** (with `libde265` and `libaom`): bundled for HEIC and AVIF photos (licenses in `Contents/Resources/licenses/` inside the app bundle).
- **Fonts & Icons:** [Roboto Flex](https://github.com/googlefonts/roboto-flex) (OFL-1.1), [Dancing Script](https://github.com/googlefonts/DancingScript) (OFL-1.1), and [Material Symbols Rounded](https://github.com/google/material-design-icons) (Apache-2.0). macOS toolbar icons are loaded dynamically from AppKit at runtime; see [`crates/prev/src/ui/reading_icons/PROVENANCE.txt`](crates/prev/src/ui/reading_icons/PROVENANCE.txt).

Full third-party notices and crate licenses are listed in [`docs/THIRD-PARTY.md`](docs/THIRD-PARTY.md).
