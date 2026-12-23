# What Cove changed in the libraries kept here

Each folder is a crate from crates.io, wired in with `[patch.crates-io]` in the
root `Cargo.toml`. What only other systems need has been taken out. `iced_graphics`
and `iced_widget` are kept in the interface library, with notes of their own.
Compare each with its release before taking a newer one, and drop a copy once the
release does what the change was for.

## mupdf-sys 0.8.0 (MuPDF 1.27.2)

Archive SHA-256 `1c20755e9694e43da4ce8ee2e0211d63883cccd68d314ea4d518c031efee7d8e`.
AGPL-3.0; MuPDF's licence is in `mupdf/COPYING`. Paths below are in
`mupdf/source` unless they say otherwise.

### Building, and what is left out

`build.rs` alone compiles the C, for `x86_64-pc-windows-gnullvm`, without `make`. Its
`FEATURES` switch off what Cove never opens or writes. The files for those, for other
systems and for other processors are gone, and so is every branch of the rest that the
compiler never enters: more than half of the release's lines. After bringing in a newer
MuPDF, build once, run the two scripts, and build again. The `.o` files must come out
the same, byte for byte, and `bindings.rs` but for its comments:

- `scripts/windows-only-c.py` cuts the branches for other systems by their names.
- `scripts/unread-c.py` asks the compiler which branches it enters and cuts the rest.
  It wants the list of compile commands, which a stand-in for the compiler can write.

Files whose functions neither the Rust side nor another file asks for, by `llvm-nm`, are
gone as well, such as e-books, Office files, barcodes and font subsetting (68 of them),
and then the headers no compile reads, by `clang -M`. The other `.o` files stay the same.

### Fonts and colours

- `fitz/font.c`, with `prev_windows::fonts` through `mupdf/src/system_font.rs`,
  finds the fonts Windows has by name, for text whose font a PDF only names and for
  marks and formulas the usual fonts lack. No font of Windows goes with Cove.
  `load_fallback_font` has no Chinese, Japanese or Korean list on purpose: what it
  finds is copied whole into the file with a styled text box, about 20 MB. Run
  `cargo test -p prev-pdf --test pdf_editing asian`.
- `wrapper/font.c` and `mupdf/src/font.rs` show the editor the same lookup, so it
  can warn before it saves a character nobody can draw.
- `fitz/color-lcms.c` and `fitz/colorspace.c` draw a page in the display's own
  colours, from its profile, through LittleCMS.
- `wrapper/image.c` reads and writes a picture's one-bit fields. Windows starts them
  at a different place, which bindgen gets wrong, so the bindings' own
  `use_colorkey`, `interpolate` and `scalable` must not be used.

### One mark's picture must not show on another

In `mupdf/source/pdf/pdf-annot.c`, `pdf_set_annot_appearance` gives an annotation
an `AP` dictionary of its own and always puts a new picture in. Fields of several
pages can share the dictionary, and pages inserted since the file was opened share
their pictures: a grade typed on one page showed on the others. A whole save leaves
the old pictures out. Test: `a_grade_shows_on_its_page_alone_though_two_boxes_share_a_picture`.

### One document must not meet another's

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

`crates/prev-pdf/tests/mupdf_cache_ownership.rs` checks the `pdf_cmp_key` change
directly and fails at once when an upgrade drops it.

### Pictures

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

### Drawing on many threads

Threads that drew one typed page used to spend nine tenths of their time
waiting for MuPDF's global locks.

- `wrapper/context.c` uses Windows' slim lock (`SRWLOCK`), and drops a context
  before the locks it takes to do so.
- `fitz/memory.c` calls the system allocator, which is thread safe, without
  `FZ_LOCK_ALLOC`. It takes the lock only to scavenge the store when memory
  runs out.
- Reference counts (`fitz/context.h`, `fitz/store.c`, `fitz/path.c`) change
  with the compiler's atomic operations, not under that lock. Every count
  has to go through `fz_count_refs`, `fz_add_ref` or `fz_sub_ref`: a plain
  `++` or `--` on one would lose changes, and a plain read could let the last
  owner change an object another thread is still finishing with. These need
  Clang, which is what builds Cove.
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

`many_threads_draw_the_same_pixels_as_one` in `prev-pdf` compares tiles
drawn on eight threads, while other PDFs open and close, with the same tiles
drawn alone. The long `store_race` tests, run by hand, look for crashes. After
a change here, also draw tiles on many threads with the C code built with
`CFLAGS=-fsanitize=thread`. When the Mac app, which has the same code, was tried
so (22 Dec 2026), only lcms2's `cmsD50_xyY` was named: it writes the same
constants every time and did so before these patches.

### Faster scans

`fitz/filter-dct.c` copies decoded rows whole instead of a byte at a time. In
`thirdparty/libjpeg`, `jidctint.c` does the 8x8 and 16x16 transforms on eight
columns or rows at once and `jdcolor.c` converts eight pixels at once, with SSE4.1.
The arithmetic is the library's own, so the pixels do not change; coefficients too
large for 32 bits, which only a damaged file has, still go to the C code.
`a_scan_keeps_its_exact_pixels` holds the sums of the unmodified decoder's pixels.

### Damaged files

- `pdf/pdf-link.c`: a bookmark or link to a page past the end leads to the last page.
  It used to fail, and with it the whole list of bookmarks.
- `pdf/pdf-graft.c`: a reference to an object the file does not have is nothing, as the
  PDF standard says. It used to stop every export and join of such a file.

## mupdf 0.8.0 (the Rust wrapper around MuPDF)

Archive SHA-256 `185fb74927a40c569b7152c01c73f4c0206059b8b3d37c7eb007cc3f63453b64`,
with only the calls Cove makes: about a fifth of it. AGPL-3.0.

- `src/device/native.rs`: Find watches MuPDF draw each page through a drawing device
  written in Rust. C calls it, and a Rust panic there ends the whole program. A label
  that is not valid UTF-8 was enough. `with_rust_device` now stops any panic. Strings
  are read lossily, a null pointer is empty, and unknown kinds, flags and blend modes
  become harmless ones (`unusual_labels_in_the_page_do_not_stop_find`).
- `src/pdf/widget.rs`: `request_appearance` asks for a form field's look to be written
  into the file. A local one is gone once the file closes.
- `src/pdf/document.rs`: `PdfDocument::from_reader` fills one private buffer that the
  stream keeps, so that a save reads the signed bytes even if another program cuts the
  file short. `wrapper/buffer.c` in `mupdf-sys` catches a failed allocation. After an
  upgrade check that `fz_open_buffer` still keeps the buffer (`opening_snapshot`).
- The image, pixmap and filter bindings take a soft mask of its own for each
  replacement, and the callback returns an owned image, so an old mask cannot be used
  again unseen. The sharpening tests cover it.

## winit 0.30.13

Apache-2.0. Written anew for Windows with only what iced and Cove ask for, about a fifth
of it; a newer release cannot simply be put in its place.

- `src/runner.rs`, `messages.rs`, `window.rs`, `state.rs`: the message loop and one window.
- `src/wheel.rs`, `src/platform/wheel.rs`: a wheel's messages become whole notches that
  grow quicker while it is spun fast for long. After 550 ms and 500 points the boost rises
  to 3 times over 1.2 seconds and to 12 times by five seconds, and fades below 550 points
  a second. A pause, a turn or a moved pointer starts over. A touchpad's become plain
  pixels and its pinch a zoom.
- `src/keyboard.rs`, `src/layout.rs`: what each key types in the layout in use, letter
  shortcuts on every keyboard, accent keys, letters that come without a key (Alt and a
  number) and an emoji another program types in two halves. `src/ime.rs`: composing.
- `src/platform/buttons.rs`: which mouse buttons are down. `src/platform/pinch.rs`:
  whether the pointer is over a page or a picture, the only places that zoom.
- `CursorIcon::Pointer`, which iced's own buttons and menus ask for, shows the standard
  arrow, and `CursorIcon::Alias`, which pages and notes ask for over links, the hand.

## iced_winit 0.14.1

MIT.

- `src/lib.rs`: a window takes in all its input and is laid out and drawn once for each
  picture the screen shows (`prev_windows::pacing::ready`). Other windows keep their
  widgets until they need them. What the pointer does within 8 ms is taken in at once,
  so a mouse that reports 1000 times a second does not build the window anew each time.
  Windows' second account of every mouse and key (`DeviceEvents`) is off. A new window
  is drawn once before it is shown.
- `src/input.rs`: each event keeps the place the pointer had. A quick click on a
  thumbnail and then on Rotate used to turn the photo before it twice. Run the
  `batched_clicks` and `batched_input` tests.
- `src/window.rs`: when `prev_windows::graphics::lost` says the graphics card is gone,
  `WindowManager::draw_anew` drops everything drawn with it, in every window, before it
  makes any of it again. To try it, build `prev` with `--features trials` and set
  `COVE_LOSE_GRAPHICS` to a number of seconds.
- `src/fingers.rs`: fingers scroll, glide, zoom, press and hold, and a pen draws. What a
  finger does before the widgets know that it is there is put off, not lost.
- `src/conversion.rs`: a window's place on the desktop is told in points of the main
  display. Windows shows each display at a scale of its own, and a place has to mean
  the same on all of them.

## iced_wgpu 0.14.0

MIT.

- `src/window/compositor.rs`: DirectX 12 alone, on the adapter Windows names first, or
  Windows' own software when no device can be had from it. A surface knows its window,
  so that `prev_windows::pacing` can say when the screen takes the next picture.
  `present` reports a card that went away as `Lost` instead of ending the program.
  `get_ready` starts the card on a thread of its own before there is a window.
- `src/triangle.rs`, `src/triangle/msaa.rs`: shapes are drawn four times finer in a
  picture only as big as the part of the window they show in, not the whole window for
  every layer (`gpu_shapes`).
- `src/image`, `src/shader`: pictures drawn pixel for pixel copy their texels, and what
  is the same all over a box is worked out once. Without a graphics card a page draws
  about four times as fast (`gpu_paint`).
- `src/image`: entries nobody used are let go on every frame, the atlas shrinks into a
  smaller texture, the worker lets go of large buffers, and the memory pictures take is
  counted once for all who use it.
- `src/lib.rs`, `src/geometry.rs`: everything is drawn at the strength set in
  `iced_graphics::afterimage`, and noted there while it records.
- Hooks count what each frame sends and uploads, for `prev-frame-timing`.

## iced_tiny_skia 0.14.1

MIT. It draws when there is no Direct3D at all, and in the headless tests, so its clipping,
rounded corners and places follow what `iced_wgpu` draws in a window.

- `src/engine.rs`: a shadow stays inside its layer, so a page's no longer covers the
  reading bar. `Mesh::Solid` triangles are drawn, so the laser pointer's trail shows.
- `src/lib.rs`, `src/geometry.rs`: `afterimage`, as in `iced_wgpu`.

## wgpu-hal 27.0.4

Archive SHA-256 `5b21cb61c57ee198bc4aff71aeadff4cbb80b927beb912506af9c780d64313ce`.
MIT or Apache-2.0. DirectX 12 alone, and of that only what `iced_wgpu`, `cryoglyph` 0.1.0
and `wgpu-core` 27.0.3 ask for. Anything else ends in `unasked()`, which no compiler
finds: after a change to what Cove draws with, or a newer one of those three, run
`one_of_everything_is_drawn` (in `iced_wgpu`) and `gpu_compiled`, `gpu_paint` and
`gpu_shapes` (in `prev-app`) on Windows.

- `src/dx12/compiled.rs` and `compiled.bin` hold the programs Cove draws with as FXC
  compiles them, which it did anew at every start, for a fifth of a second.
  `compile_fxc` looks there first, by everything a program is made from, and
  loads FXC only for one that is missing. After such a change the test `gpu_compiled`
  fails, leaves the new `compiled.bin`, and says where it goes. Until then Cove only
  starts more slowly.
- `src/dx12/instance.rs`: asked for a card to draw a window with, it looks no further than
  the first that can. Looking at one starts it, which in a laptop with two takes
  long and warms it.
- `src/dx12/mod.rs`: a window that grows shows its last picture as it was
  (`DXGI_SCALING_NONE`), not stretched, and `Surface::set_background` colours the
  rest until the next picture.
- `src/dx12/suballocation.rs`: the memory of a picture's upload is given back.
