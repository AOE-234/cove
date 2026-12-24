# Vendored dependencies

## iced_graphics 0.14.0 and iced_widget 0.14.2

Copied from crates.io. Cargo applies `[patch.crates-io]` only in the top
level workspace, so this crate's `Cargo.toml` and every app using it carry
the same patch section pointing here. License: MIT (see each crate's `LICENSE`).

**Why:** iced's text input and pick list assume left to right text. In
right to left text the cursor was drawn at the wrong character, a
selection was not drawn at all, the arrow keys moved the cursor against
the way they point, and a click or drag started left of the text began
at its start instead of its end. Pick lists kept their text on the left
in right to left interfaces. Right to left text drawn right aligned or
centred in unbounded width, as a canvas draws it, put its glyphs at
infinity, which overflowed the glyph cache. And a tooltip on a drop-down
covered the drop-down's open menu. A scrollable just scrolled kept the
wheel to itself for up to a second and a half, so Command and the wheel
over a zoomable view scrolled instead of zooming.

**Changes:**

- `iced_graphics/src/text.rs`: `align` keeps the relayout right to left
  text needs when it clears a single line's alignment, so the line is
  laid out in its own width rather than the unbounded one, where
  cosmic-text starts right to left lines at the right edge.

- `iced_graphics/src/text/paragraph.rs`: `grapheme_position` finds the
  grapheme's glyph by its byte offset (glyphs are in visual order) and
  measures a right to left glyph from its right edge; past the end of the
  text it uses the logically last glyph.
- `iced_widget/src/text_input.rs`: a selection is drawn from its leftmost
  to its rightmost edge, since in right to left text its logical start is
  on the right; in text that starts right to left, Left and Right are
  swapped so the cursor moves the way the arrow points; a press left of
  such text puts the cursor at its end, which is on the left; and the
  cursor of an empty field goes by the value, not the placeholder, so in
  a right aligned field it sits at the right edge.
- `iced_widget/src/text_input.rs` also takes a `placeholder_align`, so
  a search box's placeholder can sit on the interface's side while an
  empty field's cursor follows the language typed in.
- `iced_widget/src/text_input.rs` and `src/text_editor.rs`: a focused field
  keeps text input on while another window has the keyboard, so the emoji
  panel can insert into it.
- `iced_widget/src/text_input.rs` and `src/text_editor.rs`: a key that types
  several characters (an accent and its letter) inserts them all. In a single
  line field, pasted line breaks become spaces, a paste without text or a cut
  without a selection changes nothing, and a double click takes one word.
- `iced_widget/src/slider.rs`: a change by arrow key, wheel or Command-click
  sends `on_release` too, since no release follows it.
- `iced_graphics/src/text.rs` slants Roboto Flex for italics, which the font
  has no letters for. `src/text/editor.rs` finds the caret and selection by
  glyph position, so a right to left line may begin with a number.
- `iced_graphics/src/text/paragraph.rs`: `hit_test` counts the lines before
  the one hit. `highlights`, with `highlights` in `iced_widget`'s
  `src/text/rich.rs`, draws marks on text already laid out.
- `iced_widget/src/pick_list.rs` and `src/overlay/menu.rs`: a
  `right_to_left` option puts a pick list's text and its menu's options
  on the right and the handle on the left. The text is measured and
  drawn from its left edge, since right aligned text laid out wider than
  itself is misplaced.
- `iced_widget/src/button.rs`: a button's hover and press are kept in
  its tree state and worked out from the pointer when it is drawn, so a
  button rebuilt on every layout (inside `responsive` or a popover)
  still repaints when the pointer enters, leaves, presses or releases it,
  and is never painted as disabled while enabled.
- `iced_widget/src/tooltip.rs`: a tooltip is not shown while its content
  shows an overlay of its own, so a tooltip on a drop-down no longer
  covers the drop-down's open menu; and operations reach a shown
  tooltip's content, so tests can find its text; and a tooltip closes
  when its control is pressed and stays closed until the pointer leaves it.

- `iced_widget/src/scrollable.rs`: a change of modifier keys ends the
  scroll transaction, in which a scrollable just scrolled keeps wheel
  events from its content, so Command and the wheel reach a view that zooms
  with them. The reader can also lock direct input by axis, adjust wheel
  speed and give a new viewport its existing document offset before the
  first frame. Once the widget is mounted, its own scrolling takes over.
- `iced_widget/src/scrollable.rs` and `src/scrollable/stretch.rs` (new):
  a scrollable built with `.stretch(true)` lets fingers pull its content
  past the top or bottom and springs it back on the lift; a glide that
  meets an end bounces once. An app says where each scroll comes from with
  `set_touch_source`, whether any mouse button is down with
  `set_button_source`, and `set_stretch_allowed(false)` (Reduced Motion)
  turns it off. Only the picture moves; the offset reported stays inside
  the content. The content's cursor, its overlays and its typing caret
  move with the picture, so a click, a hover or a drag lands on what is
  drawn under the pointer. While a mouse button pressed on stretched
  content is down, the picture holds still: the spring, a bounce and new
  finger movement wait, so the press and the release land on the same spot,
  and the spring carries on from there after the release (or as soon as
  `set_button_source` reports no button down or focus is lost, even if an
  overlay captured the release). Turning the stretch off mid-stretch drops
  it at once, for an owner that places boxes over the content from its
  offset, or at the release if a button is down.

- `iced_graphics/src/afterimage.rs` (new), with `scale_alpha` and `faded`
  helpers in `color.rs`, `image.rs`, `mesh.rs` and `text.rs`: everything
  drawn through it can be shown at less than full strength, and can be
  recorded as it is drawn and replayed later. `src/fade.rs` uses both to
  fade menus, panels and dialogs in, and to fade out the last look of one
  that is already gone. The renderers that read it are prev's vendored
  `iced_wgpu` and `iced_tiny_skia`; with others nothing fades.
- `iced_widget/src/tooltip.rs`: once a tooltip has shown, the next one
  within 400 ms opens without its delay, so the names along a toolbar can
  be read by moving along it. A press ends this.

- `iced_widget/src/sensor.rs` remembers the row key even while the row is out
  of sight. A newly visible picture sends its first notification once.
- `iced_widget/src/markdown.rs` shows every word: indented text, words before
  a picture, text inside HTML and `<br>` used to vanish. A reply that arrives
  in parts reads its last two blocks again and ends up as the whole would.
  The reader gets images from the parsed items.

**Left out:** Cove is for the Mac only and draws only some of iced's
widgets. These are deleted from the copies:

- the widgets nothing in Cove uses: combo box, float, grid, image viewer,
  keyed column, lazy component, pane grid, progress bar, QR code, radio
  button, shader, SVG and vertical slider, with their helpers and macros;
- finger touch events, which macOS never sends (its trackpad scrolls and
  pinches arrive as wheel and gesture events), and the branches for Windows,
  Linux and the web;
- middle-button automatic scrolling and its overlay, delayed visibility
  notifications, borrowed row keys, deferred button messages, extra preset
  styles and unused widget and canvas shortcuts;
- syntax highlighting by `iced_highlighter`, which Cove does itself;
- the Fira Sans font, which only the web build used. The `fira-sans` feature
  stays, empty, because `iced_test` names it.

The five patch files here record earlier changes to text, buttons, hover
help and scrolling. They cover only part of the current code. The sources
also include later fixes for hand panning, Markdown and visibility.

**Updating** — compare the current sources with the exact upstream versions
before carrying changes to a new release. Check the Mac wheel, visibility
and streaming tests as well as the cursor and right-to-left text tests.

## winit 0.30.13

Not kept here: `Cargo.toml` points at the copy Cove builds with,
`../source/vendor/winit`, so this crate's own checks run on the same window
toolkit. Cove's `vendor/PATCHES.md` describes the changes.
