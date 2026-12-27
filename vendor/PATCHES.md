# Vendored dependencies

## mupdf-sys 0.8.0 (MuPDF 1.27.2)

The Mac build uses a subset of the crates.io archive. Its original
SHA-256 is `1c20755e9694e43da4ce8ee2e0211d63883cccd68d314ea4d518c031efee7d8e`.
MuPDF's license is in `mupdf/COPYING`.

In `mupdf/source/fitz/font.c`, the Mac fallback for generated appearances
uses the system CJK fonts with PDF character mappings and tries Zapf
Dingbats and small subsets of installed STIX Two fonts for otherwise
missing marks and scientific notation. No Mac font ships with Cove.
`wrapper/font.c` and `mupdf/src/font.rs` expose the same glyph lookup
to the editor so it can warn before saving an unsupported character.

In `mupdf/source/pdf/pdf-xref.c`, `pdf_drop_document_imp` used to call
`pdf_empty_store(ctx, doc)` at upstream line 2007. It now makes that call
immediately after `fz_defer_reap_start`, while this document's resources
and object table are still valid. The existing store lock protects removal
of the closing document's keys and concurrent lookups. Other documents
keep their entries.

In `mupdf/source/fitz/store.c`, `fz_find_item` (upstream line 625) and
`fz_store_item`'s duplicate-entry path (line 512) now read the cached
value into a local variable under the store lock. Both retain the value
before unlocking. Only the value is retained, so the return must use
the local variable.

In `mupdf/source/pdf/pdf-store.c`, `pdf_cmp_key` checks the two keys'
owning documents before comparing their contents. This prevents lookups
from consulting another document's changing object table during edits,
full saves or repairs. The indirect-object hash already includes its owner.
In `fitz/store.c` the two linear scans check the stored key type before
calling its comparator. The fallback font uses the same value destructor
as PDF fonts but has its own key representation.

The writer may consolidate its cross-reference table before a later,
conditional cache purge. The existing purge stays next to the garbage
collection and renumbering it serves. Document isolation applies whether
or not that purge is needed. Cargo watches the MuPDF and wrapper folders
for native rebuilds. The Mac build script compiles the selected sources
directly with `cc` and generates Rust bindings with `bindgen`. It no longer
uses make, pkg-config, regex or zerocopy.
The comic book and picture readers in `mupdf/source/cbz` are not compiled.

In `mupdf/source/pdf/pdf-annot.c`, `pdf_set_annot_appearance` gives an
annotation its own copy of an appearance (`AP`) dictionary it shares, and
always makes a new appearance stream. Form boxes on several pages can share
both, so a grade typed on one page used to show on the others. The whole-file
writer drops the streams left over. `tests/pdf_editing/shared_ap.rs` in
`prev-pdf` checks saves, exports and inserted pages. The dictionary of a
checkbox's states inside it is copied the same way.

When a redaction or a text edit removes letters, the filter in
`pdf-op-filter.c` also removes what the page's tags say in their place
(`ActualText`, `Alt`, `E` and `T`), in the content and in the structure tree
above it. Upstream wrote the edited `ActualText` over `Alt`, and left both in
place when the letters did not match. `removed` in `pdf_filter_options` counts
what was taken out, so a picture or form inside a tag clears it too.
`tests/pdf_editing/tagged_redaction.rs` reads the saved file's own bytes.
`pdf_filter_xobject_instance` in `pdf-clean.c` starts its pointers at NULL,
since a failure drops them.

When upgrading, check the upstream destructor and run the existing PDF
regression tests. `crates/prev-pdf/tests/mupdf_cache_ownership.rs` checks
the `pdf_cmp_key` change directly: an equal key from another document must
miss the first document's cached font. It fails at once if an upgrade
drops that change. Once upstream supplies equivalent lifetime protection,
remove the path override and vendored crate, then regenerate the lockfile.

The local image filter in `pdf-op-filter.c` preserves the sampling flag on
a replacement's soft mask as well as its color image. `wrapper/image.c`
wraps owned color and coverage samples as PDF-style image buffers. This lets
the screen and the saved copy use the same tile decoder at small sizes.

Save Enhanced Copy opts into an image-only filter in `pdf-op-filter.c`
and `pdf-clean.c`. The normal sanitizer can round text and transform
coordinates across pixel boundaries. The image filter uses the MuPDF lexer
to pair each original image or form invocation with its private replacement.
It keeps the surrounding instructions verbatim when every invocation agrees.
Inline images, mismatches and streams larger than 16 MiB keep the sanitizer
output. Forms can inherit page resources. A Type 3 font that inherits its
images keeps the original names for its glyphs. Ordinary saves and redaction
use their existing paths. Run `cargo test -p prev-pdf --lib sharpen` to check
shared images, inherited resources, inline data and coordinate precision.

Sharpen also replaces stencils and the images inside soft mask groups.
`mask_group` in `pdf/interpret.h` asks the image filter to visit those groups:
it gives each use of one its own copy, runs the same filter over it, and
reports when it goes in and out. Without the callback groups stay untouched.
`mupdf_deflate`, `mupdf_new_packed_image` and `mupdf_new_stencil` in
`wrapper/image.c` hold a restored picture compressed once, so the screen and a
saved copy read the very same samples. `mupdf_repack_image` packs those tighter
for the file. `ImageUse` in `mupdf/src/pdf/filter.rs`
tells pictures, stencils and mask images apart. The tests are in
`crates/prev-pdf/src/sharpen/tests/coverage.rs`.

Both raster paths in `mupdf/source/fitz/draw-glyph.c` identify Type 3 fonts
by the prepared glyph lists they draw. The source programs go away when
the PDF closes. The lists live as long as the font, including in detached
previews. `sharpen_detached_copy_keeps_type3_text_above_the_picture` checks
that a new preview can still draw previously uncached glyphs.

When a pattern fits within one cell, `pdf-op-run.c` paints the cell
directly. `FZ_DEVFLAG_PATTERN_CONTENT` in `fitz/device.h` marks this range
through `list-device.c` and the Rust device wrapper. It has no drawing
effect. This keeps pattern artwork out of the list of replaceable images
even when a clipped icon shares its image with a figure. Exercise both
paths with `sharpen_with_a_clipped_pattern_keeps_the_icon_and_other_use_intact`.

### Security fixes from later MuPDF versions (26 Dec 2026)

These faults are in 1.27.2. Drop these changes when moving to a version of
MuPDF that has its own.

- CVE-2026-3308: a picture that claims an extreme width made the room for one
  unpacked row far too small, and unpacking wrote past it.
  `fitz/draw-unpack.c` measures rows in `size_t`, refuses impossible sizes in
  `fz_unpack_stream`, and checks each sum before asking for memory.
  `pdf/pdf-image.c` multiplies a picture's size with a check at every step,
  and refuses an inline picture over 2 GB, which its reader cannot count.
- CVE-2026-7233: `index_load` in `fitz/subset-cff.c` compared the end of a
  font table with the font's length but left out where the table starts, so a
  cut-off font was read past its end. Where upstream allows a table that ends
  exactly where its data should start, this copy refuses it, because the last
  offset would already be read one byte too far.

Four later fixes for damaged or hostile files came on the same day. The names
in brackets are upstream's.

- Shading background (bug 709239, `bf0c4e65`): `fz_draw_fill_shade` in
  `fitz/draw-device.c` filled the whole clip area, though a half-clear blend
  draws into a layer only as big as the blend. All four loops now stay inside
  `bbox`.
- Colored letters (`616734fa`): `fitz/draw-glyph.c` kept one copy of a colored
  Type 3 letter for every colorspace, and a group with fewer samples a pixel
  was written past its end. The key now holds the kind of colorspace, and
  separation and indexed ones are not kept at all. Only Type 3 letters need
  this here; a letter with outlines is a mask and still shares one copy.
- JPEG profiles (bug 709561, `88047647`): `fitz/load-jpeg.c` refuses a photo
  whose color profile disagrees with its number of samples a pixel.
- Deep nesting (`5ecaa8a0`): `pdf_cycle` in `pdf/pdf-object.c` stops after 256
  levels, direct objects included, because each level is a call of its own.
  `pdf_lookup_page_loc_imp` and `pdf_lookup_page_number_slow` in
  `pdf/pdf-page.c` mark visited objects as bits, so a deep page tree still
  opens and takes time in proportion to its depth.
- The inline picture limit in the first item above covers the length that
  `pdf_open_inline_stream` takes as an `int`.

`crates/prev-pdf/tests/mupdf_damaged_sizes.rs` checks all of these.

### Files made to hang or crash the reader (26 Dec 2026)

Found by reading MuPDF 1.27.2, not from an upstream fix. Each change carries a
`Cove:` comment.

- `pdf/pdf-page.c`: a page number that starts near the largest `int` wrapped
  around, and its letters were written far outside their buffer when the file
  opened. Numbers are counted in `int64_t` and stop at `INT_MAX`; past 100,000
  letters and Roman numerals become digits. A label tree that holds itself is
  read once.
- `pdf/pdf-appearance.c`: a squiggly line with no height, a cloudy border with
  no size and a comb field for two billion letters each drew for ever or until
  memory ran out. Each now has a smallest step or a largest count. A cloudy
  side also starts afresh when a longer one before it left more than one step
  over; without that a short side after a very long one drew almost for ever.
- `pdf/pdf-function.c`: `interpolate_sample` works out one side, not two equal
  ones, when a value is on a sample. The work doubled with every input.
- `pdf/pdf-form.c`: walks up and down a form's fields end when a field is its
  own ancestor or child. `fitz/outline.c` and `pdf/pdf-outline.c` follow
  bookmarks 256 levels deep; the Rust wrapper keeps 128.
- `pdf_bake_annot` in `pdf/pdf-form.c` named a mark's picture after its object
  number. Marks written into `Annots` itself have none, so when flattened each
  was drawn as the last one. It now takes the next free name.

`crates/prev-pdf/tests/mupdf_endless.rs` checks these. The threads in
`crates/prev-pdf/src/worker.rs` have 16 MB stacks for the levels that remain.

### Pictures in notes, round line ends and shared tables (26 Dec 2026)

Found by reading MuPDF 1.27.2, not from an upstream fix. Each change carries a
`Cove:` comment and builds on the Mac and on Windows: shared values use the
`__atomic` functions, never a lock of one system.

- `html/html-parse.c`: a picture inside a text note (`/RC`) is decoded as its
  page opens, and its bytes, not its label, chose the reader. Only JPEG, PNG
  and GIF are read now. TIFF, PNM, BMP and the rest gave a hostile file four
  ways to read or write outside its memory.
- Those four sums are also right at the source, for pictures from elsewhere:
  `fitz/load-tiff.c` (a row with its colors written out, and a tile),
  `fitz/load-png.c` (rows and interlace passes in `size_t`, and room for a
  fourth clear color) and `fitz/load-pnm.c` (packed dots move on once a row).
- `fitz/draw-path.c`: a round line end takes thousands of steps at most, as
  `fz_add_arc` does. A huge line width asked for billions.
- `fitz/subset-ttf.c`: the search for a letter's name read one entry past the
  table while saving superscripts.
- `fitz/font.c`, `fitz/draw-unpack.c`, `fitz/crypt-aes.c`: another thread sees
  a shared font or table only when it is complete. Two threads may both make
  one; the first font is kept and the other let go.
- `fitz/stream-read.c`: skipping ahead no longer copies into one buffer that
  all threads share. `fitz/buffer.c`: a buffer of one byte can grow.

`crates/prev-pdf/tests/mupdf_note_pictures.rs` checks these, apart from the
table lookup, the first use of the two tables and the skipping.

### Small corrections to MuPDF's own slips (26 Dec 2026)

- `pdf-object.c`: looking up the last name of a sorted dictionary (over a
  hundred entries) said it was missing, and saving wrote it twice.
  `pdf_obj_refs` reads the count as the threads change it, and
  `pdf_drop_array` frees an array as an array.
- `pdf-op-run.c`: a drawn letter's outline pattern was looked up with an
  index that belonged to the page around it.
- `pdf-op-filter.c`: a picture that an image filter leaves alone comes back
  kept, and is now dropped here as an inline one is. Redaction leaked every
  picture it did not touch. The Rust filter in `vendor/mupdf/src/pdf/filter.rs`
  keeps every unchanged picture to match; change both together. The checks
  for a changed fill or stroke color compare the values already written.

`crates/prev-pdf/tests/mupdf_upkeep.rs` checks these.

### Drawing on many threads (22 Dec 2026)

Threads that drew one typed page used to spend nine tenths of their time
waiting for MuPDF's global locks, so a screen took longer on fourteen threads
than on one, and Cove drew typed pages on a single thread.

- `wrapper/context.c` uses `os_unfair_lock` on the Mac. A pthread mutex
  there hands itself over through the kernel whenever two threads meet.
- `fitz/memory.c` calls the system allocator, which is thread safe, without
  `FZ_LOCK_ALLOC`. It takes the lock only to scavenge the store when memory
  runs out.
- Reference counts (`fitz/context.h`, `fitz/store.c`, `fitz/path.c`) change
  with the compiler's atomic operations, not under that lock. Every count
  has to go through `fz_count_refs`, `fz_add_ref` or `fz_sub_ref`: a plain
  `++` or `--` on one would lose changes, and a plain read could let the last
  owner change an object another thread is still finishing with. These need
  Clang or GCC, so a build with MSVC needs its interlocked functions there.
- `fitz/draw-glyph.c` gives each context (one per thread) a small table of
  the letters it drew last, looked at before the shared cache and its lock.
  A purge of the shared cache bumps `purges`, which empties every table at
  its next use. Type 3 letters stay out, since closing their PDF destroys
  what they point to.
- `fitz/image.c` decodes a picture of up to ten million pixels whole for a
  screen tile and shares it, as it already did for JPEG alone. One thread
  decodes it while others that want it wait on one of eight `FZ_LOCK_DECODE`
  locks. A picture with a matte decodes its mask too, so it stays out: that
  would nest the locks. Tiles then match the page drawn in one piece, which
  parts decoded on their own did not
  (`tiles_of_a_picture_match_the_page_drawn_in_one_piece`).
- `fitz/font.c` fills a font's table of glyph numbers or glyph boxes before
  other threads can see it. `fitz/image.c` corrects the height in a JPEG's
  header in a copy, since other threads may be reading the original.

`many_threads_draw_the_same_pixels_as_one` in `prev-pdf` compares tiles
drawn on eight threads, while other PDFs open and close, with the same tiles
drawn alone. The long `store_race` tests, run by hand, look for crashes. After
a change here, also draw tiles on many threads with the C code built with
`CFLAGS=-fsanitize=thread`. On 22 Dec 2026 ThreadSanitizer reported nothing but
lcms2's `cmsD50_xyY`, which writes the same constants every time and did so
before these patches.

### Faster JPEG scans (22 Dec 2026)

`fitz/filter-dct.c` copies decoded rows whole instead of a byte at a time.
In `thirdparty/libjpeg`, `jidctint.c` does the 8x8 and 16x16 transforms on
eight columns or rows at once and `jdcolor.c` converts eight pixels at once,
on processors with NEON. The arithmetic is the library's own, so the pixels
do not change; coefficients too large for 32 bits, which only a damaged file
has, still go to the C code. `a_scan_keeps_its_exact_pixels` holds the sums
of the unmodified decoder's pixels.

## mupdf 0.8.0 (the Rust wrapper around MuPDF)

In `src/pdf/widget.rs`, `request_appearance` exposes MuPDF's request for a
permanent form appearance. Local appearances disappear when the file closes.

Cove keeps the Rust wrapper code it uses on Mac and selects it with
`[patch.crates-io]` in the root `Cargo.toml`. The wrapper no longer needs
once_cell, percent-encoding or zerocopy. Original archive SHA-256:
`185fb74927a40c569b7152c01c73f4c0206059b8b3d37c7eb007cc3f63453b64`.
License: AGPL-3.0 (see `mupdf/LICENSE`).

**Why:** Find works out which letters a reader can see by watching MuPDF
draw each page through a Rust drawing device (`NativeDevice`,
`crates/prev-pdf/src/mupdf_visibility.rs`). The wrapper's bridge
functions for that device are called from C, where a Rust panic cannot
unwind: it aborts the whole program. Several of them unwrapped values that
come from the document, so a PDF with alternate text, a structure tag or a
layer name that is not valid UTF-8 closed Cove (a real-world PDF triggered this
during testing).

**Change:** all in `src/device/native.rs`. `with_rust_device` stops any panic
with `catch_unwind` (the call then does nothing, and returns its default).
`begin_layer`, `begin_structure` and `begin_metatext` read their strings
lossily (bad bytes become U+FFFD) and treat a null pointer as empty;
an unknown structure kind becomes `Structure::Invalid` and an unknown
metatext kind `Metatext::ActualText`. `render_flags` keeps only known flag
bits, and `begin_group` treats an unknown blend mode as `Normal` (MuPDF only
passes its own). `crates/prev-pdf/tests/find_visible_text.rs`
(`unusual_labels_in_the_page_do_not_stop_find`) aborts without this patch.

When upgrading, check whether upstream's trampolines still unwrap, keep the
test, and drop the copy once they do not.

The image, pixmap and PDF filter bindings also support independent soft
masks on per-occurrence replacements. The callback returns an owned image
so it cannot silently reuse the old mask. Run the `prev-pdf` sharpening
tests on upgrades, including the shared-mask and reduced-zoom comparisons.

`mupdf/src/pdf/document.rs` adds `PdfDocument::from_reader`.
A bounded reader fills one private MuPDF buffer. The stream retains it after
opening, so an incremental save reads the original signed bytes even if
another app truncates the file. The allocator in `mupdf-sys/wrapper/buffer.c`
catches MuPDF allocation exceptions before returning to Rust. On upgrades,
check that `fz_open_buffer` still retains the buffer and rerun the signed
PDF test in `crates/prev-pdf/tests/pdf_editing/pages.rs` (opening_snapshot).

In `src/system_font.rs`, where the Mac keeps a font found by name is remembered,
so each new PDF does not search the Mac's fonts again.

In `src/system_font.rs`, `SystemFontLoader::load_cjk_font` has a macOS list.
Without it MuPDF finds no font for Chinese, Japanese
or Korean text whose font the PDF only names, and draws nothing. MuPDF asks
once for every such font in a PDF, so all share one copy of each file. There
is no such list in `load_fallback_font` on purpose: what that finds is copied whole
into the file when a styled text box is saved, about 20 MB. Run
`cargo test -p prev-pdf --test pdf_editing asian` to check.

A missing color, font name or list of letters no longer reaches Rust or MuPDF
as a bad address. In `src/device/native.rs`, `color_slice` reads no color as an
empty one. In `src/device.rs`, a color with fewer numbers than its colorspace is
refused, and a mask without a backdrop color starts black, as PDF says. Run
`cargo test -p prev-pdf --test mupdf_missing_colors` and `cargo test -p mupdf`.

## iced_graphics and iced_widget

Patched for right to left text input and pick lists; the copies now live
in [scramble-ui](https://github.com/scrambletools/scramble-ui), with their
notes in its `vendor/PATCHES.md`. The root `Cargo.toml` patches both from
the same scramble-ui commit prev depends on, so they move together.

## winit 0.30.13

Copied from crates.io and wired in with `[patch.crates-io]` in the root
`Cargo.toml`. License: Apache-2.0 (see `LICENSE`).

This copy builds only the AppKit backend. The Linux and BSD window systems
(X11 and Wayland) and the Windows, Android, iOS, web and Redox backends
are gone, along with their platform aliases, native key codes, touchscreen
events and dependencies. The upstream demos and changelogs are available with
the original release. The Mac reads the current keyboard input source in
`scramble-ui/src/input.rs`. Its trackpad and Force Click use AppKit scroll
phases and pressure events. The key tables and their Iced conversions keep
the physical and named keys that this AppKit backend uses. Unknown scan
codes still pass through as native Mac values.

**Mac changes**

- `src/platform_impl/macos/app_state.rs`: the application delegate
  implements `application:openURLs:` and hands the file paths to
  `src/platform/open_files.rs` (new), which keeps them until prev sets a
  handler; `Cargo.toml` adds the `NSURL` feature it needs.
- `src/platform/termination.rs` and `src/platform_impl/macos/app_state.rs`
  let the application defer Dock Quit, logout and restart using
  `applicationShouldTerminate:`. Without an installed handler, winit
  still answers immediately. A pending request calls the handler once
  and takes one affirmative or negative reply on the main thread.
  `observer.rs` allows termination replies and deferred window events
  through the modal-panel run loop while AppKit waits. The existing
  event proxy, waker and observers already use common modes. Ordinary
  deferred events keep default-mode delivery, and nested handlers still
  cannot re-enter one another. If a synchronous native menu has trapped
  the event handler on the stack, winit cancels the system request so
  macOS does not wait for an event Iced cannot process yet.
- `src/platform_impl/macos/window_delegate.rs`: the window's dragging
  destination methods (and `draggingUpdated:`, which it adds) hand the
  `NSWindow` and the `NSDraggingInfo` to a hook in
  `src/platform/drag_drop.rs` (new) when prev has set one, and return
  its drag operation; without a hook they behave as before. prev reads
  the drag's pasteboard with its own bindings (`crates/prev-chrome/src/dnd_macos.rs`).
- `src/platform/mod.rs`: the new modules.
- `src/platform_impl/macos/app_state.rs`: winit's default menu goes up
  only when the application has none, since iced starts prev, which puts
  up its menu bar, before winit's launch handler runs.
- `src/platform_impl/macos/view.rs`: the view answers `cut:`, `copy:`,
  `paste:` and `selectAll:` from the menu bar by handing the application
  the Command key press, the one that chose the item or, when it was
  chosen with the mouse, one made for it; without this, the menu's key
  equivalents would keep those keys from prev's text fields.
- `src/platform_impl/macos/view.rs`, `window_delegate.rs`, and
  `src/platform/macos.rs`: `WinitView::mouseDownCanMoveWindow` returns true
  while the window opts into native title-bar dragging (ordinary non-fullscreen
  movable windows), and `set_title_bar_drag_regions` places transparent
  `WinitNoDragView` subviews (`mouseDownCanMoveWindow == false`,
  `acceptsFirstResponder == true`, bouncing first responder and forwarding
  pointer events back to `WinitView`) over interactive top-bar controls and the
  band below the 54-pt reading bar. AppKit / WindowServer then moves the window
  natively from empty bar space without relying on deferred
  `performWindowDragWithEvent:` calls, while tool clicks, text drags, and
  filename drag-out stay with Cove. `WinitView::mouseDown:` also records a
  monotonic left-press sequence `(windowNumber, seq, clickCount)` for reliable
  title-bar double-click actions.
- `src/platform_impl/macos/view.rs` and `window_delegate.rs`: an always-active
  tracking area delivers movement over an exposed unfocused window. Both
  movement and direct cursor updates check that AppKit reports this window
  under the pointer, so a covered window cannot take the front app's cursor.
  A second, key-window tracking area answers AppKit cursor updates. Iced
  renews hand requests on input, including stationary key and button changes.
  Exit and focus loss release only the hand that window last displayed.
  Held drags and the final release keep their outside positions.
  Toolbar hit regions forward movement as well as clicks. An exposed move
  or first click recovers a missed entry. The document and toolbar share
  one keyboard responder when clicked, leaving native sheets alone.
- `src/platform_impl/macos/window_delegate.rs`: each window also
  watches the application's `effectiveAppearance`, which follows the
  system. iced sets every window's appearance to the app's theme, and
  winit ignored appearance changes of such windows, so a switch between
  light and dark in System Settings never reached an app following the
  system.
- `src/platform_impl/macos/view.rs`: precise scrolls (touchpads, and
  the many mice macOS reports the same way) are sent in points, as macOS
  gives them, not device pixels. iced takes pixel deltas as points, so
  on a Retina display the view scrolled twice as far as the fingers
  moved; Preview's moves with them. The per-view wheel ramp in
  `src/platform/macos/pacing.rs` measures phase-less mouse travel before
  dispatch. Match iced_widget's 15 points per Mac wheel line and count
  precise deltas directly. Leave the first 550 ms and the first 500 points
  at normal speed. After both, ease up to 3× over 1.2 seconds, then to
  12× by five seconds of fast spinning (later if distance delays the ramp).
  Recent speed (180 ms time constant) fades the boost from full at 550
  points/s to none at 350 points/s. Reading time cannot prime a short flick.
  A single 150–350 ms re-grip holds the gain and its time still advances the
  ramp, but only when the stroke before it, lift included, moved faster than
  350 points/s. Small reading nudges with a lift start over at normal speed.
  Two such gaps in a row, a longer pause, a change of direction, axis or
  units, or a pointer move of at least 32 points starts over. Touch gestures,
  momentum and Command-wheel zoom pass through unchanged and reset the ramp.
- `src/platform_impl/macos/view.rs`: text macOS inserts with no key press,
  from the emoji panel, dictation or a service, reaches the text field as a
  commit; winit dropped it. Text that ends a composition with no key press
  no longer swallows the next key, and an accent picked while holding a
  letter replaces that letter. The patch lives in `vendor/winit`.
  `crates/prev/tests/text_insertion.rs` checks it.
- `src/platform_impl/macos/view.rs`: a trackpad pinch is also sent as
  a Command-scroll: Command alone down, a scroll by pixels, then the keys
  held before. iced has no pinch event and drops winit's `PinchGesture`,
  and prev zooms with Command-scroll about the pointer. The scroll is
  sized so the view grows by `1 + magnification` each time, as in
  Preview, given prev's 1.1 per 3 points. It is sent only while prev
  says, through `src/platform/pinch.rs` (new), that the pointer is over
  a page or an image, so a pinch leaves lists and sliders alone. After a
  plain scroll, Command and the wheel zoom once 380 ms have passed since
  that scroll, however steadily the wheel turns.
- `src/window.rs`: `set_cursor` shows the standard arrow for
  `CursorIcon::Pointer`. prev shows no pointing hand on controls, and
  iced's own widgets, such as buttons, checkboxes and menus, ask for
  it; this one place catches them all, on every system. The open and closed hands,
  `CursorIcon::Grab` and `CursorIcon::Grabbing`, show as they are: the
  page and image canvases ask for them where a drag pans, and iced's
  sliders while they are hovered and dragged. `CursorIcon::Alias`,
  which no widget uses, shows the pointing hand: the page canvas asks
  for it over links, as Preview shows the hand there, and Markdown
  windows ask for it in place of the `Pointer` their links ask for
  (`crates/prev/src/markdown/links.rs`). The rule is the function
  `shown_cursor`, with tests beside it.
- `src/platform_impl/macos/view.rs` and `window_delegate.rs`: each view
  tracks its own Force Click gesture using `src/platform/force_click.rs`.
  Since iced drops pressure events, winit sends a reserved mouse button
  in that window after the cursor location. Losing focus or leaving the
  window disarms the gesture. `pressureChangeWithEvent:`, `quickLookWithEvent:`,
  and `otherMouseDown:` require the app to be active and this window to be
  unobstructed (and key for Force Click / Quick Look) so background Cove
  windows never pop up Look Up or link previews through another frontmost app.
  A forced release uses the reserved button as well so it cannot follow a
  link after opening its preview.

- `src/platform_impl/macos/view/display_link.rs` and
  `src/platform/macos/pacing.rs` add a display link for the active PDF or
  photo view. On macOS 14 and later AppKit follows the view to its current
  screen. The window delegate updates the preferred rate when the screen
  changes. Losing focus, becoming hidden or miniaturized, closing, app
  deactivation and the one-second inactivity timeout invalidate the link.
- `src/event.rs`, `view.rs`, `app_state.rs` and `src/platform/macos.rs`
  deliver ordered wheel and pinch samples to Iced. Each sample keeps its
  original delta, units, gesture and momentum phases, and cursor anchor.
  The Command-wheel compatibility events travel with their source pinch.
  Real key and mouse events, native menu commands and the drag hook flush
  pending movement before handling the new input. The presence of
  `PREV_DISABLE_FRAME_PACING` keeps ordinary event-driven redraws.

- `src/platform_impl/macos/window_delegate.rs`: hides an attached visible
  `NSToolbar` in `windowDidEnterFullScreen:` and restores it in
  `windowWillExitFullScreen:` (and transition-failure paths) so full-screen
  top-edge menu bar reveal shows only the compact macOS title strip rather
  than an empty 54-pt toolbar slab, while keeping windowed traffic lights
  centered from the first frame of the exit animation.
- `src/platform_impl/macos/window_delegate.rs` and `vendor/iced_winit/src/lib.rs`:
  adds `apply_cursor_now()` called from `set_cursor`, `set_cursor_visible`, and
  `windowDidBecomeKey:` (and re-applies hidden cursor state on `Focused(true)`
  in `iced_winit`) so returning from another window while Laser Pointer is
  active never leaves a stuck system arrow cursor visible.

- `src/platform/scroll_touch.rs` (new), `src/platform_impl/macos/view.rs`
  and `src/platform_impl/macos/pacing.rs`: each scroll is named as coming
  from a wheel, from fingers on a trackpad, from their glide after the
  lift, or as a gesture's last event, read from the macOS gesture phases.
  Paced groups split when that changes. `vendor/iced_winit/src/lib.rs`
  records it for each group before the widgets see it, so a document
  stretches at its ends under the fingers but not under a wheel.
  `scroll_touch.rs` also tracks pressed mouse buttons (updated in
  `vendor/iced_winit/src/input.rs` before overlays can capture a release,
  and reconciled against `NSEvent::pressedMouseButtons` on idle redraws) so
  a held stretch always releases when every button is up. The stretch
  itself, and holding it still while a mouse button pressed on stretched
  content is down, live in scramble-ui's vendored scroller (see its
  `vendor/PATCHES.md`).

**Updating winit**

`winit.patch` carries the Mac behavior changes against the normalized
crates.io source for 0.30.13, including wheel acceleration, display pacing
and scroll phases. Apply it in a fresh upstream copy with
`git apply ../winit.patch` before trimming the other platforms. The patch
intentionally excludes the deletions. Keep the Mac-only manifest and
module list here as the guide for that step. Run the library tests and
Cove’s input and rendering checks again when updating.

## iced_winit and iced_wgpu 0.14

Cove uses the AppKit runner, native modifier and theme events, and the
threaded image loader. The other window systems, browser canvas, WebGL
limits and alternate graphics backends have been removed. `iced_wgpu`
selects Metal and WGSL explicitly. `web-colors` keeps the existing color
conversion on the Mac. The AppKit high-resolution surface setting stays in
winit. Tiny Skia still draws in software without X11 or Wayland.

While AppKit is waiting for a termination reply, the Iced runner
continues to process save messages and redraws even if a normal exit
action was already queued.

The vendored Iced shell consumes a window's accumulated input on its display
callback and reports the resulting viewport before a command can act. Each
tick requests one presentation. Other windows retain their widget caches
until they need them. Low-level tile completions can join the pending update
for their own window. Unrelated commands retain ordinary dispatch.

`iced_winit/src/lib.rs` keeps the pointer position when each
event arrives. Previously a quick click on a photo thumbnail followed by
Rotate could turn the previous photo twice. Iced uses one pointer position
for a whole widget update, including its menus and overlays. Both the idle
loop and the Mac display callback now use `src/input.rs` to start a new
update if the pointer moves after a press, release or scroll. Messages and
event results stay in order. Movement alone still takes one widget update.
Run the `batched_clicks` library tests in `prev` for the saved photos and
the `batched_input` integration tests for menus, button releases and scrolling.

The recorder hooks in both crates measure CPU submission and actual PDF tile
uploads. Its v2 columns add input totals and the display link's timestamps.
The Metal surface keeps the existing FIFO present mode and buffer count.

Both this crate and `iced_tiny_skia` draw everything at the strength set in
`iced_graphics::afterimage` (in scramble-ui's copy) and, while it records,
note what they draw there: `src/lib.rs` for quads, text and images, and
`src/geometry.rs` for canvas drawings. At full strength and with nothing
recording, they draw as before. `text::Cache::to_vec` in `iced_wgpu`
gives cached canvas text to the recorder.

`src/text.rs` in `iced_wgpu` keeps one font scaler for each renderer instead
of making one for every group of text in every frame. When the glyph atlas is
full, that group is left out and later groups keep their own places. Before,
the count went wrong and drawing stopped Cove
(`text_too_large_for_the_glyph_atlas_leaves_other_text_in_place`).

## iced_tiny_skia 0.14.1

The software renderer drew a quad's shadow across the edge of its layer.
The page's shadow could therefore cover the reading bar above the scroller.
In `src/engine.rs`, the shadow uses the layer's existing clipping mask when
its own bounds extend beyond the layer. The page fill keeps its own bounds
check. `src/layer.rs`, `src/lib.rs`, and `src/engine.rs` also rasterize
`Mesh::Solid` vertex-colored triangles (using top-left fill rules and
linear-to-sRGB premultiplied BGRA blending) so mesh-rendered overlays like
the Laser Pointer wake and trail match the GPU path in software rendering.
Compare these files with the crates.io release when updating iced.

### Display memory in iced_wgpu

The image cache retires unused entries on every frame, including frames
with no new images. Layout reads the dimensions of raw pixels directly.
After drawing, the renderer can copy occupied atlas layers into a smaller
texture and remap both raster and vector entries. Metal starts with one
layer and needs no padding when the layer count is a multiple of six.
Single-image worker textures use the image's width and height when the
device permits, with the previous fragmented path for oversized images.
The worker releases large staging buffers after submission. The binding
counts RGBA texture storage once across all of its users for the reader's
shared display budget. See src/lib.rs and src/image in iced_wgpu.

### Antialiased drawing area in iced_wgpu (23 Dec 2026)

`src/triangle.rs` finds the area a frame's meshes cover, in whole device
pixels, and `src/triangle/msaa.rs` antialiases only that area. The textures
grow in steps of 256 pixels and shrink once more than twice too large.
`metal_keeps_ink_at_the_pointer_through_clip_and_resize` in `prev-app` checks
that ink stays in place as the area moves and grows. A mesh out of sight is
skipped together with its indices, so the next one keeps its own
(`metal_draws_the_shape_after_one_that_is_out_of_sight`).

### Binary size in mupdf-sys (W1-A)

In `vendor/mupdf-sys/build.rs`, `FZ_ENABLE_HYPHEN=0` leaves out the EPUB
hyphenation data Cove never loads. The same build script sets
`-fvisibility=hidden` for the Mac wrapper and native libraries.
