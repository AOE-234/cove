# Vendored dependencies

## mupdf-sys 0.8.0 (MuPDF 1.27.2)

The Mac build uses a subset of the crates.io archive. Its original
SHA-256 is `1c20755e9694e43da4ce8ee2e0211d63883cccd68d314ea4d518c031efee7d8e`.
MuPDF's license is in `mupdf/COPYING`.

Cove checks TIFF row and tile sizes again at the final sample depth.
The draw device refreshes the clip stack after drawing glyph outlines,
applies shading background opacity once and preserves enclosing soft masks.
The PDF interpreter transfers mask color ownership, carries shading into
Type 3 glyphs and limits fallback form and pattern expansion to one million
per device after trying the accelerated paths. It stops following structure
tags after 1,000 steps. Sampled functions clamp rounded coordinates and
interpolate the first twelve varying inputs, rounding the rest to the
nearest sample. Calculator functions honor boolean literals. HTML column
spans are limited to 1,000.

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
`prev-pdf` checks saves, exports and inserted pages.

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

`many_threads_draw_the_same_pixels_as_one` in `prev-pdf` compares tiles
drawn on eight threads, while other PDFs open and close, with the same tiles
drawn alone. The long `store_race` tests, run by hand, look for crashes. After
a change here, also draw tiles on many threads with the C code built with
`CFLAGS=-fsanitize=thread`. On 22 Dec 2026 ThreadSanitizer reported nothing but
lcms2's `cmsD50_xyY`, which writes the same constants every time and did so
before these patches.

### libjpeg-turbo for JPEG pictures (26 Dec 2026)

`thirdparty/libjpeg-turbo` replaces the IJG library and the changes Cove had
made to it. It holds the parts Cove needs of libjpeg-turbo 3.2.0, unchanged,
from https://github.com/libjpeg-turbo/libjpeg-turbo/releases (the archive's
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
  a page or an image, so a pinch leaves lists and sliders alone.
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
that ink stays in place as the area moves and grows.

### Binary size in mupdf-sys (W1-A)

In `vendor/mupdf-sys/build.rs`, `FZ_ENABLE_HYPHEN=0` leaves out the EPUB
hyphenation data Cove never loads. The same build script sets
`-fvisibility=hidden` for the Mac wrapper and native libraries.

### Standard conformance in mupdf-sys (PDF Arena work, 26 Dec 2026)

`tests/pdf_find_and_render/page_features.rs` in `prev-pdf` checks every
change below. Compare each with upstream before dropping it in an upgrade.

- `source/pdf/pdf-interpret.c`: a list of blend modes uses the first known one.
- `source/pdf/pdf-layer.c`: layer membership follows `/P` (upstream had AllOn
  and AnyOff the wrong way round) and evaluates `/VE`, with a step budget
  because expressions can refer to themselves. Deleted layers are ignored.
- `source/fitz/path.c`: the bounds of a stroked path include a point closed at
  its start, so display lists no longer drop round dots.
- `thirdparty/jbig2dec`: intermediate halftone and generic regions stay
  available to later segments; refinement uses the right part of the page,
  works among Huffman codes and starts template 1 from the right context;
  symbol dictionaries can keep and reuse bitmap coding contexts; the long
  form of a segment header has the right length. A dictionary's memory follows
  the symbols it decodes, not the number it claims. Reference counts are
  atomic because several drawing threads share a global dictionary.
  `common/jbig2` holds ten test files from SerenityOS (BSD).

### PDFs of more than 2 GB in mupdf-sys (26 Dec 2026)

`seek_buffer` in `stream-open.c` cut the distance of a jump to 32 bits. In a PDF
of more than 2 GB held in memory, as Cove holds all of them, a jump from one end
to the other landed 4 GB away and the program crashed. This is a fault in MuPDF
1.27.2 itself. `pdf_find_and_render/large_file.rs` in `prev-pdf` checks it.

### Limits on hostile files in mupdf-sys (PDF Arena work, 26 Dec 2026)

- `source/fitz/load-jpx.c` refuses JPEG 2000 images above 2^31 samples, and
  `thirdparty/openjpeg/src/lib/openjp2/j2k.c` more than 2^20 tile components,
  before allocating either. `source/fitz/image.c` refuses other images above
  4 GB once reduced for the page.
- `j2k.c` also wrote past the end of its list of tile-parts when a picture lists
  them up front (TLM) but has more, without saying how many (`bug_jpx.pdf` of
  pdf.js). This is a fault in OpenJPEG itself. The list is now built again then.
- `source/fitz/draw-path.c` skips the dashes that are out of sight and always
  moves on, so a line of any length ends, and round joins stop at the precision
  of a float.
- `source/fitz/draw-device.c` paints at most about a thousand copies of a tile
  on one pixel. The result of an 8-bit alpha no longer changes after that.
- From MuPDF 1.28: checks in `subset-cff.c` and `draw-unpack.c`, for shading
  backgrounds (`draw-device.c`), damaged JPEGs (`load-jpeg.c`) and very wide
  pictures (`pdf-image.c`), a limit on the depth of `pdf_cycle`, and `Tw` and
  `Tc` inside a text array (`pdf-interpret.c`).
- `source/pdf/pdf-page.c` walks up a page tree of any depth once, not once for
  each inherited entry, and marks the nodes it has seen in a bit set.

### Drawing speed in mupdf-sys (PDF Arena work, 26 Dec 2026)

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
- `draw-edge.c` keeps the edges of a shape in order from one line to the next,
  and paints solid and empty stretches without a mask. `draw-path.c` passes over
  lines above or below what is being drawn.
- `draw-glyph.c` draws letters without holding the shared cache and keeps
  outlined ones too. A Type 3 letter is kept per color space, and a thread
  remembers 2048 letters of up to 4 KB each.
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

### A page in strips in mupdf-sys (PDF Arena work, 26 Dec 2026)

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

### Extreme pages in mupdf-sys (PDF Arena work, 26 Dec 2026)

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

### Pages measured to the pixel in mupdf-sys (PDF Arena work, 26 Dec 2026)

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
  threads. What is simple (paths, plain text, colors, chains of clips) is drawn
  there; `pdf-interpret.c` gets the rest, and operators that lead to the same
  state. Lines keep their true width. MuPDF makes those under 0.2 pixels wider.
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
- A path of millions of thin lines is measured on the graphics processor
  (`cove_metal_cover_path`), in 16 by 8 pixel tiles, from 16 rows of
  224 points in each pixel. The exact
  area beside every side is summed in fixed units of 2^-20 square pixels
  so the order of the edges cannot affect the result. This shows what the
  points missed (`settle` in `coverage.rs`). If it can't, the threads do it.
- `wrapper/metal/cove_metal_ps4_ranges.c` proves for long tables of rounds that
  small exact floats or 16-bit integers will do. A pixel that begins outside the
  proven ranges makes the whole shading run again in 32-bit integers.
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
  (`shade` in `crates/prev-pdf/src/kernels.rs`).
- `draw-device.c` rounds flat colors to the nearest level. They were rounded
  down, so that 0.98 came out as 249, not 250. This changes the window too.

### Everyday pages in mupdf-sys (PDF Arena work, 26 Dec 2026)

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
  changing the number of keys. A glyph box is published only once it is complete.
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
- `mupdf/src/system_font.rs` remembers which fonts macOS does not have.
- `filter-dct.c` decodes a large JPEG that has restart markers on every core, some
  rows of blocks each. It does so only if every marker is in its place and the
  colors need no smoothing between rows; else, and after any error, the one
  decoder does it all. `jdhuff.c` of libjpeg-turbo uses its quick way with
  restart markers too, except for the last block before one.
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

### Real PDFs that were drawn wrong (PDF Arena work, 26 Dec 2026)

Each of these comes from a file of pdf.js that Cove drew unlike the other
readers.

- `pdf-xref.c` does not cut a huge number in the head of an old object table to
  an `int`, but makes the table anew (GHOSTSCRIPT-698804-1-fuzzed).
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

### Fixes from reading all of the drawing code (PDF Arena work, 26 Dec 2026)

- `html-parse.c` reads only JPEG, PNG and GIF pictures in the rich text of a note,
  by their bytes. `load-tiff.c`, `load-png.c` and `load-pnm.c` refuse sizes whose
  sums did not fit in 32 bits, and a packed bitmap that ends too early.
  `subset-ttf.c` no longer looks one entry past the end of its table of names.
- Tables and fonts that threads share are finished before another thread can see
  them (`draw-unpack.c`, `crypt-aes.c`, `font.c`), and `stream-read.c` skips
  without a buffer that all threads wrote to. The box of a letter is stored only
  when it is known; a letter made of a gradient lost whole strips, as each thread
  measured it anew in the shared table (type3_glyph_error). `buffer.c` lets a buffer of one byte
  grow. `draw-path.c` limits the steps of a round cap on a line of absurd width.
- `draw-device.c`: a picture that cannot be read leaves out only itself. It ended
  the strip or tile, with all that came after it (issue22486).
- `draw-device.c`: a clip of letters keeps what a group already holds under them;
  a pattern used at another place starts there; outlined and clipping letters
  left of or above the page are no longer a pixel off.
- `color-lcms.c` and `draw-mesh.c` keep colors past either end from wrapping round
  to the other. `draw-affine.c` and `draw-paint.c` paint a solid mask solidly, and
  the right pixel of a group in a knockout group.
- `path.c`: a rectangle is the start of what follows it, and a curve that is a
  line is added once.
- `draw-clip.c` keeps a copy of a deep clip, for the many clips that may come and
  go on top of it, and works through a path with millions of edges in parts.

### Fixes from reading all of the PDF code (PDF Arena work, 26 Dec 2026)

- Lists that contain themselves come to an end: page labels (`pdf-page.c`), form
  fields (`pdf-form.c`) and bookmarks (`pdf-outline.c`, `outline.c`), none deeper
  than 256. So do the cloudy edge, the wavy line and the comb of a mark with
  absurd measures (`pdf-appearance.c`), and a page label of two thousand million
  in Roman numbers. `pdf-function.c` does not add up two equal samples of a
  sampled function. In `prev-pdf`, the threads that read and draw have 16 MiB of
  stack, for forms inside forms.
- `pdf-form.c` gives every mark that is flattened a name of its own. Marks written
  in the page's own list all have number 0 and showed the picture of the last one.
- `pdf-op-filter.c`: a redaction also takes away the words that a tag gives for
  the letters inside it (`ActualText`, `Alt`, `E`), whether they are in the page,
  in its resources or in the structure of the document. Tags on a page without
  redaction marks keep theirs.
- `pdf-colorspace.c` keeps two palettes made of the same colors apart. It took
  the second for the first, and drew pictures black (internet 5394724).
- `pdf-repair.c` reads only the newest copy of an object that a damaged file holds
  more than once. `pdf-object.c` finds the last of more than 100 entries.
- `pdf-op-run.c` draws a pattern in letters and stencils as see-through as asked,
  as it did in shapes.
- `pdf-image.c`, `pdf-stream.c`: a fax or JBIG2 picture that does not say its depth
  is black and white.
