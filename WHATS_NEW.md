## Cove 1.0.8

- **Edit Markdown right in Preview.** While editing a Markdown note in Preview, click any paragraph, heading, list, table, or code block to open its Markdown right there with the cursor where you clicked, then click elsewhere or press Escape to turn it back into the finished page. The formatting buttons, Undo, and Save work there, links and checkboxes still work as usual, and clicking while reading still never changes the note.
- **Switching Markdown views while editing keeps your place.** Moving between Preview, Source, and Split in either direction keeps the line you were on at the same height on the screen.
- **Highlights, underlines, and redaction marks undo in one step.** Highlighting, underlining, or marking text for redaction across several lines or pages now undoes in one step.
- **The Hand drags Markdown notes smoothly.** In Markdown, the page follows the Hand smoothly while you drag, and the glide after you let go stops cleanly instead of creeping.
- **Long lines wrap inside code boxes.** Long lines in Markdown code boxes now wrap inside the box instead of running off the side.
- **The Markdown editing bar is centered.** Source, Split, and Preview now sit in the middle of the window, and the title shows "Edited" once when you have unsaved changes instead of showing "Editing" and "Edited" together.
- **Words a PDF cannot store return to their box, and other edits still save.** If a PDF cannot store words you typed into a text box or form field, they go back into their box and closing asks what to do while they are there; if you already opened another box or the pages changed meanwhile, Cove only tells you they were not saved. A note or text box that Cove cannot put into the PDF no longer stops the rest of your edits from saving.
- **Form fields stay closed while pages change.** While a redaction or another page change is running, a form field does not open, so an old answer can no longer come back.
- **Remove Location Info cleans more from photos.** Remove Location Info now also clears places a photo names in words or points to, as well as second copies of the notes in iPhone (HEIC) photos. If a HEIC photo's notes cannot be read, Cove says it could not remove the location instead of saying it did. Photos cleaned with 1.0.3 or earlier can still hold such a place, so open them in 1.0.8 and, if Remove Location Info is offered, use it before sharing them again.
- **Unsavable photo edits ask what to do on close.** If a photo edit cannot be saved when you close it, Cove now asks what you want to do instead of waiting without end.
- **Renaming a file keeps its earlier versions.** Earlier versions stay with the file when you rename it, and Cove never deletes versions it cannot list.
- **Dragging the Markdown scrollbar stays where you let go.** Dragging a Markdown page by its scrollbar no longer also grabs it with the Hand, so the page follows the scrollbar and stays in place instead of lagging and sliding back.
- **Crowded PDF form fields stay readable.** When a PDF form field has more boxes than can fit, Cove shows the answer as a normal line instead of letters lying on top of each other.
- **Bookmarks stay put while you work.** The bookmark name you are typing stays in place if another app updates the PDF, and your bookmarks list stays visible if the bookmarks file cannot be read for a moment.
- **Unsent Assistant pictures do not carry over.** If an Assistant question could not be sent, its picture is no longer attached to the next question you ask.
- **Updates found while quitting wait until next time.** If Cove finds an update while quitting, it offers the update the next time you open Cove instead of installing it without you seeing it.

## Cove 1.0.3

- **PDFs open, scroll, and mark faster.** When you open a PDF without a table of contents, the first page no longer waits while Cove looks for headings, and after a very fast scroll through heavy pages, the page in front of you comes first. With the Notes sidebar open, clicking a note is faster, and drawing a stroke stays quick even with 300 notes in the document.
- **Long Markdown notes and photo folders keep up.** In long Markdown notes, scrolling, typing in Split, and pressing Return near the top are quicker, and the first letter after a pause appears at once. In a folder of photos, Cove prepares the next photo ahead so Next shows it right away, and pressing Next or Previous twice quickly counts both.
- **Start and saved tabs open sooner.** Previews of your recent files on the Start screen appear faster, and when you open Cove without opening a file, your tabs from last time reopen a little sooner.
- **Find in Markdown Split keeps the page in step.** When you search a Markdown note in Split, the page beside the editor scrolls to the match and highlights the current one just as in Preview. If the match is in something the page doesn't show, such as a link's address, the page goes to that paragraph without marking a current match.
- **Typed signatures keep the same letter height and the whole last letter.** Typed signatures are now placed with the same letter height no matter how short or long the name is, without cutting off the end of the last letter, while any size you set by hand stays. Earlier typed signatures stay as they are until you type them again, and drawn or photographed signatures are unchanged.
- **Drop several pictures from the web at once.** Dropping more than one web picture together, including alongside files, now brings all of them in order instead of only the first. In Markup, each lands a little beside the last.
- **Changing the bookmarks file keeps note folders and updates open PDFs.** When you choose another bookmarks file in Settings, Cove copies your bookmarks and note folders there. If a bookmarks file is already there, Cove uses its bookmarks as they are, leaves your old file untouched, and joins both sets of note folders. Open PDFs update right away, and adding, renaming, or removing a bookmark leaves the rest as they are.
- **Very large PDF pages can be exported as pictures.** Exporting PDF pages as images now works with much larger pages.
- **Remove Location Info is more thorough.** Photos whose location you removed with an earlier version can still hold a place, so open them and check Location in the Inspector. If Remove Location Info is still offered, use it before sharing them again, and replace copies you already shared if the place matters. Cove may not recognize every place a file can hold, so the Inspector alone cannot prove an old copy has no location.
- **Typing in another tab is no longer left out.** If you are still typing in another tab or window of the same PDF, Print, Export, Copy Pages, and dragging the title or pages out stop and tell you to finish there first, while Combine Files brings those words along. Print also waits for an Undo or Redo pressed a moment before.
- **Edited photos keep their captions, comments, and print size.** Saving an edited JPEG or PNG keeps those details.
- **Photos in Markup follow the text-recognition setting.** A photo in Markup is now read for text only when "Recognize text in scanned pages" is on in Settings, so Find won't match words in the photo while it is off, though Find outside Markup still reads it. Separately, if you add a mark to a photo while Share is preparing a copy, that mark is included too.
- **One damaged entry no longer hides your lists.** A damaged entry no longer makes your list of bookmarks, note folders, or signatures look empty.
- **Close Other Tabs asks about one tab at a time.** When several other tabs need an answer before closing, Cove asks about them one by one.
- **HTML in Markdown handles < and > inside quotes.** HTML in a Markdown note with `<` or `>` inside quotes now shows right.

## Cove 1.0.2

- **Undo and Redo wait while pages change.** If you press Undo or Redo while pages are being added, deleted, moved, or turned, Cove remembers one press and carries it out as soon as the pages are ready instead of ignoring it.
- **Cove quits right after you close a window.** Quitting, logging out, or shutting down your Mac right after closing a window now quits the app instead of rarely reopening that window and staying open. Nothing was lost.
- **Photos stay in view when you open Markup.** While Markup gets ready on a photo, the photo stays on screen instead of disappearing for a moment on a slow Mac.
- **Photos in PDFs open a little sooner.** PDF pages with photos, such as phone photos of student work, show up a little sooner.

## Cove 1.0.1

### In brief

Cove 1.0.1 closes security faults when opening PDFs and strengthens redaction, password exports, clean copies, and page deletion. It also fixes forms filled in side by side in Split View, waits for recent edits before closing or exporting, and improves notes and photos.

**What you should do if you used Cove 1.0.0 (or earlier):**
- **Password-protected PDFs exported in Cove:** Export them again from the original with a password in Cove 1.0.1 and replace the old files (re-saving does not help, and sent copies stay weak, though passwords were never given away). Files locked by other apps are not affected.
- **Redacted PDFs you shared or kept:** Redact them again from the original and replace or re-share the old copies, because earlier versions could leave markup, form answers, screen-reader text, off-screen pages, letters beside a mark, or words in background patterns, see-through masks, or text shown only as blank space.
- **Any chosen pages taken from a private PDF:** If you exported, dragged, copied, or moved one or more pages from a PDF with private pages, make the copy again from the original and replace or re-share it; earlier versions could carry unseen images from other pages (exporting pages as pictures was not affected).
- **PDFs where you deleted private pages:** Delete those pages again from the original and replace or re-share the copy, because in some PDFs pictures from deleted pages could remain in the file (opening and saving in 1.0.1 does not clean an old copy).
- **Clean copies you shared or kept:** Make them again from the original, because earlier versions could still hold words from a removed note where nobody sees them.
- **Flattened copies:** Compare earlier copies with the original and export again if any picture, word, or answer is missing or wrong, or if hidden notes appeared.
- **Forms filled in or graded side by side in Split View:** Check those fields for missing or wrong entries.

### Grading and forms

- **Click once to fill in text fields and drop-downs in Split View.** With two different PDFs side by side in Split View, clicking a text field or drop-down menu in the other half now opens it right away instead of only switching sides, where typing was ignored and Tab could overwrite another field without warning.
- **Symbols and international names show up in form answers.** Fields and drop-downs now display ✓, ≤, α × β, CO₂, Ł, and Chinese or Japanese names; fill in any earlier field that still looks blank. If a redacted field shares its answer with other fields, those fields turn blank too while staying editable.
- **Flattened copies keep page content and match the answers Cove shows.** Export Flattened Copy keeps the page's own pictures and words in rare PDFs, matches the form answers Cove shows, and keeps hidden layers hidden. For that missing-content bug, other exports and your original file were not affected.
- **Your tools, Undo, and Space stay where you are working.** Clicking a Cove window in the background to bring it to the front no longer leaves a pen dot. Closing dialogs or switching tabs no longer leaves Hand stuck on, and Command with a number no longer leaves Cove ignoring marks or typing. While typing in Find, page numbers, file names, photo details, or the Assistant, Undo (`⌘Z`) leaves your document alone until you click it, and Space only types in text fields.

### PDFs

- **Page commands act on the page in front of you.** Returning to a tab left on a later page no longer runs Rotate or Delete on that hidden page while showing page 1. Separately, in rare PDFs with wrong internal page counts, page changes now act on the page shown. Check any PDFs where you rotated or deleted pages.
- **Deleted pages and clean copies leave less behind.** When you save after deleting a page, Cove now cleans out the page's own pictures, form answers, and hidden screen-reader text (anything shared with another page, some special form copies, bookmark titles, and earlier versions on your Mac can still remain). Undo brings the page back while the PDF is open; after closing, use File > Revert To. Export Clean Copy now removes hidden words from stripped notes too.
- **Password-protected PDFs keep every page intact.** Saving markup keeps page text intact; if an earlier save looks blank, choose File > Revert To and pick the version from before that save (later markup is lost). Rare password-protected PDFs that opened blank now open and save normally; if you saved one earlier, use your original copy.
- **Edits to damaged PDFs are no longer lost quietly.** Cove keeps your changes in slightly damaged PDFs, or tells you it cannot save while keeping your work open. Open and check any damaged PDF you marked up before.
- **Dragged, pasted, and exported pages go where you expect.** Dragging pages from one Cove window to another copies them unless you hold `⌘` or Shift when you drop, `⌘V` pastes pages only while they are the last thing you copied, and pasted or dropped files land on your chosen page in order. Exporting chosen pages writes only the pages you picked or cancels if they were deleted; check any chosen-page exports made while adding pages.
- **Choose what to do when you paste files from Finder.** Copy one or more files in Finder and press ⌘V in Cove to get a menu of choices: open them in tabs, windows, or Split View, add them to the open PDF, combine them into a new PDF, or paste a single picture onto the current page or photo.

### Notes

- **More of your Markdown and HTML shows accurately.** Numbered checklists show checkboxes, HTML struck-out words, boxes, pictures, and list marks appear, and three-hyphen dividers no longer hide text (your words stayed in the file). Superscripts, subscripts, formulas, and diagrams read more accurately, and many unsupported ones show their source text with the reason. Click the top line for hidden document information; web pictures are never downloaded.
- **Printing and exporting notes wait for local pictures and tables.** Printing and exporting wait for local pictures, diagrams, and tables to finish and warn if any picture cannot be shown; the export window also warns if a very long note must be scaled down.
- **Your typing stays safe when a file changes or closes.** Typing is kept during outside-change prompts, canceling a multi-note close still asks about every unsaved note next time, and unsavable notes offer a recovery copy.

### Photos

- **Your photo's details and Photoshop layers stay safe.** Edited photos keep their color profile, date, camera, and long captions (including PNG notes), or ask you to export a copy instead of overwriting your original. Photoshop-layered TIFFs stay untouched unless exported as a copy, and unreadable details warn they may include a location instead of saying there is none.
- **One unsavable photo no longer costs others their edits.** Cove saves other open photos first, names the failing photo, and drops only its edits on Close Without Saving. You can no longer type descriptions or keywords for unsupported formats such as HEIC and TIFF.
- **More drawings and photos open properly.** Many undamaged SVGs (such as Matplotlib charts), more TIFFs, and some animated WebPs that showed the wrong frame now open and display properly, and a damaged picture inside a PDF no longer hides the rest of its page. An SVG with an enormous photo now tells you it is too large to draw instead of leaving the photo out without a word.

### Safety

- **Safer when opening PDFs, drawings, and photos.** With a damaged or purposely harmful PDF, earlier versions of Cove could close unexpectedly, freeze, exhaust your Mac's memory, or corrupt Cove's memory; damaged drawings or photos could also close Cove, freeze it, or exhaust memory. No one has reported this happening, and installing Cove 1.0.1 soon is recommended.
- **Redaction cleans more and checks the saved file.** New redactions remove touched markup, links, form fields, replies, hidden images, and screen-reader text (drawings on the page itself only when completely covered), as well as covered words behind see-through masks, words shown only as blank space when a font lacks those letters, and in most cases covered words in repeating background patterns when no other copy remains visible on the page. They no longer leave leftover letters beside the mark and preserve nearby pictures in most PDFs. Before replacing your original, Cove checks the saved file for those removed words too, and refuses to save if it cannot read a part instead of guessing. Apply Redactions runs only when every chosen page is ready; otherwise Cove tells you, changes nothing, and lets you try again. If redacting stops partway, Cove saves earlier edits first and prevents saving over your original so you can close and reopen it (a copy exported from that window may still hold words you meant to remove).
- **What to keep in mind when redacting.** In long PDFs with many drawings, redact fewer pages at a time. In some PDFs, other text can still shift or change its look, and in rare PDFs a picture your mark touches can look different outside the mark, so look over each page afterward. Bookmark titles, the document's title, subject, and keywords, links outside your marks, and form fields outside your marks that do not share a redacted answer stay as they are, so check those yourself. Hidden names of places that links jump to and, in rare PDFs, a hidden page description or table summary remain in the file although you cannot see them. Words in a repeating background pattern stay in the file on purpose if another copy of the pattern still shows them on the page, and in rare PDFs (such as a pattern filling an unusual shape) they can remain even when every visible copy is covered. For a very private page, export it as a picture and share the picture.
- **Closing, printing, and exporting wait for your work.** Closing a window waits for running exports, renames, and anything still being added, asking before continuing if an added item takes long or keeping the window open with a notice for a long export or rename. If you draw a mark on a photo after choosing Close Anyway while the window is still closing, Cove asks about it instead of losing it. Printing and exporting wait for anything still being added and ask if it takes long, a photo asks you to try again in a moment, and Combine Files stops with an error until the item arrives. Cove is also better at reopening after an automatic update.

### Speed

- **Less waiting when searching PDFs and typing in notes.** Repeat PDF searches rescan only changed pages, blank scans are checked once, and rapid typing in Markdown Split updates the preview smoothly.
- **Smoother scrolling and lighter sharpening.** Background tabs stop drawing pages ahead until shown, drops and renames run in the background, and Sharpen does less work for the same image while keeping the Loupe and copied areas sharp.

Cove 1.0.1 also includes many smaller repairs in menus, windows, large files, signatures, Assistant notices, and shortcuts, and pressing Print twice now opens one panel.

## Cove 1.0.0

### New features

- **Go back to an earlier version of a Markdown note.** Cove keeps what the note said before the first save each time you open it. Choose File > Revert To to pick a version. What you have now is kept as a version first.
- **A small formatting bar while you edit Markdown.** Bold, Italic, Heading and List sit in the bar, and the ⋯ beside them has Code, Quote, Link, Checklist and Divider. Click Bold again to take it off, or Heading again for a smaller size. ⌘B, ⌘I and ⌘K work too, and Undo takes back one step at a time.
- **Tick checkboxes with a click.** While you edit a Markdown note, click a box in Split or Preview to tick or clear it, then save. While you are only reading, a stray click changes nothing.
- **Export a clean copy.** Choose File > Export Clean Copy…, or turn it on in Export, to get a PDF without highlights, notes or other markup. Applied redactions stay redacted, your own file is not touched, and your bookmarks already stay on your Mac.
- **Sharpen anything in a PDF.** Scans that were cut into strips sharpen as one page with no lines between them. Figures with see-through backgrounds and one-color stamps work too, and you can now crop or redact a page after sharpening it.
- **Fine-tune it while you watch.** Sharpen Image works at once and opens a small panel: pick Auto, Document, Photo or Motion and a strength, and compare it with the original with Before and After. More Options has finer detail, clean-up and faint ink.
- **Whole pages and whole scans.** Choose Sharpen Whole Page, or Sharpen All Scanned Pages. One Undo takes it all back, and you can stop at any time.
- **The same tool for photos.** Photos get the full Sharpen Image panel from ⋯, right-click and the menu bar. You can give it a shortcut in Settings > Shortcuts.
- **Drag an open file by its title.** Drop the title into Split View and it opens there with your edits. If you drag it to another app before saving, Cove tells you how to save first.

### Improvements

- **Sharpen rescues much worse pictures.** It now works out what went wrong, then undoes it: a figure far out of focus, a photo of homework taken with a shaky hand, heavy JPEG blocks, dots from a printing press, pale pencil in a shadow, dark slides, and tiny formulas or labels.
- **Zoom out without waiting.** On a trackpad, hold ⌘ and start a new scroll, and the page under the pointer zooms right away, even just after you scrolled. It works on either side of Split View and in every kind of file.
- **Split View zooms the page under the pointer.** You no longer have to click a page first. With three or more tabs, each name sits over its own page.
- **Zoom Lock tells you.** When a locked page won't zoom, Cove says so and shows an Unlock Zoom button. In Split View it also names the side.
- **Zoom buttons match the page you mean.** With two files in Split View, the zoom buttons and menus follow the page you last pointed at, so a lock or size limit on one no longer holds up the other. On photos and SVGs, the Fit button switches between the whole picture and actual size on every click, on either side.
- **Right-click and pan the other page on the first try.** In Split View, one right-click on the page you are not using opens its menu. Drag it with the Hand tool or ⌘ and it moves, while the page you are working in stays in use.
- **Movement you can follow.** Switches glide, and the Markdown bars, the questions Cove asks, the menu over selected words and the floating PDF bar slide and fade into place. If Reduce Motion is on in your Mac's settings, they simply appear.
- **Lists and menus that show there is more.** Long lists in Settings, Export and Revert To fade at the edge where they go on. Rename has room for longer names, the color picker is one tidy panel, and Edge Bounce is a switch that explains itself.
- **Neater words and buttons.** Text sits clear of edges and level with what is beside it: file names in the top bar, Markdown lists, contents and code blocks, the Inspector, Export, Revert To, Settings and Combine Files. A wrong PDF password is explained right under its field.
- **Long Markdown notes ask less of your Mac.** Showing or editing a very long note takes less than half the work it did, so reading and typing keep up.
- **Markdown opens for editing where you were reading.** Choose Edit partway down a long note and the text opens at that same passage instead of at the top.
- **Typing works the way it does in other Mac apps.** In notes, text boxes, form answers and the Markdown editor, Option-Delete takes a word and Command-Delete takes the line. A drag keeps selecting past the edge of the box, and Shift-click extends what you selected. Control-A, E, B and F move through the words too.
- **Less waiting on big files.** The first save of a large file has less copying to do, and making a smaller PDF of scanned pages shrinks its pictures much sooner.
- **Truer photo colors and wider format support.** Wide-color and Display P3 photos now match macOS color rendering, grayscale and CMYK images open cleanly, and Remove Location checks every metadata block in WebP files.
- **Paste a photo you copied in Finder.** Copy a picture file in Finder and paste it straight onto a PDF page.
- **Slides print bigger.** A page that is wider than it is tall turns to fill upright paper. If a page can't be drawn, Cove tells you which sheet came out blank.
- **Dates and paper sizes the way your Mac writes them.** On a Mac set to US English, a file's details show dates like Dec 4, 2026 and paper as 8.5 × 11 in.
- **Easier on the eyes in Night and Hearth.** Form answers are typed on the page's own paper color instead of a bright white box.
- **Arrange the Share menu by dragging.** Drag a row to where you want it. The arrow buttons still work too.
- **Fold long notes and highlights in the sidebar.** Choose "less" to shorten one you opened, or click a highlight a second time.
- **Notes and names that fit.** Note bubbles are sized to their words, and long note and bookmark names wrap neatly.
- **Only finished languages are offered.** Cove shows itself in English until another translation covers every part of the app, instead of mixing two languages in one window.

### Bug fixes

- **Redaction removes hidden copies of the words.** Some PDFs keep a second, unseen copy of their text for screen readers, and an earlier Cove could leave the redacted words in it. Those copies now go too. If you shared a redacted PDF made with an earlier version, redact the original once more and send the new file.
- **Safer with files from strangers.** A damaged or hostile PDF could crash Cove, hang it, or reach outside its own memory as the file opened. Many such faults in the PDF engine are closed, including two with public security notices, and only everyday picture types are read inside a text note.
- **Marks stay on the right page.** While you drag a mark, pages can no longer be turned, moved or deleted under it, and keys you press during a page change wait for it to finish.
- **The right file, always.** If another app puts a different photo or note under the same name, Cove will not rename it, move it to the Trash or write over it, and your own edits are kept.
- **Every saved photo is checked.** Cove reads a photo back after writing it and leaves the original alone if anything came out wrong. A caption or keyword you are typing is saved before the next photo shows.
- **Remove Location reaches every copy.** It now covers iPhone HEIC photos, pictures inside TIFF files with several pages, and places written in other ways. The date and camera stay.
- **A clear way out when a save fails.** If a PDF can't be saved, ⌘S opens Export so you can keep a copy. ⌘S also saves details you typed in the Photo Inspector.
- **Combine Files keeps what matters.** Form boxes keep their fonts and text style, the photo you have open joins the list, and if combining fails while you quit, Cove stays open to tell you.
- **Flatten keeps every mark.** In some PDFs made by other apps, flattening drew the last mark in place of all the others.
- **Find skips words you cannot see.** Words covered by something drawn over them later on the page no longer count as matches.
- **Bold and italic keep every word.** Styling words that were already partly bold or italic no longer drops any of them.
- **Two Pages keeps linked pages level.** Pages that scroll together stay side by side, and a narrow full screen window uses the narrow toolbar.
- **Split View edges and the divider answer.** A click near a page's edge reaches the page when there is no scroll bar there. You can also drag the divider in a Cove window that is behind another one.
- **Your turned SVG stays turned.** If another app changes an SVG you have rotated but not saved, Cove keeps your rotation.
- **Double-click picks the whole word.** In a PDF, words with an apostrophe such as "don't" are now selected in one piece.
- **Steadier sliders.** Clicking a slider's knob without moving it no longer changes the value.
- **Safer pictures in Markdown.** A note shows pictures from its own folder and the folders inside it, not from elsewhere on your Mac.
- **Fewer hiccups.** Quitting, saving, printing and moving between controls with the keyboard are more reliable. If a page can't be exported as a picture, Cove no longer leaves half of the set behind.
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
