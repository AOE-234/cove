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
settings-default-app = Default App
settings-default-app-label = Open files with Cove
settings-default-app-note-macos = macOS asks you to confirm each type: PDF, PNG, JPEG, HEIC, GIF, TIFF, WebP and AVIF.
# $set of the $total file types the button covers open with Cove.
settings-default-app-status = { $set } of { $total } file types open with Cove.
settings-default-app-button = Make Default
settings-default-app-no-bundle = Open Cove from its Mac app bundle to make it the default.
settings-default-app-failed = Could not make Cove the default: { $error }
settings-storage = Storage
# The version at the foot of Settings.
settings-version = Cove { $version } ({ $build })

## Markup toolbar

markup-tool-select = Cursor
markup-tool-area = Select Area
markup-tool-eraser = Eraser
# The button that opens the menu of highlight, underline and strikethrough.
markup-tool-highlight = Highlight
markup-tool-note = Note
# Opens the menu of saved signatures (a verb).
markup-tool-sign = Sign
# A verb: the tool that marks areas to black out.
markup-tool-redact = Redact
markup-apply-redactions = Apply redactions
markup-shape-style = Shape style
markup-border-color = Border color
markup-fill-color = Fill color
markup-text-style = Text style
markup-text-bold = Bold
markup-text-italic = Italic
markup-text-box-color = Back to the box’s color
markup-text-other-size = Other size
markup-wrap-off = Turn off word wrap
markup-wrap-on = Turn on word wrap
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
markup-note-color-failed = Could not change the note's color because it could not be read.
# The page is as it was before the Loupe was added, moved, or resized.
markup-loupe-failed = The Loupe could not be drawn, so the page stays as it was. Try again.
markup-copy-area-failed = Could not copy the area: { $error }
# $page is the page's number or label as the window shows it.
pdf-copy-text-failed = Could not read the text of page { $page }, so nothing was copied
# Reasons placed in the messages above and in drag-area-failed.
markup-document-closed = the document closed
markup-render-area-failed = could not render the area
markup-copy-stopped = copying stopped

## Signatures

stamp-title = Quick Stamps
stamp-check = Checkmark
stamp-cross = Cross
stamp-date = Today’s Date
stamp-failed = Could not draw the stamp.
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
signature-missing-letters = This handwriting font doesn't include { $letters }. Type the name another way, or draw it.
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
drag-files-only = Only files can be dropped here. Any web pictures or links were skipped.
drag-image-unsupported = Cove can't open this image.
# $error is a lowercase reason or a technical message.
drag-area-failed = Could not drag the area: { $error }
drag-pages-failed = Could not drag the pages: { $error }
drag-start-failed = Could not start dragging.
drag-press = Press { $key }
drag-choose-save = Choose File > Save
drag-saving = Cove is still saving this file. Drag it again in a moment.
# The same PDF is open twice, and words are being typed in the other place.
drag-editing-elsewhere = Cove didn’t hand this file over because it’s still being edited in another tab or window. Finish editing there, then drag it again.
drag-saved-now = This file is saved now. Drag it again.
drag-loading = This photo is still loading. Drag it again in a moment.
drag-changed-outside = This file changed outside Cove. Drag it again when the new version shows here. If it doesn’t show, close the file and open it again.
drag-pdf-save-failed = Cove couldn’t save your latest changes to this file. { $save } to export a copy with them, then drag the copy.
drag-photo-save-failed = Cove couldn’t save your latest changes to this file. { $save } to try again, or choose File > Export… to save a copy with them, then drag the copy.
drag-marks = Your marks aren’t in this file. { $save } to save a copy with them, then drag the copy.
drag-copy-only = Cove can’t save changes into this kind of file. { $save } to save a copy with them, then drag the copy.
drag-copied = Your changes are in the copy you saved, not in this file. Drag the copy instead.
drag-turned-drawing = Cove can’t turn the drawing in its own file. Choose File > Export Image… to save a turned copy, then drag the copy.
drag-details = { $save } to save the Inspector changes, then drag this photo again.
drag-markdown-unsaved = { $save } to save your edits, then drag the file again.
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
pdf-open-failed = This file is damaged or isn't a real PDF.
pdf-no-pages = The document has no pages.
# Shown after "Could not save:" and similar when the window closed first.
pdf-document-closed = the document closed
pdf-keep-original-failed = could not keep the original version: { $error }
pdf-save-failed = Could not save: { $error }
# A save failed inside the PDF library: its own words go to the log, not here.
pdf-save-failed-internal = Could not save this file because of an internal problem with the PDF. Your changes are still in this window — export a copy to keep them.
# A save failed because the file is locked in Finder. The window writes nothing more after a failed save, so this does not ask to unlock it.
pdf-save-failed-locked = Could not save this file because it is locked in Finder. Your changes are still in this window — export a copy to keep them.
pdf-save-unwritten = Some changes could not be saved to this file. To keep them, export a copy.
pdf-unsaved-title = Close without saving your changes?
pdf-unsaved-failed = Cove could not save your latest changes to this file. Export a copy to keep them, or close without them.
# Words typed into a note, text box or form field that the PDF cannot hold.
pdf-unsaved-words = Cove could not save the words you typed. To keep them, cancel and copy or change them first.
pdf-unsaved-discard = Close Without Saving
pdf-unsaved-export = Export a Copy…
pdf-save-stopped = Cove could not save your latest changes to this file and will not try again, as that could damage it. They are still in this window: export a copy to keep them.
image-unsaved-failed = Cove could not save your latest changes to this image. Export a copy to keep them, or close without them.
# The photo in the window is not the one that could not be saved.
image-unsaved-named = Cove could not save your latest changes to “{ $name }”. Export a copy to keep them, or close without saving.
image-unsaved-several = { $count ->
    [one] Cove could not save your latest changes to “{ $name }” and { $count } other image. Export a copy of each to keep them, or close without saving.
   *[other] Cove could not save your latest changes to “{ $name }” and { $count } other images. Export a copy of each to keep them, or close without saving.
}
image-unsaved-unopened = Cove could not open “{ $name }”, so your changes to it could not be saved.
image-unsaved-details = Cove could not save the description or keywords you typed. An exported copy won't include them, so copy them first to keep them.
pdf-nothing-to-paste = There is nothing to paste.
# Something else changed the PDF between pressing Paste and the paste.
pdf-paste-refused = Nothing was pasted because this PDF changed. Paste again.
# Print or Export waits for a paste, a drop, a Loupe, or pages still being read.
arrival-wait = Waiting for something you added to arrive…
# The same wait has taken long, or a window waits for it before closing.
arrival-late-title = Something you added has not arrived yet
arrival-late-detail = If you go on now, it may be left out. Cancel to wait in this window.
arrival-go-on = Go On Without It
# Shown after an error prefix when pasting was interrupted.
pdf-pasting-stopped = pasting stopped
pdf-file-dialog-failed = Could not show the file dialog: { $error }
pdf-bookmarks-no-home = Bookmarks cannot be saved: HOME is not set
pdf-bookmarks-read-failed = Could not read your bookmarks: { $error }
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
pdf-fit-page = Fit Page
reading-fit-page = Fit Page
pdf-fit-width = Fit Width
pdf-view-two-pages = Two Pages
pdf-undo = Undo
pdf-redo = Redo
pdf-rotate-left = Rotate Left
pdf-rotate-right = Rotate Right
pdf-inspector = Inspector
pdf-markup = Markup

# Search field.
pdf-search = Search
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
# The same where inches are the usual unit, as in the United States.
pdf-inspector-page-size-value-inches = { $width_in } × { $height_in } in ({ $width_mm } × { $height_mm } mm)
pdf-loading = Loading…

# Sidebar tabs and lists.
pdf-tab-pages = Pages
pdf-tab-contents = Contents
pdf-tab-notes = Highlights and Notes
pdf-tab-bookmarks = Bookmarks
pdf-no-outline = No table of contents
pdf-no-outline-detail = This document has no outline.
pdf-no-bookmarks = No bookmarks
# $keys is the shortcut as the platform writes it, such as Ctrl+D.
pdf-no-bookmarks-detail = Press { $keys } to bookmark a page.
# When no shortcut is set for bookmarking.
pdf-no-bookmarks-detail-unbound = Bookmarked pages show here.
pdf-bookmark-page-badge = p. { $page }
pdf-rename-bookmark = Rename Bookmark
reading-bookmarked = Remove Bookmark
reading-remove-bookmark = Remove Bookmark
pdf-remove-bookmark = Remove Bookmark

## Page editing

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
pages-read-failed = Could not read the file: { $error }
pages-insert-cancelled = Nothing was added because this PDF's pages changed first. Try again.
pages-insert-busy = Another change to this PDF is still in progress. Finish it or wait a moment before adding more pages.
pages-at-least-one = A document needs at least one page.
pages-crop-needs-area = Choose an area with the Select Area tool first.
pages-change-failed = Could not change the pages: { $error }
pages-no-redactions = There were no redactions to apply.
pages-redactions-applied = { $count ->
    [one] Applied { $count } redaction.
   *[other] Applied { $count } redactions.
}
pages-forget-versions-failed = Could not delete earlier versions: { $error }
pages-redact-wait = Another change to this PDF is still open or in progress. Finish it or wait a moment, then try again.
pdf-editing-elsewhere = Cove didn’t carry this out because this PDF is still being edited in another tab or window. Finish editing there, then try again.
pages-redact-title = Apply redactions?
pages-redact-body = { $count ->
    [one] Text, images, and fully covered drawings under this mark are removed, along with any comments, markup, or form answers it touches. The mark becomes a solid box. This can't be undone, and earlier versions Cove keeps are deleted.
   *[other] Text, images, and fully covered drawings under these { $count } marks are removed, along with any comments, markup, or form answers they touch. The marks become solid boxes. This can't be undone, and earlier versions Cove keeps are deleted.
}
# Button that applies redactions.
pages-redact-apply = Apply

## PDF export

# Heading of the export dialog and title of its file dialog.
pages-export-title = Export
pages-export-format = Format
pages-export-reduce = Reduce file size (images at 150 dpi)
pages-export-flattened = Flattened Copy…
pages-export-clean = Clean Copy…
pages-export-without-marks = Clean copy without highlights, notes or markup
pages-export-without-marks-detail = Highlights, notes, text boxes, drawings, stamps and signatures are left out. Applied redactions stay hidden. Redaction marks not yet applied are left out too, so the words under them show. The pages, links and filled-in fields stay as they are, and this PDF keeps all its markup.
pages-export-flatten = Flatten annotations and form fields
pages-export-flatten-detail = Markup and filled-in fields become part of the pages and can no longer be edited. Redaction marks you haven't applied yet are left out, so what's under them stays visible.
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
# The same for a copy without highlights, notes or markup.
pages-export-clean-file-name = { $name } (clean copy)
# Suggested file name when the document's own name is unknown.
pages-export-untitled = document
pages-export-same-file = Export to a new file; this document saves itself.
pages-export-exporting = Exporting “{ $name }”…
pages-export-done = Exported “{ $name }”.
pages-export-done-images = Exported { $count } images.
pages-export-failed = Could not export: { $error }
# Shown after "Could not export:" when exporting was interrupted.
pages-export-stopped = exporting stopped
# Shown after "Could not export:".
pages-export-page-too-large = page { $page } is too large at { $dpi } dpi, so no files were created. Choose a lower resolution and try again.
pages-export-pages-gone = Export was canceled because the chosen pages are no longer in this PDF.

## Start window

# Under the app name in a window with no file open.
app-start-open = Open…
# The heading over the start window's recent files.
# Opens the full list of recent files, in the start window.
# The title of the start window's full list of recent files.
# The placeholder of that list's search field.
# Shown when no recent file matches the search.
app-preview-stale = This file changed after its preview was made. Click it again to open it as it is now.
app-still-saving = This window is still saving its changes, so it stayed open. Try again in a moment.
app-share-still-saving = This file is still being saved, so it was not shared. Try again in a moment.
# Share, when the file on the disk is no longer the one the window shows.
share-changed = Nothing was shared because another app changed this file.
share-missing = Nothing was shared because this file was moved or deleted.
# $kind is one of the app-kind- names below.
app-viewer-missing = { $kind }: this viewer is not built yet.
app-cannot-open = Cove can't open this kind of file.
app-cannot-read = Cove can't read this file: { $error }
file-empty = This file is empty (0 bytes).
file-gone = This file is no longer in the folder.
file-no-access = Cove isn't allowed to read this file.
file-details = Details
folder-next-file = Next File
folder-previous-file = Previous File
folder-next-tip = Next File: { $name }
folder-previous-tip = Previous File: { $name }
folder-marked-photo = Export the marked-up photo before moving to another file.
folder-marked-svg = Save or export the marked-up SVG drawing before moving to another file.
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

app-link-open-failed = Could not open { $uri }: { $error }
app-copy-no-pixels = the area has no pixels
app-copy-failed = Could not copy to the clipboard

## Printing

print-failed = Could not print: { $error }
print-stopped = Printing stopped
# $pages lists page numbers, such as 3 or 3, 5; $count is how many.
print-pages-blank = { $count ->
    [one] Page { $pages } could not be drawn, so its sheet came out blank.
   *[other] Pages { $pages } could not be drawn, so their sheets came out blank.
}
print-unavailable = Printing is not available on this system yet.

## File dialogs

dialog-open = Open
dialog-filter-all = All supported files
dialog-filter-pdf = PDF documents
dialog-filter-images = Images
dialog-filter-svg = SVG drawings
dialog-filter-markdown = Markdown
dialog-choose-signatures = Choose the signatures folder
dialog-choose-versions = Choose the version history folder
dialog-choose-bookmarks = Choose a folder for bookmarks

## Command line

# The text of prev --help. Keep the option names (-h, --help, -V,
# --version) and "prev [FILE]..." as they are; reflow the rest freely.
usage-help =
    Usage: prev [FILE]...
           prev --mcp

    View and edit PDFs, Markdown files, photos and SVGs. Files open in windows
    of the running prev, which starts if needed.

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
settings-input-language = Input Language
settings-input-language-system = Follow the keyboard layout
settings-input-language-note = Sets the side an empty text field starts on. Text you type keeps its own direction.

settings-appearance-system = System
settings-appearance-light = Light
settings-appearance-dark = Dark
settings-colors-cove = Cove
settings-colors-system = System Accent
settings-colors-custom = Custom
settings-colors-cove-note = Cove’s warm palette with coral accents, in light and dark.
settings-system-accent-note = Colors are built from the system's accent color.
settings-system-accent-none = No system accent color is set, so Cove uses Cove Coral. Choose Custom to pick your own.
settings-accent-chosen-note = Colors are built from the color chosen below.
settings-animations = Animations
settings-animations-note = Sliding bars and panels, gliding pages, and softly fading menus and dialogs.
settings-animations-reduced = Off while the system asks for reduced motion.
settings-recent-previews = Show previews of recent files
settings-recent-previews-note = Start shows a small preview of each recent PDF, photo, drawing or Markdown file. Turn this off to show file icons without reading files for previews.
settings-tone-light-only = Used in light mode.
settings-storage-signatures = Signatures folder
settings-storage-versions = Version history folder
settings-storage-bookmarks = Bookmarks file
settings-storage-apply = Apply
settings-storage-choose = Choose…
# $file is where the settings file is.
settings-storage-note = Moving the bookmarks file copies your bookmarks and note folders over and leaves the old files intact. If a bookmarks file is already there, Cove uses it as it is. Signatures and version history stay where they were; move them over to keep using them. Cove app settings are saved in { $file }.
settings-storage-show-in-finder = Show in Finder
settings-storage-note-no-path = Moving the bookmarks file copies your bookmarks and note folders over and leaves the old files intact. If a bookmarks file is already there, Cove uses it as it is. Signatures and version history stay where they were; move them over to keep using them.
settings-save-failed = Could not save settings: { $error }
settings-no-location = No settings location: HOME is not set
settings-full-path = Use a full path, such as ~/Documents/Cove.
settings-path-is-folder = { $path } is a folder, not a file.
settings-folder-missing = There is no folder { $path }. Create it first, or choose one.
settings-path-is-file = { $path } is a file, not a folder.
settings-cannot-write = Cove can't write in { $path }: { $error }.
settings-note-folders-move-failed = Bookmarks stayed where they were because Cove couldn’t copy note folders to { $path }: { $error }. Fix that or choose another folder, then try again.
settings-bookmarks-move-failed = Bookmarks stayed where they were because Cove couldn’t copy them to { $path }: { $error }. Fix that or choose another location, then try again.

## Export dialog

# Title of the export dialog, and of the save dialog it opens.
export-title = Export
# Section headings in the export dialog.
export-format = Format
export-quality = Quality
export-size = Size
# Button that goes on to choose where to save the export.
export-choose = Export…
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
# Tips of the lock between an SVG picture's own width and height.
export-aspect-locked = Aspect ratio locked
export-aspect-unlocked = Aspect ratio unlocked (fits centered)
# $error is the system's reason.
export-dialog-failed = Could not show the save dialog: { $error }
# $path is where the file was saved.
export-done = Exported { $path }
export-failed = Could not export: { $error }
# Shown if exporting ends unexpectedly.
export-stopped = exporting stopped

## Image window

# Shown when the user tries to edit (crop, rotate, adjust) an image that has markup.
image-marked-no-edit = To edit this image, remove its markup and close the markup bar. Export saves only visible marks.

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
image-revert-markup = Export or discard this photo’s markup before you revert it.
image-save-failed = Could not save { $path }: { $error }
# A photo's save failed because the file is locked in Finder; the next save tries again.
image-save-failed-locked = Could not save { $name } because it is locked in Finder. Unlock it there, then save again.
image-markup-start-failed = Could not start the markup: { $error }
image-cannot-edit = Animations and SVG drawings can't be edited.
image-cannot-mark-up = Animations can't be marked up.
image-mark-up-wait = Wait for the edit to finish, then mark up.
image-mark-wait = Nothing was added because this photo is still opening. Try again in a moment.
image-mark-failed = Nothing was added because this photo could not be marked up.
image-mark-arriving = Cove is still adding something to this photo. Try again in a moment.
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
# Something dropped on a photo arrived after another photo was opened.
image-drop-missed = Nothing was added because you moved to another photo first. Go back and try again.
image-drag-failed = Could not start dragging.
image-picture-save-failed = Could not save the picture in your Downloads folder.
image-open-failed = This file is damaged or isn't a real picture.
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
# Toolbar tooltips.
image-fit = Fit to window
image-undo = Undo
image-redo = Redo
# Tooltip and panel title.
image-inspector = Inspector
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
image-location-unread = Cove couldn’t read all of this photo’s details. They may include a location.
image-location-place = This photo’s details include a place, possibly exact coordinates. Use Remove Location Info to clear it.
image-keywords-description = Keywords and Description
image-keywords-hint = Keywords, separated by commas
image-description = Description
image-keywords-unsupported = Keywords can be saved in JPEG, PNG and WebP files.
# Heading over the earlier versions of the file.
image-revert-to = Revert To
image-no-versions = No earlier versions.
image-revert = Revert
revert-saving = Saving your changes…
revert-running = Reverting…
# A version's file size; $size is a number such as 512 or 1.5.
image-size-kb = { $size } KB
image-size-mb = { $size } MB
# Asked when closing a window whose markup was not exported. $count is
# how many images have such markup.
image-close-title = Close without exporting the markup?
image-export-notes = Export saves note icons without the note text. Use Text to add the words to the image.
image-close-body = { $count ->
    [one] Markup on an image lasts only while its window is open. Export the image to keep it: the markup is drawn into the copy you save.
   *[other] Markup on images lasts only while their window is open. Export each image to keep it: the markup is drawn into the copy you save.
}
image-close-anyway = Close Anyway

## Markdown

# Shown if reading the file ends unexpectedly.
markdown-reading-stopped = reading stopped
markdown-read-failed = This file is damaged or isn't plain text.
markdown-draw-failed = Could not draw the document
# A Markdown file's save failed because it is locked in Finder; ⌘S tries again.
markdown-save-failed-locked = Could not save this file because it is locked in Finder. Unlock it there, then save again.
# Under the export's size choices.
markdown-export-size = The whole document, { $width } × { $height } pixels
# The quiet line above a note that begins with lines such as "title: …" between
# two "---". The page leaves those lines out; a click shows or hides them.
markdown-front-closed = This note begins with hidden document information
markdown-front-open = Document information
# Stands where a picture in a note is that Cove does not show and that has no
# description, such as one on the internet or a file that is gone.
markdown-picture = Picture
# In the export window, when the note is so long that the whole picture is made
# smaller than the size chosen.
markdown-export-small = This note is too long for one picture at this size. It will be scaled down, so the text may be hard to read. Printing the note keeps it readable.
# In the export window, and beside the print window, when the page shows the
# descriptions of pictures, or a placeholder, instead of the pictures.
markdown-output-pictures = { $count ->
    [one] One picture is not shown in this note. Only its description or a placeholder is included.
   *[other] { $count } pictures are not shown in this note. Only their descriptions or placeholders are included.
}
# Print was chosen again while the pictures and diagrams are still being read.
markdown-print-waiting = This note is still being prepared for printing.
# The text or its size changed after Print was chosen; nothing was printed.
markdown-print-changed = The note changed before it could be printed. Print it again.
# Search results.
markdown-match = { $current } of { $total }
# Placeholder of the search field.
markdown-search = Search
# Tooltip and panel title.
markdown-inspector = Inspector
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
error-pdf-pages-listed-twice = this PDF lists the same pages twice, so its pages can’t be added, moved, or deleted
error-pdf-password-protected = the document is password protected; open it and copy its pages instead
error-pdf-no-pages = no pages to extract
error-pdf-crop-outside = the crop area is outside the page
error-pdf-closed = document closed
error-pdf-saved-unreadable = the saved document no longer opens
error-pdf-saved-lost-notes = the saved document was missing notes, so Cove kept the file as it was
error-pdf-writes-stopped-failed = an earlier save of this file failed, so Cove does not try again: saving again could damage it. Your changes are still in this window; export a copy to keep them.
pdf-half-redacted = Redaction didn't finish, so Cove won't overwrite your file. Your file on disk still has everything up to your last save. Close this window and reopen it. A copy exported from here may still contain what you meant to remove.
error-image-read = cannot read the file: { $detail }
error-image-invalid = the image is damaged or invalid: { $detail }
error-image-too-large = this image is too large to open in Cove
# $library is a program name, such as libheif.
# $format is an image format name, such as HEIC.
error-image-unsupported = { $format } images are not supported yet
error-image-encode = cannot encode the image: { $detail }
error-exif-malformed = the EXIF data is malformed
error-settings-read = cannot read settings: { $detail }
error-settings-invalid = invalid settings: { $detail }
error-remove-location = could not remove the location: { $error }
error-location-unsupported = location info can be removed from JPEG, PNG, HEIC, WebP and TIFF files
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
menu-clear-recent = Clear Menu
menu-close = Close Window
menu-export = Export…
menu-export-flattened = Export Flattened Copy…
menu-export-clean = Export Clean Copy…
menu-share = Share
menu-print = Print…
menu-edit = Edit
menu-undo = Undo
menu-redo = Redo
menu-cut = Cut
menu-copy = Copy
menu-paste = Paste
# A picture file copied in Finder; the other choice is Add to This PDF.
menu-paste-on-page = Paste on This Page
menu-select-all = Select All
menu-find = Find
menu-find-next = Find Next
menu-find-previous = Find Previous
menu-view = View
menu-hide-sidebar = Hide Sidebar
menu-thumbnails = Pages
menu-contents = Contents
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
menu-remove-bookmark = Remove Bookmark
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

# Settings tabs; Appearance and Storage use settings-appearance and
# settings-storage.
settings-tab-general = General
settings-whats-new = What’s New
settings-tab-reading = Reading
settings-tab-agents = Agents
settings-tab-assistant = Assistant
settings-assistant-lead = The Assistant button opens:
settings-assistant-external = External AI app
settings-assistant-external-detail = Opens a Mac app you choose. Right-clicking text or a figure copies it and switches to the app so you can paste with ⌘V.
settings-assistant-panel-detail = Chat about the open document in a panel inside Cove.
settings-assistant-panel = Built-in side panel
settings-assistant-choose = Choose…
settings-assistant-clear = Clear
settings-assistant-none = No models yet. Add one below: a local model, such as Ollama's, stays on this computer; a cloud model needs an API key from its provider.
settings-assistant-in-use = In use
settings-assistant-use = Use
settings-assistant-remove = Remove
settings-assistant-add = Add a Model
# The menu entry for a server that speaks OpenAI's API.
settings-assistant-compatible = OpenAI-compatible server
# $example is a model name.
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
settings-allow-outside-control-note = AI agents can read and change your files in Cove. Cove asks before each new agent.
# $agents is a list of agent names.
settings-allowed-agents = Allowed: { $agents }
settings-forget-agents = Forget
# $agent is the agent's name.
agent-prompt-title = Allow { $agent } to control Cove?
agent-prompt-body = { $agent } asks to use Cove's outside control, to read your open files and change them. You can turn outside control off in Settings.
agent-prompt-allow = Allow
agent-prompt-deny = Don't allow
settings-ask-before-note = Ask before an agent:
settings-ask-reading = Reads a file
settings-ask-viewing = Changes the view or a window
settings-ask-marking-up = Marks up a file
# The prompt before an agent's tool runs; $agent is the agent's name.
agent-ask-read = Let { $agent } read this file?
agent-ask-view = Let { $agent } change the view?
agent-ask-markup = Let { $agent } mark up this file?
# $tool is the name of what the agent asks to do, such as Highlight text.
agent-ask-body = { $agent } asks to use “{ $tool }”. Settings chooses what Cove asks about.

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
# $model is the model's name.
assistant-switched = Now talking to { $model }.
assistant-add-another = Add a model…
# A heading in the model menu for models on this computer; $provider is
# the server, such as Ollama.
assistant-group-local = { $provider } on this computer
# A heading for models on another computer; $host is its address, such
# as 192.168.4.61.
assistant-group-remote = { $provider } at { $host }
# Why the assistant's model did not answer. $model is the model's name,
# such as local-model; $provider is who serves it, such as Anthropic or Ollama.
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
# The right-click Look Up row when the selection is too long to quote whole.
pdf-look-up-plain = Look Up
# The right-click submenu holding the view, sharing and printing commands.
reading-view-share-print = View, Share and Print
# The Markdown right-click row that searches the document for a long selection.
markdown-search-document = Search This Document
# The thumbnail right-click submenu holding Insert Blank Page and Insert from File.
pages-insert-pages = Insert Pages
pdf-search-web = Search with Google
pdf-open-link = Open Link
reading-page = Page
reading-one-page = One Page
reading-two-pages = Two pages side by side
reading-move-page = Hand
reading-bookmark = Add Bookmark
reading-more-marks = More marking tools
reading-pen = Pen
reading-text = Text
reading-shape = Shape
reading-page-tools = Page Tools
reading-choose-app = Choose application…
reading-invalid-app = Choose a Mac application.
reading-launch-error = Could not open the Assistant application. { $error }
reading-no-app = No app chosen

## Name popover and rename

rename-saving = Saving…
# The Rename popover's title, and where the file is (on hover).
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
toolbar-customize-full-screen-hint = Shared by wide windows and full screen.
toolbar-customize-tool-tip = Drag to move it, or drag it off the bar to remove it.
toolbar-reset = Reset to Default
toolbar-done = Done
toolbar-item-sidebar = Sidebar
toolbar-item-back = Back
toolbar-item-forward = Forward
toolbar-item-assistant = Assistant
toolbar-item-fit-width = Fit Width
toolbar-item-fit-page = Fit Page
toolbar-item-rotate-right = Rotate Right
toolbar-item-mark-up = Markup
toolbar-item-info = Inspector
toolbar-item-share = Share
toolbar-item-bookmark = Bookmark
toolbar-item-add-note = Add Note
reading-add-note = Add Note
reading-note-stop = Stop Adding Notes
toolbar-item-undo = Undo
toolbar-item-redo = Redo
toolbar-item-rotate-left = Rotate Left
toolbar-item-zoom-out = Zoom Out
toolbar-item-zoom-in = Zoom In
toolbar-item-one-page = One Page
toolbar-item-split = Split View
toolbar-item-two-pages = Two Pages

reading-tools = Tools
reading-search-clear = Clear Search
reading-search-active = Search: “{ $query }”, { $status }
reading-tips = Cove Tips
tips-subtitle = Handy things Cove can do while you read.
tips-done = Done
tips-more = More Tips
tips-fewer = Fewer Tips
tips-group-reading = Reading
tips-group-moving = Getting around
tips-group-grading = Marking up
tips-group-pages = Pages and files
tips-group-editing = Editing
tips-group-files = Copying and exporting
# Each tip has a short title and one short line.
tips-zoom = Zoom in and out
tips-zoom-pinch = Or pinch on the trackpad, or hold ⌘ and scroll.
tips-zoom-buttons = Or use the bar's zoom buttons, or hold ⌘ and scroll.
tips-markup = Mark up the page
tips-markup-line = Pens, highlights, notes and signatures.
tips-ask = Ask about a passage
tips-ask-line = Right-click text and choose Ask Assistant.
tips-laser = Point with the laser
tips-laser-line = Point at the page without marking it.
tips-look-up = Look up a word
tips-look-up-line = Force Click it, or right-click and choose Look Up.
tips-peek = Peek at a link
tips-peek-line = Force Click a link to preview its page.
tips-sharpen = Sharpen a blurry picture
tips-sharpen-line = Right-click it and choose Sharpen Image.
tips-paper = Read in dim light
tips-paper-line = Choose ⋯ → Paper, then Hearth or Night.
tips-locks = Keep your place
tips-locks-line = ⋯ → Reading Locks stops zooming or scrolling.
tips-pan = Move around the page
tips-pan-line = Hold ⌘ and drag, or switch to the Hand.
tips-back = Go back after a link
tips-back-line = Return to where you were, then forward.
tips-go-to-page = Jump to a page
tips-go-to-page-line = Click the page number and type one.
tips-search = See every match
tips-search-line = Show All Results lists them by section.
tips-bookmark = Bookmark a page
tips-bookmark-line = Your bookmarks are listed in the sidebar.
tips-sidebar = Switch the sidebar
tips-sidebar-line = Pages, contents, notes and bookmarks.
tips-split = Compare side by side
tips-split-line = Choose ⋯ → Split View, or drag a tab to an edge.
tips-tool-letters = Switch tools with a letter
tips-tool-letters-line = Hover over a tool to see its letter.
tips-forms = Fill in a form
tips-forms-line = Click a field and type. Cove saves it.
tips-sign = Sign a page
tips-sign-line = Choose Sign in the Markup toolbar.
tips-stamp = Stamp an image
tips-stamp-line = Copy an image, then paste it on the page.
tips-notes = Sort your notes
tips-notes-line = Group them into folders in Highlights and Notes.
tips-delete-pages = Delete pages safely
tips-delete-pages-line = Select their thumbnails first.
tips-drag-pages = Save pages as a new PDF
tips-drag-pages-line = Drag thumbnails to Finder or the Desktop.
tips-step-files = Go through a folder
tips-step-files-line = Or use the arrows on the Folder Bar.
tips-combine = Combine PDFs
tips-combine-line = Drop a PDF on a page, then Add to This PDF.
tips-toolbar = Make the toolbar yours
tips-toolbar-line = Choose ⋯ → Customize Toolbar…
tips-shortcuts = Change a shortcut
tips-shortcuts-line = Open Settings → Shortcuts and click a key.
tips-replaced-file = When another app replaces a file
tips-replaced-file-line = Cove stops saving to it. Use File → Export…

# Document tabs
menu-reopen-closed-tab = Reopen Closed Tab
settings-restore-session = Reopen windows and tabs after quitting
settings-restore-session-note = Remember open windows, tabs and reading positions on this Mac. Turning this off forgets the saved session. Opening a file directly skips it.
settings-session-error = Cove couldn’t update the saved session. Check that the settings folder is writable and try again.
session-file-unavailable = Cove couldn’t reopen a file. It may have moved, changed or become unavailable.
session-opening = Reopening…
menu-close-tab = Close Tab
menu-close-other-tabs = Close Other Tabs
menu-close-whole-window = Close Window
menu-previous-tab = Show Previous Tab
menu-next-tab = Show Next Tab
menu-merge-all-windows = Merge All Windows
tab-save-failed = Cove couldn't save the edits in this file. Open this tab to choose what to do.
tab-drag-out-hint = Drag out to open in a new window
settings-open-files-in = Open Files
settings-open-files-tabs = In Tabs
settings-open-files-windows = In Separate Windows

reading-go-to-note-page = Go to Page { $page }
reading-edit-note = Edit Note
reading-edit-text = Edit Text
reading-note-more = more
reading-note-less = less
reading-rename-bookmark = Rename Bookmark

markup-note-title-placeholder = Title (optional)
notes-delete = Delete { $kind }
pdf-context-add-note = Add Note
pdf-context-add-text = Add Text
pdf-context-bookmark = Add Bookmark
pdf-context-remove-bookmark = Remove Bookmark
pdf-context-share = Share…
pdf-context-recognize-text = Recognize Text on This Page
pdf-context-rerecognize-text = Re-recognize Text on This Page
pdf-context-own-text = Use the PDF’s Own Text
# For a picture, in a PDF or as a photo.
context-sharpen = Sharpen Image
context-sharpen-restore = Restore Original Image
context-sharpen-clear = Clear All Sharpened Images
context-sharpen-save = Save Enhanced Copy…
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
bookmarks-clear-title = { $count ->
    [one] Clear 1 bookmark?
   *[other] Clear all { $count } bookmarks?
}
bookmarks-clear-detail = This removes every bookmark from “{ $file }”. The PDF itself isn't changed.
bookmarks-clear-confirm = Clear Bookmarks
notes-clear-title = { $count ->
    [one] Clear 1 note?
   *[other] Clear all { $count } notes?
}
notes-clear-markups-title = { $count ->
    [one] Clear 1 mark?
   *[other] Clear all { $count } notes and markups?
}
notes-clear-detail = This removes { $breakdown } from “{ $file }”. Undo (⌘Z) brings them all back.
notes-clear-confirm = Clear All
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
settings-share-menu = Share Menu
settings-share-note = Choose which apps appear in the Share menu and put them in your preferred order. Cove saves your edits first before handing the file to another app.
settings-share-customize = Customize Share Menu…
# Short enough for one line in its fixed 40-point row; the row's title
# already names the app.
settings-share-web-short = Web app: drag in the file from Finder
settings-share-browser = Opens the file in a browser tab.
settings-share-missing = Not found
settings-share-picker = Choose apps for the Share menu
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
app-start-clear-body = This empties Cove’s recent files on the Start screen and in the File menu. Your files aren’t touched.
app-start-clear-confirm = Clear
app-start-menu-open = Open
app-start-menu-reveal = Show in Finder
app-start-menu-remove = Remove from Recents
# Open… becomes Open Both (Open 3, …) while several recent
# files are picked; its ▾ and their right-click menu offer the three ways.
app-start-open-both = Open Both
app-start-open-count = Open { $count }
app-start-open-choices = More ways to open
app-start-open-in-tabs = In Tabs
app-start-open-in-split = In Split View
app-start-open-in-windows = In Separate Windows
app-start-menu-open-tabs = Open in Tabs
app-start-menu-open-split = Open in Split View
app-start-menu-open-windows = Open in Separate Windows
app-start-open-missing = { $count ->
    [one] Couldn’t find { $names }, so Cove skipped it. It may have been moved, renamed or deleted.
   *[other] Couldn’t find { $names }, so Cove skipped them. They may have been moved, renamed or deleted.
}
settings-open-several-in = Open Several Files
settings-open-several-hint = Used by Open Both and Return when you select two or more recent files on Start. Split View takes exactly two files; more open in tabs.
app-start-no-match = No recent files match “{ $query }”
app-start-clear-filter = Clear Search
app-start-welcome = Welcome to Cove
app-start-subtitle = Read and mark up PDFs, Markdown files, photos and SVGs.
app-start-drop-here = Drop to open
app-start-drop-kinds = PDFs, Markdown files, photos and SVGs
app-start-cleared = No recent files
app-start-yesterday = Yesterday

markup-section-color = Color
markup-section-thickness = Thickness
markup-section-style = Style
markup-section-size = Size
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
markup-erase-text-boxes = Erase text boxes
markup-erase-text-boxes-hint = Only applies to the Stroke Eraser.
markup-eraser-object-hint = Erase whole strokes
markup-eraser-circle-hint = Erase where you drag
markup-eraser-small = Small
markup-eraser-medium = Medium
markup-eraser-large = Large
markup-note-color-hint = New notes use this color.
markup-note-color = Note Color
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
markup-customize-drop-remove = Release to remove “{ $item }” from the bar.
markup-default-set = …or drag the default set into the bar.
markup-pin-pen-color = Pen Color
markup-pin-pen-thickness = Pen Thickness
markup-pin-eraser-mode = Eraser Mode
markup-pin-highlight-color = Highlight Color
markup-pin-highlight-style = Highlight Style
markup-pin-text-color = Text Color
markup-pin-text-size = Text Size
markup-pin-redact-fill = Redact Fill
markup-setting-value = { $setting }: { $value }
markup-text-size-smaller = Smaller text
markup-text-size-larger = Larger text

## Reading Markdown, photos and SVG

reading-filmstrip = Filmstrip
reading-one-word = 1 word
reading-word-count = { $count } words
reading-text-size = Text Size
reading-text-size-tip = Text Size (pt)
reading-point-unit = pt
reading-no-matches = No matches
reading-width-label = Reading Width
reading-width-focused = Focused
reading-width-full = Full
reading-more = More
reading-copy-all-markdown = Copy All as Markdown
reading-export-image = Export Image…
svg-copy-png = Copy as PNG @2x
svg-copy-source = Copy SVG Source
svg-export-png = Export PNG @2x…
reading-cove-tips = Cove Tips
tips-text-size = Change the text size
tips-text-size-line = Also in ⋯ → Page Layout.
tips-find = Find a word
tips-find-line = Type in the Search field on the bar.
tips-outline = Jump to a heading
tips-outline-line = Open the Contents from the bar.
tips-edit-markdown = Edit the Markdown
tips-edit-markdown-line = Click any passage in Preview to edit it there.
tips-width = Choose a reading width
tips-width-line = ⋯ → Page Layout, then Focused or Full.
tips-copy-markdown = Copy the whole note
tips-copy-markdown-line = Choose ⋯ → Copy All as Markdown.
tips-export-image = Save it as a picture
tips-export-image-line = Choose ⋯ → Export Image…
tips-browse = Browse the folder
tips-browse-line = The arrow keys step through the filmstrip.
tips-image-tools = Crop or rotate a photo
tips-image-tools-line = Choose ⋯ → Image Tools.
tips-photo-markup = Mark up a photo
tips-photo-markup-line = Saving makes a copy. The original stays.
tips-adjust-color = Adjust color and light
tips-adjust-color-line = ⋯ → Image Tools → Adjust Color…
tips-resize = Resize a photo
tips-resize-line = ⋯ → Image Tools → Resize…
tips-versions = Go back to an earlier version
tips-versions-line = Open the Inspector and pick a version.
tips-location = Remove location info
tips-location-line = Open the Inspector and remove it.
tips-backdrop = Change the backdrop
tips-backdrop-line = Warm, white, dark or checkerboard.
tips-copy-png = Copy as a picture
tips-copy-png-line = Choose ⋯ → Copy as PNG @2x.
tips-pixel-grid = See the pixel grid
tips-pixel-grid-line = Shows at 600% zoom and above.
tips-copy-svg = Copy the SVG code
tips-copy-svg-line = Choose ⋯ → Copy SVG Source.
tips-export-png = Export at any size
tips-export-png-line = Choose ⋯ → Export Image…
reading-copy-code = Copy Code
reading-rename-confirm = Rename
menu-save = Save
menu-rename = Rename…
menu-reveal = Show in Finder
menu-revert-to = Revert To…
menu-first-page = First Page
menu-last-page = Last Page
menu-customize-toolbar = Customize Toolbar…
menu-help = Help
pdf-context-copy-link = Copy Link
reading-done = Done
reading-characters = Characters
reading-headings = Headings
reading-rename-file = Rename…
reading-reveal-file = Show in Finder
reading-copy = Copy
reading-copied = Copied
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
reading-copy-image = Copy Image
reading-print = Print…
reading-share = Share…
reading-export = Export…
reading-crop = Crop
reading-adjust-color = Adjust Color…
reading-resize = Resize…
reading-markup = Markup
reading-image-details = Inspector
reading-rotate-left = Rotate Left
reading-rotate-right = Rotate Right
reading-flip-horizontal = Flip Horizontal
reading-flip-vertical = Flip Vertical
reading-cancel = Cancel
reading-save = Save
reading-save-copy = Save Copy…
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
color-picker-recent = Recent
color-picker-replace = Replace a Swatch…
color-picker-replace-hint = Click a swatch to put this color in its place.
color-picker-restore = Restore Default Swatches
color-picker-custom = Custom color…
settings-accent-tuned = Cove fine-tunes this color slightly so text stays easy to read.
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
notes-copy = Copy Text
notes-delete-note = Delete Note
share-customize-title = Customize Share Menu
share-customize-hint = Drag to reorder, or use the arrows. Switch off any you never use.
share-add-app = Add App…
share-remove-app = Remove from Share Menu
share-restore = Restore Defaults
reading-back = Back
reading-forward = Forward
markdown-edit = Edit Markdown
markdown-edited = Edited
markdown-saving = Saving…
markdown-source = Source
markdown-split = Split
markdown-preview = Preview
markdown-more-formatting = More Formatting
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
pdf-revert-unsaved = This PDF still has changes that aren’t saved. Finish them, then revert.
pdf-live-reload-dirty = This PDF changed on disk. Your edits are kept — Export a copy or reopen to see the updated file.
laser-trail = Trail
laser-trail-hint = Fades behind the pointer
laser-dot = Dot
laser-dot-hint = Just the dot, no tail
laser-edge-bounce = Edge Bounce
laser-hint = Pointing only. Never changes your file.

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

menu-link-scrolling = Link Scrolling

settings-width-margins = Page Margins
settings-width-edge = Edge to Edge
settings-width-small = Small
settings-width-medium = Medium
settings-width-wide = Wide
settings-width-extra-wide = Extra Wide
settings-width-hint = Used for Fit Width and when you zoom out until the page fits.
settings-recognize-text-note = Automatically make text in scanned PDFs selectable and searchable on this Mac. Also applies to photos in Markup.
settings-default-paper = Default Paper
settings-default-paper-hint = PDF and Markdown files open on this paper. To change one file, use ⋯ → Paper.
settings-pdf-layout = PDF Page Layout
settings-pdf-layout-hint = For PDFs you haven't read yet. A PDF you've read, or a new one in a folder you've read, opens the way you left it.

menu-paper-original = Original
menu-paper-night = Night
menu-paper-hearth = Hearth

# Edit menu commands and explanations of the short Undo and Redo controls.
undo-typing = Undo Typing
redo-typing = Redo Typing
undo-formatting = Undo Formatting
redo-formatting = Redo Formatting
undo-checkbox = Undo Checkbox
redo-checkbox = Redo Checkbox
undo-revert = Undo Revert
redo-revert = Redo Revert
undo-form-entry = Undo Form Entry
redo-form-entry = Redo Form Entry
undo-move = Undo Move
redo-move = Redo Move
undo-erase = Undo Erase
redo-erase = Redo Erase
undo-delete-marks = Undo Delete Marks
redo-delete-marks = Redo Delete Marks
undo-rotate-pages = Undo Rotate Pages
redo-rotate-pages = Redo Rotate Pages
undo-move-pages = Undo Move Pages
redo-move-pages = Redo Move Pages
undo-delete-pages = Undo Delete Pages
redo-delete-pages = Redo Delete Pages
undo-insert-pages = Undo Insert Pages
redo-insert-pages = Redo Insert Pages
undo-crop-pages = Undo Crop Pages
redo-crop-pages = Redo Crop Pages
undo-sharpen-images = Undo Sharpen Images
redo-sharpen-images = Redo Sharpen Images
undo-rotate = Undo Rotate
redo-rotate = Redo Rotate
undo-flip = Undo Flip
redo-flip = Redo Flip
undo-crop = Undo Crop
redo-crop = Redo Crop
undo-resize = Undo Resize
redo-resize = Redo Resize
undo-adjust-color = Undo Adjust Color
redo-adjust-color = Redo Adjust Color
undo-sharpen = Undo Sharpen
redo-sharpen = Redo Sharpen
undo-add-note = Undo Add Note
redo-add-note = Redo Add Note
undo-edit-note = Undo Edit Note
redo-edit-note = Redo Edit Note
undo-delete-note = Undo Delete Note
redo-delete-note = Redo Delete Note
undo-add-text-box = Undo Add Text Box
redo-add-text-box = Redo Add Text Box
undo-edit-text-box = Undo Edit Text Box
redo-edit-text-box = Redo Edit Text Box
undo-delete-text-box = Undo Delete Text Box
redo-delete-text-box = Redo Delete Text Box
undo-add-highlight = Undo Add Highlight
redo-add-highlight = Redo Add Highlight
undo-edit-highlight = Undo Edit Highlight
redo-edit-highlight = Redo Edit Highlight
undo-delete-highlight = Undo Delete Highlight
redo-delete-highlight = Redo Delete Highlight
undo-add-underline = Undo Add Underline
redo-add-underline = Redo Add Underline
undo-edit-underline = Undo Edit Underline
redo-edit-underline = Redo Edit Underline
undo-delete-underline = Undo Delete Underline
redo-delete-underline = Redo Delete Underline
undo-add-strikethrough = Undo Add Strikethrough
redo-add-strikethrough = Redo Add Strikethrough
undo-edit-strikethrough = Undo Edit Strikethrough
redo-edit-strikethrough = Redo Edit Strikethrough
undo-delete-strikethrough = Undo Delete Strikethrough
redo-delete-strikethrough = Redo Delete Strikethrough
undo-add-squiggly = Undo Add Squiggly
redo-add-squiggly = Redo Add Squiggly
undo-edit-squiggly = Undo Edit Squiggly
redo-edit-squiggly = Redo Edit Squiggly
undo-delete-squiggly = Undo Delete Squiggly
redo-delete-squiggly = Redo Delete Squiggly
undo-add-drawing = Undo Add Drawing
redo-add-drawing = Redo Add Drawing
undo-edit-drawing = Undo Edit Drawing
redo-edit-drawing = Redo Edit Drawing
undo-delete-drawing = Undo Delete Drawing
redo-delete-drawing = Redo Delete Drawing
undo-add-shape = Undo Add Shape
redo-add-shape = Redo Add Shape
undo-edit-shape = Undo Edit Shape
redo-edit-shape = Redo Edit Shape
undo-delete-shape = Undo Delete Shape
redo-delete-shape = Redo Delete Shape
undo-add-line = Undo Add Line
redo-add-line = Redo Add Line
undo-edit-line = Undo Edit Line
redo-edit-line = Redo Edit Line
undo-delete-line = Undo Delete Line
redo-delete-line = Redo Delete Line
undo-add-stamp = Undo Add Stamp
redo-add-stamp = Redo Add Stamp
undo-edit-stamp = Undo Edit Stamp
redo-edit-stamp = Redo Edit Stamp
undo-delete-stamp = Undo Delete Stamp
redo-delete-stamp = Redo Delete Stamp
undo-add-signature = Undo Add Signature
redo-add-signature = Redo Add Signature
undo-edit-signature = Undo Edit Signature
redo-edit-signature = Redo Edit Signature
undo-delete-signature = Undo Delete Signature
redo-delete-signature = Redo Delete Signature
undo-add-redaction = Undo Add Redaction
redo-add-redaction = Redo Add Redaction
undo-edit-redaction = Undo Edit Redaction
redo-edit-redaction = Redo Edit Redaction
undo-delete-redaction = Undo Delete Redaction
redo-delete-redaction = Redo Delete Redaction

image-tiff-read = Cove couldn’t read every page in this TIFF.
image-tiff-page-only = This TIFF has several pages. Export a copy of this page only. The original will stay unchanged.
image-depth-copy = This image has more color detail than Cove can save directly. Export a copy with less color detail instead. Your original stays unchanged.
image-layers-copy = This TIFF has Photoshop layers, which Cove can’t save. Export a copy without layers instead. Your original stays unchanged.
image-notes-copy = Cove can’t keep all of this photo’s details, such as its date, camera, or colors. Export a copy instead. Your original stays unchanged.
# The photo changed, or another one was opened, while the save window was open.
image-export-missed = Nothing was exported because the open photo changed while you chose where to save. Export it again.
image-export-no-details = The original photo is unavailable or has changed. The copy won’t include its details.
save-missing-folder = The folder is missing. Reconnect the drive or save a copy in another folder.
pdf-repaired-copy = Cove repaired this PDF to open it. Some pages may be incomplete. Export a recovery copy to keep the original intact.
pages-export-note-icons = Sticky notes will show only their icons. To keep the words, export a PDF without flattening it.
markup-missing-symbol = Some characters won’t appear in the saved copy. Replace them before sharing.
image-svg-save-title = Save a marked-up copy?
image-svg-save-body = Save a PNG beside the SVG. The original drawing stays unchanged. Closing without saving discards all unsaved markup.
