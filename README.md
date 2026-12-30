<p align="center">
  <img src="docs/screenshots/cove-icon.png" alt="Cove app icon" width="112" height="112" />
</p>

<h1 align="center">Cove</h1>

<p align="center">
  A free, open-source alternative to Apple Preview. Read PDFs side by side, sharpen blurry diagrams, and save notes right in the file. Edit Markdown, browse photos, and view SVGs, too.
</p>

<p align="center">
  <strong><a href="https://github.com/AOE-234/cove/releases/latest/download/Cove-1.0.8-arm64.dmg">Download Cove for Mac (.dmg)</a></strong><br />
  <sub>v1.0.8 · Apple Silicon (M1 or newer) · macOS 26+</sub><br />
  <sub>GitHub builds current releases automatically from the public code in this project.</sub>
</p>

<p align="center">
  <strong>On Windows 10 or 11?</strong> <a href="https://github.com/AOE-234/cove-windows">Try Cove for Windows (beta)</a>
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

1. Open the downloaded **Cove-1.0.8-arm64.dmg** file, drag **Cove.app** into **Applications**, and open it. Click **Done** on the warning.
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

Your documents stay on your Mac as you read and edit. Cove has no accounts, no tracking, and no automatic uploads. Cove doesn’t send crash reports. By default, public releases check GitHub for updates without sending your documents, usage data, or user or device identifiers. You can turn this off in Settings → General → Updates.

<details>
<summary>When does Cove use the internet?</summary>

- **Updates.** Cove downloads updates from GitHub in the background and verifies them before installation. Click ↻ on Start to check now. When an update is ready, you can restart or let Cove install it when you quit.
- **Assistant.** Opening the optional Assistant’s settings can contact a service on your Mac or online, even before you finish setup. When you chat, your chosen service receives the file name, selected text, and other document content.
- **Links.** Drop a link to an image or PDF into Cove and it downloads the file from that website. Links you click and web searches open in your usual browser or app.
- **Mac features.** macOS handles printing, sharing, and Look Up. The download does not include the optional tool for letting other apps control Cove.

</details>

### Verify your download

<details>
<summary>Check the download in Terminal (optional)</summary>

Save the [SHA-256 checksum file](https://github.com/AOE-234/cove/releases/latest/download/Cove-1.0.8-arm64.dmg.sha256) in the same folder as the disk image (usually Downloads), open Terminal, and move to that folder (for example, `cd ~/Downloads`).

1. Check that the file matches the published checksum using the tool built into macOS:

   ```bash
   shasum -a 256 -c Cove-1.0.8-arm64.dmg.sha256
   ```

2. Optional: if you have the [GitHub CLI](https://cli.github.com/) installed and signed in (`gh auth login`), check the [signed GitHub build record](https://cli.github.com/manual/gh_attestation_verify):

   ```bash
   gh attestation verify Cove-1.0.8-arm64.dmg -R AOE-234/cove
   ```

Starting with `v0.12.1`, each release includes a signed build record from GitHub Actions and a checksum. The earlier `v0.11.0` download was built locally and does not exactly match its public tag.

</details>

**Homebrew:** Cove doesn’t have its own Homebrew tap yet. The official list requires Apple notarization.

---

## Why switch from Preview, Skim, or PDF Expert

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/split-view-dark.webp" />
  <img src="docs/screenshots/split-view-light.webp" alt="Two pages of a coastal survey open side by side in Cove." width="1152" />
</picture>

### What Apple Preview lacks
- **Built-in Split View with independent scroll speeds:** Keep documents in tabs and press `⌘\` for Side by Side or Top & Bottom Split View (two files or the same file) without losing your page, with independent `0.5×` to `2×` linked scroll speeds.
- **4× PDF diagram sharpening:** Right-click a supported blurry PDF figure to sharpen it at up to 4× resolution, or sharpen the whole page or every scanned page, without touching the original file. Revert in one click, or pick **Save Enhanced Copy…** for a validated new PDF.
- **Circle Eraser and Laser Pointer:** Trim part of a pen stroke with the Circle Eraser (`E`) instead of deleting the whole line, and point during talks with the Laser Pointer (`L`) without modifying the file.
- **118 custom shortcuts and Search by page:** Rebind 118 actions in **Settings ▸ Shortcuts** (bare letters stay active while reading and never interrupt typing in forms or notes), and press `⇧⌘F` to browse search matches grouped from your current page.
- **Pointer-anchored zoom without trackpad drift:** `⌘ + Scroll` centers small pages and zooms straight under your pointer once zoomed in, ignoring leftover trackpad momentum.
- **Markdown and SVGs built in:** Edit `.md` files in live `Source` / `Split` / `Preview` with a formatting bar, earlier versions under **File ▸ Revert To**, offline Mermaid diagrams and LaTeX math (literal currency like `$5` to `$10` stays plain text), and inspect `.svg` files on four backdrops with PNG/JPEG/WebP export.
- **Safer saving and page deletion:** Every saved PDF is re-opened and checked for readability, encryption consistency, and page count before replacing the original. If Cove detects another app replaced your file, use **Export a Copy** to recover your edits. Finder tags and Date Created stay intact, and deleting pages requires `⌘⌫`.

### Compared to Skim
- **Standard embedded annotations:** By default, Skim stores notes in macOS extended attributes (with an optional `.skim` backup file) unless you export a copy with embedded notes. Cove writes highlights, notes, ink, shapes, and form entries directly into the PDF so Windows, iPad, and Apple Preview users see them immediately.
- **Two-document Split View & more formats:** While Skim includes single-document Split PDF, Cove lets you compare two separate documents (or two spots in one file) Side by Side or Top & Bottom with independent linked scroll speeds, alongside interactive PDF forms, signatures, redaction, Markdown, folder photos, and SVGs.

### Compared to PDF Expert and PDFgear
- **Free and open source (`AGPL-3.0-or-later`):** No accounts, subscriptions, or paywalled markup, form, redaction, or page tools.
- **Honest scope:** Cove does not rewrite existing PDF body text or reflow paragraphs in place. If you need full PDF word-processing edits, PDF Expert or PDFgear is a better fit.

---

## What's new in 1.0.8

If you have 1.0.3 (or 0.14.24–1.0.2), Cove downloads this update for you automatically. If you're on an older version, download 1.0.8 and drag it into **Applications** to replace your copy. macOS may ask once more for permission to access your folders.

- **Edit Markdown right in Preview.** While editing a Markdown note in Preview, click any paragraph, heading, list, table, or code block to open its Markdown right there with the cursor where you clicked, then click elsewhere or press Escape to turn it back into the finished page. The formatting buttons, Undo, and Save work there, links and checkboxes still work as usual, and clicking while reading still never changes the note.
- **Switching Markdown views while editing keeps your place.** Moving between Preview, Source, and Split in either direction keeps the line you were on at the same height on the screen.
- **Highlights, underlines, and redaction marks undo in one step.** Highlighting, underlining, or marking text for redaction across several lines or pages now undoes in one step.
- **The Hand drags Markdown notes smoothly.** In Markdown, the page follows the Hand smoothly while you drag, and the glide after you let go stops cleanly instead of creeping.
- **Long lines wrap inside code boxes.** Long lines in Markdown code boxes now wrap inside the box instead of running off the side.
- **The Markdown editing bar is centered.** Source, Split, and Preview now sit in the middle of the window, and the title shows "Edited" once when you have unsaved changes instead of showing "Editing" and "Edited" together.
- **Words a PDF cannot store return to their box, and other edits still save.** If a PDF cannot store words you typed into a text box or form field, they go back into their box and closing asks what to do while they are there; if you already opened another box or the pages changed meanwhile, Cove only tells you they were not saved. A note or text box that Cove cannot put into the PDF no longer stops the rest of your edits from saving.
- **Form fields stay closed while pages change.** While a redaction or another page change is running, a form field does not open, so an old answer can no longer come back.
- **Remove Location Info cleans more from photos.** Remove Location Info now also clears places a photo names in words or points to, as well as second copies of the notes in iPhone (HEIC) photos. If a HEIC photo's notes cannot be read, Cove says it could not remove the location instead of saying it did. Photos cleaned with 1.0.8 or earlier can still hold such a place, so open them in 1.0.8 and, if Remove Location Info is offered, use it before sharing them again.
- **Unsavable photo edits ask what to do on close.** If a photo edit cannot be saved when you close it, Cove now asks what you want to do instead of waiting without end.
- **Renaming a file keeps its earlier versions.** Earlier versions stay with the file when you rename it, and Cove never deletes versions it cannot list.
- **Dragging the Markdown scrollbar stays where you let go.** Dragging a Markdown page by its scrollbar no longer also grabs it with the Hand, so the page follows the scrollbar and stays in place instead of lagging and sliding back.
- **Crowded PDF form fields stay readable.** When a PDF form field has more boxes than can fit, Cove shows the answer as a normal line instead of letters lying on top of each other.
- **Bookmarks stay put while you work.** The bookmark name you are typing stays in place if another app updates the PDF, and your bookmarks list stays visible if the bookmarks file cannot be read for a moment.
- **Unsent Assistant pictures do not carry over.** If an Assistant question could not be sent, its picture is no longer attached to the next question you ask.
- **Updates found while quitting wait until next time.** If Cove finds an update while quitting, it offers the update the next time you open Cove instead of installing it without you seeing it.

**What you should do if you used Cove 1.0.0 (or earlier):**
- **Password-protected PDFs exported in Cove:** Export them again from the original with a password in Cove 1.0.8 and replace the old files (re-saving does not help, and sent copies stay weak, though passwords were never given away). Files locked by other apps are not affected.
- **Redacted PDFs you shared or kept:** Redact them again from the original and replace or re-share the old copies, because earlier versions could leave markup, form answers, screen-reader text, off-screen pages, letters beside a mark, or words in background patterns, see-through masks, or text shown only as blank space.
- **Any chosen pages taken from a private PDF:** If you exported, dragged, copied, or moved one or more pages from a PDF with private pages, make the copy again from the original and replace or re-share it; earlier versions could carry unseen images from other pages (exporting pages as pictures was not affected).
- **PDFs where you deleted private pages:** Delete those pages again from the original and replace or re-share the copy, because in some PDFs pictures from deleted pages could remain in the file (opening and saving in 1.0.8 does not clean an old copy).
- **Clean copies you shared or kept:** Make them again from the original, because earlier versions could still hold words from a removed note where nobody sees them.
- **Flattened copies:** Compare earlier copies with the original and export again if any picture, word, or answer is missing or wrong, or if hidden notes appeared.
- **Forms filled in or graded side by side in Split View:** Check those fields for missing or wrong entries.

The [changelog](CHANGELOG.md) lists everything else.

---

## What else is included

- **PDF markup & forms:** Pen, Circle Eraser (`E`), Stroke Eraser (`X`), Highlight/Underline/Strikethrough, sticky notes with sidebar folders, text boxes, shapes, signatures, redaction, interactive forms, and `File → Combine Files…`.
- **On-device OCR:** Uses Apple Vision to make scanned and rotated PDFs searchable and selectable without modifying the PDF on disk.
- **Folder photo browsing:** Views PNG, JPEG, HEIC, AVIF, GIF, TIFF, WebP, and camera RAW with Left/Right arrow navigation, two-step Crop, Rotate/Flip, Adjust Color, Resize, right-click undoable Sharpen, GPS metadata removal, and Version Revert.
- **Themes & Look Up:** Light and Dark modes (warm paper, macOS System Accent, or custom accent), middle-click / Force Click / `⌃⌘D` Dictionary Look Up, and reading-place memory stored outside your PDFs.

---

## Known Limitations

- **First launch:** [Approve Cove once in System Settings](#opening-cove-the-first-time).
- **Apple Silicon `.dmg` only:** Pre-built Mac releases target Apple Silicon (`arm64`); Intel Macs must build from source.
- **No in-place PDF body-text editing:** Cove annotates, redacts, fills forms, and manages pages, and PDF diagram sharpening is view-only unless you choose **Save Enhanced Copy…**.
- **No VoiceOver support yet:** Built with `iced`, which does not yet expose an accessibility tree to macOS VoiceOver.
- **Brief OS rename window:** Cove checks file identity before saving and again right before replacing the file, leaving only the narrow OS-level atomic rename window if another app replaces the file at the exact same instant.
- **Hardware testing in progress:** Middle-click Look Up, trackpad momentum filtering, and multi-display full-screen transitions are still being tested across mice and external displays.

---

## Changelog

See [`CHANGELOG.md`](CHANGELOG.md) for the full 1.0.8 release notes, or browse [GitHub Releases](https://github.com/AOE-234/cove/releases) for earlier versions.

---

## Funding Goal

Cove is free and open source. The only funding goal is **$99 for an Apple Developer ID so macOS stops blocking Cove on first launch**.

[Support the $99 Developer ID goal](https://ko-fi.com/aoe234)

Bug reports, sample PDFs that render poorly, and pull requests are welcome on [GitHub Issues](https://github.com/AOE-234/cove/issues). Please don’t include student files in a public issue or an email.

Suggestions, improvements, or feedback? Email Cove Support at [coveapp.support@gmail.com](mailto:coveapp.support@gmail.com).

---

## Build from Source

Requirements on macOS:
- Rust toolchain (stable; workspace `rust-version` is declared as `1.99` in `Cargo.toml`, tested with Rust `1.100.1`)
- Xcode Command Line Tools (`xcode-select --install`)
- For the test suite: `brew install qpdf poppler libheif pdftk-java`
- Use a folder path without spaces when running the disk image packaging script.

```bash
# Run the test suite
cargo test --workspace --locked --no-fail-fast

# Build a release binary
cargo build --release --locked -p prev

# Build a self-contained Apple Silicon Cove.app and .dmg
PREV_PRODUCTION=1 packaging/macos/bundle.sh --arch arm64 --dmg
```

Automatic updates are only enabled in the official download. The build commands above leave them off.

Internal crate names and the bundled executable name remain `prev`. Release builds store settings and version backups in `~/Library/Application Support/prev`; development builds use `~/Library/Application Support/prev-dev`.

---

## License and Credits

Cove is licensed under the **GNU Affero General Public License v3.0 or later** (`AGPL-3.0-or-later`; see [`LICENSE`](LICENSE)).

Cove is built on:
- **[prev](https://github.com/scrambletoolsllc/prev)** by **Scramble Tools LLC**: macOS-focused fork building on its document architecture, viewer core, and original SVG icons.
- **[MuPDF](https://mupdf.com)** by **Artifex Software**: PDF rendering, text extraction, and annotation engine (`AGPL-3.0-or-later`).
- **[iced](https://iced.rs)** and **[scramble-ui](https://github.com/scrambletools/scramble-ui)**: Rust GUI framework and component library.
- **Fonts & Icons:** [Roboto Flex](https://github.com/googlefonts/roboto-flex) (OFL-1.1), [Dancing Script](https://github.com/googlefonts/DancingScript) (OFL-1.1), and [Material Symbols Rounded](https://github.com/google/material-design-icons) (Apache-2.0). macOS toolbar icons are loaded dynamically from AppKit at runtime; see [`crates/prev-chrome/src/ui/reading_icons/PROVENANCE.txt`](crates/prev-chrome/src/ui/reading_icons/PROVENANCE.txt).

Full third-party notices and crate licenses are listed in [`docs/THIRD-PARTY.md`](docs/THIRD-PARTY.md).
