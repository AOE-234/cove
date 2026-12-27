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
