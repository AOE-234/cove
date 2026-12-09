# Changelog

All notable changes to **Cove** are listed here. Cove is built on [prev](https://github.com/scrambletoolsllc/prev) (v2.4.2) and [MuPDF](https://mupdf.com).

## 0.12.0 (2026-12-08)

### Release & Distribution
- **GitHub Actions builds with signed provenance:** Release `.dmg` downloads are now built by GitHub from the tagged public source and ship with a `.sha256` checksum sidecar and a GitHub build-provenance attestation (`gh attestation verify Cove-0.12.0-arm64.dmg -R AOE-234/cove`). *(Earlier `v0.11.0` downloads were built locally.)*

### Reading Bar, Full Screen & Markup
- **Window dragging across every format:** Drag any empty part of the top bar to move the window in PDF, Markdown, Photo, SVG, and the Start screen (fixing cases where dragging the top bar would not move the window).
- **Even spacing in every top bar:** The file name now sits with equal space on each side between the tools and Search in every format, in both windowed and full-screen views and at every width, with even padding around the hovered name plate.
- **Pointer stays visible over menus:** The pointer now stays visible over the **More (`⋯`)** menu and its submenus even when the Eraser or Laser Pointer is chosen, instead of disappearing.
- **Centred Mark up row:** The labelled Mark up tool row is now centred, with **More (`⋯`)** at the right edge.
- **Sticky Add Note:** Clicking **Add Note** keeps note-placement mode on until you turn it off, instead of switching back after one note.
- **Eraser highlight option:** Circle Eraser and Stroke Eraser can now erase text highlights when you turn on **Also erase highlights** in Eraser Options (off by default, so normal ink erasing leaves highlights alone). Partial highlight erasing preserves untouched highlight ends and restores cleanly on Undo.
- **Cleaner Laser Pointer behaviour:** Separate laser drags stay separate instead of connecting across the page, and dragging with the Laser Pointer no longer selects text underneath.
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
- **Warm-coral scroll bar:** A slim warm-coral scroll bar rests on a faint rail and grows to a wider 9 pt bar when you point at it, with the same look shared by the sidebar and Markdown contents.
- **Consistent tooltips and typography:** Unified tooltip spacing, warm dark-mode tooltips across all views (including sidebar tabs), and matched text sizes across popovers, Share rows, and photo filmstrip names.
- **Settings fixes:** Dark-mode Soft Stone paper-tone labels stay legible, language dropdowns show clear borders, long storage paths truncate in the middle instead of mid-letter, disabled permission switches dim when Outside Control is off, and confusing phrasing in Share and preview settings was rewritten.

### Known issues
- The scroll bar cannot be dragged while the Laser Pointer is on. To work around this, turn the Laser off or scroll with the trackpad.
- The scroll bar's colour is still being fine-tuned, and a warmer shade will come in the next version.

For earlier versions, see [GitHub Releases](https://github.com/AOE-234/cove/releases).
