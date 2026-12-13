# Changelog

All notable changes to **Cove** are listed here. Cove is built on [prev](https://github.com/scrambletoolsllc/prev) (v2.4.2) and [MuPDF](https://mupdf.com).

## 0.14.0 (2026-12-12)

### Custom Keyboard Shortcuts
- **Customize 105 actions in Settings ▸ Shortcuts.** Assign custom single-letter or `⌘` shortcuts across Markup & Grading Tools, Reading & Navigation, View & Split View, and Document & Window. Filter actions by name, click any chip to record a binding, catch conflicts before saving, reset individual rows, or click **Restore All Defaults**.
- **Safe single-letter bindings and live menu updates.** Bare letters stay out of global Mac menu shortcuts so they never interrupt typing in PDF forms, sticky notes, or search fields. Tooltips and Mac menus update live as soon as you change a shortcut.

### 4× PDF Diagram Sharpening & Photo Sharpen
- **Sharpen blurry PDF images at up to 4× resolution on right-click.** Right-click any blurry embedded PDF diagram or figure (including faint transparent diagrams, clicking anywhere inside the figure's bounds) and choose **Sharpen Image** or **Sharpen More** to sharpen color and alpha masks separately at up to 4× resolution without touching the original file. Revert in one click with **Restore Original Image** (or **Clear All Sharpened Images**).
- **Save Enhanced Copy…** Write sharpened figures into a validated new PDF copy that preserves text, links, forms, annotations, bookmarks, and shared-image isolation.
- **Undoable Photo Sharpen.** Right-clicking a photo adds an undoable sharpness step, and undoing back to the saved state leaves the original file untouched on close.

### Contextual Search Results Sidebar
- **Scan all matches by page.** Default `⌘F` stays compact and fast. Click the match count or press `⇧⌘F` (**Edit ▸ Find ▸ Show All Results**) to open a contextual results sidebar grouped by page, starting at your current reading page.
- **Clearer hits and sidebar memory.** Matched phrases appear in bold, OCR hits from scanned pages display a `"From scan"` tag, clicking a result jumps directly to that location, and closing search restores your previous sidebar automatically.
- **Slideshow shortcut.** Slideshow moves to `⌥⌘P` (preserving any custom shortcut you already configured).

### Simpler Split View & Independent Linked Scroll Speeds
- **Non-invasive Split View layout.** **Side by Side** and **Top & Bottom** sit cleanly in the Split View menu, and dragging a file, tab, or window to the side produces the exact same clean layout with no extra secondary top bar and only a quiet corner close button.
- **Keeps your reading position.** Turning on Split View (`⌘\`) keeps your first document right where you were reading (never jumping back to page 1) and opens a clean blank `+` second pane. Click `+` to choose **Open Tabs**, **This Document Again** (starting right on your current page), **Recent Files**, or **Open File…**, or drop a Finder file, another Cove window, a tab pill, or a dragged filename straight into the pane.
- **Linked scrolling with independent pane speeds.** Choose **Same Distance** or **Keep Pages Aligned**, and set each pane's own scroll speed independently from `0.5×` to `2×` (for example, scrolling a long reference at `1.5×` while shorter notes move at `0.5×`).
- **Reliable Pages sidebar dragging and snappier drag feedback.** Dragging a PDF or tab onto the Pages thumbnail sidebar gives steady insertion-line feedback, smooth edge auto-scroll, and exact page placement, alongside faster window and tab drag animations and the **Add to This PDF** and **Open in New Tab** window-onto-window drop cards.

### Consistent Sideways Menus, Hover Help, Settings & Reading Controls
- **Consistent sideways `⋯` submenus and unified Mac Menu Bar.** Every submenu in the `⋯` More menu opens sideways consistently to the left, keeping the top-level menu calm and compact. PDF, Markdown, and Photo share one predictable layout for **Page Layout**, **Paper**, **Split View**, **Reading Locks**, and format-specific tools.
- **Delayed hover help.** Hovering slightly longer (~700 ms) over menu options shows a brief plain-English explanation card without crowding the menu.
- **Reorganized Settings.** Settings is now grouped into **General · Reading · Appearance · Shortcuts · Assistant · Storage**.
- **Scroll Speed, PDF Page Margins, and Reading Locks.** Choose **Scroll Speed** (`Slow`, `Normal`, or `Fast`) and **PDF Page Margins** (`Edge to Edge`, `Small`, or `Wide`). Per-document **Reading Locks** (`Lock Zoom`, `Lock Horizontal Scroll`, and `Lock Vertical Scroll`) show a quick-unlock badge and a brief notice when a locked gesture is blocked.

### Paper Modes, Session Recovery & Markup Favorites
- **Night and Hearth PDF paper.** Read PDFs on **Night** or **Hearth** paper without changing the underlying file, with legible dark chart captions and links.
- **Reopen Closed Tabs & window restoration.** Press `⇧⌘T` to reopen closed tabs, and optionally restore open windows after a clean quit.
- **Shared toolbar layouts and named markup favorites.** Save shared toolbar layouts and reusable named markup favorites.

### Live Pen Drawing, Laser Pointer, Reading History & Polish
- **Smoother live pen drawing.** Pen strokes draw smoothly with low latency and clip cleanly at the page edge in real time while drawing.
- **Smooth Laser gravity and Edge Bounce toggle.** Gentle bottom-edge exits settle calmly, fast bounces roll smoothly to rest, and **Edge Bounce** can be toggled off in Laser Options or **Settings ▸ Reading** (respecting macOS Reduce Motion).
- **Split View pointer fix.** With the Laser Pointer active in Split View, the macOS pointer stays hidden over both PDF panes while staying visible over scrollbars, pane dividers, badges, and menus.
- **Reading history, Start screen, and faster jumps.** Back and Forward remember exact reading positions (with Back returning to the beginning when history runs out). Hovering shortened filenames reveals the full name, Start shows cleaner previews and distinguishing folder names on matching tabs, and rapid navigation and Find are faster with fewer blank pages during quick jumps.

## 0.13.2 (2026-12-11)

This is the first downloadable 0.13 release. The 0.13.0 and 0.13.1 builds stopped during testing. This update installs the missing PDF test tool on GitHub and waits for drag events in the window tests. It includes all the changes below.

### Tabs & Window Dragging
- **Reorder tabs and open new windows.** Drag a tab along the bar to move it. Pull it away to open a new window. A preview under the pointer shows where it will land.
- **Join windows.** Drag a tab or a whole window onto a compatible tab bar. A gap shows where the tabs will go. PDF windows group together, while Markdown, photos and SVGs share a separate group. Drop a single eligible PDF onto another PDF’s page to choose **Add to This PDF** or **Open in New Tab**. A saved photo offers only **Add to This PDF**.
- **Merge All Windows.** Choose **Window → Merge All Windows** to gather compatible windows into tabs and keep the active window in front.
- **Smoother dragging.** Cove redraws the windows involved in a drag and stacks the drop targets in narrow windows. Hidden windows no longer catch drops.

### Smarter Find & Readable Highlights
- **Start on the current page.** A new PDF search checks the page you’re reading, then looks ahead. If it finds nothing there, it goes back to the nearest earlier page with a match.
- **Find more of the text you can see.** Find filters out more hidden text and handles words split across lines. When embedded fonts are unreadable, Cove uses macOS text recognition in the background. A `+` beside the count means the search is still running.
- **Spot the current match.** A coral highlight with an outer ring marks the current result. Other matches appear in honey yellow. Tighter highlights reduce overlap with nearby letters.
- **Step through matches.** PDF and Markdown search bars make room for Previous and Next arrows alongside longer match counts. In narrow windows the search panel opens below the tabs.

### Diagram Text Selection
- **Select diagram labels.** Small movements above or below a label are less likely to jump to another part of the figure. Cove groups nearby lines in callouts and follows the angle of slanted labels, including in Slideshow.

### Safer PDF Saving, Forms, Undo & Trash
- **Saving PDFs.** Cove rewrites unsigned PDFs to remove earlier versions of edited notes, grades and deleted marks from the saved file. Cove appends ordinary edits to digitally signed PDFs when possible. Removing pages, applying redactions or saving a file that requires a full rewrite can invalidate digital signatures.
- **Forms and Undo.** Undo restores the data needed for the item or page you bring back. Combining pages gives duplicate form fields separate names so they can keep different values. Cove also handles missing entries in iPad PDFs and form field lists.
- **Move to Trash.** Move files to the Trash directly from the Start screen or **File → Move to Trash**, with a confirmation prompt (cancellable with `Escape`), automatic saving of pending edits before moving, a clear warning on unsaved photo markup, and protection against deleting a file another app replaced.
- **Locked files.** If Finder has locked a PDF, Cove suggests exporting a copy to keep your edits. For photos and Markdown files, Cove asks you to unlock the file in Finder and save again. Saving one photo leaves any warnings for other photos in place.

### Layout, Dialogs, Start Screen & Polish
- **Tight Fit Width and wide-window zoom buttons.** **Fit Width** uses tight 4 pt margins with balanced centering between the sidebar (or window edge) and the scroll bar's resting track, whether the sidebar is open or closed. Wide windows display **Zoom Out** and **Zoom In** (or Markdown text-size controls) right before the file name with equal spacing across every format.
- **Improved dialogs.** The save-failure close prompt and **Export Options** sheet now sit cleanly below the 54 pt top bar with even margins, centered alert text, and full-height single-line pill buttons down to Cove's smallest window size.
- **Start and everyday fixes.** Recent files load when Start opens. Selected rows have clearer outlines, and `Escape` dismisses the Clear Recents prompt. In Markdown, Save is available when edits are pending and no save is running. Undo and Redo follow the edit history.

## 0.12.1 (2026-12-08)

*`v0.12.0` was tagged without a download after a test-timing failure in GitHub Actions; `0.12.1` is the first downloadable `0.12` release and includes all `0.12` changes.*

### Release & Distribution
- **GitHub Actions builds with signed provenance:** Release `.dmg` downloads are now built by GitHub from the tagged public source and ship with a `.sha256` checksum sidecar and a GitHub build-provenance attestation (`gh attestation verify Cove-0.12.1-arm64.dmg -R AOE-234/cove`). *(Earlier `v0.11.0` downloads were built locally.)*

### Reading, Zoom & Page Layout
- **Centred-then-pointer zoom:** When you pinch or use `⌘ + Scroll` on a PDF (or on a photo you are marking up), the page stays centred while it fits the reading area, then zooms smoothly around the pointer once it fills the width. Keyboard zoom (`⌘+` / `⌘−`) and zoom buttons still zoom around the centre, and photo and SVG windows still zoom into the point under the pointer.
- **PDF page centring:** With the sidebar open, PDF pages sit centred between the sidebar and the scroll bar's resting track. With the sidebar closed, pages match Apple Preview's placement, centred in the window with a slightly wider strip on the right for the scroll bar. In both layouts, pages never shift sideways when the scroll bar widens under the pointer.
- **Mixed-width PDF pages and Fit Width:** In a PDF with a few wider pages, the document opens at its usual page width instead of shrinking every page to the widest one; pages stay centred as you scroll, a wider page arrives centred too, and no sideways scroll bar appears while the pages on screen fit. In Continuous and Two Pages, Fit Width fits the page (or pair) in view when you press it, keeps that zoom while you scroll, and fits the page in view again if you resize the window or toggle the sidebar.

### Reading Bar, Full Screen & Markup
- **Window dragging across every format:** Drag any empty part of the top bar to move the window in PDF, Markdown, Photo, SVG, and the Start screen (fixing cases where dragging the top bar would not move the window).
- **Even spacing in every top bar:** The file name now sits with equal space on each side between the tools and Search in every format, in both windowed and full-screen views and at every width, with even padding around the hovered name plate.
- **Pointer stays visible over menus:** The pointer now stays visible over the **More (`⋯`)** menu and its submenus even when the Eraser or Laser Pointer is chosen, instead of disappearing.
- **Centred Mark up row:** The labelled Mark up tool row is now centred, with **More (`⋯`)** at the right edge.
- **Sticky Add Note:** Clicking **Add Note** keeps note-placement mode on until you turn it off, instead of switching back after one note.
- **Eraser highlight option:** Circle Eraser and Stroke Eraser can now erase text highlights when you turn on **Also erase highlights** in Eraser Options (off by default, so normal ink erasing leaves highlights alone). Partial highlight erasing preserves untouched highlight ends and restores cleanly on Undo.
- **Laser Pointer fixes and new icon:** Separate laser drags stay separate instead of connecting across the page, dragging with the Laser Pointer no longer selects text underneath, and the Laser Pointer uses a new pointer-pen-and-beam icon across the toolbars, the **More (`⋯`)** menu, and **Customize Toolbar**.
- **Scroll bar works with the Laser Pointer on:** You can point at and drag the scroll bar while the Laser Pointer is on in PDFs (including both Split View panes and a zoomed page's bottom scroll bar), Markdown, photos, and SVGs. A press that starts on the scroll bar keeps the arrow pointer until you release and never draws a Laser dot or trail, even if the drag drifts off the bar.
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
