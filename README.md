<p align="center">
  <img src="docs/screenshots/cove-icon.png" alt="Cove app icon" width="112" height="112" />
</p>

<h1 align="center">Cove</h1>

<p align="center">
  A free, open-source alternative to Apple Preview. Read PDFs side by side, sharpen blurry diagrams, and save notes right in the file. Edit Markdown, browse photos, and view SVGs, too.
</p>

<p align="center">
  <strong><a href="https://github.com/AOE-234/cove/releases/latest/download/Cove-0.14.11-arm64.dmg">Download Cove for Mac (.dmg)</a></strong><br />
  <sub>v0.14.11 · Apple Silicon (M1 or newer) · macOS 15+</sub><br />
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

1. Open the downloaded **Cove-0.14.11-arm64.dmg** file, drag **Cove.app** into **Applications**, and open it. Click **Done** on the warning.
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

Save the [SHA-256 checksum file](https://github.com/AOE-234/cove/releases/latest/download/Cove-0.14.11-arm64.dmg.sha256) in the same folder as the disk image (usually Downloads), open Terminal, and move to that folder (for example, `cd ~/Downloads`).

1. Check that the file matches the published checksum using the tool built into macOS:

   ```bash
   shasum -a 256 -c Cove-0.14.11-arm64.dmg.sha256
   ```

2. Optional: if you have the [GitHub CLI](https://cli.github.com/) installed and signed in (`gh auth login`), check the [signed GitHub build record](https://cli.github.com/manual/gh_attestation_verify):

   ```bash
   gh attestation verify Cove-0.14.11-arm64.dmg -R AOE-234/cove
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

## What's new in 0.14.11

- **Find a passage while Cove reads scanned pages.** Step through matches as soon as they’re available. Your current match stays selected as new ones appear.
- **Right-click what you want to change.** Select text to highlight it, or right-click a sticky note to move it to a folder. You can cut across a corner on the way to a submenu without closing it.
- **Get around long PDFs.** Spin the mouse wheel quickly to cover more ground. Drag a page near the top or bottom of the Pages sidebar to scroll faster. For more space beside the page, try **Wide** or **Extra Wide** in Fit Width.
- **Compare two places in one file.** Drag the title to an edge of its own window with edge splitting enabled. You can also drag a Cove window with several tabs onto another window.
- **Browse photos sooner.** In tests with 40 photos, the filmstrip filled about 2× to 4× faster than in 0.14.9. Rotate and Flip take effect even if you click before the photo finishes loading, and a quick click from a thumbnail to Rotate turns the photo you picked.
- **Edit busy pages more easily.** A small wobble as you click leaves a note in place. On a test page with about 1,000 marks, Cove processed each Eraser movement 6× to 15× faster.

See the [release notes](CHANGELOG.md) for the measurements, motion settings, and fixes for large photos and SVG drawings.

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

See [`CHANGELOG.md`](CHANGELOG.md) for the full 0.14.11 release notes, or browse [GitHub Releases](https://github.com/AOE-234/cove/releases) for earlier versions.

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
