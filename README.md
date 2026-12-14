<p align="center">
  <img src="docs/screenshots/cove-icon.png" alt="Cove app icon" width="112" height="112" />
</p>

<h1 align="center">Cove</h1>

<p align="center">
  A free, open-source alternative to Apple Preview. Read PDFs side by side, sharpen blurry diagrams, and save notes right in the file. Edit Markdown, browse photos, and view SVGs, too.
</p>

<p align="center">
  <strong><a href="https://github.com/AOE-234/cove/releases/latest/download/Cove-0.14.4-arm64.dmg">Download Cove for Mac (.dmg)</a></strong><br />
  <sub>v0.14.4 · Apple Silicon (M1 or newer) · macOS 15+</sub><br />
  <sub>GitHub builds current releases automatically from the public code in this project.</sub>
</p>

<p align="center">
  <a href="https://aoe-234.github.io/cove/">Website</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="#why-switch-from-preview-skim-or-pdf-expert">Compare</a> ·
  <a href="#known-limitations">Known Limitations</a> ·
  <a href="#build-from-source">Build from Source</a> ·
  <a href="#license-and-credits">License</a>
</p>

---

### Opening Cove the first time

Cove doesn’t yet have the Developer ID that comes with Apple’s $99 annual membership, so your Mac asks you to [approve it once](https://support.apple.com/en-us/102445).

1. Open the downloaded **Cove-0.14.4-arm64.dmg** file, drag **Cove.app** into **Applications**, and open it. Click **Done** on the warning.
2. Open **System Settings → Privacy & Security**, scroll to **Security**, and click **Open Anyway** beside Cove.
3. Click **Open** and enter your Mac login password if asked. After that, your Mac remembers Cove.

If **Open Anyway** is missing, try opening Cove again. The button is available for about an hour. Work or school Macs may restrict this option.

<details>
<summary>Prefer Terminal? (optional)</summary>

Only use this if you’ve [checked the download](#verify-your-download) and trust it. After you move Cove to Applications, this command skips the warning.

```bash
xattr -dr com.apple.quarantine /Applications/Cove.app
```

</details>

### Privacy

Your documents stay on your Mac as you read and edit. Cove has no accounts, no tracking, and no automatic uploads. It doesn’t send crash reports or check for updates on its own.

<details>
<summary>When does Cove use the internet?</summary>

- **Assistant.** Opening the optional Assistant’s settings can contact a service on your Mac or online, even before you finish setup. When you chat, your chosen service receives the file name, selected text, and other document content.
- **Links.** Drop a link to an image or PDF into Cove and it downloads the file from that website. Links you click and web searches open in your usual browser or app.
- **Mac features.** macOS handles printing, sharing, and Look Up. Optional automation stays on your Mac through a private local connection and never opens a network port.

</details>

### Verify your download

<details>
<summary>Check the download in Terminal (optional)</summary>

Save the [SHA-256 checksum file](https://github.com/AOE-234/cove/releases/latest/download/Cove-0.14.4-arm64.dmg.sha256) in the same folder as the disk image (usually Downloads), open Terminal, and move to that folder (for example, `cd ~/Downloads`).

1. Check that the file matches the published checksum using the tool built into macOS:

   ```bash
   shasum -a 256 -c Cove-0.14.4-arm64.dmg.sha256
   ```

2. Optional: if you have the [GitHub CLI](https://cli.github.com/) installed and signed in (`gh auth login`), check the [signed GitHub build record](https://cli.github.com/manual/gh_attestation_verify):

   ```bash
   gh attestation verify Cove-0.14.4-arm64.dmg -R AOE-234/cove
   ```

Starting with `v0.12.1`, each release includes a signed build record from GitHub Actions and a checksum. The earlier `v0.11.0` download was built locally and does not exactly match its public tag.

</details>

**Homebrew:** Cove doesn’t have its own Homebrew tap yet. The official list requires Apple notarization.

---

## Why switch from Preview, Skim, or PDF Expert

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/more-menu-dark.png" />
  <img src="docs/screenshots/more-menu-light.png" alt="Cove Split View with linked scrolling set to 1.5× on the left and 0.5× on the right." width="1152" />
</picture>

### What Apple Preview lacks
- **Built-in Split View with independent scroll speeds:** Keep documents in tabs and press `⌘\` for Side by Side or Top & Bottom Split View (two files or the same file) without losing your page, with independent `0.5×` to `2×` linked scroll speeds.
- **4× PDF diagram sharpening:** Right-click a supported blurry embedded PDF figure to sharpen color and alpha masks at up to 4× resolution without touching the original file. Revert in one click, or pick **Save Enhanced Copy…** for a validated new PDF.
- **Circle Eraser and Laser Pointer:** Trim part of a pen stroke with the Circle Eraser (`E`) instead of deleting the whole line, and point during talks with the Laser Pointer (`L`) without modifying the file.
- **105 custom shortcuts and Search by page:** Rebind 105 actions in **Settings ▸ Shortcuts** (bare letters stay active while reading and never interrupt typing in forms or notes), and press `⇧⌘F` to browse search matches grouped from your current page.
- **Pointer-anchored zoom without trackpad drift:** `⌘ + Scroll` centers small pages and zooms straight under your pointer once zoomed in, ignoring leftover trackpad momentum.
- **Markdown and SVGs built in:** Edit `.md` files in live `Source` / `Split` / `Preview` with offline Mermaid diagrams and LaTeX math (literal currency like `$5` to `$10` stays plain text), and inspect `.svg` files on four backdrops with PNG/JPEG/WebP export.
- **Safer saving and page deletion:** Every saved PDF is re-opened and checked for readability, encryption consistency, and page count before replacing the original. If Cove detects another app replaced your file, use **Export a Copy** to recover your edits. Finder tags and Date Created stay intact, and deleting pages requires `⌘⌫`.

### Compared to Skim
- **Standard embedded annotations:** By default, Skim stores notes in macOS extended attributes (with an optional `.skim` backup file) unless you export a copy with embedded notes. Cove writes highlights, notes, ink, shapes, and form entries directly into the PDF so Windows, iPad, and Apple Preview users see them immediately.
- **Two-document Split View & more formats:** While Skim includes single-document Split PDF, Cove lets you compare two separate documents (or two spots in one file) Side by Side or Top & Bottom with independent linked scroll speeds, alongside interactive PDF forms, signatures, permanent redaction, Markdown, folder photos, and SVGs.

### Compared to PDF Expert and PDFgear
- **Free and open source (`AGPL-3.0-or-later`):** No accounts, subscriptions, or paywalled markup, form, redaction, or page tools.
- **Honest scope:** Cove does not rewrite existing PDF body text or reflow paragraphs in place. If you need full PDF word-processing edits, PDF Expert or PDFgear is a better fit.

---

## What's new in 0.14.4

- **Visible 4-edge Split View targets & strict off-target cancellation:** With edge splitting enabled (**Brief hold** or **Instant**), dragging an eligible file, tab, or Cove window over a document window shows **Split Left**, **Split Right**, **Split Top**, and **Split Bottom** zones alongside the center drop cards (turning edge splitting **Off** hides them). Releasing over a Cove window outside a valid target cancels cleanly without opening a tab, adding pages, or moving pages between PDFs, while dropping a pulled-out tab on the desktop still opens it in its own window.
- **Reversible Split View menus & early Linked Scrolling:** Clicking the active **Side by Side** or **Top & Bottom** layout again closes Split View cleanly while keeping your reading spot (no redundant `Close Split View` row), and **Link Scrolling** with independent pane speeds appears even before picking a second document.
- **Bold filled active Reading Locks icon:** When any reading lock is enabled, the **Reading Locks** row in `⋯` displays the same filled active lock icon as the locked items inside its submenu.
- **105 customizable keyboard shortcuts:** Rebind tools, Reading & Navigation, View & Split View, and Document & Window in **Settings ▸ Shortcuts** with search filtering, click-to-record chips, conflict checks, per-row reset, **Restore All Defaults**, and live tooltip and menu updates.
- **4× PDF diagram sharpening & undoable Photo Sharpen:** Right-click supported blurry PDF diagrams (including faint transparent figures) for view-only **Sharpen Image** / **Sharpen More**, one-click restore, or **Save Enhanced Copy…**. Right-clicking a photo and choosing **Sharpen Image** adds an undoable sharpness step that leaves the file untouched if undone back to saved state.
- **Contextual Search Results sidebar (`⇧⌘F`):** Keeps `⌘F` compact, opens page-grouped matches starting at your current page, highlights hits in bold, tags OCR matches `"From scan"`, and restores your prior sidebar on close. (Slideshow moves to `⌥⌘P`.)

<details>
<summary>Split View, Reading Locks, redactions and more</summary>

- **Simpler Split View, edge dragging & duplicate tabs:** Clean Side by Side and Top & Bottom layout with no extra top bar and a quiet corner close button, preserving your reading position (`⌘\`), adding a `+` picker pane (**Open Tabs**, **This Document Again**, **Recent Files**, **Open File…**), edge-drag splitting (`Brief hold`, `Instant`, or `Off`), smooth center-divider scrollbars, independent tabs of the same file sharing one guarded writer, a stay-open Split View toolbar menu, and **Same Distance** or **Keep Pages Aligned** with per-pane `0.5×` to `2×` scroll speeds.
- **Stay-open sideways `⋯` menus, unified wide/fullscreen toolbars, Settings & Reading Locks:** Consistent left-opening submenus across PDF, Markdown, and Photo that stay open while toggling settings, ~700 ms plain-English hover help cards, one balanced toolbar layout across wide windowed and fullscreen views with full-filename hover tips, reorganized Settings (**General · Reading · Appearance · Shortcuts · Assistant · Storage**), **Scroll Speed**, **PDF Page Margins**, and per-document **Reading Locks** (`Lock Zoom`, `Lock Horizontal Scroll`, `Lock Vertical Scroll`) with accurate unlocked/locked icons.
- **Night & Hearth PDF paper, Copy Image, closed-tab recovery & safer redactions:** Read PDFs on Night or Hearth paper without modifying the file, right-click PDF figures for crisp white-paper **Copy Image** (PNG and 72 DPI TIFF) or **Ask Assistant** (which stages a draft in the Assistant panel or copies it for pasting in external-app mode using only your selected text, area, or clicked word/figure), reopen closed tabs (`⇧⌘T`), restore windows optionally after a clean quit, save shared toolbar layouts and named markup favorites, open percent-encoded relative links in Markdown, and confirm exact saved redaction counts on reopened PDFs with disk-verified completion notices.
- **Live pen drawing, Pages sidebar dragging & Laser Pointer polish:** Low-latency pen drawing with real-time page-edge clipping, steady insertion-line dragging with edge auto-scroll in the Pages sidebar, **Add to This PDF** / **Open in New Tab** drop cards, smooth Laser gravity with an **Edge Bounce** toggle (respecting Reduce Motion), Split View pointer fixes, exact Back/Forward position history, full filenames on hover, and faster rapid navigation.

</details>

---

## What else is included

- **PDF markup & forms:** Pen, Circle Eraser (`E`), Stroke Eraser (`X`), Highlight/Underline/Strikethrough, sticky notes with sidebar folders, text boxes, shapes, signatures, permanent redaction, interactive forms, and `File → Combine Files…`.
- **On-device OCR:** Uses Apple Vision to make scanned and rotated PDFs searchable and selectable without modifying the PDF on disk.
- **Folder photo browsing:** Views PNG, JPEG, HEIC, AVIF, GIF, TIFF, WebP, and camera RAW with Left/Right arrow navigation, two-step Crop, Rotate/Flip, Adjust Color, Resize, right-click undoable Sharpen, GPS metadata removal, and Version Revert.
- **Themes & Look Up:** Light and Dark modes (warm paper, macOS System Accent, or custom accent), middle-click / Force Click / `⌃⌘D` Dictionary Look Up, and reading-place memory stored outside your PDFs.

---

## Known Limitations

- **First launch:** [Approve Cove once in System Settings](#opening-cove-the-first-time).
- **Apple Silicon `.dmg` only:** Pre-built releases target Apple Silicon (`arm64`); Intel Macs must build from source.
- **No in-place PDF body-text editing:** Cove annotates, redacts, fills forms, and manages pages, and PDF diagram sharpening is view-only unless you choose **Save Enhanced Copy…**.
- **No VoiceOver support yet:** Built with `iced`, which does not yet expose an accessibility tree to macOS VoiceOver.
- **Brief OS rename window:** Cove checks file identity before saving and again right before replacing the file, leaving only the narrow OS-level atomic rename window if another app replaces the file at the exact same instant.
- **Hardware testing in progress:** Middle-click Look Up, trackpad momentum filtering, and multi-display full-screen transitions are still being tested across mice and external displays.

---

## Changelog

See [`CHANGELOG.md`](CHANGELOG.md) for the full 0.14.4 release notes, or browse [GitHub Releases](https://github.com/AOE-234/cove/releases) for earlier versions.

---

## Funding Goal

Cove is free and open source. The only funding goal is **$99 for an Apple Developer ID so macOS stops blocking Cove on first launch**.

[Support the $99 Developer ID goal](https://ko-fi.com/aoe234)

Bug reports, sample PDFs that render poorly, and pull requests are welcome on [GitHub Issues](https://github.com/AOE-234/cove/issues).

---

## Build from Source

Requirements on macOS:
- Rust toolchain (stable; workspace `rust-version` is declared as `1.99` in `Cargo.toml`, tested with Rust `1.100.1`)
- Xcode Command Line Tools (`xcode-select --install`)
- For the test suite: `brew install qpdf poppler libheif pdftk-java`
- For the self-contained `.dmg`: CMake and Ninja (plus NASM on Intel Macs for `libheif`). Clone into a path without spaces before running `packaging/macos/bundle.sh`.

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

---

## License and Credits

Cove is licensed under the **GNU Affero General Public License v3.0 or later** (`AGPL-3.0-or-later`; see [`LICENSE`](LICENSE)).

Cove is built on:
- **[prev](https://github.com/scrambletoolsllc/prev)** by **Scramble Tools LLC**: macOS-focused fork building on its document architecture, viewer core, and original SVG icons.
- **[MuPDF](https://mupdf.com)** by **Artifex Software**: PDF rendering, text extraction, and annotation engine (`AGPL-3.0-or-later`).
- **[iced](https://iced.rs)** and **[scramble-ui](https://github.com/scrambletools/scramble-ui)**: Rust GUI framework and component library.
- **decode-only [libheif](https://github.com/strukturag/libheif)** (with `libde265` and `libaom`): bundled for HEIC and AVIF photos (licenses in `Contents/Resources/licenses/` inside the app bundle).
- **Fonts & Icons:** [Roboto Flex](https://github.com/googlefonts/roboto-flex) (OFL-1.1), [Dancing Script](https://github.com/googlefonts/DancingScript) (OFL-1.1), and [Material Symbols Rounded](https://github.com/google/material-design-icons) (Apache-2.0). macOS toolbar icons are loaded dynamically from AppKit at runtime; see [`crates/prev/src/ui/reading_icons/PROVENANCE.txt`](crates/prev/src/ui/reading_icons/PROVENANCE.txt).

Full third-party notices and crate licenses are listed in [`docs/THIRD-PARTY.md`](docs/THIRD-PARTY.md).
