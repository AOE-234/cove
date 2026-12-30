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
- `iced_widget/src/table.rs`: a table's header is square at the bottom, where
  the line under it runs the full width, and round only at the top;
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
- `iced_widget/src/text_input.rs`: a secure field measures its dots, not the
  letters behind them, as soon as something is typed.
- `iced_widget/src/text_input.rs`: a line longer than its box keeps the place
  it is scrolled to until the cursor would leave the box, and stays still
  while the button is down, so a click lands on the letter shown there.
- `iced_widget/src/text_input.rs` and `src/text_editor.rs`: a letter pressed
  with Command types nothing and is left for the app's shortcuts.
- `iced_widget/src/markdown.rs`: quotes and lists go 24 deep; what lies
  deeper stays at that depth, so a hostile file cannot use up the stack.
- `iced_widget/src/slider.rs`: a change by arrow key, wheel or Command-click
  sends `on_release` too, since no release follows it.
- `iced_graphics/src/text.rs` slants Roboto Flex for italics, which the font
  has no letters for. `src/text/editor.rs` finds the caret and selection by
  glyph position, so a right to left line may begin with a number. A
  selection in a line that mixes directions is one box for each run of
  selected letters, so the letters between them stay unshaded.
- `iced_graphics/src/text/paragraph.rs`: `hit_test` counts the lines before
  the one hit. `highlights`, with `highlights` in `iced_widget`'s
  `src/text/rich.rs`, draws marks on text already laid out.
- `iced_widget/src/text_editor.rs` takes the Mac's keys and pointer: Option
  and Command with Delete take a word or the rest of the line (a selection
  goes by itself), Command with the up and down arrows goes to the ends of
  the text, a drag goes on selecting past the edges and scrolls when held
  above or below, and a Shift-click moves the end of the selection.
  `iced_graphics/src/text/editor.rs` picks one word on a double click, also
  at the word's first and last letter, and a drag from it whole words.
- `iced_widget/src/toggler.rs`: a switch's knob and colors glide across in
  0.12 seconds, and are there at once with Reduced Motion or when another
  setting's switch takes the place of this one (`tests/switch_glide.rs`).
- `iced_widget/src/scrollable/hand.rs`: a slow frame shortens the glide after
  a Hand drag and no longer ends it (`tests/hand_glide.rs`).
- `iced_widget/src/scrollable.rs`: `.device_scale(scale)` moves the content by
  whole pixels of the display instead of whole points, so a page held by the
  Hand keeps to the pointer. A glide ends before it creeps (`hand.rs`).
- `iced_graphics/src/text/editor.rs`, `iced_widget/src/text_editor.rs`: an app
  can ask which row is at the top of an editor (`top`, `first_row`,
  `line_top`) or holds the cursor (`caret`), and scroll a row to a height
  (`show`).
- `iced_widget/src/text/rich.rs` tells an operation its words and place, as
  `Words` to `custom`, and the letter nearest to a point it asks about.
- `iced_widget/src/slider.rs`: the pointer and the handle use the same track,
  and a handle taken hold of stays under the pointer, so a click on it leaves
  the value alone.
- `iced_widget/src/text/rich.rs` keeps where highlighted and underlined
  pieces stand until the text is laid out again. `src/stack.rs` does not ask
  the bottom layer about the pointer, as nothing is under it.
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
  A page held with the Hand follows the pointer past the window's edge for
  as long as the button is down.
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
  A minus sign in a power or an index is raised or lowered with its number.
  The reader gets images from the parsed items.
  A tag of one letter is hidden also with a bare word HTML knows, as in
  `<a href="x" download>`; `a <b and c> d` stays as it is written.

**Left out:** Cove is for the Mac only and draws only some of iced's
widgets. These are deleted from the copies:

- the widgets nothing in Cove uses: combo box, float, grid, image viewer,
  keyed column, lazy component, pane grid, pick list and its menu (Cove has
  `src/dropdown.rs`), progress bar, QR code, radio button, shader, SVG,
  vertical slider and wrapping column, with their helpers and macros;
- finger touch events, which macOS never sends (its trackpad scrolls and
  pinches arrive as wheel and gesture events), and the branches for Windows,
  Linux and the web;
- middle-button automatic scrolling and its overlay, delayed visibility
  notifications, borrowed row keys, deferred button messages, extra preset
  styles, icons in text fields and unused widget and canvas shortcuts;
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
