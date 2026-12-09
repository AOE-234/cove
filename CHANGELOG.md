# Changelog

All notable changes to **Cove** are listed here. Cove is built on [prev](https://github.com/scrambletoolsllc/prev) (v2.4.2) and [MuPDF](https://mupdf.com).

## 0.12.1 (2026-12-08)

*`v0.12.0` was tagged without a download after a test-timing failure in GitHub Actions; `0.12.1` is the first downloadable `0.12` release and includes all `0.12` changes.*

### Release & Distribution
- **GitHub Actions builds with signed provenance:** Release `.dmg` downloads are now built by GitHub from the tagged public source and ship with a `.sha256` checksum sidecar and a GitHub build-provenance attestation (`gh attestation verify Cove-0.12.1-arm64.dmg -R AOE-234/cove`). *(Earlier `v0.11.0` downloads were built locally.)*

### Reading, Zoom & Page Layout
- **Centred-then-pointer zoom:** When you pinch or use `⌘ + Scroll` on a PDF (or on a photo you are marking up), the page stays centred while it fits the reading area, then zooms smoothly around the pointer once it fills the width. Keyboard zoom (`⌘+` / `⌘−`) and zoom buttons still zoom around the centre, and photo and SVG windows still zoom into the point under the pointer.
- **PDF page centring:** With the sidebar open, PDF pages sit centred between the sidebar and the scroll bar's resting track. With the sidebar closed, pages match Apple Preview's placement—centred in the window with a slightly wider strip on the right for the scroll bar. In both layouts, pages never shift sideways when the scroll bar widens under the pointer.
- **Mixed-width PDF pages and Fit Width:** In a PDF with a few wider pages, the document opens at its usual page width instead of shrinking every page to the widest one; pages stay centred as you scroll, a wider page arrives centred too, and no sideways scroll bar appears while the pages on screen fit. In Continuous and Two Pages, Fit Width fits the page (or pair) in view when you press it, keeps that zoom while you scroll, and fits the page in view again if you resize the window or toggle the sidebar.

### Reading Bar, Full Screen & Markup
- **Window dragging across every format:** Drag any empty part of the top bar to move the window in PDF, Markdown, Photo, SVG, and the Start screen (fixing cases where dragging the top bar would not move the window).
- **Even spacing in every top bar:** The file name now sits with equal space on each side between the tools and Search in every format, in both windowed and full-screen views and at every width, with even padding around the hovered name plate.
- **Pointer stays visible over menus:** The pointer now stays visible over the **More (`⋯`)** menu and its submenus even when the Eraser or Laser Pointer is chosen, instead of disappearing.
- **Centred Mark up row:** The labelled Mark up tool row is now centred, with **More (`⋯`)** at the right edge.
- **Sticky Add Note:** Clicking **Add Note** keeps note-placement mode on until you turn it off, instead of switching back after one note.
- **Eraser highlight option:** Circle Eraser and Stroke Eraser can now erase text highlights when you turn on **Also erase highlights** in Eraser Options (off by default, so normal ink erasing leaves highlights alone). Partial highlight erasing preserves untouched highlight ends and restores cleanly on Undo.
- **Laser Pointer fixes and new icon:** Separate laser drags stay separate instead of connecting across the page, dragging with the Laser Pointer no longer selects text underneath, and the Laser Pointer uses a new pointer-pen-and-beam icon across the toolbars, the **More (`⋯`)** menu, and **Customize Toolbar**.
- **Scroll bar works with the Laser Pointer on:** You can point at and drag the scroll bar while the Laser Pointer is on—in PDFs (including both Split View panes and a zoomed page's bottom scroll bar), Markdown, photos, and SVGs. A press that starts on the scroll bar keeps the arrow pointer until you release and never draws a Laser dot or trail, even if the drag drifts off the bar.
- **Simpler Eraser and Markup menus:** Eraser Options now shows two flat rows with a check mark on the active eraser and one switch below a divider. In the Notes sidebar, **New Folder…** and **Delete All…** live inside a **Markup Actions** menu, and **Bookmarks** uses a matching **Bookmark Actions** menu with clearer labels (**Bookmark This Page**, **Remove Bookmark from This Page**).

### Search, Rename & Panels
- **Clearer Find status:** PDF search always shows `Searching…`, `No matches`, or `3 of 12` (even when the search box is narrow) and hides the next/previous arrows when nothing matches. While searching scanned pages, it now says which scanned page it is reading so progress is not mistaken for a match count.
- **Consistent Rename popover:** Clicking the file name in PDF, Markdown, Photo, or SVG now opens the same Rename card with the base name pre-selected, **Show in Finder** on the left, and a **Rename** button that waits until you edit the name.
- **Inspector and Assistant placement:** Both the PDF Inspector and the Assistant panel now open underneath the reading bar instead of pushing beside it, with compact headers and one-line folder paths. Photo and SVG menus now use the same Assistant icon as PDF and Markdown.
- **Share menu placement:** Clicking Share opens its menu directly below the Share button and keeps it inside the window.

### Markdown, Photos, SVGs & Start Screen
- **Markdown reading and outline fixes:** The contents sidebar shows real headings (trimmed only at the end, with the full heading on hover) instead of collapsing to `…`. Focused reading mode centres the text column on wide screens, long code lines scroll sideways instead of clipping, and inline math superscripts like `mol⁻¹` and `ΔG°′` render raised rather than as caret text.
- **Markdown toolbar icons:** The arrow and hand buttons in the Markdown bar are no longer squashed.
- **Start screen & SVG thumbnails:** SVG files now show real thumbnails on the Start screen (labelled `SVG` under the Photos filter), opening a file from Start keeps your window size and position, and **Start Screen** sits at the top of every More menu and in the File menu so you can jump back in one click.
- **Reopening a picture:** Reopening a picture that is already open (from Finder, **Open File**, or **Recent Files**) now shows that picture instead of another picture from the same folder. A picture put back from the Trash also reopens properly.
- **Photo & SVG safety fixes:** Dragging a picture into Downloads can never overwrite an existing file with the same name. Opening Markup on a very large photo shows `Preparing photo…` until ready. Exporting an SVG with light marks on a transparent background preserves transparency instead of baking in the dark viewer backdrop.

### Visual Polish & Settings
- **Warm-coral scroll bar:** A slim warm-coral scroll bar rests on a faint rail and widens to 9 pt when you point at it while keeping the same colour, in PDF and Markdown views as well as the sidebar and Markdown contents.
- **Consistent tooltips and typography:** Unified tooltip spacing, warm dark-mode tooltips across all views (including sidebar tabs), and matched text sizes across popovers, Share rows, and photo filmstrip names.
- **Settings fixes:** Dark-mode Soft Stone paper-tone labels stay legible, language dropdowns show clear borders, long storage paths truncate in the middle instead of mid-letter, disabled permission switches dim when Outside Control is off, and confusing phrasing in Share and preview settings was rewritten.

### Tests
- **Reliable test timing:** Markup save, full-screen selection, and reading-bar rendering tests now wait for in-flight window updates and page renders before asserting, so `cargo test` passes reliably on slower machines. How Cove saves and renders did not change.
- **Isolated test folders:** `cargo test` runs keep settings, saved versions, signatures, bookmarks, recent files, and caches in a temporary folder of their own, and fail immediately if a test tries to touch `~/Library/Application Support/prev` or `prev-dev`. Normal app builds are unchanged.

For earlier versions, see [GitHub Releases](https://github.com/AOE-234/cove/releases).
