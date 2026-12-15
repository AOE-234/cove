# prev's interface text in English, the source for every other language.
#
# Each line is `key = text`. Keys stay the same in every language; only the
# text after `=` is translated. `{ $name }` is a value prev fills in, such
# as a page number or a file name; keep it, and move it where the
# language needs it. Plural and other variants use Fluent's selectors:
# https://projectfluent.org/fluent/guide/selectors.html
#
# Sections follow the parts of the interface. Keys shared by several
# parts are under "Common".

## Language

# This language's name in itself, as the Settings language list shows it,
# such as English, Deutsch or עברית.
language-name = English (US)

## Common

common-cancel = Cancel
common-close = Close
common-save = Save

## Settings

settings-title = Settings
settings-appearance = Appearance
settings-colors = Colors
settings-windows = Windows
# The button that makes prev the system's default app. It changes the
# system's setting, not prev's.
settings-default-app = Default app
settings-default-app-label = Open files with Cove
settings-default-app-note = Make Cove the app that opens PDFs, images, SVG drawings and Markdown files.
settings-default-app-note-windows = Windows lets you choose default apps only in its own Settings. This opens Cove's page there.
settings-default-app-note-macos = macOS asks you to confirm each type: PDF, PNG, JPEG, HEIC, GIF, TIFF, WebP and AVIF.
# $set of the $total file types the button covers open with Cove.
settings-default-app-status = { $set } of { $total } file types open with Cove.
settings-default-app-button = Make Default
settings-default-app-button-windows = Open Settings
settings-default-app-no-entry = Cove's desktop entry is not installed, so the system cannot open files with it. Install Cove from a package or with scripts/install.sh.
settings-default-app-no-bundle = Open Cove from its Mac app bundle to make it the default.
settings-default-app-failed = Could not make Cove the default: { $error }
settings-storage = Storage
# The version at the foot of Settings.
settings-version = Cove { $version } ({ $build })
settings-version-development = Cove { $version } (dev build, { $build })

## Markup toolbar

markup-tool-select = Select
markup-tool-area = Rectangular selection
markup-tool-sketch = Sketch
markup-tool-draw = Draw
markup-tool-eraser = Eraser
markup-tool-shapes = Shapes
markup-tool-text-box = Text box
# The button that opens the menu of highlight, underline and strikethrough.
markup-tool-highlight = Highlight
markup-tool-note = Note
# Opens the menu of saved signatures (a verb).
markup-tool-sign = Sign
# A verb: the tool that marks areas to black out.
markup-tool-redact = Redact
# A short button next to the Redact tool; its tooltip is markup-apply-redactions.
markup-apply = Apply
markup-apply-redactions = Apply redactions
markup-shape-style = Shape style
markup-border-color = Border color
markup-fill-color = Fill color
markup-text-style = Text style
markup-text-bold = Bold
markup-text-italic = Italic
markup-text-box-color = Box color
markup-delete = Delete
markup-undo = Undo
markup-redo = Redo

## Markup menus

markup-shape-rectangle = Rectangle
markup-shape-rounded-rectangle = Rounded Rectangle
markup-shape-oval = Oval
markup-shape-line = Line
markup-shape-arrow = Arrow
markup-shape-star = Star
markup-shape-polygon = Polygon
markup-shape-speech-bubble = Speech Bubble
# A shape that magnifies the part of the page under it.
markup-shape-loupe = Loupe
# A shape that darkens the page around it.
markup-shape-mask = Mask
# Ways to mark text; also shown in the notes sidebar for marks without text.
markup-style-highlight = Highlight
markup-style-underline = Underline
markup-style-strikethrough = Strikethrough
markup-style-squiggly = Squiggly
# Menu section headings.
markup-menu-color = Color
markup-menu-font = Font
markup-menu-size = Size
markup-menu-alignment = Alignment
# A line thickness; $width is a number of points (1/72 inch).
markup-line-width = { $width } pt
markup-dashed = Dashed

## Notes

# The heading of a note being edited, when it has no author, and the
# notes sidebar's name for an empty note.
markup-kind-note = Note
markup-kind-text-box = Text Box
markup-kind-stamp = Stamp
markup-kind-redaction = Redaction
markup-kind-shape = Shape
# Tooltips on a note being edited.
markup-note-delete = Delete note
markup-note-done = Done
markup-note-placeholder = Add a note…
markup-note-save-hint = ⌘↩ to save
markup-notes-empty = No highlights or notes
markup-notes-empty-hint = Highlights, notes and text boxes appear here.
# Above each entry in the notes sidebar; $page is the page's label, such as 3 or iv.
markup-notes-page = Page { $page }

## Markup errors

# $error is one of the lowercase reasons below, or a technical message.
markup-change-failed = Could not change the document: { $error }
markup-copy-area-failed = Could not copy the area: { $error }
# $page is the page's number or label as the window shows it.
pdf-copy-text-failed = Could not read the text of page { $page }, so nothing was copied
# Reasons placed in the messages above and in drag-area-failed.
markup-document-closed = the document closed
markup-render-area-failed = could not render the area
markup-copy-stopped = copying stopped

## Signatures

signature-menu-empty = No signatures yet.
signature-delete = Delete signature
signature-create = Create Signature…
signature-dialog-title = Create Signature
# Tabs of the Create Signature dialog: ways to make a signature.
signature-tab-draw = Draw
signature-tab-type = Type
signature-tab-image = Image
signature-draw-hint = Sign with your mouse, pen or touchpad on the line.
# The placeholder of the field where a signature is typed, and its preview.
signature-your-name = Your name
signature-image-hint = Choose a photo or scan of your signature on white paper.
signature-choose-image = Choose Image…
# Placeholder of the field naming the signature in the library.
signature-description = Description, such as Full name or Initials
# Clears the drawing, typed name or image.
signature-clear = Clear
# The color the signature is drawn or typed in.
signature-ink = Ink
# The pen's width, for drawing.
signature-thickness = Thickness
signature-sign-first = Sign first, then save.
# The name a signature gets when the user gives none; $number counts up from 1.
signature-default-name = Signature { $number }
# $error is one of the lowercase reasons below, or a technical message.
signature-change-failed = Could not change signatures: { $error }
# Reasons shown in the dialog or placed in signature-change-failed. HOME is
# the name of a setting and stays as it is.
signature-no-data-folder = no data folder: HOME is not set
signature-removing-stopped = removing stopped
signature-saving-stopped = saving stopped
signature-reading-stopped = reading stopped
signature-not-an-image = that file is not an image Cove can read
signature-no-frames = the image has no frames
signature-not-found = no signature found in the image

## Dragging

drag-pages-need-document = Pages can be dropped on a document.
drag-image-unsupported = Cove can't open this image.
# $error is a lowercase reason or a technical message.
drag-area-failed = Could not drag the area: { $error }
drag-pages-failed = Could not drag the pages: { $error }
drag-start-failed = Could not start dragging.
# File names for pages dragged out to a file manager; ".pdf" is added
# after them. $name is the document's file name without its extension;
# $page, $first and $last are page labels, such as 3 or iv.
drag-file-pages = Pages
drag-file-one-page = { $name } page { $page }
drag-file-page-range = { $name } pages { $first }-{ $last }
drag-file-page-list = { $name } pages { $labels }
drag-file-page-count = { $name } ({ $count } pages)
# File name, before ".png", for an image annotation dragged to an image
# window's sidebar and saved in Downloads.
drag-file-image = Image
# Asked when PDF files are dropped on a document's page. $name is a
# file name; $count is 2 or more.

## PDF window

pdf-opening = Opening…
pdf-open-failed = Cove can't open this document
pdf-no-pages = The document has no pages.
# Shown after "Could not save:" and similar when the window closed first.
pdf-document-closed = the document closed
pdf-keep-original-failed = could not keep the original version: { $error }
pdf-save-failed = Could not save: { $error }
# A save failed inside the PDF library (wish 197): its own words go to the log, not here.
pdf-save-failed-internal = Could not save this file because of an internal problem with the PDF. Your changes are still in this window — export a copy to keep them.
# A save failed because the file is locked in Finder (wish 197). The window writes nothing more after a failed save, so this does not ask to unlock it.
pdf-save-failed-locked = Could not save this file because it is locked in Finder. Your changes are still in this window — export a copy to keep them.
pdf-save-unwritten = Some changes could not be saved to this file. To keep them, export a copy.
pdf-unsaved-title = Close without saving your changes?
pdf-unsaved-failed = Cove could not save your latest changes to this file. Export a copy to keep them, or close without them.
pdf-unsaved-discard = Close Without Saving
pdf-unsaved-export = Export a Copy…
pdf-save-stopped = Cove could not save your latest changes to this file and will not try again, as that could damage it. They are still in this window: export a copy to keep them.
image-unsaved-failed = Cove could not save your latest changes to this image. Export a copy to keep them, or close without them.
pdf-nothing-to-paste = There is nothing to paste.
# Shown after an error prefix when pasting was interrupted.
pdf-pasting-stopped = pasting stopped
pdf-file-dialog-failed = Could not show the file dialog: { $error }
pdf-bookmarks-no-home = Bookmarks cannot be saved: HOME is not set
pdf-bookmarks-save-failed = Could not save bookmarks: { $error }
# Title of a bookmark on a page outside any table of contents entry;
# $page is the page's label, usually its number.
pdf-bookmark-page = Page { $page }

# Password prompt. $name is the file name.
pdf-password-protected = “{ $name }” is password protected
pdf-password = Password
pdf-password-wrong = Incorrect password. Try again.
# Button that opens a locked document.
pdf-unlock = Unlock

# Toolbar tooltips and labels.
pdf-sidebar = Sidebar
# After the page number box: "3 of 12". $count is the number of pages.
pdf-page-of = of { $count }
pdf-zoom-out = Zoom out
pdf-zoom-in = Zoom in
# The zoom level, such as 150%.
pdf-zoom-percent = { $percent }%
pdf-fit-page = Fit page
reading-fit-page = Fit Page
pdf-fit-width = Fit width
pdf-actual-size = Actual size
pdf-view-continuous = Continuous scroll
pdf-view-single-page = Single page
pdf-view-two-pages = Two Pages
pdf-undo = Undo
pdf-redo = Redo
pdf-rotate-left = Rotate Left
pdf-rotate-right = Rotate right
pdf-inspector = Inspector
pdf-markup = Markup
# Tooltip of the button whose menu exports or prints the document.
pdf-export = Export
pdf-settings = Settings

# Search field.
pdf-search = Search
pdf-search-not-found = Not found
pdf-searching = Searching…
# While scanned pages are read for Find: which page, of how many scanned pages.
pdf-searching-page = Searching page { $page } of { $pages }…
# The match shown, of all matches found.
pdf-search-match = { $current } of { $total }
# The same while the search goes on, so more matches may come.
pdf-search-match-more = { $current } of { $total }+

# Inspector: section headings.
pdf-inspector-file = File
pdf-inspector-document = Document
pdf-inspector-pages = Pages
# Inspector: fact labels and values.
pdf-inspector-title = Title
pdf-inspector-author = Author
pdf-inspector-subject = Subject
pdf-inspector-keywords = Keywords
pdf-inspector-created = Created
pdf-inspector-modified = Modified
pdf-inspector-application = Application
pdf-inspector-producer = PDF producer
pdf-inspector-version = Version
pdf-inspector-security = Security
pdf-inspector-not-encrypted = Not encrypted
# $method is the encryption method, such as AES-256.
pdf-inspector-encrypted = Encrypted ({ $method })
pdf-inspector-page-count = { $count ->
    [one] { $count } page
   *[other] { $count } pages
}
pdf-inspector-page-size = Page size
# The current page's size in millimetres and inches.
pdf-inspector-page-size-value = { $width_mm } × { $height_mm } mm ({ $width_in } × { $height_in } in)
pdf-loading = Loading…

# Sidebar tabs and lists.
pdf-tab-pages = Pages
pdf-tab-contents = Contents
pdf-tab-notes = Highlights and notes
pdf-tab-bookmarks = Bookmarks
pdf-no-outline = No table of contents
pdf-no-outline-detail = This document has no outline.
pdf-no-bookmarks = No bookmarks
# $keys is the shortcut as the platform writes it, such as Ctrl+D.
pdf-no-bookmarks-detail = Press { $keys } to bookmark a page.
# When no shortcut is set for bookmarking.
pdf-no-bookmarks-detail-unbound = Bookmarked pages show here.
pdf-bookmark-page-badge = p. { $page }
pdf-rename-bookmark = Rename bookmark
reading-bookmarked = Remove Bookmark
reading-remove-bookmark = Remove bookmark
pdf-remove-bookmark = Remove bookmark

## Page editing

# Tooltip of the Pages menu button.
pages-menu = Pages
pages-insert-blank = Insert Blank Page
pages-insert-file = Insert from File…
pages-copy = { $count ->
    [one] Copy Page
   *[other] Copy Pages
}
# $count is the number of pages copied earlier.
pages-paste = { $count ->
    [one] Paste Page
   *[other] Paste { $count } Pages
}
pages-crop = Crop to Selection
pages-select-all = Select All Pages
pages-delete = { $count ->
    [one] Delete Page
   *[other] Delete Pages
}
pages-apply-redactions = Apply Redactions…
pages-no-copied = There are no copied pages to paste.
pages-copied = { $count ->
    [one] Copied { $count } page.
   *[other] Copied { $count } pages.
}
pages-copy-failed = Could not copy the pages: { $error }
# Shown after an error prefix when reading files was interrupted.
pages-reading-stopped = reading stopped
# Shown after a file name when an image dropped among the pages could
# not be read.
pages-image-unreadable = not an image Cove can read
pages-read-failed = Could not read the file: { $error }
pages-insert-cancelled = Page insertion was cancelled because the document's pages changed.
pages-insert-busy = Wait for the current page change to finish before dropping more pages.
pages-at-least-one = A document needs at least one page.
pages-crop-needs-area = Choose an area with the rectangular selection tool first.
pages-change-failed = Could not change the pages: { $error }
pages-no-redactions = There were no redactions to apply.
pages-redactions-applied = { $count ->
    [one] Applied { $count } redaction.
   *[other] Applied { $count } redactions.
}
pages-forget-versions-failed = Could not delete earlier versions: { $error }
pages-redact-title = Apply redactions?
pages-redact-body = { $count ->
    [one] Text, images and drawings under the mark are removed from the document for good, and the marks become black boxes. This can't be undone, and the earlier versions of this file that Cove keeps are deleted.
   *[other] Text, images and drawings under the { $count } marks are removed from the document for good, and the marks become black boxes. This can't be undone, and the earlier versions of this file that Cove keeps are deleted.
}
# Button that applies redactions.
pages-redact-apply = Apply

## PDF export

# Heading of the export dialog and title of its file dialog.
pages-export-title = Export
pages-export-format = Format
pages-export-reduce = Reduce file size (images at 150 dpi)
pages-export-flatten = Flatten annotations and form fields
pages-export-flatten-detail = Markup and filled-in fields become part of the pages and can no longer be edited. Redaction marks not yet applied are left out.
pages-export-encrypt = Encrypt with a password
pages-export-password = Password
pages-export-verify-password = Verify password
pages-export-resolution = Resolution
pages-export-dpi = { $dpi } dpi
pages-export-quality = Quality
# JPEG quality choices.
pages-export-quality-low = Low
pages-export-quality-medium = Medium
pages-export-quality-high = High
pages-export-quality-best = Best
pages-export-one-file = All pages go into one file.
pages-export-file-per-page = Each page is saved as its own file, numbered after the name you choose.
pages-export-selected-only = { $count ->
    [one] Only the selected page
   *[other] Only the { $count } selected pages
}
# Button that opens the file dialog to choose where to export.
pages-export-choose = Export…
pages-export-no-password = Enter a password.
pages-export-password-mismatch = The passwords don't match.
# Suggested file name for a whole document exported as PDF; the
# extension is added after it.
pages-export-file-name = { $name } (exported)
# Suggested file name when the document's own name is unknown.
pages-export-untitled = document
pages-export-same-file = Export to a new file; this document saves itself.
pages-export-exporting = Exporting “{ $name }”…
pages-export-done = Exported “{ $name }”.
pages-export-done-images = Exported { $count } images.
pages-export-failed = Could not export: { $error }
# Shown after "Could not export:" when exporting was interrupted.
pages-export-stopped = exporting stopped

## Start window

# Under the app name in a window with no file open.
app-start-open = Open…
# The heading over the start window's recent files.
# Opens the full list of recent files, in the start window.
# The title of the start window's full list of recent files.
# The placeholder of that list's search field.
# Shown when no recent file matches the search.
app-preview-stale = This file changed after its preview was made. Click it again to open it as it is now.
app-changed-while-opening = This file or its folder changed while it was opening, so it may not match the preview you clicked. Check that it is the file you meant.
app-still-saving = This window is still saving its changes, so it stayed open. Try again in a moment.
app-share-still-saving = This file is still being saved, so it was not shared. Try again in a moment.
# A window title in a development build; $title is the usual title.
app-title-dev = { $title } (dev)
# $kind is one of the app-kind- names below.
app-viewer-missing = { $kind }: this viewer is not built yet.
app-cannot-open = Cove can't open this kind of file.
app-cannot-read = Cove can't read this file: { $error }
app-kind-pdf = PDF document
# $format is an image format's name, such as Png or Jpeg.
app-kind-image = { $format } image
app-kind-svg = SVG drawing
app-kind-markdown = Markdown document
app-file-dialog-failed = Could not show the file dialog: { $error }

## Actions

# Names of actions, shown beside their keyboard shortcuts.
action-open = Open
action-settings = Settings

## Toolbar

app-toolbar-keep-shown = Keep the toolbar shown
app-toolbar-auto-hide = Hide the toolbar when the pointer leaves
# The button that shows the toolbar's hidden tools.
app-toolbar-more = More

## File facts

# Labels in a file's inspector.
app-fact-name = Name
app-fact-folder = Folder
app-fact-size = Size
app-fact-modified = Modified
# File sizes; $size is a number such as 1.5 or 73.
app-size-bytes = { $count } bytes
app-size-kb = { $size } KB
app-size-mb = { $size } MB
app-size-gb = { $size } GB
app-size-tb = { $size } TB

## Links and clipboard

app-link-invalid = Invalid link { $uri }: { $error }
app-link-open-failed = Could not open { $uri }: { $error }
# Shown after a message such as "Could not paste"; wl-clipboard is a program's name.
app-paste-needs-wl-clipboard = install wl-clipboard to paste images
app-copy-needs-wl-clipboard = install wl-clipboard to copy images
app-copy-no-pixels = the area has no pixels
# wl-copy is a program's name.
app-copy-no-input = wl-copy has no input
app-copy-failed = wl-copy failed
app-clipboard-open-failed = Could not open the clipboard: { $error }
app-copy-image-failed = Could not copy the image: { $error }

## Printing

print-failed = Could not print: { $error }
print-stopped = Printing stopped
print-unavailable = Printing is not available on this system yet.
print-no-window = Could not print: no window to show the print dialog over
print-dialog-failed = Could not show the print dialog: { $error }
# Shown after "Could not print:".
print-job-not-started = the printer did not start the job
# Shown after "Could not print:".
print-printer-stopped = the printer stopped
# On Linux, when no desktop portal has a print dialog; the package name
# stays as it is.
print-no-dialog = Printing needs the desktop's print dialog, which comes with an XDG desktop portal such as xdg-desktop-portal-gtk.
# On Linux, after a print that didn't go through: what keeps printers from
# being used. CUPS is the name of the printing service, and localhost:631
# the address of its web page; both stay as they are.
print-no-cups = Only printing to a file works: printers need CUPS, which isn't installed.
print-cups-stopped = Only printing to a file works while CUPS, the printing service, isn't running.
print-no-printer = No printer is set up, so only printing to a file works. Add one in your printer settings, or at localhost:631.
# { $printer } is the printer's name on the network.
print-not-set-up = { $printer } was found on the network but isn't set up, so the print dialog may not reach it. Add it in your printer settings, or at localhost:631.

## File dialogs

dialog-open = Open
dialog-filter-all = All supported files
dialog-filter-pdf = PDF documents
dialog-filter-images = Images
dialog-filter-svg = SVG drawings
dialog-filter-markdown = Markdown
dialog-choose-signatures = Choose the signatures folder
dialog-choose-versions = Choose the version history folder
dialog-choose-bookmarks = Choose the bookmarks file

## Command line

# The text of prev --help. Keep the option names (-h, --help, -V,
# --version) and "prev [FILE]..." as they are; reflow the rest freely.
usage-help =
    Usage: prev [FILE]...
           prev --mcp

    View and edit PDFs and images. Files open in windows of the running prev,
    which starts if needed.

    Options:
      -h, --help     Show this help
      -V, --version  Show the version
          --mcp      Serve MCP on stdin and stdout, for AI agents to control
                     the running prev

## Settings, continued

settings-language = Language
# The first entry of the language list; $language is the language that
# following the system gives, named in itself, such as English.
settings-language-system = System default: { $language }
# The language typed into text fields, which can differ from the
# interface's.
settings-input-language = Input language
settings-input-language-system = Follow the keyboard layout
settings-input-language-note = Sets the side an empty text field starts on. Text you type keeps its own direction.

settings-appearance-system = System
settings-appearance-light = Light
settings-appearance-dark = Dark
settings-colors-cove = Cove
settings-colors-system = System Accent
settings-colors-custom = Custom
settings-colors-cove-note = Cove's warm cream and coral, in light and dark.
settings-system-accent = Use the system accent color
# $theme is the Omarchy theme's name.
settings-omarchy-note = Colors are built from the accent of “{ $theme }”.
settings-system-accent-note = Colors are built from the system's accent color.
settings-system-accent-none = No system accent color is set, so Cove uses Cove Coral. Choose Custom to pick your own.
settings-accent-chosen-note = Colors are built from the color chosen below.
settings-auto-hide = Hide the toolbar when the pointer leaves
settings-auto-hide-note = The toolbar floats over the document and slides away while the pointer is outside the window.
settings-animations = Animations
settings-animations-note = Sliding bars and panels, gliding pages, and softly fading menus and dialogs.
settings-animations-reduced = Off while the system asks for reduced motion.
settings-recent-previews = Show previews of recent files
settings-recent-previews-note = A small picture of each recent PDF, image or drawing in the start window. Previews are made safely in a separate process. When off, files show their type icon and no recent file is read.
settings-tone-light-only = Used in light mode.
settings-corner-radius = Corner radius
settings-corner-radius-note = For dialogs and the floating toolbar.
# $radius is a whole number of pixels.
settings-corner-radius-value = { $radius } px
settings-overlay = Overlay transparency
settings-overlay-note = How much of the page shows through the floating toolbar.
settings-overlay-value = { $percent }%
settings-storage-signatures = Signatures folder
settings-storage-versions = Version history folder
settings-storage-bookmarks = Bookmarks file
settings-storage-apply = Apply
settings-storage-choose = Choose…
# $file is where the settings file is.
settings-storage-note = Files already kept at an old place stay there; move them over to keep using them. Cove app settings are saved in { $file }.
settings-previews-unknown = The saved preview setting could not be verified. { $error }
settings-save-failed = Could not save settings: { $error }
settings-no-location = No settings location: HOME is not set
settings-full-path = Use a full path, such as ~/Documents/Cove.
settings-path-is-folder = { $path } is a folder, not a file.
settings-folder-missing = There is no folder { $path }. Create it first, or choose one.
settings-path-is-file = { $path } is a file, not a folder.
settings-cannot-write = Cove can't write in { $path }: { $error }.

## Export dialog

# Title of the export dialog, and of the save dialog it opens.
export-title = Export
# Section headings in the export dialog.
export-format = Format
export-quality = Quality
export-size = Size
# Button that goes on to choose where to save the export.
export-choose = Export…
# The export button's menu in every window: the export dialog, and
# the system's print dialog.
export-menu-export = Export…
export-menu-print = Print…
# Format choice; the format name stays as it is.
export-format-webp = WebP (lossless)
# Stands in for a format name in a sentence when the format is unknown.
export-format-unknown = image
# JPEG quality choices.
export-quality-low = Low
export-quality-medium = Medium
export-quality-high = High
export-quality-best = Best
# Size choices: the picture at its own size, or scaled up.
export-size-actual = Actual size
# $scale is how many times larger, such as 2.
export-size-scale = { $scale }×
# Under the size choices: the exported picture's size.
export-size-pixels = { $width } × { $height } pixels
# $error is the system's reason.
export-dialog-failed = Could not show the save dialog: { $error }
# $path is where the file was saved.
export-done = Exported { $path }
export-failed = Could not export: { $error }
# Shown if exporting ends unexpectedly.
export-stopped = exporting stopped

## Image window

# Shown when the user tries to edit (crop, rotate, adjust) an image that has markup.
image-marked-no-edit = Images with markup can't be edited. Export to keep the markup, or delete it and close the markup bar.

# Shown if a background task ends unexpectedly.
image-loading-stopped = loading stopped
image-reverting-stopped = reverting stopped
image-rendering-stopped = rendering stopped
image-saving-stopped = saving stopped
image-markup-stopped = the markup stopped
image-no-version-store = No place to keep versions
image-revert-failed = Could not revert: { $error }
image-read-failed = Could not read { $path }: { $error }
image-keep-original-failed = Could not keep the original version: { $error }
image-save-failed = Could not save { $path }: { $error }
# A photo's save failed because the file is locked in Finder (wish 208); the next save tries again.
image-save-failed-locked = Could not save { $name } because it is locked in Finder. Unlock it there, then save again.
image-markup-start-failed = Could not start the markup: { $error }
image-cannot-edit = Animations and SVG drawings can't be edited.
image-cannot-mark-up = Animations and SVG drawings can't be marked up.
image-mark-up-wait = Wait for the edit to finish, then mark up.
# Shown in the markup bar's place while a large photo is made ready for Markup.
image-markup-preparing = Preparing photo…
image-crop-needs-selection = Drag a selection first (Select tool), then crop.
image-size-needed = Enter a width and height in pixels.
# $name is a file name.
image-cannot-save-format = Changes to “{ $name }” can't be saved in its format. Use Export ({ $keys }).
# When no shortcut is set for Export.
image-cannot-save-format-unbound = Changes to “{ $name }” can't be saved in its format. Use Export.
image-cannot-export-animation = Animations can't be exported yet.
image-drop-pages = Pages can be dropped on a document.
image-drag-failed = Could not start dragging.
image-picture-save-failed = Could not save the picture in your Downloads folder.
image-open-failed = Cove can't open this image
image-opening = Opening…
# Asked when an export's file name has another format's extension.
image-name-mismatch-title = The name doesn't match the format
# $name is the file name, $format a format name such as PNG, $extension
# the name's extension without the dot.
image-name-mismatch = “{ $name }” will be saved as a { $format } file, but its name ends in .{ $extension }. Other apps may not open it.
image-name-mismatch-no-extension = “{ $name }” will be saved as a { $format } file, but its name has no extension. Other apps may not open it.
image-choose-again = Choose Again
image-save-as-is = Save as Is
# Toolbar details, shown one after another: the image's size in pixels,
# the frame of an animation, the image's place among the window's, and
# whether it has unsaved edits.
image-dimensions = { $width } × { $height }
image-frame-position = frame { $current } of { $total }
image-position = { $current } of { $total }
image-edited = edited
image-preparing = Preparing…
# Toolbar tooltips.
image-sidebar = Sidebar
image-zoom-out = Zoom out
image-zoom-in = Zoom in
image-zoom = { $percent }%
image-fit = Fit to window
image-actual-size = Actual size
image-undo = Undo
image-redo = Redo
image-rotate-left = Rotate left
image-rotate-right = Rotate right
image-flip-horizontal = Flip horizontal
image-flip-vertical = Flip vertical
image-select = Rectangular selection
image-crop = Crop to selection
image-adjust-size-tool = Adjust size
image-adjust-color-tool = Adjust color
# Tooltip and panel title.
image-inspector = Inspector
image-markup = Markup
# Tooltip of the button whose menu exports or prints the image.
image-export = Export
image-settings = Settings
# Panel titles.
image-adjust-color = Adjust Color
image-adjust-size = Adjust Size
# Adjust Color sliders.
image-exposure = Exposure
image-contrast = Contrast
image-saturation = Saturation
image-temperature = Temperature
image-tint = Tint
image-sepia = Sepia
image-sharpness = Sharpness
image-levels = Levels
image-black-point = Black point
image-midtones = Midtones
image-white-point = White point
image-reset-all = Reset All
# Adjust Size panel.
image-current-size = Current size: { $width } × { $height } pixels
image-width = Width
image-height = Height
image-scale-proportionally = Scale proportionally
# Button that applies the new size.
image-resize = Resize
# Inspector panel.
image-inspector-loading = Loading…
image-file = File
image-format = Format
image-dimensions-label = Dimensions
image-pixels = { $width } × { $height } pixels
image-no-camera = No camera information.
image-location = Location
image-remove-location = Remove Location Info
image-no-location = No location information.
image-keywords-description = Keywords and Description
image-keywords-hint = Keywords, separated by commas
image-description = Description
image-keywords-unsupported = Keywords can be saved in JPEG, PNG and WebP files.
# Heading over the earlier versions of the file.
image-revert-to = Revert To
image-no-versions = No earlier versions.
image-revert = Revert
# A version's file size; $size is a number such as 512 or 1.5.
image-size-kb = { $size } KB
image-size-mb = { $size } MB
# Asked when closing a window whose markup was not exported. $count is
# how many images have such markup.
image-close-title = Close without exporting the markup?
image-close-body = { $count ->
    [one] Markup on an image lasts only while its window is open. Export the image to keep it: the markup is drawn into the copy you save.
   *[other] Markup on images lasts only while their window is open. Export each image to keep it: the markup is drawn into the copy you save.
}
image-close-anyway = Close Anyway

## Markdown

# Shown if reading the file ends unexpectedly.
markdown-reading-stopped = reading stopped
markdown-read-failed = Cove can't read this file
markdown-draw-failed = Could not draw the document
# A Markdown file's save failed because it is locked in Finder (wish 208); ⌘S tries again.
markdown-save-failed-locked = Could not save this file because it is locked in Finder. Unlock it there, then save again.
# Under the export's size choices.
markdown-export-size = The whole document, { $width } × { $height } pixels
# Search results.
markdown-not-found = Not found
markdown-match = { $current } of { $total }
# Placeholder of the search field.
markdown-search = Search
# Toolbar tooltips.
markdown-smaller-text = Smaller text
markdown-larger-text = Larger text
markdown-zoom = { $percent }%
markdown-actual-size = Actual size
markdown-limit-width = Limit text width
# Tooltip and panel title.
markdown-inspector = Inspector
# Tooltip of the button whose menu exports or prints the document.
markdown-export = Export
markdown-settings = Settings
# Inspector headings and labels.
markdown-file = File
markdown-document = Document
markdown-words = Words
markdown-lines = Lines
markdown-pictures = Pictures

## Image details
# The camera's data in the image inspector: group headings, field names
# and the values prev words itself.

image-meta-camera = Camera
image-meta-exposure = Exposure
image-meta-image = Image
image-meta-make = Make
image-meta-model = Model
image-meta-lens = Lens
image-meta-exposure-time = Exposure time
# The lens aperture, written like f/2.8.
image-meta-f-number = F-number
image-meta-iso = ISO
image-meta-focal-length = Focal length
image-meta-exposure-bias = Exposure bias
image-meta-flash = Flash
image-meta-date-taken = Date taken
image-meta-orientation = Orientation
image-meta-color-space = Color space
image-meta-software = Software
image-meta-artist = Artist
image-meta-copyright = Copyright
# $value is a number or fraction of seconds, such as 1/200.
image-meta-seconds = { $value } s
image-meta-millimeters = { $value } mm
image-meta-ev = { $value } EV
# How the camera was held; $value is the EXIF orientation, 1 to 8.
image-meta-orientation-value = { $value ->
    [1] Normal
    [2] Mirrored horizontally
    [3] Rotated 180°
    [4] Mirrored vertically
    [5] Mirrored horizontally, rotated 90° counterclockwise
    [6] Rotated 90° clockwise
    [7] Mirrored horizontally, rotated 90° clockwise
    [8] Rotated 90° counterclockwise
   *[other] Unknown ({ $value })
}
# $fired is yes or no; $mode is on (forced), off, auto or unknown;
# $redeye is yes when red-eye reduction was used.
image-meta-flash-value = { $fired ->
    [yes] Fired
   *[no] Did not fire
}{ $mode ->
    [on] , forced on
    [off] , off
    [auto] , auto
   *[unknown] {""}
}{ $redeye ->
    [yes] , red-eye reduction
   *[no] {""}
}
# $space names the color space; $code is its EXIF number, for other ones.
image-meta-color-space-value = { $space ->
    [srgb] sRGB
    [adobe] Adobe RGB
    [uncalibrated] Uncalibrated
   *[other] Other ({ $code })
}

## Errors
# Reasons from prev's PDF, image and settings code. They are shown inside
# other messages, after a colon, such as "Could not save: { $error }", so
# they start in lower case. $detail is the underlying error, as MuPDF or
# the system gives it, often in English.

error-pdf-open = cannot open document: { $detail }
error-pdf-page-out-of-range = page { $page } does not exist
error-pdf-password-protected = the document is password protected; open it and copy its pages instead
error-pdf-no-pages = no pages to extract
error-pdf-crop-outside = the crop area is outside the page
error-pdf-closed = document closed
error-pdf-saved-unreadable = the saved document no longer opens
error-pdf-saved-lost-notes = the saved document was missing notes, so Cove kept the file as it was
error-pdf-writes-stopped-failed = an earlier save of this file failed, so Cove does not try again: saving again could damage it. Your changes are still in this window; export a copy to keep them.
error-image-read = cannot read the file: { $detail }
error-image-invalid = the image is damaged or invalid: { $detail }
# $library is a program name, such as libheif.
error-image-missing-library = opening this format needs { $library }, which is not installed
# $format is an image format name, such as HEIC.
error-image-unsupported = { $format } images are not supported yet
error-image-encode = cannot encode the image: { $detail }
error-exif-malformed = the EXIF data is malformed
error-settings-read = cannot read settings: { $detail }
error-settings-invalid = invalid settings: { $detail }
error-remove-location = could not remove the location: { $error }
error-location-unsupported = location info can be removed from JPEG, PNG, WebP and TIFF files
error-xmp-unsupported = keywords and descriptions can only be saved in JPEG, PNG and WebP files

## Formats
# Image format names are the same in every language; this one has a word.

format-camera-raw = Camera RAW

## The macOS menu bar, named as in macOS's own apps.
menu-about = About Cove
menu-settings = Settings…
menu-start-screen = Start Screen
menu-services = Services
menu-hide = Hide Cove
menu-hide-others = Hide Others
menu-show-all = Show All
menu-quit = Quit Cove
menu-file = File
menu-open = Open…
menu-open-recent = Open Recent
menu-clear-recent = Clear Menu
menu-close = Close Window
menu-export = Export…
menu-share = Share
menu-print = Print…
menu-edit = Edit
menu-undo = Undo
menu-redo = Redo
menu-cut = Cut
menu-copy = Copy
menu-paste = Paste
menu-select-all = Select All
menu-find = Find
menu-find-next = Find Next
menu-find-previous = Find Previous
menu-view = View
menu-hide-sidebar = Hide Sidebar
menu-thumbnails = Thumbnails
menu-contents = Table of Contents
menu-notes = Highlights and Notes
menu-bookmarks = Bookmarks
menu-zoom-in = Zoom In
menu-zoom-out = Zoom Out
menu-actual-size = Actual Size
menu-zoom-to-fit = Zoom to Fit
menu-fit-width = Fit Width
menu-inspector = Show Inspector
menu-slideshow = Slideshow
menu-full-screen = Enter Full Screen
menu-exit-full-screen = Exit Full Screen
menu-go = Go
menu-next-page = Next Page
menu-previous-page = Previous Page
menu-back = Back
menu-forward = Forward
menu-go-to-page = Go to Page…
menu-bookmark = Add Bookmark
menu-tools = Tools
menu-markup = Show Markup Toolbar
menu-rotate-left = Rotate Left
menu-rotate-right = Rotate Right
menu-crop = Crop
menu-adjust-color = Adjust Color…
menu-window = Window
menu-minimize = Minimize
menu-zoom = Zoom
menu-bring-all-to-front = Bring All to Front

## Outside control

settings-outside-control = Outside control
# Settings tabs; Appearance and Storage use settings-appearance and
# settings-storage.
settings-tab-general = General
settings-tab-reading = Reading
settings-tab-agents = Agents
settings-tab-assistant = Assistant
settings-assistant-note = Clicking the Assistant button opens Cove’s built-in chat sidebar using your API key or a local model.
settings-assistant-lead = The Assistant button opens:
settings-assistant-external = Separate AI app
settings-assistant-external-detail = Opens a Mac app you choose, such as ChatGPT or Claude.
settings-assistant-panel-detail = Chat about this PDF in a panel inside Cove.
settings-assistant-panel = Built-in side panel
settings-assistant-external-note = Clicking the Assistant button opens the Mac app you pick below.
settings-assistant-choose = Choose…
settings-assistant-clear = Clear
settings-assistant-none = No models yet. Add one below: a local model, such as Ollama's, stays on this computer; a cloud model needs an API key from its provider.
settings-assistant-in-use = In use
settings-assistant-use = Use
settings-assistant-remove = Remove
settings-assistant-add = Add a model
# The menu entry for a server that speaks OpenAI's API.
settings-assistant-compatible = OpenAI-compatible server
# $example is a model name, such as claude-sonnet-5-5.
settings-assistant-model = Model, such as { $example }
settings-assistant-key = API key
# $example is an address, such as http://localhost:11434.
settings-assistant-address = Address, such as { $example }
# The menu of how much a local model reads at once.
settings-assistant-context = Context
# $thousands is the size in thousands of tokens, such as 32.
settings-assistant-context-size = { $thousands }K tokens
settings-assistant-context-note = More lets the assistant read more of a file in one chat, but the model takes more memory and may answer more slowly.
settings-assistant-add-button = Add
settings-assistant-use-key = Continue
# $provider is a cloud provider, such as Anthropic.
settings-assistant-key-where = Make a key on { $provider }'s site and paste it here.
settings-assistant-get-key = Get an API key
settings-assistant-key-kept = Your { $provider } key is kept in the system's keychain.
settings-assistant-change-key = Change key
settings-assistant-key-refused = { $provider } turned down this key. Check that it was copied whole, from the right account.
# $provider is a local server, such as Ollama; $address is where it answered.
settings-assistant-found-at = { $provider } is running at { $address }.
settings-assistant-no-server = Cove found no { $provider } running on this computer. Start it, or give its address below.
settings-assistant-get-server = Get { $provider }
settings-assistant-look-again = Look again
# Shows the address field, to use a server on another computer.
settings-assistant-other-address = Use another address
settings-assistant-looking = Looking for models…
settings-assistant-found-none = { $provider } has no models yet. Download one with it, then look again.
settings-assistant-recommended = Recommended
settings-assistant-uses-tools = Uses tools
settings-assistant-sees = Sees pictures
settings-assistant-no-tools = Can't use tools, which the assistant needs
settings-assistant-added-tag = Added
settings-assistant-trying = Trying…
# Opens the provider's page that fixes the problem shown, such as billing.
settings-assistant-fix-it = Open the page
# $model is the model's name.
settings-assistant-added = { $model } answered and is added.
settings-assistant-key-needed = This model needs an API key.
# $error is what the keychain said.
settings-assistant-key-failed = The key could not be kept in the keychain: { $error }
settings-allow-outside-control = Allow outside control
settings-allow-outside-control-note = AI agents such as Claude Code can read and change your files in Cove. Cove asks before each new agent.
# $agents is a list of agent names, such as claude-code.
settings-allowed-agents = Allowed: { $agents }
settings-forget-agents = Forget
# $agent is the agent's name, such as Claude Code.
agent-prompt-title = Allow { $agent } to control Cove?
agent-prompt-body = { $agent } asks to use Cove's outside control, to read your open files and change them. You can turn outside control off in Settings.
agent-prompt-allow = Allow
agent-prompt-deny = Don't allow
settings-ask-before-note = Ask before an agent:
settings-ask-reading = Reads a file
settings-ask-viewing = Changes the view or a window
settings-ask-marking-up = Marks up a file
settings-ask-editing = Edits a file
settings-ask-signing = Signs a file
settings-ask-redacting = Applies redactions
settings-ask-exporting = Exports a file
settings-ask-printing = Prints a file
# The prompt before an agent's tool runs; $agent is the agent's name,
# such as Claude Code.
agent-ask-read = Let { $agent } read this file?
agent-ask-view = Let { $agent } change the view?
agent-ask-markup = Let { $agent } mark up this file?
agent-ask-edit = Let { $agent } edit this file?
agent-ask-sign = Let { $agent } sign this file?
agent-ask-redact = Let { $agent } apply redactions?
agent-ask-export = Let { $agent } export this file?
agent-ask-print = Let { $agent } print this file?
# $tool is the name of what the agent asks to do, such as Highlight text.
agent-ask-body = { $agent } asks to use “{ $tool }”. Settings chooses what Cove asks about.
agent-ask-final = Undo cannot take this back.

## The assistant panel

assistant-title = Assistant
assistant-new-chat = New chat
assistant-ask = Ask about this file
assistant-send = Send
assistant-stop = Stop
assistant-thinking = Thinking…
# Folded away above a reply: what the model thought before it.
assistant-thoughts = Thoughts
assistant-running = Running…
assistant-stopped = Stopped.
assistant-compacting = Summarizing the earlier chat
# $model is the model's name, as in assistant-problem-context.
assistant-compacted = The chat was getting too long for { $model } to read at once, so its earlier part was summarized. The assistant may read some pages again.
assistant-shortened = The chat was too long for { $model } to read at once, so earlier tool results were left out. The assistant may read some pages again.
assistant-no-model = Add a model in Settings first.
assistant-add-model = The assistant needs a model: a cloud model with its API key, or a local model.
assistant-open-settings = Add a model
# $model is the model's name, such as claude-sonnet-5.
assistant-switched = Now talking to { $model }.
assistant-add-another = Add a model…
# A heading in the model menu for models on this computer; $provider is
# the server, such as Ollama.
assistant-group-local = { $provider } on this computer
# A heading for models on another computer; $host is its address, such
# as 192.168.4.61.
assistant-group-remote = { $provider } at { $host }
# Why the assistant's model did not answer. $model is the model's name,
# such as qwen3.8; $provider is who serves it, such as Anthropic or Ollama.
assistant-problem-context = The conversation no longer fits in what { $model } can read at once. Start a new chat, or choose a model that can read more.
assistant-problem-key = { $provider } turned down the API key. Check it in Settings.
assistant-problem-rate = { $provider } asks to slow down. Try again in a moment.
# $message is the provider's own words, untranslated, such as which limit
# was reached and when to try again.
assistant-problem-rate-said = { $provider } asks to slow down: { $message }
assistant-problem-credit = { $provider } says the account has no credit. A new account needs some bought on { $provider }'s site before its key works; then try again.
assistant-problem-model = { $provider } has no model named { $model }. Check its name in Settings.
assistant-problem-unavailable = { $provider } is busy or having trouble. Try again in a moment.
assistant-problem-unreachable = Cove could not reach { $provider }. Check your connection, or that the server is running.
assistant-problem-refused = { $model } declined to answer.
# $message is what the provider said, untranslated.
assistant-problem-other = { $model } did not answer: { $message }

pdf-look-up = Look Up “{ $text }”
pdf-search-web = Search with Google
pdf-open-link = Open Link
reading-page = Page
reading-scrolling = Scrolling
reading-one = One
reading-two = Two side by side
reading-one-page = One Page
reading-two-pages = Two pages side by side
reading-move-page = Move the page
reading-bookmark = Bookmark This Page
reading-pages = Page layout
reading-more-marks = More marking tools
reading-pen = Pen
reading-text = Text
reading-shape = Shape
reading-page-tools = Page Tools
reading-choose-app = Choose application…
reading-invalid-app = Choose a Mac application.
reading-launch-error = Could not open the Assistant application. { $error }
reading-assistant-app = Reading bar Assistant
reading-no-app = No app chosen
reading-built-in-assistant = Built-in assistant panel
reading-other-toolbars = Toggle auto-hide for other toolbars

## Name popover and rename

rename-saving = Saving…
# The Rename popover's title, and where the file is (on hover).
rename-title = Rename File
rename-in-folder = In { $folder }
rename-renaming = Renaming…
rename-still-saving = Still saving. Try again in a moment.
rename-empty = Enter a file name.
rename-bad-chars = Names can't contain “/” or “:”.
rename-leading-dot = Names can't start with a dot “.”.
rename-not-allowed = That name isn't allowed.
rename-keep-pdf = Keep the “.pdf” ending.
rename-too-long = That name is too long.
rename-taken = That name is taken.
rename-changed = Another app changed this file.
rename-missing = This file was moved or deleted.
rename-locked = File is locked. Unlock it in Finder.
rename-folder-readonly = This folder can't be changed.
rename-disk-readonly = This disk is read-only.
rename-icloud-busy = iCloud is busy. Try again.
rename-icloud-evicted = Download from iCloud to rename.
rename-share-wait = Wait for Share to finish.
rename-save-failed = Latest changes couldn't be saved. Export a copy before renaming.
rename-unsafe = Couldn't rename safely. Close and reopen this file.
rename-failed = Couldn't rename this file.
rename-versions-failed = Renamed, but could not move version history: { $error }
rename-version-cleanup-not-recorded = Could not record where earlier versions are stored: { $error }. Keep this window open if you plan to redact this PDF.
rename-bookmarks-failed = Renamed, but could not update bookmarks: { $error }

## Customize toolbar

toolbar-customize = Customize Toolbar…
toolbar-customize-title = Customize Toolbar
toolbar-customize-title-full-screen = Customize Wide Toolbar
toolbar-customize-hint = Drag tools onto the bar, or drag them off it here.
toolbar-customize-full-screen-hint = Shared by wide windows and full screen.
toolbar-customize-drop-hint = Release to take it off the bar.
toolbar-customize-overflow-hint = Tools that don't fit are in ⋯.
toolbar-customize-empty = Every tool is on the bar. Drag one here to take it off.
toolbar-customize-tool-tip = Drag to move it, or drag it off the bar to remove it.
toolbar-customize-tile-tip = Drag it to the bar, or click to add it.
toolbar-reset = Reset to Default
toolbar-reset-tip = Put the toolbar back to its standard arrangement.
toolbar-reset-standard-tip = The toolbar is already in its standard arrangement.
toolbar-reset-full-screen-tip = Put the wide toolbar back to its standard arrangement.
toolbar-reset-full-screen-standard-tip = The wide toolbar is already in its standard arrangement.
toolbar-done = Done
toolbar-item-sidebar = Sidebar
toolbar-item-back = Back
toolbar-item-forward = Forward
toolbar-item-assistant = Assistant
toolbar-item-fit-width = Fit width
toolbar-item-fit-page = Fit page
toolbar-item-rotate-right = Rotate right
toolbar-item-mark-up = Mark up
toolbar-item-info = Info
toolbar-item-share = Share
toolbar-item-bookmark = Bookmark
toolbar-item-notes = Notes
toolbar-item-add-note = Add Note
reading-add-note = Add Note
reading-note-stop = Stop Adding Notes
toolbar-item-undo = Undo
toolbar-item-redo = Redo
toolbar-item-rotate-left = Rotate left
toolbar-item-zoom-out = Zoom out
toolbar-item-zoom-in = Zoom in
toolbar-item-one-page = One page
toolbar-item-split = Split View
toolbar-item-two-pages = Two pages

reading-tools = Tools
reading-search-clear = Clear Search
reading-search-active = Search: “{ $query }”, { $status }
reading-tips = Cove Tips
tips-subtitle = Handy things Cove can do while you read.
tips-done = Done
tips-section-reading = Reading
tips-section-moving = Getting around
tips-section-pages = Pages and files
tips-look-up = Look up any word
tips-look-up-body = Middle-click a word with a mouse, or Force Click it on a trackpad, to see its definition right on the page. You can also select text, right-click it and choose Look Up.
tips-tool-letters = Tool letters
tips-tool-letters-body = Press a letter to switch tools: V Select, M Move, N Note, L Laser. In Markup: P Pen, H Highlight, T Text, S Shape, E Circle Eraser, X Stroke Eraser, R Redact.
tips-peek = Peek at a link
tips-peek-body = Force Click a link to another page of this document to preview that page without losing your place. Click the preview to go there.
tips-back = Go back after a link
tips-back-body = After following a link, go back to where you were, then forward again.
tips-zoom = Zoom smoothly
tips-zoom-body = Pinch on the trackpad, hold ⌘ and scroll with your mouse, or press ⌘+ and ⌘− to zoom. Press ⌘0 for actual size.
tips-go-to-page = Jump to a page
tips-go-to-page-body = Click the page number in the bar, type the page you want and press Return.
tips-bookmark = Bookmark a page
tips-bookmark-body = Bookmark the page you’re reading. Your bookmarks are listed in the sidebar.
tips-sidebar = Switch the sidebar
tips-sidebar-body = Show page thumbnails, the table of contents, your highlights and notes, or bookmarks. They’re all in the View menu with their shortcuts.
tips-delete-pages = Delete pages safely
tips-delete-pages-body = Select page thumbnails in the sidebar and press ⌘⌫ to delete them. The Delete key on its own only removes a selected mark, never a page.
tips-drag-pages = Drag pages out
tips-drag-pages-body = Select page thumbnails and drag them onto Finder or the Desktop to save those pages as a new PDF.
tips-rename = Rename from the bar
tips-rename-body = Click the file name in the bar to see its full name, or type a new one and press Return to rename the file.
tips-toolbar = Make the toolbar yours
tips-toolbar-body = Widen the window to see more tools. Choose ⋯ → Customize Toolbar… to add, remove or rearrange them. Reset to Default brings back the standard bar.
tips-reading-locks = Keep your place
tips-reading-locks-body = Open ⋯ → Reading Locks. Click a lock to stop zooming or scrolling in that direction. Click the closed lock to unlock it.
tips-shortcuts = Change a shortcut
tips-shortcuts-body = Open Settings → Shortcuts and click a key to change it. If another action uses that key, pick a suggestion, choose Custom… or leave it blank. Cancel keeps both shortcuts as they were.
tips-split = Compare two views
tips-split-body = Choose ⋯ → Split View and pick a layout. Use the same document twice or choose another file. Choose Close Split View to return to one pane.
tips-context = Search in context
tips-context-body = Choose Show All Results to see matches with nearby text. Click a result to jump to that page.
tips-figure = Read a blurry figure
tips-figure-body = Right-click a figure and choose Sharpen Image. Choose Restore Original Image to undo the change or Save Enhanced Copy… to keep a separate file.
tips-ask = Ask about a passage
tips-ask-body = Choose an assistant in Settings → Assistant. Use the Assistant button to open it while you read.
# Final wording for the split, search, figure and assistant changes. Switch
# each corresponding tip when its commands are present in the reader.
tips-split-controls-body = Click Split View to compare two documents. Use the scroll bars beside the center divider to move each pane. To split by dragging, hold a tab or file at a window edge until the split areas appear. Click Split View again to close it.
tips-context-sections-body = Open Context Search to see matches under their section titles when available. Click a result, then use Back to return to where you were.
tips-figure-edit-body = Right-click a figure and choose Sharpen Image. Press ⌘Z to undo it. Choose Copy Image to paste just the figure elsewhere.
tips-ask-selection-body = Select text, right-click and choose Ask Assistant or the name of your AI app. Review the question before you send it.
tips-replaced-file = Keep both versions of a file
tips-replaced-file-body = If Cove detects that another app has replaced the PDF, it stops saving to that file. Choose Export a Copy to keep your edits.

# Document tabs
menu-new-window = New Window
menu-reopen-closed-tab = Reopen Closed Tab
settings-restore-session = Reopen windows and tabs after quitting
settings-restore-session-note = Cove keeps file paths and reading positions on this Mac. Opening a file directly skips the previous session.
settings-forget-session = Forget Session and Turn Off
settings-session-error = Cove couldn’t update the saved session. Check that the settings folder is writable and try again.
session-file-unavailable = Cove couldn’t reopen a file. It may have moved, changed or become unavailable.
session-opening = Reopening…
menu-new-tab = Open in New Tab…
menu-close-tab = Close Tab
menu-close-other-tabs = Close Other Tabs
menu-close-whole-window = Close Window
menu-previous-tab = Show Previous Tab
menu-next-tab = Show Next Tab
menu-merge-all-windows = Merge All Windows
tab-open-tooltip = Open in New Tab  { $shortcut }
tab-save-failed = Cove couldn't save the edits in this file. Open this tab to choose what to do.
tab-drag-out-hint = Drag out to open in a new window
settings-open-files-in = Open files in
settings-open-files-tabs = Tabs
settings-open-files-windows = New windows


reading-go-to-note-page = Go to Page { $page }
reading-edit-note = Edit Note
reading-edit-text = Edit Text
reading-note-more = more
reading-rename-bookmark = Rename Bookmark

markup-note-title-placeholder = Title (optional)
notes-delete = Delete { $kind }
pdf-context-add-note = Add Note
pdf-context-add-text = Add Text
pdf-context-bookmark = Bookmark Page
pdf-context-remove-bookmark = Remove Bookmark
pdf-context-share = Share…
pdf-context-delete-pages = { $count ->
    [one] Delete Page
   *[other] Delete { $count } Pages
}
reading-delete-bookmark = Remove Bookmark
# The Bookmarks sidebar's "…" menu and its commands.
bookmark-actions = Bookmark Actions
bookmark-actions-add = Bookmark This Page
# Acts on the page on screen, not on a highlighted row in the list.
bookmark-actions-remove = Remove Bookmark from This Page
bookmark-actions-delete-all = Delete All Bookmarks…
# The Notes sidebar's "…" menu and its two commands.
markup-actions = Markup Actions
markup-actions-new-folder = New Folder…
markup-actions-delete-all = Delete All…
bookmarks-count = { $count ->
    [one] 1 bookmark
   *[other] { $count } bookmarks
}
markup-notes-count = { $count ->
    [one] 1 item
   *[other] { $count } items
}
bookmarks-clear-title = { $count ->
    [one] Clear 1 bookmark?
   *[other] Clear all { $count } bookmarks?
}
bookmarks-clear-detail = This removes every bookmark from “{ $file }”. The PDF itself isn't changed.
bookmarks-clear-confirm = Clear Bookmarks
notes-clear-title = Clear all { $count } notes?
notes-clear-markups-title = Clear all { $count } notes and markups?
notes-clear-detail = This removes { $breakdown } from “{ $file }”. Undo (⌘Z) brings them all back.
notes-clear-confirm = Clear All
notes-new-folder = New Folder
notes-folder-default = New Folder
notes-folder-rename = Rename Folder
notes-folder-delete-action = Delete Folder
notes-folder-delete = Delete Folder (keeps its notes)
notes-folder-none = No Folder
notes-folder-unfile = Drop here to remove from folder
notes-move-folder = Move to Folder
notes-folders-save-failed = Couldn't save note folders: { $error }
rename-note-folders-failed = Couldn't move note folders: { $error }
share-customize = Customize Share Menu…
share-app-failed = Couldn't open “{ $file }” in { $app }: { $error }
share-web-app-notice = { $app } is open, and “{ $file }” is selected in Finder. Drag it into { $app } to attach it.
settings-share-menu = Share menu
settings-share-note = Apps added here appear in Share, below AirDrop, Mail and Messages. Cove saves your edits first, then hands the PDF to the app.
settings-share-customize = Customize Share Menu…
settings-share-web = Web app: opens { $app } and selects the PDF in Finder to drag in.
# The same, short enough for one line in its fixed 40-point row; the row's
# title already names the app.
settings-share-web-short = Web app: drag in the PDF from Finder
settings-share-browser = Opens the PDF in a browser tab.
settings-share-missing = Not found
settings-share-remove = Remove
settings-share-add = Add App…
settings-share-picker = Choose apps for the Share menu
settings-share-picker-hint = Web apps made with Chrome or Safari are in the Applications folder inside your home folder.
app-start-filter = Search recents…
app-start-heading = Recents
app-start-view-grid = Show as Grid
app-start-view-list = Show as List
app-start-kind-all = All
app-start-kind-pdfs = PDFs
app-start-kind-photos = Photos
app-start-kind-markdown = Markdown
app-start-type-pdf = PDF
app-start-type-photo = Photo
app-start-type-svg = SVG
app-start-type-markdown = Markdown
app-start-type-other = File
app-start-drop-cue = Drop files anywhere to open
app-start-clear = Clear Recents…
app-start-clear-title = Clear recent files?
app-start-clear-body = This empties Cove’s recent files and File › Open Recent. Your files aren’t touched.
app-start-clear-confirm = Clear
app-start-menu-open = Open
app-start-menu-reveal = Show in Finder
app-start-menu-remove = Remove from Recents
app-start-no-match = No recent files match “{ $query }”
app-start-clear-filter = Clear Search
app-start-modified = Modified { $date }
app-start-welcome = Welcome to Cove
app-start-subtitle = Read and mark up PDFs, Markdown files, photos and SVGs.
app-start-open-file = Open File…
app-start-drop-here = Drop to open
app-start-drop-kinds = PDFs, photos and Markdown
app-start-key-open = Open
app-start-key-settings = Settings
app-start-cleared = No recent files
app-start-yesterday = Yesterday

markup-options = { $tool } options
markup-section-color = Color
markup-section-thickness = Thickness
markup-section-style = Style
markup-section-size = Size
markup-section-eraser = Eraser
markup-section-redact-fill = Fill after applying
markup-section-tools = Tools
markup-section-tool-settings = Tool settings
markup-pen-thickness-value = Pen thickness: { $size }
markup-pen-fine = Fine
markup-pen-medium = Medium
markup-pen-bold = Bold
markup-eraser-object = Stroke Eraser
markup-eraser-circle = Circle Eraser
markup-erase-highlights = Also erase highlights
markup-erase-highlights-hint = When off, highlighted text is never erased.
markup-eraser-object-hint = Erase whole strokes
markup-eraser-circle-hint = Erase where you drag
markup-eraser-small = Small
markup-eraser-medium = Medium
markup-eraser-large = Large
markup-note-color-hint = New notes use this color.
markup-note-color = Note color
markup-redact-black = Black
markup-redact-charcoal = Charcoal
markup-redact-white = White
markup-redact-fill-hint = Applied redactions are filled with this color.
markup-points = { $size } pt
markup-more-tools = Tools
markup-more-extras = More Shapes & Text
markup-more-shapes = More Shapes
markup-more-actions = Actions
markup-more-hidden = Hidden tools
markup-no-color = No color
markup-customize-menu = Customize Markup Toolbar…
markup-customize-title = Customize Markup Toolbar
markup-customize-hint = Drag items into the markup bar above, or drag them back here to remove them.
markup-customize-drop-remove = Release to remove “{ $item }” from the bar.
markup-customize-overflow = Tools that don’t fit are in ⋯.
markup-in-bar = In the bar. Drag it within the bar to move it.
markup-drag-into-bar = Drag into the bar
markup-default-set = …or drag the default set into the bar.
markup-all-tools-on-bar = All tools are on the toolbar.
markup-all-settings-on-bar = All tool settings are on the toolbar.
markup-setting-tiles = Tool settings
markup-quick-colors = Quick colors
markup-pin-pen-color = Pen color
markup-pin-pen-thickness = Pen thickness
markup-pin-eraser-mode = Eraser mode
markup-pin-highlight-color = Highlight color
markup-pin-highlight-style = Highlight style
markup-pin-text-color = Text color
markup-pin-text-size = Text size
markup-pin-redact-fill = Redact fill
markup-setting-value = { $setting }: { $value }
markup-text-size-smaller = Smaller text
markup-text-size-larger = Larger text

## Reading Markdown, photos and SVG

reading-outline = Outline
reading-filmstrip = Filmstrip
reading-one-word = 1 word
reading-word-count = { $count } words
reading-text-size = Text Size
reading-text-size-tip = Text Size (pt)
reading-point-unit = pt
reading-smaller-text-tip = Smaller Text  ⌘−
reading-larger-text-tip = Larger Text  ⌘+
reading-no-matches = No matches
reading-clear-search = Clear Search
reading-width-label = Reading Width
reading-width-focused = Focused
reading-width-full = Full
reading-more = More
reading-copy-markdown = Copy Markdown
reading-copy-all-markdown = Copy All as Markdown
reading-export-image = Export Image…
reading-cove-tips = Cove Tips
reading-markdown-tips = Use the Outline to jump to a heading, or search with ⌘F. Change text size with ⌘− and ⌘+. Open ⋯ → Reading Locks to keep your place.
reading-photo-tips = Use the arrow keys to browse the filmstrip. Choose ⋯ → Image Tools to crop, rotate or flip a photo. Open Reading Locks in ⋯ to keep your place.
reading-svg-tips = Switch the Background to Warm, White, Dark or Checkerboard to check transparency. Use ⋯ to copy a PNG or the SVG source. Open Reading Locks there to keep your place.
reading-copy-code = Copy Code
reading-rename-confirm = Rename
menu-save = Save
menu-rename = Rename…
menu-reveal = Show in Finder
menu-first-page = First Page
menu-last-page = Last Page
menu-customize-toolbar = Customize Toolbar…
menu-help = Help
pdf-context-copy-link = Copy Link
pdf-context-crop-selection = Crop to Selection
reading-done = Done
reading-characters = Characters
reading-headings = Headings
reading-rename-file = Rename…
reading-reveal-file = Show in Finder
reading-copy = Copy
reading-copied = Copied
reading-backdrop = Background
reading-backdrop-warm = Warm
reading-backdrop-light = White
reading-backdrop-dark = Dark
reading-backdrop-check = Checkerboard
reading-backdrop-warm-tip = Warm background
reading-backdrop-light-tip = White background
reading-backdrop-dark-tip = Dark background
reading-backdrop-check-tip = Checkerboard background
# SVG's pixel-grid toggle; the grid appears from 600% zoom.
reading-pixel-grid = Pixel Grid (600% and above)
reading-edited = Edited
reading-preparing = Preparing…
reading-vector = Vector
reading-fit = Zoom to Fit
reading-actual-size = Actual Size
reading-now-zoom = Now { $percent }%
reading-crop-start = Drag across the photo to choose an area
reading-crop-adjust = Drag the corners to adjust
reading-crop-apply = Apply Crop
reading-rotate-flip = Rotate and Flip
reading-copy-svg = Copy SVG Source
reading-copy-image = Copy Image
reading-print = Print…
reading-share = Share…
reading-export = Export…
reading-crop = Crop
reading-adjust-color = Adjust Color…
reading-resize = Resize…
reading-markup = Markup
reading-inspector = Inspector
reading-image-details = Details
reading-rotate-left = Rotate Left
reading-rotate-right = Rotate Right
reading-flip-horizontal = Flip Horizontal
reading-flip-vertical = Flip Vertical
reading-cancel = Cancel
reading-save = Save
reading-play = Play
reading-pause = Pause
reading-zoom-in = Zoom In
reading-zoom-out = Zoom Out
reading-revert-version = Revert Version
reading-revert-confirm = Restore this version? Cove will keep the current file as a version first.
reading-revert = Revert
reading-save-metadata-first = Save the Inspector changes before sharing this image.
reading-open-link = Open Link
reading-copy-link = Copy Link
reading-larger-text = Larger Text
reading-smaller-text = Smaller Text

color-picker-eyedropper = Pick a color from the screen
color-picker-hex = Hex color
color-picker-recent = Recent
color-picker-replace = Replace a Swatch…
color-picker-replace-hint = Click a swatch to put this color in its place.
color-picker-restore = Restore Default Swatches
color-picker-custom = Custom color…
settings-accent-tuned = Cove fine-tunes this color slightly so text stays easy to read.
app-start-open-tip = Open a file
markup-options-tip = { $tool } Options
# Hover help on the active markup tool: its current setting, and that a
# second click opens its options.
markup-adjust-tip = { $tool } · { $setting } · click again for options
markup-adjust-tip-plain = { $tool } · click again for options
markup-extra-star = Drag to draw a star.
markup-extra-polygon = Drag to draw a five-sided shape.
markup-extra-bubble = Draw a speech bubble to call out a detail.
markup-extra-loupe = Magnifies part of the page.
markup-extra-mask = Dims the page outside the shape.
markup-extra-shape-style = Set the thickness of the outline in points.
markup-extra-text-style = Use this font for the text box.
markup-clear-all = Clear All Markups…
notes-edit = Edit Note…
notes-change-color = Change Color
notes-jump = Jump to Page
notes-copy = Copy Text
notes-delete-note = Delete Note
notes-color-changed = Change Note Color
share-customize-title = Customize Share Menu
share-customize-hint = Drag to reorder. Switch off anything you never use.
share-add-app = Add App…
share-remove-app = Remove from Share Menu
share-restore = Restore Defaults
reading-back = Back
reading-forward = Forward
reading-pan = Pan
markdown-edit = Edit Markdown
markdown-editing = Editing
markdown-saved = Saved
markdown-edited = Edited
markdown-saving = Saving…
markdown-source = Source
markdown-split = Split
markdown-preview = Preview
link-opens-browser = Opens in your browser
link-opens-mail = Opens in Mail
link-go-to = Go to “{ $target }”
link-open-file = Open “{ $file }”
file-changed-elsewhere = “{ $file }” was changed by another app.
file-changed-banner = “{ $file }” changed in another app.
file-save-copy = Save as Copy…
file-show-theirs = Show Their Version
file-keep-editing = Keep Editing
reading-pointer = Pointer
reading-pointer-cursor = Cursor
reading-pointer-hand = Hand
toolbar-item-laser = Laser Pointer
laser-pointer = Laser Pointer
laser-options = Laser Options
laser-section-style = Style
laser-section-size = Size
laser-size-small = Small
laser-size-medium = Medium
laser-size-large = Large
laser-section-length = Trail length
laser-short = Short
laser-medium = Medium
laser-long = Long
laser-turn-off = Turn Off Laser
menu-split-view = Split View
pdf-split-close = Close Split View
pdf-live-reload-dirty = This PDF changed on disk. Your edits are kept — Export a copy or reopen to see the updated file.
laser-trail = Trail
laser-trail-hint = Fades behind the pointer
laser-dot = Dot
laser-dot-hint = Just the dot, no tail
laser-edge-bounce = Edge Bounce
laser-hint = Pointing only. Never changes your file.
laser-close = Turn off Laser Pointer

# The same catalog arranges the reading and markup controls.
toolbar-unified-hint = Drag between rows to move. Drag from here to add, or back here to remove. Tab selects a tool.
toolbar-unified-hint-short = Drag between rows or from here. Tab selects a tool.
toolbar-reading-tools = Reading
toolbar-main-row = Main
toolbar-markup-row = Markup
toolbar-row-keys = { $row } · { $tool }    ← → reorder    ↑ ↓ move between rows    Delete removes
toolbar-tray-keys = { $tool }    ↑ add to Main    ↓ add to Markup
toolbar-reset-strip = Restore just the markup row
toolbar-favorites = Favorites
toolbar-new-favorite = New Favorite
toolbar-edit-favorite = Edit
toolbar-edit-title = Edit Favorite
toolbar-favorite-name = Favorite name
toolbar-pen-range = Pen width (0.25–20 pt)
toolbar-text-range = Text size (6–72 pt)
toolbar-feedback = Feedback (optional)
toolbar-feedback-hint = Click the page to place your comment. You can edit it there.
toolbar-invalid-color = Choose a color or enter a hex code like #007AFF.
toolbar-remove-favorite = Remove…
toolbar-confirm-remove = Remove from both rows
toolbar-update-favorite = Update
toolbar-shared-markup = Markup and favorites are shared across views.
toolbar-favorite-keys = Press ⌥Return to edit a selected favorite or create a new one.

menu-compare-tabs = Compare Recent Tabs
menu-link-scrolling = Link Scrolling
pair-link = Link scroll
pair-unlink = Unlink
pair-done = Done
pair-link-tip = Align the pages first, then link their scrolling
pair-done-tip = Keep both tabs open and show only the active PDF
pair-drop-left = View on Left
pair-drop-right = View on Right
pair-continuous = Use continuous scrolling in both PDFs to link them.

settings-width-margins = Page Margins
settings-width-edge = Edge to Edge
settings-width-small = Small
settings-width-wide = Wide
settings-width-extra-wide = Extra Wide
settings-width-hint = Used for Fit Width and when you zoom out until the page fits.

menu-paper = PDF Paper
menu-paper-original = Original
menu-paper-night = Night
menu-paper-hearth = Hearth
