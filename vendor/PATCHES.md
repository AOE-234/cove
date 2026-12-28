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
place when the letters did not match. `removed` in `pdf_sanitize_filter_options`
counts what was taken out, so a picture or form inside a tag clears it too.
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

### Safer reading, drawing and saving (26 to 28 Dec 2026)

These files are changed from the originals. Most changes carry a `Cove:` comment
in the code. Tests are in `crates/prev-pdf/tests`. For every changed file,
those trimmed for the Mac too, compare this folder with the archive named at the
top.

Taken over from later versions of MuPDF, to be dropped when moving to one of
them (CVE-2026-3308, CVE-2026-7233, `bf0c4e65`, `616734fa`, `88047647`,
`5ecaa8a0`):

- `fitz/draw-unpack.c`, `pdf/pdf-image.c`: pictures are read more safely.
- `fitz/subset-cff.c`: fonts are read more safely.
- `fitz/draw-device.c`, `fitz/draw-glyph.c`: shadings and colored letters are
  drawn more safely.
- `fitz/load-jpeg.c`: JPEG photos are read more safely.
- `pdf/pdf-object.c`, `pdf/pdf-page.c`: objects and page trees are read more
  safely.
- `pdf/pdf-interpret.c`: spacing inside a text array is read.

Our own changes to MuPDF:

- `fitz/image.c`, `fitz/draw-scale-simple.c`, `fitz/filter-dct.c`,
  `fitz/filter-fax.c`, `fitz/filter-lzw.c`, `fitz/load-jpx.c`,
  `fitz/load-gif.c`, `fitz/load-png.c`, `fitz/load-pnm.c`, `fitz/load-tiff.c`, `pdf/pdf-stream.c`:
  pictures are read more safely and within a limit.
- `fitz/draw-affine.c`, `fitz/draw-clip.c`, `fitz/draw-device.c`,
  `fitz/draw-mesh.c`, `fitz/draw-paint.c`, `fitz/draw-path.c`,
  `fitz/draw-glyph.c`, `fitz/shade.c`, `fitz/color-lcms.c`, `fitz/path.c`,
  `pdf/pdf-pattern.c`: lines, patterns,
  pictures and colors are drawn more safely and more exactly.
- `fitz/font.c`, `fitz/subset-ttf.c`, `fitz/crypt-aes.c`, `fitz/draw-unpack.c`,
  `fitz/buffer.c`, `fitz/memory.c`, `fitz/printf.c`, `fitz/stream-open.c`,
  `fitz/stream-read.c`, `wrapper/buffer.c`: fonts, shared tables and large files
  are handled more safely.
- `html/html-parse.c`, `html/html-layout.c`, `html/css-apply.c`,
  `html/css-parse.c`, `fitz/xml.c`, and in `thirdparty/gumbo-parser/src`
  `parser.c`, `tokenizer.c`: text notes are read more safely and within a limit.
- `fitz/stext-device.c`, `pdf/pdf-cmap.c`, `pdf/pdf-unicode.c`: the words of a page
  are read more safely.
- `fitz/random.c`, `fitz/context.c`, `fitz/context-imp.h`,
  `include/mupdf/fitz/context.h`: random bytes come from macOS.
- `pdf/pdf-op-run.c`, `pdf/pdf-run.c`, `pdf/pdf-imp.h`, `pdf/pdf-layer.c`,
  `pdf/pdf-function.c`, `pdf/pdf-colorspace.c`, `pdf/pdf-interpret.c`,
  `include/mupdf/pdf/interpret.h`: page contents, layers and colors
  are read more safely and within a limit.
- `pdf/pdf-annot.c`, `pdf/pdf-appearance.c`, `pdf/pdf-form.c`: marks, form
  fields and flat copies are handled more safely and more exactly.
- `pdf/pdf-clean.c`, `pdf/pdf-op-filter.c`, `pdf/pdf-op-buffer.c`: redaction is more
  thorough, and what stands beside it stays as it was.
- `pdf/pdf-outline.c`, `pdf/pdf-nametree.c`, `fitz/outline.c`, `pdf/pdf-page.c`,
  `pdf/pdf-graft.c`: bookmarks, page labels and copied pages are handled more safely.
- `pdf/pdf-crypt.c`, `pdf/pdf-object.c`, `pdf/pdf-parse.c`, `pdf/pdf-repair.c`,
  `pdf/pdf-write.c`, `pdf/pdf-xref.c`: files are opened and saved more safely.
- `wrapper/pdf_document.c`: added pages can bring their own layers.
- `vendor/mupdf`, `src/pdf`: texts that are partly unreadable are still shown.

Our own changes to OpenJPEG, in `thirdparty/openjpeg/src/lib/openjp2`:

- `j2k.c`, `pi.c`, `t2.c`, `tcd.c`, `thread.c`: JPEG 2000 pictures are read more safely and within a
  limit.

Our own changes to Little CMS, in `thirdparty/lcms2/src`:

- `cmsio0.c`, `cmslut.c`, `cmstypes.c`: color profiles are read more safely and within a
  limit.

Our own changes to FreeType, in `thirdparty/freetype/src`:

- `t1decode.c`, `psintrp.c`, `ttinterp.c`, `ttgload.c`, `ttcmap.c`, `cffload.c`,
  `cidload.c`: fonts are read within a limit.

Our own changes to jbig2dec, in `thirdparty/jbig2dec`:

- `jbig2_arith_iaid.c`, `jbig2_halftone.c`, `jbig2_image.c`, `jbig2_priv.h`,
  `jbig2_symbol_dict.c`, `jbig2_symbol_dict.h`, `jbig2_text.c`: scans are read
  more safely and within a limit.

### Answers in form fields (27 Dec 2026)

Each change is in `pdf/pdf-appearance.c` and carries a `Cove:` comment.
`crates/prev-pdf/tests/pdf_forms/form_fields.rs` checks saved files.

- An answer with a letter outside the form's own fonts (✓, →, ₂, ő), or in a
  field with a default style (`/DS`), is laid out as a story. For one line that
  gave no size where the form says automatic, and started too low where it
  names one: the answer was blank or cut. `write_rich_content` now lays the line
  out once to measure it, then again as large as the box holds, in the middle.
  A set size only shrinks when the letters are higher than the box. A line no
  longer wraps out of sight. Text boxes without a size get 12, as their ordinary
  letters do.
- `write_rich_comb` puts such letters into the cells of a comb.
- `text_needs_rich_layout` also sees letters that `write_string` would replace
  by a dot, as in "≤ 5".
- A field nobody changed keeps its picture when no font here has all its letters.
  It counts as drawn then, so that the next update leaves it alone.
- `choice_word`: a drop-down of a form that asks for its pictures
  (`/NeedAppearances`) showed the code of its answer, as "2" for "Fat". It shows
  the entry's word now, and `forms.rs` no longer puts the word in for a moment.
- `language_with_letters`: a Chinese name in a form of another language got the
  Japanese font, which lacks many of its letters, and they were not drawn. Such
  an answer now takes the simplified Chinese font as a whole, or the Japanese one
  if only that has all its letters (𠮷). An answer the form's own language can draw
  keeps its font.
- `pdf-annot.c`: without a language, the font a field names tells it. The test was
  the wrong way round, so every font meant simplified Chinese. One that names no
  Japanese, Korean or traditional Chinese font still does. A line's caption
  goes through `language_with_letters` too now.
- `pdf_append_utf16`: a letter beyond the first 65,536 (𠮷 in a name) went out as
  five digits and garbled the rest of its line, here and in `pdf-device.c`. The
  latter also places letters by the full width that a reader gives them there.
- `struct text_ahead` keeps the length and script of a long text from line to line;
  what is drawn is the same (`mupdf_endless.rs`).

### Drawn letters beside a redaction (28 Dec 2026)

A Type 3 font without a list of its own takes what its letters name from the list
around the text. The sanitize filter writes a new list there, with only what the
text itself names, so such letters vanished or changed their font. In
`pdf-op-filter.c`, `keep_letter_resources` gives the font a copy with its own
list: what the letters that are still shown name, each after its operator. What
only removed letters drew leaves the file. Test: `text_beside_redactions.rs`.

### Text beside a redaction (28 Dec 2026)

What a redaction writes anew has to look as before, except under the marks. In
`pdf-op-filter.c` (test: `text_beside_redactions.rs`):

- `Tm_adjust` is a distance, turned into the units of `TJ` when it is written. A
  change of size or width in between moved the text after a gap.
- What a graphics state sets counts as written (`pdf_filter_gs_end`). Its font
  was written again under the name `ExtGState`, which no list has.
- A form starts with the font and lines of its caller (`pdf_set_filter_caller`),
  whose text state is written before (`FLUSH_TEXT_STATE`).
- A `Q` without a `q` is left out. In `pdf-op-run.c` it no longer takes away the
  level that the page starts with (`gbot`), which other readers never did.
- Text outside of `BT` and `ET` gets a block of its own (`filter_show`).
- `flush_tags` is a loop, and made-up names go on from the last (`last_name`).
- A form can show letters in the font of its caller, so what such a letter names
  is kept in the caller's list (`font_from`).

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

### libjpeg-turbo for JPEG pictures (26 Dec 2026)

`thirdparty/libjpeg-turbo` replaces the IJG library and the changes Cove had
made to it. It holds the parts Cove needs of libjpeg-turbo 3.2.0, with one
change of ours, in `src/jdhuff.c` (its quick way also works with restart
markers), from https://github.com/libjpeg-turbo/libjpeg-turbo/releases (the archive's
SHA-256 is `6f30092cef9fb839779646608f4ee14ae3cbac989c47fa05e841b0841f09878e`):
no tools, tests, TurboJPEG interface or code for other processors.
`scripts/libjpeg-turbo` holds the four headers its own build would write.
`build.rs` compiles it with everything else, so nothing outside Cove is needed.
Processors other than arm64 get its plain C code.

- `source/fitz/jmemcust.c`, which gives the library MuPDF's memory, counts in
  `size_t` as libjpeg-turbo does.
- `fitz/filter-dct.c` copies decoded rows whole instead of a byte at a time.

A picture with color at half size comes out slightly different at sharp color
edges, because the two libraries enlarge the color in different ways. This way
is the one of most browsers. `a_scan_keeps_its_exact_pixels` holds the sums of
the pixels that libjpeg-turbo's plain C code gives.

### Parts Cove never calls (28 Dec 2026)

These files are gone, with their lines in the headers and in `build.rs`. Nothing
in Cove, in `wrapper` or in the rest of the engine used them. A new MuPDF brings
them back; each piece is a commit of its own, and `git log` finds it.

- `source/pdf`: attached files and invoices (`pdf-af.c`, `pdf-zugferd.c`), the
  whole-file cleaner (`pdf-clean-file.c`), the picture shrinker
  (`pdf-image-rewriter.c`), letters into shapes (`pdf-op-vectorize.c` and
  `pdf_vectorize_page` in `pdf-clean.c`), recoloring (`pdf-op-color.c`,
  `pdf-recolor.c`, `pdf-shade-recolor.c`) and shortcuts for drawing (`pdf-util.c`).
- `source/html` and `source/reflow`: the readers for e-books, web pages, text and
  office files (`epub-doc.c`, `html-doc.c`, `html-outline.c`, `mobi.c`,
  `office.c`, `txt.c`, `reflow-doc.c`), `story-writer.c` and `xml-dom.c`.
- `source/fitz`: `barcode.c`, `deskew.c`, `document-all.c`, `encode-basic.c`,
  `encode-jpx.c`, `getopt.c`, `gz-doc.c`, `json.c`, `memento.c` (its header
  stays), `ocr-device.c`, `skew.c`, `stext-classify.c`, `test-device.c`, `time.c`,
  `trace-device.c`, `transition.c`, `warp.c`, `xml-write.c`, `xmltext-device.c`.
- The font `NimbusBoxes-Regular`, which `TOFU` leaves out.
- lcms2: `cmscam02.c`, `cmscgats.c`, `cmsmd5.c`, `cmsps2.c`, `cmssm.c`. FreeType:
  `ftbbox.c`, `ftgasp.c`, `ftsynth.c`, `fttype1.c`. libjpeg-turbo: `jcicc.c`,
  `jctrans.c`, `jdatadst.c`, `jdatasrc.c`, `jdicc.c`, `jdtrans.c` and the wrappers
  of `jcapistd.c` and `jdapistd.c` for 12 and 16 bits. Their headers are as
  published and still name these functions.
- `ARCH_HAS_SSE` and `ARCH_HAS_NEON` in `build.rs`, which nothing read.

## mupdf 0.8.0 (the Rust wrapper around MuPDF)

In `src/pdf/widget.rs`, `request_appearance` exposes MuPDF's request for a
permanent form appearance. Local appearances disappear when the file closes.
In `src/pdf/annotation.rs`, `bounds` exposes where a mark is drawn. Applying
redactions needs it for note icons, which leave their `Rect` on a turned page.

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
layer name that is not valid UTF-8 closed Cove.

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

`TextSpan::letters` and `letter_box` (`src/text.rs`, `wrapper/text.c`) give each
letter's glyph and the box in which `filter_show_char` in `pdf-op-filter.c` looks
for it when a page is redacted. The check of a redacted file compares letters by
them: if upstream changes that box, change `wrapper/text.c` with it. It leaves
out pictures in colors that `pdf_add_image` cannot write
(`Pixmap::has_spot_or_lab_colors`), which a redaction writes in others, and only
compares dots of one color space (`Pixmap::color_space_name`).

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

In `src/system_font.rs`, a font found by name stays in memory for a while, so
each new PDF does not search the Mac's fonts again. One that is missing is
asked for again after a minute, as it may be added.

In `src/system_font.rs`, `SystemFontLoader::load_cjk_font` has a macOS list.
Without it MuPDF finds no font for Chinese, Japanese
or Korean text whose font the PDF only names, and draws nothing. MuPDF asks
once for every such font in a PDF, so all share one copy of each file. There
is no such list in `load_fallback_font` on purpose: what that finds is copied whole
into the file when a styled text box is saved, about 20 MB. Run
`cargo test -p prev-pdf --test pdf_editing asian` to check.

`src/device/native.rs` and `src/device.rs` handle missing colors, font names and
lists of letters more safely. Run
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
  It also says whether the press brought its window forward
  (`scroll_touch::press_raised_window`), so that a pen tap then leaves no dot.
  AppKit makes the window key before it asks `acceptsFirstMouse:` and before
  `mouseDown:`, so `windowDidBecomeKey:` records its time and the press is
  compared with that.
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
A release also starts its own update: macOS sends a last move with every
release, and that move must still find the button down or a page let go of in
mid-drag stops dead.
A menu that closes itself ends Iced's update early, and everything that came
after it in the same batch was lost. `src/input.rs` now hands the rest to the
page in a further update.
Run the `batched_clicks` library tests in `prev` for the saved photos and
the `batched_input` integration tests for menus, button releases and scrolling.

`place_on_monitor` in `iced_winit/src/conversion.rs` gives a new window its
place in points. In pixels, winit divided it by the scale of the screen the
window was made on, and a centered window missed a second screen of another
density. A window whose input leaves its widgets out of date now asks for its
own redraw, also when the messages of that turn name only other windows.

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
(`text_too_large_for_the_glyph_atlas_leaves_other_text_in_place`). Text that a
canvas keeps is left out in the same way instead of showing its last version.

`src/wait.rs` in `iced_wgpu` waits for the graphics chip a quarter of a second
at a time, as often as it takes. `wgpu-hal` 27.0.4 never ends a wait without a
time limit if the chip reports an error for the work being waited on, and the
window stood still for good. It is used for screenshots, for picture uploads
and before a surface is set up again after a window changes size; an ordinary
frame waits for nothing.

`src/geometry.rs` in `iced_wgpu` draws odd shapes and dashed lines more safely.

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

### Standard conformance in mupdf-sys (26 Dec 2026)

`tests/pdf_find_and_render/page_features.rs` in `prev-pdf` checks every
change below. Compare each with upstream before dropping it in an upgrade.

- `source/pdf/pdf-interpret.c`: a list of blend modes uses the first known one.
- `source/pdf/pdf-layer.c`: layer membership follows `/P` (upstream had AllOn
  and AnyOff the wrong way round) and evaluates `/VE`. Deleted layers are
  ignored.
- `source/fitz/path.c`: the bounds of a stroked path include a point closed at
  its start, so display lists no longer drop round dots.
- `thirdparty/jbig2dec`: intermediate halftone and generic regions stay
  available to later segments; refinement uses the right part of the page,
  works among Huffman codes and starts template 1 from the right context;
  symbol dictionaries can keep and reuse bitmap coding contexts; the long
  form of a segment header has the right length. Dictionaries are read
  more safely. Reference counts are
  atomic because several drawing threads share a global dictionary.
  `common/jbig2` holds ten test files from SerenityOS (BSD).

### Drawing speed in mupdf-sys (26 Dec 2026)

Unless it says otherwise, a change here gives the same bytes as before. To check
one, draw the same pages with a build from before it and compare every byte.

- `draw-scale-simple.c`, `color-lcms.c`, `draw-unpack.c` and `filter-predict.c`
  work on many values at once. Each keeps the plain C code for what it does not
  cover. `filter-flate.c` skips the checksum, whose result was ignored.
- macOS's own zlib unpacks, nearly twice as fast as the one here, which only packs
  what is saved. Its files for unpacking are gone (`build.rs`).
- `pixmap-imp.h` holds a table of colors already converted. Pictures, ink
  mixtures (`pixmap.c`, `colorspace.c`) and mesh shadings (`draw-mesh.c`,
  `shade.c`) use it instead of a hash with chains.
- `colorspace.c` makes each ICC conversion once for all threads, under
  `FZ_LOCK_LINK`, and lcms2 fills its tables on every core (`cmslut.c`,
  `cmsintrp.c`). It asks macOS for the display's colors only to draw for the
  display.
- `draw-edge.c` paints solid and empty stretches without a mask. `draw-path.c`
  passes over lines above or below what is being drawn.
- `draw-glyph.c` draws letters without holding the shared cache and keeps
  outlined ones too. A Type 3 letter is kept per color space, apart for the
  screen, which has colors of its own, and a thread remembers 2048 letters of up
  to 4 KB each.
- `draw-mesh.c` converts the 256 colors of a gradient between inks once and looks
  them up, where the tint program ran for every pixel.
- `load-jpx.c` lets OpenJPEG use helper threads and gives it its own lock.
- `pdf-run.c` leaves out the extra layer around a page that never blends. The
  function that says whether a page has transparency is unchanged, because
  saving uses it.
- `pdf-unicode.c` goes through the shorter of a font's two lists of codes.
- `pdf-lex.c` reads plainly written numbers straight from the buffer. The result
  equals `fz_atof` to the last bit.
- FreeType uses `_setjmp`, which does not ask macOS for the signal mask.
- `mupdf/src/system_font.rs` in the Rust wrapper opens the fonts PDFs name most
  by their path in macOS, and asks the system for any other.

### A page in strips in mupdf-sys (26 Dec 2026)

`crates/prev-pdf/src/banded.rs` draws a page in strips on several threads. The
strips together must have exactly the bytes of the page in one piece, which is
only so while nothing depends on where a strip begins or which one came first:

- Edges, dashes, gradients and turned pictures are placed by the page
  (`draw-edge.c`, `draw-path.c`, `draw-mesh.c`, `draw-affine.c`, `shade.c`).
  A clip that a strip cuts down to two edges is not taken for a rectangle.
- `path.c` counts sharp corners and square ends in a stroke's bounds, so a list
  no longer skips lines whose tips show.
- `cove_share_images` in the context makes strips share one decoded picture and
  use a smaller copy only at its own size. `fz_convert_pixmap_rows` converts
  just the rows a strip shows.

These changed some edges slightly, in the window's tiles too, and drew some
corners and dashes that were missing before. The window still draws tiles.
`pdf_find_and_render/strips.rs` in `prev-pdf` checks all of it.

### Extreme pages in mupdf-sys (26 Dec 2026)

`pdf_find_and_render/patterns.rs` and `strips.rs` in `prev-pdf` check these. All
of them change what is drawn, and only for such pages:

- `draw-path.c` draws dashes far smaller than a pixel as one paler line.
- `draw-clip.c` is new. After 32 clips inside one another, further ones share a
  mask with 64 samples in a pixel, instead of a mask and a copy of the picture
  each. Fewer clips work as before.
- `draw-device.c` paints a pattern whose cells are up to a pixel in their average
  color, and a turned one with cells of up to 128 pixels as a texture that
  repeats without a seam. Cells that overlap, and knockout groups, take the old
  way. Tiles that land a thousandth of a pixel early no longer leave a gap.
- `pdf-op-run.c` replaces a pattern with cells below 0.01 of a point by its
  average, however many patterns it holds. It skips what a pattern paints out of
  sight, and does not draw a pattern inside itself. Clips and layers may be
  nested to any depth.
- `device.c` gives the place of a pattern's cell on the page as the clip inside
  it. It was a rectangle in the pattern's own units. `stext-device.c` reads it too.
- `draw-edge.c` cuts edges that end more than a million pixels away. Moving their
  ends turned them.
- `pdf-lex.c` reads a number with ten or more digits before the point as it is
  written, up to 3.4e38. Only its last 32 bits were used, as in Acrobat.

### Pages measured to the pixel in mupdf-sys (26 Dec 2026)

While `ctx->cove_target` is set, MuPDF records a page for one size only and may
hand marks to the kernels in `crates/cove-pdf-kernels`, which return finished
pixels (`include/mupdf/fitz/cove.h` is the contract). A kernel that cannot be
exact returns 0 and MuPDF draws the mark itself. The window never sets it, so
nothing in this section changes what the window draws, except the last item.

- `pdf-cove.c` has the hooks: function shadings, crowded fills, large pictures,
  meshes, deeply nested forms and patterns, and lines with invisible dashes that
  wait for each other (`pending` in `device.c`, before any other mark is drawn).
  `pdf-shade.c` does not sample the function of a shading a kernel will take.
- An image with `cove_exact` holds one sample for each pixel and is copied, not
  scaled or fitted to the grid.
- `pdf-cove-content.c` reads page contents of 2 MB or more, compressed, on all
  threads, also with an ASCII filter around Flate. Other filters are undone
  first, as long as that takes no more than 512 MB. What is simple (paths, plain
  text, colors, chains of clips) is drawn there; `pdf-interpret.c` gets the
  rest, and operators that lead to the same state. Lines keep their true width.
  MuPDF makes those under 0.2 pixels wider. If the kernel stops halfway,
  `wrapper/page.c` records the page again from the start, and MuPDF reads all
  contents (`fz_cove_target.contents`). A file that had to be mended is left to
  MuPDF, here and for every other stream the kernels read in place.
- `pdf-cove-page.c` finds a page far down a page tree in object streams, with
  the boxes and resources it inherits, without loading the nodes on the way. It
  only runs once `fz_cove_large_files` is set, for a file nobody changed, and
  gives up on anything unusual. `pdf-page.c` stops earlier when it maps a deep
  tree. A cross-reference stream with 100,000 entries or more is read and checked
  on all threads too, from `pdf-xref.c`.
- `pdf-cove-scene.c` keeps a display list for self-contained Form XObjects
  made only of paths with explicit RGB fills. The document store owns it.
  MuPDF still applies the caller's placement and clip on each use. Forms
  that inherit color, use resources or blend go through the existing reader.
- After the last 32 KiB no longer depend on an earlier part of a compressed
  stream, the kernels finish the current block and give the next ones to
  macOS zlib with that dictionary. Z_BLOCK preserves the exact bit where
  neighboring pieces must meet. The image reader reuses the decoded bytes.
  The method of starting in the middle of a compressed stream, and filling in later
  what an earlier part has to give, is that of rapidgzip. The code is our own.
- A path of millions of thin lines is measured on the graphics processor
  (`cove_metal_cover_path`), in 16 by 8 pixel tiles, from 16 rows of
  224 points in each pixel. The exact
  area beside every side is summed in fixed units of 2^-20 square pixels
  so the order of the edges cannot affect the result. This shows what the
  points missed (`settle` in `coverage.rs`). If it can't, the threads do it.
- `wrapper/metal/cove_metal_ps4_ranges.c` proves for long tables of rounds that
  small exact floats or 16-bit integers will do. A pixel that begins outside the
  proven ranges makes the whole shading run again in 32-bit integers.
- `wrapper/metal/cove_metal_ps4_compiler.c` leaves a function it can't
  handle to the threads, or to MuPDF.
- `wrapper/metal/build-kernels.sh` makes `cove_kernels_metallib.h` from
  `cove_metal_kernels.metal`. `lattice_top` there finds the last triangle of a
  large lattice mesh over each pixel; `mesh.rs` colors them. A mesh drawn again
  in the same place is kept (`fz_cove_target.mesh`).
- `pdf-cove-exact.c` goes over a page's list once more if a kernel drew any of
  it. Its text, shapes, lines, gradients and turned small pictures then become
  finished pixels too, as long as they are few (`MARK`, eight pages of pixels).
  Clips and opaque shapes wait for each other there, and for the finished
  picture or gradient on top of them. `pile` in
  `crates/cove-pdf-kernels/src/vector/pile.rs` measures them together, so that
  nothing from below shows where two of them meet. A clip that cuts nothing off
  is left out, except inside a tile or soft mask.
- There is no target inside the cell of a pattern (`pdf-op-run.c`) and the glyph
  of a Type 3 font (`font.c`): they are recorded once and shown in many places.
- `pdf-object.c` keeps real numbers as doubles, with all the digits in the file
  (`pdf_to_double`). `pdf_to_real` still gives the same float to the last bit.
  Function shadings use them for their matrix, and `wrapper/page.c` for the scale
  of the page.
- The graphics processor draws function shadings with 32-bit floats. Pixels that
  stand out from those beside them are calculated again with doubles
  (`shade` in `crates/prev-pdf/src/kernels/colors.rs`).
- `draw-device.c` rounds flat colors to the nearest level. They were rounded
  down, so that 0.98 came out as 249, not 250. This changes the window too.

### Everyday pages in mupdf-sys (26 Dec 2026)

Threads that draw strips of one page used to wait for each other. All of this
gives the same bytes as before.

- `font.c` draws letters without the FreeType lock. It keeps each letter's
  outline with its font, up to 2 MB each, at the one size that FreeType loads all
  of them at. Turning, moving, outlining and filling it are done by the same
  functions of FreeType, in a small library that each thread has of its own
  (`letter_pen` in the context). A letter that is not a plain outline, or whose
  matrix is extreme, takes the old way.
- `font.c` finds letters by name in a table (`fz_new_glyph_names`), made while a
  font's encoding is read. FreeType goes through every name each time.
- `list-device.c` keeps the color spaces and pens of a list once for each run, not
  at every change. In `store.c`, dropping a key owner takes the same lock as
  changing the number of keys, and `fz_remove_item` takes the size of what it
  removes off the total. A glyph box is published only once it is complete.
  `draw-device.c` remembers the last colors it converted and passes over letters
  above, below or beside the strip, by the boxes measured when the page was
  recorded. Each lock in `wrapper/context.c` has its own cache line.
- `load-jpx.c` lets OpenJPEG decode a picture at half its size, a quarter and so
  on when a page drawn in strips shows it that small (`cove_share_images`). This
  one does change the pixels a little; the result is as close to other readers as
  before. The window's tiles, indexed colors and pictures with a color key still
  decode everything. `dwt.c` and `tcd.c` of OpenJPEG do four or eight values at
  once with the same results.
- `cove_only_drawing` in the context is set while a page is recorded for one
  drawing. `pdf-op-run.c` then leaves out tags, alternative text, languages and
  the meaning of letters, and `pdf-font.c` and `pdf-type3.c` do not read
  ToUnicode, except for a font that stands in for another. `pdf_load_font` loads
  such a font again when somebody wants the text. The window never sets it.
- `pdf-type3.c` reads a letter of a Type 3 font when a page first shows it, if the
  font says how large its letters are. `pdf-page.c` and `pdf-link.c` find out
  where links go, and whether a page overprints, when somebody asks.
  `pdf-layer.c` makes the menu of layers then too. These also hold for the window.
- `pdf-xref.c` starts looking for an object in the section where it was last
  found, and returns one that is in memory without setting up an error frame. The
  index now notes deleted objects too, so that they stay deleted.
- `pdf-stream.c` passes on a picture whose only filter is written as a list.
- `jdhuff.c` of libjpeg-turbo uses its quick way with restart markers too, except
  for the last block before one.
- `cmsintrp.c` of lcms2 converts a run of equal CMYK pixels once. Premultiplied
  samples round to the nearest level and saturate at the alpha value.
- `draw-blend.c` blends 16 pixels at a time where a layer is empty or opaque.
- `thread.c` of OpenJPEG collects its jobs and shares them out over the threads
  that macOS keeps ready. It used to start threads for each picture and wake one
  for each job. `load-jpx.c` also copies CMYK without a function for each pixel.

- `pdf-cove-fonts.c` unpacks the font files of a page on other cores while the
  page is read (`pdf-run.c`), and the same file only once. Only for a page that is
  just drawn, from a file that stays in memory; anything odd is left to
  `pdf_load_stream`.
- `mupdf/src/system_font.rs` reads the Mac's own font files where they are instead
  of copying them, and knows where the East Asian ones are. If one has another
  name than expected, macOS is asked as before.
- `banded::warm_up` starts MuPDF and macOS's fonts before a document is opened, as
  `prepare_gpu` did for the graphics processor.
- `list-device.c` starts to work out the conversion of a color when a page that is
  just drawn first uses it (`fz_cove_ready_colors` in `colorspace.c`), on other
  cores. The recorder waits for these jobs even on error. Page drawing also
  waits for the calculator compiler and all workers drawing strips.
- `draw-scale-simple.c`, `draw-device.c`: a picture that is tilted on the page is
  scaled down only for the rows that a strip shows. Every strip scaled all of it.
- `image.c`, `draw-unpack.c`: a picture that was mixed with a background color
  beforehand (Matte) is left alone where its mask is opaque, eight pixels at a
  time, and gets its place for transparency sixteen pixels at a time.
- `filter-fax.c` decodes a whole row of a Group 4 fax from the places where the
  color changes. A row with anything odd in it, or at the end of the bytes at
  hand, is decoded one code at a time as before.

### Real PDFs that were drawn wrong (26 Dec 2026)

Each of these comes from a file of pdf.js that Cove drew unlike the other
readers.

- `pdf-xref.c` makes a damaged object table anew.
- `pdf-shade.c` does not draw a shading whose function wants another number of
  inputs (axial_shading_many_inputs). `pdf-function.c` refuses a stitching
  function without parts.
- `mupdf/src/system_font.rs` and `pdf-font.c` find the Mac's own font for
  `Arial,Bold` and for the name of a subset, `ABCDEF+TimesNewRoman` (bug1050040).
  The codes of such a CID font are used as glyph numbers if the widths in the PDF
  fit those glyphs (issue2840, issue5244). A TrueType font without names of
  letters takes `g123` as a number (issue13316_reduced). A Japanese or Korean
  font that is not there gets a stand-in with the serifs its name implies.
- `pdf-interpret.c` narrows the origin of a letter in vertical text with the text
  (issue11555).
- `pdf-page.c` opens a PDF whose page tree is just its only page (issue21436).
  Adding or taking away a page there fails, as there is no list to change.
- `pdf-op-run.c` gives each form and pattern a path of its own, so that a clip or
  line left unfinished in one does not affect what follows (issue6413). A soft
  mask whose transfer function makes something of nothing covers everything, not
  only its form, and keeps that function for the next object
  (smask_alpha_oob_transfer).
- `draw-device.c` draws a line of width 0 one pixel wide, which ISO 32000 calls
  the thinnest line of the device (perf_paths_hairlines). It was a fifth of a
  pixel, and faint. Other thin lines are as before. `path.c` leaves room for
  that pixel and the sharp corners it makes, or a strip lost their tips.

### Reading a document does not change it (28 Dec 2026)

MuPDF mended two things in the open document while only reading it, so Cove wrote
a file on close that nobody had edited. (Tests in pdf_editing, nobody_edited.)

- `pdf-outline.c`: `pdf_load_outline` follows `/First` and `/Next` only, with the
  same refusals as before, and never needs `/Parent`, `/Prev` or `/Last`. MuPDF's
  repair of these links and its editing of bookmarks are gone; Cove used neither.
- `pdf-form.c`: `pdf_load_field_value` replaces `pdf_field_value` and gives the
  caller a copy, also of an answer kept as a stream. `update_field_value` takes
  only a text as the old answer, so a stream, a name or a list can be cleared.
- A wrong number of pages is no longer corrected while reading; see the next part.

### The page shown is the page changed (28 Dec 2026)

A PDF keeps its pages in groups, and each group says how many it has. MuPDF
showed the pages by walking the groups, but deleted and inserted by those
numbers, so wrong ones led to another page. (Tests in pdf_editing, page_counts.)

- `pdf-page.c`: one walk through all groups lists the pages, and showing,
  counting, finding and changing pages all use it. `kind_of_kid` alone says what is
  a page, a group or neither. The walk changes nothing in the document, and the
  list holds every page there is, whatever the total in the document says.
- Before a page is put in or taken out, `pdf_settle_page_counts` puts wrong numbers
  right, and `pdf_find_page_place` refuses if the page found is not the page shown.
  The groups counted are those on the way to the page, not those `/Parent` names.
- A document that lists one group of pages in two places keeps its pages as they
  are: `page_group_twice` in `document.h`, asked by `PdfDocument::lists_pages_twice`.
- Trees too deep for a list are still read by their numbers, as before.

### Empty parts of protected files (28 Dec 2026)

- `pdf-stream.c`: where a file's streams are protected with AES, one whose data
  starts with `endstream` is empty, unless one also stands where its length says.
  Some programs give an empty stream a length of 32, and what stands behind it hid
  the rest of the page, also after a save. A stream with a `Crypt` filter of its
  own is left as it was. (Tests in mupdf_protected.)

### Lists that a flattened page shares (28 Dec 2026)

- `pdf-form.c`: a page whose marks are drawn into it gets a copy of the fonts and
  pictures listed in the page tree, as in `pdf-page.c`, and of a layer written in
  the mark itself, unless they have a number. What had two holders was renumbered
  twice when the copy was written, so the page lost what it showed, or showed a
  mark whose layer is off. (Tests in pdf_editing, shared_ap.)

### Lists that several pages or marks share (28 Dec 2026)

A list with a number can have several holders. MuPDF changed such lists in place,
so a change to one page or mark reached others. `pdf_cove_own_value`
(`pdf-annot.c`) gives the one that changes its own copy first, with all that is
written inside the list. (Tests in pdf_editing, shared_lists.)

- `pdf-annot.c`, `pdf-clean.c`: the list of marks of a page, when a mark is added
  or deleted and when a redaction takes a link away.
- `pdf-annot.c`: the border of a mark and its dashes.
- `pdf-form.c`: when the marks of a page are drawn into it, its list of marks and
  its lists of fonts, pictures and layers.

### Data that breaks off (28 Dec 2026)

- `wrapper/pdf_object.c`: `mupdf_pdf_read_sound_stream` fails where MuPDF takes
  damaged data for the end. What a damaged page may use then stays in the file
  when another page is deleted. (Tests in pdf_editing, deleted_page.)

### Fonts of the Mac are held once (28 Dec 2026)

- `html-font.c`: a font is kept together with whether small capitals were asked
  for. It was always kept as if not, so text in small capitals read its font anew
  for every change of style.
- `src/system_font.rs` in the Rust wrapper: every use of such a font held its own
  copy of the whole file, and one more per name and style stayed for good. All
  fonts of one file read the same bytes now. What no font or PDF needs any more
  goes when a PDF is closed or another font is read, except for the last 64 MB.
- `buffer.h`, `buffer.c`: the bytes of a buffer that is `fixed` never move, as fonts
  on other threads read them. Whoever wants to make it longer is refused.
- `load_system_font` still gives each use a font of its own, as MuPDF writes the
  style that was asked for into it.

## usvg, resvg 0.46.0 and simplecss 0.2.2

These read and draw SVG. The first commit of each folder is the crates.io
archive as published, so `git log -p vendor/usvg vendor/resvg
vendor/simplecss` shows every change of ours. SHA-256 of the archives:

- usvg `e419dff010bb12512b0ae9e3d2f318dfbdf0167fde7eb05465134d4e8756076f`
- resvg `b563218631706d614e23059436526d005b50ab5f2d506b55a17eb65c5eb83419`
- simplecss `7a9c6883ca9c3c7c90e888de77b7a5c849c779d25d74a1269b0218b14e8b136c`

Their licenses (Apache-2.0 or MIT) are in each folder.

The packages count the work and memory of a drawing themselves. What passes a
limit is an error, never half a drawing.

**usvg** has `parser/limits.rs`, set with `Options::limits`, and each finished
group knows its depth (`Group::levels`).

**simplecss** has `parse_more_within`, with a limit of its own.

**resvg** has `limits.rs` and `render_within`, with a limit for the memory of
all layers, masks, tiles and filter steps alive at once, a time limit and a
question whether the picture is still wanted. Two more changes are for
ordinary drawings:

- `filter/mod.rs`: a layer is cut to the surroundings of the canvas, but the
  filter's region was not. At high zoom an inner shadow then met pictures of
  different sizes and stopped. Both are cut now.
- `path.rs`: a photo that fills a shape is a pattern tile as large as the
  shape. A tile of more than 64 million dots is made smaller.

Two repairs change how a drawing looks, on purpose, to what the SVG standard
says: a spot light took its height from the left edge of the filter's region
(`filter/mod.rs`), and the scale of a displacement map was applied twice
(`filter/displacement_map.rs`).

`text/layout.rs` in usvg shapes long lines in parts. With kerning turned off
and a font that has a `kern` or `kerx` table, `rustybuzz` leaves Hebrew and
Arabic in the wrong order; that text keeps its kerning now. Text after a
paragraph mark (U+2029) was missing. (`door_tests` in `prev-image`.)

`morphology.rs` looks along rows, then along columns, with the same result.

When updating, compare all drawings on this Mac, old against new, dot for dot.

## cosmic-text 0.15.0

This shapes and lays out all text in the window. The first commit of the folder
is the crates.io archive as published (SHA-256
`173852283a9a57a3cbe365d86e74dc428a09c50421477d5ad6fe9d9509e37737`), without
`.gitattributes` and `.gitignore`, which would act on this repository. The folders
`fonts`, `sample`, `screenshots`, `tests` and `benches`, with their entries in
`Cargo.toml`, were taken out later: Cove builds none of them. Its
licenses (MIT or Apache-2.0) are in the folder. Both changes are in
`src/shape.rs`, and neither touches the text itself:

- A line in two directions takes the direction of its first part where it cannot
  be split.
- A very long word in an Indian script is shaped in parts, between two graphemes
  where it can be.

### Widths and stand-in fonts (28 Dec 2026)

Each change carries a `Cove:` comment. The tests are in `mupdf_fonts.rs`.

- `pdf-font.c`: the widths of a font are read within a limit.
- `pdf-font.c`: the font that stands in for a missing one is loaded again when it
  was made for drawing only and somebody wants the text, as `pdf_load_font` does.
  Search found nothing in such a page once it was drawn.

### Text inside what fills or masks text (28 Dec 2026)

- `pdf-op-run.c`: text in the cells of a pattern no longer moves the text that they
  fill. `pdf_show_pattern` keeps the whole state of the text object, not only its
  place: by then the next letter may have been measured. `begin_softmask` does the
  same for the text in a soft mask. (Tests in `pdf_find_and_render/patterns.rs`.)

### Pictures that are all height, or too large (28 Dec 2026)

- `draw-unpack.c` unpacks several short rows of a picture at once, and `image.c`
  reads whole rows of a part of one as if they were a single row. The dots are the
  same. (Tests in `pdf_find_and_render/page_features.rs`.)
- `image.c`, `image.h`, `load-jpx.c`, and OpenJPEG's `opj_malloc.h`, `pi.c` and
  `tcd.c` find out only once that a picture is too large.

### Drawing of shapes, enlarged pictures and numbers (28 Dec 2026)

None of this changes a pixel. The tests are in `shape_edges.rs` and
`page_features.rs` in `prev-pdf/tests/pdf_find_and_render`.

- `draw-edge.c` works out a whole row of pixels at once: each edge writes down
  where it crosses the lines of samples in it, and each line is then sorted. The
  coverage is that of MuPDF's own way, line by line, which is still there for
  drawing without smooth edges.
- `draw-path.c` does not cut a curve, or a large part of one, into lines if it is
  wholly above or below the tile.
- `draw-affine.c` enlarges a color picture several bytes at a time.
- `pdf-lex.c` reads a number that begins with a plus or a point in the same way as
  others, and to the same value.
- `colorspace.c` tells color profiles apart by half of a SHA-256, which the
  processor has instructions for, instead of an MD5. MuPDF only compares them.
- `pdf-font.c` goes over the widths of a font once, not twice.
