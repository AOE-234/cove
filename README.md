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

Cove is a standalone macOS viewer and lightweight PDF markup app built in Rust on top of [prev](https://github.com/scrambletoolsllc/prev) and [MuPDF](https://mupdf.com). It focuses on comfortable long-form reading, smooth trackpad panning and pinch-to-zoom, warm paper surfaces in light and dark themes, and safe, predictable saving for everyday reading, form filling, and grading.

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

1. Download **`Cove-0.1.0-arm64.dmg`** from the [latest GitHub Release](https://github.com/AOE-234/cove/releases/latest).
2. Open the disk image and drag **Cove.app** into **Applications**.
3. **First launch:** This build is ad-hoc signed. It has no Apple notarization ticket. On first launch, macOS Gatekeeper may show a warning:
   - Open **System Settings → Privacy & Security**, scroll to the message about **Cove**, and click **Open Anyway**, or
   - Run `xattr -dr com.apple.quarantine /Applications/Cove.app` in Terminal.

Cove bundles a self-contained, decode-only `libheif` for HEIC and AVIF photos (see `Contents/Resources/licenses/` inside the app bundle) and loads macOS system toolbar icons live from AppKit at runtime.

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
- **Close & Quit waits:** closing a window or quitting with `⌘Q` waits for pending edits across all open windows before exiting.

<p align="center">
  <img src="docs/screenshots/welcome-light.png" alt="Cove start screen in light mode" width="415" />
  <img src="docs/screenshots/welcome-dark.png" alt="Cove start screen in dark mode" width="415" />
</p>

## Known Limitations

Cove is an early `0.1` open-source release. Please be aware of a few current limitations:
- **Not notarized yet:** macOS requires one-time Gatekeeper approval on first launch (see installation steps above).
- **Dock Quit / macOS logout or restart:** `⌘Q` and **Cove → Quit Cove** wait for every pending save across all open windows. Quitting directly from the Dock icon or during macOS system logout/restart does not yet hook `applicationShouldTerminate:` to wait for in-flight saves; save or use `⌘Q` first when you have active edits.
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
