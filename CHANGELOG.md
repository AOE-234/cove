# Changelog

All notable changes to **Cove** are listed here. Cove is built on [prev](https://github.com/scrambletoolsllc/prev) (v2.4.2) and [MuPDF](https://mupdf.com).

## 1.0.8 (2026-12-30)

If you have 1.0.3 (or 0.14.24–1.0.2), Cove downloads this update for you.

Cove 1.0.8 adds editing Markdown right in Preview, keeps your place when switching Markdown views, smooths Markdown dragging and scrolling, and fixes issues with unsavable PDF and photo edits, form fields, photo location removal, renamed files, and bookmarks.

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

## 1.0.3 (2026-12-29)

If you have 1.0.2 (or 0.14.24–1.0.1), Cove downloads this update for you.

Cove 1.0.3 makes PDFs, long Markdown notes, photo folders, Start, and saved tabs faster, keeps Find in Markdown Split in step with the page, fixes typed signatures, edited photos, and typing in another tab, and handles changing the bookmarks file cleanly.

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

## 1.0.2 (2026-12-28)

If you have 1.0.1 (or 0.14.24–1.0.0), Cove downloads this update for you.

- **Undo and Redo wait while pages change.** If you press Undo or Redo while pages are being added, deleted, moved, or turned, Cove remembers one press and carries it out as soon as the pages are ready instead of ignoring it.
- **Cove quits right after you close a window.** Quitting, logging out, or shutting down your Mac right after closing a window now quits the app instead of rarely reopening that window and staying open. Nothing was lost.
- **Photos stay in view when you open Markup.** While Markup gets ready on a photo, the photo stays on screen instead of disappearing for a moment on a slow Mac.
- **Photos in PDFs open a little sooner.** PDF pages with photos, such as phone photos of student work, show up a little sooner.

## 1.0.1 (2026-12-28)

If you have 1.0.0 (or 0.14.24–0.14.31), Cove downloads this update for you.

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

## 1.0.0 (2026-12-26)

If you have 0.14.31 (or 0.14.24–0.14.30), Cove downloads this update for you.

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

## 0.14.31 (2026-12-23)

If you have 0.14.30 (or 0.14.24–0.14.29), Cove downloads this update for you.

### Improvements

- **Faster Find, smoother pen, quicker exports.** Find in long Markdown notes and scanned PDFs stays more responsive as you type, live pen drawing is smoother on your Mac, page-range PDF exports avoid writing the file twice, and Find guards against very large pages.

### Bug fixes

- **Grades stay on their own page.** In earlier versions, form boxes that shared a hidden drawing inside a PDF, export, or inserted page could make a typed grade appear on another student's page. Cove now separates those drawings on save, export, and page insert. If you already graded or exported form PDFs in an earlier version, check those files. Note: exporting the exact same page twice in one editable export still links its form boxes.
- **Safer Split View, drags, exports, renames, redactions, and Trash.** Split View's second pane clears old words and links after a page change or redaction. Exporting pages as pictures refuses to overwrite the open PDF even under different letter casing. Move to Trash checks the open Markdown or PDF revision before closing. If Cove can't move a file's earlier versions when you rename it, it tells you and remembers them, so a later redaction tries to delete them too. Partial redactions still save a clean copy of the PDF without leaving old text behind. Dropped photos stay on the page you aimed at even if you zoom, unexpected window closes rescue unsaved Markdown and photo markup, and whole-copy rescue export works with Sharpen active.
- **Better typing, Markdown emphasis, see-through layers, and photo controls.** Markdown `*emphasis*` slants cleanly, selecting words after a line break in Markdown lands on the right letters, pasting an image into a text box keeps selected text, extracted and inserted PDF pages preserve see-through layers, and arrow keys or Control-wheel on photo sliders save their changes.

## 0.14.30 (2026-12-23)

If you have 0.14.29 (or 0.14.24–0.14.28), Cove downloads this update for you.

- **Every word of a Markdown file shows.** Paragraphs indented with spaces or a tab, words inside HTML tags, words beside a picture and line breaks in a table no longer go missing. A long indented line wraps, so it prints and exports whole.
- **Big PDFs export much sooner.** Exporting a long textbook used to hold Cove up for as much as ten seconds and now takes a moment. Saving pages as pictures takes less than half the time.
- **Less waiting everywhere.** Find keeps up as you type in a long scan, Sharpen finishes sooner on large photos, Start appears without pausing, and long Markdown notes stay smooth while you type and scroll.
- **Marks land where you click.** Clicking right after turning a mouse wheel stops the page at once, so a grade or pen mark no longer lands below the question you meant.
- **Closing keeps your edits.** If Cove cannot save as you close a window, your edits are kept so you can try once more or export a copy.
- **Save problems stay in view.** A message about printing or a link no longer covers up one that says a file could not be saved.
- **Steadier PDFs.** A damaged PDF that gives the wrong number of pages no longer trips Cove up. A password too long for a PDF is refused instead of being cut short. If redactions cannot be applied, Undo and your earlier versions stay.
- **Cropped photos give less away.** Cropping or marking up a photo now also removes the small preview of the original hidden inside the file. Remove Location Info clears every copy of the place.
- **The Assistant no longer sees your folders.** Cove now gives the optional Assistant a file's name instead of its full location on your Mac.

## 0.14.29 (2026-12-22)

If you have 0.14.28 (or 0.14.24–0.14.27), Cove downloads this update for you.

- **Pages look sharp sooner.** A page of text is ready in about a third of the time when you open, scroll or zoom a PDF. Scanned pages take about half as long.
- **Marking keeps up with you.** Pen, highlighter, shapes and both erasers settle on the page much sooner, most of all when a page already has a lot of markup.
- **Quicker search.** Searching a 300-page PDF takes well under half the time.
- **Photos save and open sooner.** Saving an edited photo as a JPEG is about five times quicker, and iPhone photos open in about half to two thirds of the time.
- **A lighter app.** Cove takes 4 MB less space, with nothing taken out.

## 0.14.28 (2026-12-22)

If you have 0.14.27 (or 0.14.24–0.14.26), Cove downloads this update for you.

- **A tidier Folder Bar.** A thin coral progress line now runs under “File 13 of 15” on the top and bottom bar, the previous and next arrows are wider and stay put as you step, and the small up arrow is gone. Click the count to open the file list.
- **Paste warns you too.** Pasting text from a page’s right-click menu now tells you if a character, such as a color emoji, can’t be drawn.
- **Checks, crosses and formulas reach your students.** ✓, ✗, H₂O, CO₂, Ca²⁺ and ⅔ typed on a page now show for whoever opens the file. Before, some of them arrived blank. Cove tells you if a character, such as a color emoji, still can’t be drawn.
- **Safer files.** An export never replaces a file that turned up while Cove was working, a photo keeps its own caption, and a scan with several pages keeps them all. Cove warns you before a copy leaves out the words in your sticky notes.
- **What you are typing is saved.** A grade, text box or note is saved after a short pause, even while you are still in it.
- **Revert To.** Choose File > Revert To… to bring back an earlier version Cove kept of a PDF or photo. The version you have now is kept too.
- **Every name over its own page.** With two tabs side by side, each name sits above the page it belongs to.
- **Bad files don’t stop you.** A damaged, empty or locked file says what is wrong and offers Next File. Next File and Previous File are in the Go menu, and pointing at an arrow shows which file is next.
- **No more waiting on lists.** Opening many files at once and stepping to the next one no longer pause the window.
- **Smoother changes.** Pages turn the right way, the next file replaces the last without a white page, and panels, menus and notices move together.
- **Emoji and dictation.** Text from the emoji panel or dictation goes where you are typing.
- **Quicker everyday steps.** iPhone photos open sooner, two large photos in Split View redraw without delay, reopening the Folder Bar’s previews is almost instant, stepping through Markdown search results is quicker, and erasing on a heavily marked page takes about a third less time.
- **Safer saving and renaming.** If another app replaces a file at the moment Cove saves, exports or renames it, Cove leaves that file alone and keeps yours. This now covers every kind of file, and drives that cannot swap two files in one step.
- **SVGs from other people stay in their own file.** Pictures stored inside an SVG still show. Links to other files on your Mac are ignored.
- **Fit and Fit Width side by side.** They sit together in the ⋯ menu for photos and SVGs, and Rotate stays on the bar longer in a narrow window.
- **A smaller app.** Code left over from Linux and Windows is gone.
- **One file count for photos in a folder.** Photo windows now show only the Folder Bar’s count, with no second picture-only count in the title bar.
- **Fit Width for photos and SVGs.** Choose Fit Width from the zoom menu, the right-click menu or View in the menu bar.
- **Drag the Folder Bar past the window edge.** The bar stays in your hand when the pointer leaves the window, docks cleanly on the nearest edge when you let go, and never leaves the grab hand stuck.
- **A reliable ⌘ grab hand.** Holding ⌘ or ⌘-dragging shows the grab hand every time, and it always goes back to the normal pointer when you let go or switch apps.
- **Smooth turns.** Rotating a PDF page, photo or SVG now turns smoothly like Preview, even when you rotate several times in a row, and turns instantly when Reduce Motion is on.
- **Safer Combine Files and saving.** Combine Files warns before combining an open photo or SVG with unsaved markup or rotations, and Cove guards saved documents and memory more carefully when opening files from unknown sources.

## 0.14.27 (2026-12-21)

If you have 0.14.26 (or 0.14.24–0.14.25), Cove downloads this update for you.

### SVG markup and Markdown Search Results

- **Draw on SVGs without touching the original.** Open an SVG, pick Pen or another markup tool, and Cove saves a marked-up PNG copy beside your file while leaving the SVG untouched. Stepping from a PDF with Pen in hand keeps Pen on SVGs too.
- **See all search matches in Markdown.** Press ⌘⇧F or click the match count to open the Search Results sidebar with surrounding context, click any result to jump there, and click Back to return to your sidebar. Find now starts from where you are reading across PDFs, Markdown, photos and SVGs, keeps your search words across tab switches, and closes in one Escape everywhere.

### Folder Bar and File Name menu

- **Step between files smoothly.** Next and Previous on the Folder Bar keep your current file on screen until the next one is ready instead of flashing an opening screen, and the bottom Folder Bar leaves room below photos and SVGs. Stepping past a Markdown file brings Pen back on the next PDF or SVG.
- **A cleaner File Name menu.** Click the filename to rename in one line with Show in Finder beside it, tuck folder settings under collapsed Folder Options, and enjoy aligned left and right edges in light and dark themes.
- **A slimmer Folder Bar on every edge.** Left and right Always show a slim capsule with the file number over the total, Auto-Hide rests as a subtle edge handle with a coral progress mark, and View ▸ Folder Bar ▸ Position lets you pick an edge from the menu bar.

### Cross-format continuity

- **Photos and SVGs match PDFs.** Fit Width works from the keyboard, zooming past fit stays centered, scrolling past the ends stretches softly, Space scrolls a page, and reopening a photo or SVG returns to your zoom, position and filmstrip state.
- **Balanced margins and rotation.** Top and bottom margins grow proportionally with zoom alongside side margins across every reader, photo rotation preserves clean borders and sharp previews, and oversized phone-photo PDFs open fitted to the window.
- **Warm scrollbars and matching menus everywhere.** Sideways scrollbars in zoomed files and Markdown code blocks stay warm coral, Split View scrollbars drag with Laser on, Export Options fits Cove's smallest window, and panels, menus, tooltips, drag targets and top bars work the same way across every format.

## 0.14.26 (2026-12-20)

If you have 0.14.24 or 0.14.25, Cove downloads this update for you.

### Folder grading and tabs

- **Grade a folder in one tab.** Choose File ▸ Open Folder or open a file, then step with ⌥← and ⌥→. Click the count at the bottom for previews or a list. Click the filename for Folder options, where you can show a sidebar or turn on Track Graded and skip finished files.
- **Open files together.** PDFs, photos, Markdown files and SVGs open as tabs in one window by default, and any file can be dragged into a tab bar, Split View, or another window.

### Speed, panning, and rotation

- **Pan with the Hand or ⌘-drag.** Release while moving to glide, or pause before letting go to stop in place.
- **Zoom in and back out.** PDFs sharpen as you zoom, photos reuse earlier sizes, and drawings keep their detail as you pan.
- **Keep your place when rotating.** Zoomed PDFs and photos turn around the detail you are reading.

### Photos, sharpening, and saving

- **Save HEIC photos in place.** Rotate or adjust a photo and save it in its original format.
- **Sharpen photos and scanned pages.** Fine details stand out with less grain on paper. Exporting a PDF page as an image keeps your sharpening.
- **Keep your work safe.** Stepping through a folder flushes edits before switching files, and Quit waits for exports and saves.

### Continuity and background windows

- **See the same layout in every document.** Toolbars, search bars, Inspector panels and coral scrollbars match the PDF viewer in photos, SVGs and Markdown. In a narrow window, a PDF's filename stays readable, and Back and Forward move into ⋯.
- **Use background windows.** Move over a scrollbar to widen it, hold ⌘ and drag to pan, or click once to bring Cove forward and act right away.
- **Search photos and SVGs.** Press ⌘F to find words, then ⌘G or ⇧⌘G to move between matches on your Mac.
- **Choose tools from the Mac menu bar.** Open Tools for Cursor and Hand, or Tools ▸ Markup Tools to draw, highlight, sign or add a note.

## 0.14.25 (2026-12-19)

If you have 0.14.24, Cove downloads this update for you.

### Write on a page

- **A cleaner text box.** Point at a text box to see its four corners. Click it and they join into one thin outline. Click again to type.
- **Make words bigger or smaller by dragging.** Drag an edge or corner of a text box you have clicked and its words resize to fill it. While you are typing, dragging changes only the box.
- **Word wrap starts on.** The wrap button under a text box stays lit while wrap is on. Click it to turn wrap off for that box.
- **Change how a text box looks as you type.** Font, size, color, bold and italic are in a small menu under it.
- **Write right up to the edge.** A short text box near the right side of a page stays where you click, and you can drag it to the very edge.
- **Chinese, Japanese and Korean text boxes.** Plain words now show on the page as well as in the saved file. Bold and italic ones don’t yet.
- Keyboard shortcuts keep working after you delete a note while its color menu is open.

### Fill in and send

- **Fill in forms from the keyboard.** Tab goes to the next entry, Space ticks a box, and Return starts a new line in a comment box.
- **Quick stamps.** In a PDF, Sign has a check mark, a cross and today’s date.
- **Send a copy nobody can change by accident.** Export Flattened Copy makes your marks and form entries part of the page. Your own file stays as it is.

### Find your way

- **Cursor and Hand in Mark up.** They come first in the row in any size window, for PDFs and photos.
- **See what changed.** What’s New is always in Settings, under General, in Updates.

## 0.14.24 (2026-12-17)

### Get future updates in Cove

**Install 0.14.24 by hand.** This is the first release with automatic updates. Quit the old version and drag the new Cove into Applications to replace it. Because Cove now uses a new signing certificate, macOS may ask once more for access to your folders. Cove now needs macOS 26 or later.

- **Check for updates on Start.** Click **↻** beside the gear. A coral dot means an update is ready. Click the arrow to choose **Restart** or **Later**. Cove can also install the update when you quit.
- Public releases check GitHub and download updates in the background. Cove verifies each update before installing it. To turn this off, go to **Settings → General → Updates**, just above **More…**.

### Open the right files together

- **See where a file lives.** Hover over a recent file to see its full name and folder, so you can tell two copies apart.
- **Select several files on Start** using the circles on their cards, then open them in tabs or separate windows. With two files selected, choose **Open Both → In Split View** to compare them. Set your preferred way to open files in **Settings → General**.
- **Find the essentials in Cove Tips.** Start with four everyday tips and choose **More Tips** for the rest. In **Settings → Reading**, choose your default paper and open **More…** to set the PDF page layout. **Show in Finder** in Storage opens Cove’s data folder.

### Read without losing sight of the page

- **Jump through a PDF at high zoom.** A quick preview keeps the page visible while the details sharpen. Filling in a PDF form no longer flashes the page white, and copies of the same form field refresh together in Split View.
- **Choose how much space surrounds a PDF.** Medium is the new default margin. In Fit Width, pages sit evenly between the sidebar and the scroll bar.
- **Feel the end of a document.** Scroll past either end of a PDF, Markdown file, or Settings with the trackpad and the view stretches and springs back. A mouse wheel stops at the edge. Reduce Motion turns off the stretch.

### Mark up a file and undo edits

- **Check the Edit menu before you undo.** Undo and Redo name the next change and follow the active PDF, photo, or Markdown file. One photo eraser sweep takes one Undo. Markdown groups typing by word or pause.
- **Draw smoother pen strokes** on PDFs and photos, even around tight loops. Laser Pointer marks fade smoothly when you pause and start again.
- **See truer colors** in wide-color photos and PDFs. Cove matches colors to your Mac’s display and keeps embedded RGB profiles in supported photo formats. Saving a WebP image preserves transparency.
- Right-click submenus stay open as you move diagonally into them and switch when you point to a different row.

## 0.14.23 (2026-12-16)

This release brings together the changes since 0.14.11.

### Read at your own pace

- **Move a few lines or cross a long document.** Ordinary mouse-wheel turns and short flicks stay at reading speed. Keep spinning quickly and Cove gradually moves farther with each turn. The fastest sustained scroll reaches 12 times the normal distance per turn.
- **Keep bookmarks with their pages.** Moving pages updates bookmarks across tabs. The Go menu shows **Add Bookmark** on an unmarked page and **Remove Bookmark** on a bookmarked page.
- Large PDFs and Markdown files use less memory when opening. Zoomed SVG drawings stay sharper on large displays.

### Mark up PDFs and photos

- **See your edits sooner.** Change the pen color or thickness, erase a stroke, or undo a mark without waiting for the whole page to redraw. Drawing on a photo and redoing a stroke are faster too.
- **Pick a pen color and thickness for photos** and your next stroke uses them.
- **Open the saved PDF in macOS Preview** and colored pen strokes and rectangles appear in the colors you chose. Cove also fixes a case where closing a PDF right after a second highlight could lose that highlight.
- Dragging a small mark or cropping a photo picks the nearest handle. A note preview stays open while you move the pointer onto it.
- **Photo exports keep note icons but leave out the words.** Cove warns you when closing or exporting a marked photo with notes. Use **Text** to put the words on the photo before you export it. PDF notes still keep their text.

### Find the right command

- **Right-click either PDF pane in Split View.** The first click opens that pane’s menu. Copy and Paste sit together, and you can right-click a drawn PDF diagram to copy it.
- Hover to open a submenu or move straight to a different one. Highlight, Underline, and Strikethrough are centered in their buttons. Switching Laser Pointer on or off no longer makes the More menu flicker.
- When you drag a file from Finder, the green plus follows the pointer and clears as soon as you leave a valid drop area.
- Drop a file on **Open in New Tab** and it opens as a tab in that window, even when it is a different kind of file.
- **About Cove** shows the version and build in a more compact layout, with the license listed once.

### A smaller Mac app

Cove now uses macOS to open HEIC and AVIF photos. The Mac-only app has fewer components to download. It no longer opens TGA, portable anymap (PBM, PGM, PPM, PNM), QOI, Radiance HDR, or OpenEXR files. If you use those formats, keep another viewer available or convert a copy to PNG or TIFF.

## 0.14.11 (2026-12-15)

This release includes the changes from 0.14.5 through 0.14.11.

### Find text and move through long documents

- **Start using Find as soon as a match appears.** Step through PDF text while Cove recognizes words on scanned pages in the background. If a new match appears earlier in the file, your current match stays selected. The previous, next, and clear buttons respond across the full height of the search field.
- **Turn the mouse wheel faster to travel farther** through PDFs, Markdown, and lists. Slow clicks still move in small steps. Trackpad gestures, Scroll Speed, Reading Locks, and Linked Scrolling keep their usual behavior.
- **Move pages farther in one drag.** Hold a page or PDF near the top or bottom of the Pages sidebar to speed up scrolling. Move away from the edge to place it precisely.
- **Leave more space beside a PDF in Fit Width.** In PDF Page Margins, choose Edge to Edge (0 points), Small (4), the wider Wide setting (up to 48), or the new Extra Wide setting (up to 96). Cove limits the larger margins in narrow panes.
- **Compare two places in one document.** With edge splitting enabled, drag the title over its own window to see all four Split View targets. Dragging a Cove window with several tabs also shows the targets. The center cards now have clean corners, and the green plus disappears when you leave a valid add target.

### Menus, markup, and everyday controls

- **Right-click a PDF page, selection, thumbnail, sticky note, tab bar, or Start card** for grouped commands with icons and shortcuts in Warm Cream or Dark. Use Move to Folder to organize notes.
- **Move diagonally into a submenu** without losing it when the pointer crosses another row. Pause on a different row to switch. Fixed crashes when moving through the ⋯ menu or closing a sidebar.
- **Click a note or mark without nudging it.** Cove allows up to four points of pointer movement before starting a drag. Selected page thumbnails now have an even gap inside the outline.
- **See the full title in a warm hover card.** Button hints use the same style. Markdown links wait half a second before showing a hint. On Start, the outline follows your pointer and two-line names leave room for the folder path.
- **Animations is on by default for new installations** and respects Reduce Motion in macOS.

### Photos and large files

- **Rotate or flip a photo while it loads.** Cove applies the change once to the photo you chose, and Share waits for it. In a narrow window, the photo name stays centered when the details below it no longer fit.
- **Keep rapid clicks on the target you clicked.** A quick click on another photo’s thumbnail followed by Rotate could turn the previous photo; each click now acts where the pointer was.
- **Open large files more safely.** Cove declines to open a photo that would need more than 512 MB to decode, and says why, instead of running out of memory. At extreme zoom levels in a huge SVG, Cove suggests zooming out instead of crashing or repeatedly trying to draw the same area.
- Closing, sharing, and quitting now release background helpers promptly.

### What got faster

- **Photo filmstrips filled about 2× to 4× faster** in tests against 0.14.9 with folders of 40 JPEG or HEIC photos. For example, all 40 previews of 12-megapixel HEIC photos were ready in 1.7 to 2.7 seconds, down from 5.6 seconds. Nearby previews load together without holding up the photo you pick.
- **Eraser work per pointer move was 6× to 15× faster** on a page with about 1,000 marks. The saved and reopened result matched 0.14.9.
- **Page previews take priority during fast scrolling.** Cove cancels text processing for distant pages. During zoom, it loads just the visible part of the temporary preview.
- Ordinary scrolling, pinching, and deep zooming were already well within the 8.3 milliseconds available per frame at 120 Hz. Cove’s own work usually took under 1 millisecond in both versions. Very fast jumps at 400% zoom can still show a blank page for a frame or two.

## 0.14.4 (2026-12-14)

### Split View Menus, Reading Locks & Drag-and-Drop Polish
- **Reversible Split View layout buttons:** Clicking the already-active **Side by Side** or **Top & Bottom** button in `⋯ → Split View`, the toolbar Split View options menu, or the Mac Menu Bar now closes Split View cleanly while keeping your reading spot, removing the redundant `Close Split View` row.
- **Linked Scrolling before picking a second document:** Turning on Split View now shows **Link Scrolling**, **Same Distance** / **Keep Pages Aligned**, and per-pane scroll speeds immediately on the empty `+` chooser pane and carries those choices straight into the paired or same-document split once filled.
- **Bold filled active Reading Locks icon:** When one or more Reading Locks are enabled, the **Reading Locks** row in `⋯` displays the same filled active lock icon as the locked rows inside its submenu.
- **Visible 4-edge Split View drop targets & strict off-target cancellation:** With edge splitting enabled (**Brief hold** or **Instant**), dragging an eligible file, tab, or Cove window over a document window shows **Split Left**, **Split Right**, **Split Top**, and **Split Bottom** zones alongside the center drop cards (turning edge splitting **Off** hides them). Releasing a Finder file, window, tab, or outgoing page drag over a Cove window outside a valid target cancels cleanly without opening a tab, adding pages, or modifying either PDF, while releasing a pulled-out tab on the desktop still opens it in its own window.

## 0.14.3 (2026-12-14)

This is the first downloadable 0.14 release. Earlier 0.14 tags stopped during testing and packaging on GitHub; this update fixes the shared-runner test waits, reads the bundle version directly from `COVE_VERSION`, and includes all the changes below.

## 0.14.0 (2026-12-14)

### Custom Keyboard Shortcuts
- **Customize 105 actions in Settings ▸ Shortcuts.** Rebind single-letter or `⌘` shortcuts across markup and reading tools, Reading & Navigation, View & Split View, and Document & Window with search filtering, click-to-record chips, conflict warnings, per-row reset, and **Restore All Defaults**.
- **Safe bare-letter bindings and live menus.** Single-letter shortcuts stay out of global Mac menus so typing in forms, sticky notes, or search is never interrupted, while tooltips and Mac menus update live.

### 4× PDF Diagram Sharpening & Photo Sharpen
- **View-only 4× PDF image sharpening on right-click.** Right-click a supported blurry embedded PDF diagram or figure (including faint transparent figures, anywhere inside its bounds) and pick **Sharpen Image** or **Sharpen More** to sharpen color and alpha masks separately at up to 4× resolution without modifying the original file. Revert in one click with **Restore Original Image** or **Clear All Sharpened Images**.
- **Save Enhanced Copy…** Export sharpened figures into a validated new PDF copy that preserves text, links, forms, annotations, bookmarks, and shared-image isolation.
- **Undoable Photo Sharpen.** Right-clicking a photo and choosing **Sharpen Image** adds an undoable sharpness step; undoing back to the saved state leaves the original file untouched on close.

### Contextual Search Results Sidebar
- **Browse all matches by page.** Keep `⌘F` compact, or click the match count / press `⇧⌘F` (**Edit ▸ Find ▸ Show All Results**) to open page-grouped results starting at your current page.
- **Bold hits, OCR tags, and sidebar memory.** Matched phrases stand out in bold, scanned OCR matches carry a `"From scan"` tag, clicking any hit jumps straight there, and closing search restores your prior sidebar automatically.
- **Slideshow shortcut.** Slideshow moves to `⌥⌘P` (preserving custom shortcuts).

### Simpler Split View, Edge Dragging & Duplicate Tabs
- **Clean Side by Side and Top & Bottom Split View.** Both options sit in the Split View menu and the active Split View toolbar menu stays open while adjusting layout or speeds, with smooth center-divider scrollbars, no extra secondary top bar, and a quiet corner close button.
- **Edge-drag splitting and duplicate tabs.** Dragging a file or tab to any edge reveals split targets after a configurable **Brief hold**, **Instant**, or **Off** setting (clearing immediately when you drag back onto the canvas), and dragging an already-open file can open another independent tab of that document sharing one guarded writer.
- **Preserves your reading place and independent pane scroll speeds.** Toggling Split View (`⌘\`) keeps your first document on its exact page, opens a clean `+` second pane (**Open Tabs**, **This Document Again** on your current page, **Recent Files**, **Open File…**, or drag-and-drop), and links scrolling with **Same Distance** or **Keep Pages Aligned** at independent `0.5×` to `2×` per-pane speeds.
- **Reliable Pages sidebar dragging and drop cards.** Dragging PDFs or tabs onto the Pages sidebar gives steady insertion-line feedback, smooth edge auto-scroll, and exact placement, alongside faster drag animations and **Add to This PDF** / **Open in New Tab** drop cards.

### Stay-Open Sideways `⋯` Menus, Wide/Fullscreen Toolbar Parity & Reading Locks
- **Consistent stay-open sideways submenus and unified Mac Menu Bar.** Every submenu in `⋯` opens sideways to the left across PDF, Markdown, and Photo and stays open while toggling settings, paired with one predictable Menu Bar layout (**Page Layout**, **Paper**, **Split View**, **Reading Locks**, and format tools).
- **Balanced wide and fullscreen toolbars with delayed hover help.** Wide windowed and fullscreen views share one balanced toolbar without blank gaps, reveal full shortened filenames on hover, and show brief ~700 ms plain-English hover help cards on menu options without crowding the menu.
- **Reorganized Settings & Reading Locks.** Settings is grouped into **General · Reading · Appearance · Shortcuts · Assistant · Storage**, adding **Scroll Speed** (`Slow`, `Normal`, `Fast`), **PDF Page Margins** (`Edge to Edge`, `Small`, `Wide`), and per-document **Reading Locks** (`Lock Zoom`, `Lock Horizontal Scroll`, `Lock Vertical Scroll`) with accurate unlocked/locked icons, a quick-unlock badge, and a blocked-gesture notice.

### Copy Image, Safer Redactions, Paper Modes & Markdown Fixes
- **Crisp Copy Image and exact-selection Ask Assistant.** Right-clicking a PDF figure copies it cleanly onto white paper as both PNG and 72 DPI TIFF for external apps, and right-click **Ask Assistant** stages a draft in the Assistant panel (or copies it for pasting in external-app mode) using only the highlighted selection, selected area, or clicked word or figure.
- **Disk-verified redactions and accurate reopened counts.** Applying redactions reads the true mark count even on reopened PDFs with the Notes sidebar closed, blocks edits while the confirmation prompt is open, and waits until the validated redacted PDF is written to disk before showing the completion notice.
- **Night and Hearth PDF paper, closed-tab recovery & Markdown links.** Read PDFs in low light without modifying the underlying file, reopen closed tabs with `⇧⌘T`, optionally restore windows after a clean quit, save shared toolbar layouts and named markup favorites, and follow percent-encoded relative links (such as `%20`) in Markdown files.

### Live Pen Drawing, Laser Pointer & Reading Polish
- **Low-latency pen drawing.** Pen strokes draw smoothly and clip cleanly at the page edge in real time.
- **Smooth Laser gravity and Split View pointer fix.** Gentle bottom-edge exits settle calmly, **Edge Bounce** can be turned off in Laser Options or **Settings ▸ Reading** (respecting Reduce Motion), and the macOS pointer stays hidden over both Split View PDF panes while remaining visible over scrollbars, dividers, badges, and menus.
- **Reading history and navigation speed.** Back and Forward track exact reading positions, hovering shortened filenames reveals the full name, Start shows cleaner previews with folder names on matching tabs, and rapid jumps and Find render fewer blank frames.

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
