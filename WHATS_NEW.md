## New in this build

- **Zoom out without waiting.** On a trackpad, hold ⌘ and start a new scroll, and the page under the pointer zooms right away, even just after you scrolled. It works on either side of Split View and in every kind of file.
- **Zoom Lock tells you.** When a locked page won't zoom, Cove says so and shows an Unlock Zoom button. In Split View it also names the side.
- **Zoom buttons match the page you mean.** With two files in Split View, the zoom buttons and menus follow the page you last pointed at, so a lock or size limit on one no longer holds up the other. On photos and SVGs, the Fit button switches between the whole picture and actual size on every click, on either side.
- **Right-click and pan the other page on the first try.** In Split View, one right-click on the page you are not using opens its menu. Drag it with the Hand tool or ⌘ and it moves, while the page you are working in stays in use.
- **Split View edges and the divider answer.** A click near a page's edge reaches the page when there is no scroll bar there. You can also drag the divider in a Cove window that is behind another one.
- **Your turned SVG stays turned.** If another app changes an SVG you have rotated but not saved, Cove keeps your rotation.
- **Neater words and buttons.** Text sits clear of edges and level with what is beside it: file names in the top bar, Markdown lists, contents and code blocks, the Inspector, Export, Revert To, Settings and Combine Files. A wrong PDF password is explained right under its field.

## Also new since Cove 0.14.31

- **Markdown opens for editing where you were reading.** Choose Edit partway down a long note and the text opens at that same passage instead of at the top.
- **A small formatting bar while you edit Markdown.** Bold, Italic, Heading and List sit in the bar, and the ⋯ beside them has Code, Quote, Link, Checklist and Divider. Click Bold again to take it off, or Heading again for a smaller size. ⌘B, ⌘I and ⌘K work too, and Undo takes back one step at a time.
- **Tick checkboxes with a click.** While you edit a Markdown note, click a box in Split or Preview to tick or clear it, then save. While you are only reading, a stray click changes nothing.
- **Go back to an earlier version of a Markdown note.** Cove keeps what the note said before the first save each time you open it. Choose File > Revert To to pick a version. What you have now is kept as a version first.
- **Typing works the way it does in other Mac apps.** In notes, text boxes, form answers and the Markdown editor, Option-Delete takes a word and Command-Delete takes the line. A drag keeps selecting past the edge of the box, and Shift-click extends what you selected.
- **Double-click picks the whole word.** In a PDF, words with an apostrophe such as "don't" are now selected in one piece.
- **Slides print bigger.** A page that is wider than it is tall turns to fill upright paper. If a page can't be drawn, Cove tells you which sheet came out blank.
- **Dates and paper sizes the way your Mac writes them.** On a Mac set to US English, a file's details show dates like Dec 4, 2026 and paper as 8.5 × 11 in.
- **Easier on the eyes in Night and Hearth.** Form answers are typed on the page's own paper color instead of a bright white box.
- **Less waiting on big files.** The first save of a large file has less copying to do, and making a smaller PDF of scanned pages shrinks its pictures much sooner.
- **Steadier sliders.** Clicking a slider's knob without moving it no longer changes the value.
- **Export a clean copy.** Choose File > Export Clean Copy…, or turn it on in Export, to get a PDF without highlights, notes or other markup. Applied redactions stay redacted, your own file is not touched, and your bookmarks already stay on your Mac.
- **Arrange the Share menu by dragging.** Drag a row to where you want it. The arrow buttons still work too.
- **Fold long notes and highlights in the sidebar.** Choose "less" to shorten one you opened, or click a highlight a second time.
- **Split View zooms the page under the pointer.** You no longer have to click a page first. With three or more tabs, each name sits over its own page.
- **Drag an open file by its title.** Drop the title into Split View and it opens there with your edits. If you drag it to another app before saving, Cove tells you how to save first.
- **A clear way out when a save fails.** If a PDF can't be saved, ⌘S opens Export so you can keep a copy. ⌘S also saves details you typed in the Photo Inspector.
- **Notes and names that fit.** Note bubbles are sized to their words, and long note and bookmark names wrap neatly.
- **Safer pictures in Markdown.** A note shows pictures from its own folder and the folders inside it, not from elsewhere on your Mac.
- **Fewer hiccups.** Quitting, saving, printing and moving between controls with the keyboard are more reliable. If a page can't be exported as a picture, Cove no longer leaves half of the set behind.
- **Sharpen rescues much worse pictures.** It now works out what went wrong, then undoes it: a figure far out of focus, a photo of homework taken with a shaky hand, heavy JPEG blocks, dots from a printing press, pale pencil in a shadow, dark slides, and tiny formulas or labels.
- **Sharpen anything in a PDF.** Scans that were cut into strips sharpen as one page with no lines between them. Figures with see-through backgrounds and one-color stamps work too, and you can now crop or redact a page after sharpening it.
- **Fine-tune it while you watch.** Sharpen Image works at once and opens a small panel: pick Auto, Document, Photo or Motion and a strength, and compare it with the original with Before and After. More Options has finer detail, clean-up and faint ink.
- **Whole pages and whole scans.** Choose Sharpen Whole Page, or Sharpen All Scanned Pages. One Undo takes it all back, and you can stop at any time.
- **The same tool for photos.** Photos get the full Sharpen Image panel from ⋯, right-click and the menu bar. You can give it a shortcut in Settings > Shortcuts.
- **Truer photo colors and wider format support.** Wide-color and Display P3 photos now match macOS color rendering, grayscale and CMYK images open cleanly, and Remove Location checks every metadata block in WebP files.
- **More reliable everyday tools.** Right-click Paste works on PDF pages, inline math negative exponents display properly in Markdown, dragging from the photo filmstrip guards unsaved edits, sharing edited files to other apps keeps them intact, shortcuts stay blocked while sheets are open, and redactions, notes, OCR, and Undo behave cleanly across tabs and reloads.

## Cove 0.14.31

- **Grades stay on their own page.** In earlier versions, form boxes that shared a hidden drawing inside a PDF, export, or inserted page could make a typed grade appear on another student's page. Cove now separates those drawings on save, export, and page insert. If you already graded or exported form PDFs in an earlier version, check those files. Note: exporting the exact same page twice in one editable export still links its form boxes.
- **Safer Split View, drags, exports, renames, redactions, and Trash.** Split View's second pane clears old words and links after a page change or redaction. Exporting pages as pictures refuses to overwrite the open PDF even under different letter casing. Move to Trash checks the open Markdown or PDF revision before closing. If Cove can't move a file's earlier versions when you rename it, it tells you and remembers them, so a later redaction tries to delete them too. Partial redactions still save a clean copy of the PDF without leaving old text behind. Dropped photos stay on the page you aimed at even if you zoom, unexpected window closes rescue unsaved Markdown and photo markup, and whole-copy rescue export works with Sharpen active.
- **Better typing, Markdown emphasis, see-through layers, and photo controls.** Markdown `*emphasis*` slants cleanly, selecting words after a line break in Markdown lands on the right letters, pasting an image into a text box keeps selected text, extracted and inserted PDF pages preserve see-through layers, and arrow keys or Control-wheel on photo sliders save their changes.
- **Faster Find, smoother pen, quicker exports.** Find in long Markdown notes and scanned PDFs stays more responsive as you type, live pen drawing is smoother on your Mac, page-range PDF exports avoid writing the file twice, and Find guards against very large pages.

## Cove 0.14.30

- **Every word of a Markdown file shows.** Paragraphs indented with spaces or a tab, words inside HTML tags, words beside a picture and line breaks in a table no longer go missing. A long indented line wraps, so it prints and exports whole.
- **Big PDFs export much sooner.** Exporting a long textbook used to hold Cove up for as much as ten seconds and now takes a moment. Saving pages as pictures takes less than half the time.
- **Less waiting everywhere.** Find keeps up as you type in a long scan, Sharpen finishes sooner on large photos, Start appears without pausing, and long Markdown notes stay smooth while you type and scroll.
- **Marks land where you click.** Clicking right after turning a mouse wheel stops the page at once, so a grade or pen mark no longer lands below the question you meant.
- **Closing keeps your edits.** If Cove cannot save as you close a window, your edits are kept so you can try once more or export a copy.
- **Save problems stay in view.** A message about printing or a link no longer covers up one that says a file could not be saved.
- **Steadier PDFs.** A damaged PDF that gives the wrong number of pages no longer trips Cove up. A password too long for a PDF is refused instead of being cut short. If redactions cannot be applied, Undo and your earlier versions stay.
- **Cropped photos give less away.** Cropping or marking up a photo now also removes the small preview of the original hidden inside the file. Remove Location Info clears every copy of the place.
- **The Assistant no longer sees your folders.** Cove now gives the optional Assistant a file's name instead of its full location on your Mac.

## Cove 0.14.29

- **Pages look sharp sooner.** A page of text is ready in about a third of the time when you open, scroll or zoom a PDF. Scanned pages take about half as long.
- **Marking keeps up with you.** Pen, highlighter, shapes and both erasers settle on the page much sooner, most of all when a page already has a lot of markup.
- **Quicker search.** Searching a 300-page PDF takes well under half the time.
- **Photos save and open sooner.** Saving an edited photo as a JPEG is about five times quicker, and iPhone photos open in about half to two thirds of the time.
- **A lighter app.** Cove takes 4 MB less space, with nothing taken out.
