//! The markup toolbar and its menus, text and form editors over the page,
//! the notes sidebar, and the signature library and its dialog.

use std::sync::Arc;
#[cfg(target_os = "macos")]
pub(super) mod arranging;
#[cfg(target_os = "macos")]
pub(super) mod capsules;
#[cfg(target_os = "macos")]
pub(super) mod favorites;
#[cfg(target_os = "macos")]
mod marking_row;
#[cfg(target_os = "macos")]
pub(super) mod options;
pub(in crate::pdf) mod palette;

use crate::ui::dir::{column, row};
use crate::{column, row};
use iced::widget::image::Handle as ImageHandle;
use iced::widget::{
    container, image, mouse_area, opaque, pin, responsive, space, stack, text, text_editor,
    text_input,
};
use iced::{Center, Color, Element, Fill, Length, Task, Theme};
use prev_pdf::annotation::{Align, Annotation, FieldKind, Font, Kind, Rgb, Style, TextMarkup};
use prev_pdf::engine::Bitmap;
use prev_pdf::rich::RunChange;
use prev_store::signatures::{Signature, SignatureStore};

use super::{
    Bar, Message, PdfWindow, Sidebar, State, note_folders_ui, sidebar_cards,
};
use crate::dialog;
use crate::i18n::Describe;
use crate::image::editor::spawn;
use crate::pdf::layout;
use crate::pdf::markup::{Shape, Tool};
use crate::pdf::signature;
use crate::pdf::signature_pad::signature_pad;
use crate::pdf::viewer::PdfMessage;
use crate::pdf::viewer::PdfViewer;
use crate::pdf::viewer::editing::{EditMessage, StyleChange, ToolSetting};
use crate::shortcuts::Action;
use crate::ui::button::{self, Kind as ButtonKind};
use crate::ui::component::{self, Backdrop};
use crate::ui::dropdown::{self, Entry, Segment, Swatch};
use crate::ui::reading as bar;
use crate::ui::{self, Icon, Scheme, Type, icon, shape, style};
use iced::widget::{Id, operation};

/// Where the redaction tools are among the markup bar's slots.
const REDACT_SLOT: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorPalette {
    Pen,
    Highlight,
    Line,
    Text,
    Note,
}

impl ColorPalette {
    pub fn key(self) -> &'static str {
        match self {
            Self::Pen => "pen.v2",
            Self::Highlight => "highlight.v2",
            Self::Line => "line.v2",
            Self::Text => "text.v2",
            Self::Note => "note",
        }
    }

    /// Pre-v0.10 key used by existing saved standalone custom swatches.
    pub fn legacy_key(self) -> &'static str {
        match self {
            Self::Pen => "pen",
            Self::Highlight => "highlight",
            Self::Line => "line",
            Self::Text => "text",
            Self::Note => "note",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColorPrefs {
    pub recent_colors: Vec<String>,
    pub custom_swatches: std::collections::BTreeMap<String, String>,
    pub palette_overrides:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

impl ColorPrefs {
    pub fn push_recent(&mut self, hex: String) {
        self.recent_colors
            .retain(|entry| !entry.eq_ignore_ascii_case(&hex));
        self.recent_colors.insert(0, hex);
        self.recent_colors.truncate(8);
    }

    pub fn resolved(&self, palette: ColorPalette, index: usize, default: Rgb) -> Rgb {
        self.palette_overrides
            .get(palette.key())
            .and_then(|map| map.get(&index.to_string()))
            .and_then(|hex| crate::ui::color_picker::parse_hex(hex))
            .map_or(default, Rgb::from_channels)
    }

    pub fn custom(&self, palette: ColorPalette) -> Option<Rgb> {
        self.custom_swatches
            .get(palette.key())
            .or_else(|| self.custom_swatches.get(palette.legacy_key()))
            .and_then(|hex| crate::ui::color_picker::parse_hex(hex))
            .map(Rgb::from_channels)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Pages,
    Export,
    Shapes,
    Highlight,
    Signatures,
    LineStyle,
    BorderColor,
    FillColor,
    TextStyle,
    PenOptions,
    EraserOptions,
    HighlightOptions,
    TextOptions,
    NoteOptions,
    RedactOptions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureTab {
    Draw,
    Type,
    Image,
}

#[derive(Debug, Clone)]
pub struct LoadedSignature {
    pub signature: Signature,
    pub bitmap: Arc<Bitmap>,
    pub handle: ImageHandle,
}

pub struct SignatureDialog {
    tab: SignatureTab,
    strokes: Vec<Vec<(f32, f32)>>,
    typed: String,
    /// An imported image, already turned into a transparent PNG.
    image: Option<(Vec<u8>, ImageHandle)>,
    description: String,
    error: Option<String>,
    saving: bool,
    /// Pen width in pad pixels, for drawn signatures.
    pen_width: f32,
    /// Ink for drawn and typed signatures.
    ink: [u8; 3],
    /// Labels the dialog lends to widgets that borrow their text.
    text: DialogText,
}

/// The dialog's text that widgets borrow rather than own, looked up when
/// the dialog opens.
struct DialogText {
    draw: String,
    type_: String,
    image: String,
    your_name: String,
    description: String,
}

impl DialogText {
    fn new() -> Self {
        Self {
            draw: crate::fl!("signature-tab-draw"),
            type_: crate::fl!("signature-tab-type"),
            image: crate::fl!("signature-tab-image"),
            your_name: crate::fl!("signature-your-name"),
            description: crate::fl!("signature-description"),
        }
    }
}

pub(super) const MARKUP_BAR_HEIGHT: f32 = 48.0;
/// The markup bar's height over an image, for what stands in its place.
pub const IMAGE_MARKUP_BAR_HEIGHT: f32 = MARKUP_BAR_HEIGHT;

const PAD: iced::Size = iced::Size::new(460.0, 170.0);

use palette::{HIGHLIGHTS as HIGHLIGHT_COLORS, INK as SWATCHES};

const LINE_WIDTHS: [f32; 6] = [0.5, 1.0, 2.0, 3.0, 5.0, 8.0];
const FONT_SIZES: [f32; 7] = [9.0, 10.0, 12.0, 14.0, 18.0, 24.0, 36.0];

fn to_color(rgb: Rgb) -> Color {
    Color::from_rgb(rgb.red, rgb.green, rgb.blue)
}

fn shape_icon(shape: Shape) -> Icon {
    match shape {
        Shape::Rectangle => Icon::Rectangle,
        Shape::RoundedRectangle => Icon::RoundedCorner,
        Shape::Oval => Icon::Circle,
        Shape::Line => Icon::HorizontalRule,
        Shape::Arrow => Icon::ArrowRightAlt,
        Shape::Star => Icon::Star,
        Shape::Polygon => Icon::Hexagon,
        Shape::SpeechBubble => Icon::ChatBubble,
        Shape::Loupe => Icon::Loupe,
        Shape::Mask => Icon::Vignette,
    }
}

fn markup_label(style: TextMarkup) -> (String, Icon) {
    let label = match style {
        TextMarkup::Highlight => crate::fl!("markup-style-highlight"),
        TextMarkup::Underline => crate::fl!("markup-style-underline"),
        TextMarkup::StrikeOut => crate::fl!("markup-style-strikethrough"),
        TextMarkup::Squiggly => crate::fl!("markup-style-squiggly"),
    };
    (label, markup_icon(style))
}

fn markup_icon(style: TextMarkup) -> Icon {
    match style {
        TextMarkup::Highlight => Icon::InkHighlighter,
        TextMarkup::Underline | TextMarkup::Squiggly => Icon::FormatUnderlined,
        TextMarkup::StrikeOut => Icon::FormatStrikethrough,
    }
}

/// A menu's color swatch; `None` stands for no color.
fn swatch(color: Option<Rgb>, selected: bool, message: Message) -> Swatch<Message> {
    Swatch {
        color: color.map(to_color),
        selected,
        message,
    }
}

/// Room between the editor's frame and its text, in pixels: more than the
/// frame is wide, so the frame stays clear of the text.
const EDITOR_PAD: f32 = 3.0;

/// The spacing of a text box's lines, in sizes, as MuPDF lays them out.
const LINE_HEIGHT: f32 = 1.2;

/// Where MuPDF puts a plain text box's first baseline, in sizes below the
/// top of its text.
const MUPDF_PLAIN_BASELINE: f32 = 0.8;

/// The ascent of MuPDF's own Helvetica, URW's Nimbus Sans, in sizes: the
/// first baseline of the rich text it lays out as HTML.
const MUPDF_SANS_ASCENT: f32 = 0.729;

/// The system font a text box is typed in, matching the one the page is
/// drawn in, and its ascent in sizes: the editor puts its first baseline
/// that far below the top, with the rest of the line below it.
struct Face {
    font: iced::Font,
    ascent: f32,
}

/// The page fonts' look-alikes each system has: URW's, as MuPDF draws
/// with, on Linux; Arial and its kin on Windows; the originals on macOS.
fn page_face(font: Font) -> Face {
    let (name, ascent) = if cfg!(windows) {
        // Measured on Windows 11 against MuPDF's drawing: the editor's
        // first baseline falls 0.145 sizes above the fonts' ascents there.
        match font {
            Font::Helvetica => ("Arial", 0.76),
            Font::Times => ("Times New Roman", 0.746),
            Font::Courier => ("Courier New", 0.688),
        }
    } else if cfg!(target_os = "macos") {
        // Measured on macOS 26 against MuPDF's drawing: the editor's first
        // baseline falls 0.11 sizes above the fonts' ascents there.
        match font {
            Font::Helvetica => ("Helvetica", 0.66),
            Font::Times => ("Times", 0.64),
            Font::Courier => ("Courier", 0.644),
        }
    } else {
        match font {
            Font::Helvetica => ("Nimbus Sans", 0.729),
            Font::Times => ("Nimbus Roman", 0.683),
            Font::Courier => ("Nimbus Mono PS", 0.603),
        }
    };
    Face {
        font: iced::Font::with_name(name),
        ascent,
    }
}

/// The height of the bar over a text box being typed in.
const TEXT_RUN_BAR_HEIGHT: f32 = 40.0;
const TEXT_RUN_BAR_MARGIN: f32 = 8.0;
const TEXT_RUN_BAR_GAP: f32 = 4.0;

/// Exact outer width of `text_run_bar()` so viewport clamping keeps every
/// color swatch (including the rightmost Red swatch) unclipped.
fn text_run_bar_width() -> f32 {
    let swatches = 1 + SWATCHES.len();
    let items = 3 + swatches;
    8.0 + 2.0 * 40.0 + 9.0 + swatches as f32 * component::SWATCH_WIDTH + (items - 1) as f32 * 2.0
}

fn text_run_bar_position(
    field_x: f32,
    field_y: f32,
    field_height: f32,
    viewport: iced::Size,
) -> (f32, f32) {
    let width = text_run_bar_width();
    let max_x = (viewport.width - width - TEXT_RUN_BAR_MARGIN).max(0.0);
    let min_x = TEXT_RUN_BAR_MARGIN.min(max_x);
    let x = field_x.clamp(min_x, max_x);
    let above = field_y - TEXT_RUN_BAR_HEIGHT - TEXT_RUN_BAR_GAP;
    let max_y = (viewport.height - TEXT_RUN_BAR_HEIGHT - TEXT_RUN_BAR_MARGIN).max(0.0);
    let y = if above >= TEXT_RUN_BAR_MARGIN {
        above.min(max_y)
    } else {
        let below = field_y + field_height + TEXT_RUN_BAR_GAP;
        if below <= max_y {
            below
        } else {
            above.clamp(0.0, max_y)
        }
    };
    (x, y)
}

/// Bold, italic and colors for the selected text of the box being typed
/// in; a swatch without a color gives the text back the box's own.
fn text_run_bar<'a>() -> Element<'a, Message> {
    let change = |change| edit(EditMessage::TextRun(change));
    // Tooltips go above: below, they would cover the text.
    let tool = |glyph, label, message| {
        component::tip_above(ui::icon_button(glyph).on_press(message), label)
    };
    let mut bar = row![
        tool(
            Icon::FormatBold,
            crate::fl!("markup-text-bold"),
            change(RunChange::Bold)
        ),
        tool(
            Icon::FormatItalic,
            crate::fl!("markup-text-italic"),
            change(RunChange::Italic)
        ),
        component::toolbar_divider(),
        component::tip_above(
            component::swatch(None, false, change(RunChange::Color(None))),
            crate::fl!("markup-text-box-color"),
        ),
    ]
    .spacing(2)
    .align_y(Center);
    for (color, _) in SWATCHES.iter() {
        bar = bar.push(component::swatch(
            Some(to_color(*color)),
            false,
            change(RunChange::Color(Some(*color))),
        ));
    }
    container(bar)
        .height(TEXT_RUN_BAR_HEIGHT)
        .padding([0, 4])
        .align_y(Center)
        .style(|theme: &Theme| {
            let scheme = Scheme::of(theme);
            iced::widget::container::Style {
                background: Some(scheme.chrome.into()),
                border: iced::border::rounded(shape::LARGE),
                shadow: crate::ui::elevation::shadow(&scheme, 2),
                ..Default::default()
            }
        })
        .into()
}

fn edit(message: EditMessage) -> Message {
    Message::Edit(message)
}

/// The Notes sidebar's one utility row and the 28-point controls in it.
pub(super) const NOTE_UTILITY_ROW: f32 = 32.0;
pub(super) const NOTE_ACTION_SIZE: f32 = 28.0;

impl PdfWindow {
    fn apply_palette_color(&mut self, palette: ColorPalette, color: Rgb) -> Task<Message> {
        let setting = match palette {
            ColorPalette::Pen => ToolSetting::PenColor(color),
            ColorPalette::Highlight => ToolSetting::HighlightColor(TextMarkup::Highlight, color),
            ColorPalette::Line => {
                let style = self
                    .viewer()
                    .map(|v| v.edit.highlight_style())
                    .filter(|s| *s != TextMarkup::Highlight)
                    .unwrap_or(TextMarkup::Underline);
                ToolSetting::HighlightColor(style, color)
            }
            ColorPalette::Text => ToolSetting::TextColor(color),
            ColorPalette::Note => ToolSetting::NoteColor(color),
        };
        self.viewer_update(PdfMessage::Editing(EditMessage::ToolSetting(
            setting, false,
        )))
    }

    fn toggle_menu(&mut self, menu: Option<Menu>) -> Task<Message> {
        self.page_tools_pinned = false;
        self.menu = if self.menu == menu { None } else { menu };
        self.color_picker = None;
        if self.menu == Some(Menu::Signatures) {
            return load_signatures();
        }
        Task::none()
    }

    #[cfg(target_os = "macos")]
    fn close_other_groups(&mut self) {
        self.markup_extras.close();
        self.close_page_tools();
        self.reading.close_panel();
        self.open_menu.close();
    }

    pub(super) fn markup_update(&mut self, message: Message) -> Task<Message> {
        match message {
            #[cfg(target_os = "macos")]
            Message::ToolbarMenu(row, menu, overflow) => {
                self.close_other_groups();
                if self.main_markup_anchor != (row == Bar::Main)
                    || self.markup_option_in_more != overflow
                {
                    self.menu = None;
                }
                self.main_markup_anchor = row == Bar::Main;
                self.markup_option_in_more = overflow && menu.is_some();
                self.markup_option_anchor = None;
                self.toggle_menu(menu)
            }
            #[cfg(target_os = "macos")]
            Message::MarkupOption(item, menu, in_more)
            | Message::MainMarkupOption(item, menu, in_more) => {
                self.close_other_groups();
                let main = matches!(message, Message::MainMarkupOption(..));
                let toggled = self.main_markup_anchor == main
                    && self.menu == Some(menu)
                    && self.markup_option_anchor == Some(item)
                    && self.markup_option_in_more == in_more;
                if !in_more {
                    self.close_overflow();
                }
                self.menu = (!toggled).then_some(menu);
                self.main_markup_anchor = main;
                self.markup_option_anchor = (!toggled).then_some(item);
                self.markup_option_in_more = in_more && !toggled;
                self.color_picker = None;
                if toggled {
                    return Task::none();
                }
                // Clicking a tool's options chevron selects the tool and opens
                // its options popover (Opus Spec §3.1).
                let target_tool = match item {
                    prev_store::settings::MarkupItem::Pen => Some(Tool::Draw),
                    prev_store::settings::MarkupItem::Eraser => Some(Tool::Eraser),
                    prev_store::settings::MarkupItem::Highlight => self
                        .viewer()
                        .map(|v| Tool::Highlight(v.edit.highlight_style())),
                    prev_store::settings::MarkupItem::Text => Some(Tool::TextBox),
                    prev_store::settings::MarkupItem::Note => Some(Tool::Note),
                    prev_store::settings::MarkupItem::Redact => Some(Tool::Redact),
                    _ => None,
                };
                if let Some(tool) = target_tool
                    && self.viewer().is_some_and(|v| v.edit.tool != tool)
                {
                    return self.viewer_update(PdfMessage::Editing(EditMessage::SetTool(tool)));
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::MarkupExtras(event) => {
                if self.overflow == Some(Bar::Markup) {
                    self.markup_extras.update(event);
                    if self.markup_extras.is_open() {
                        self.close_overflow_tool();
                    }
                }
                Task::none()
            }
            Message::ToggleMarkupBar => {
                #[cfg(target_os = "macos")]
                {
                    self.cancel_customizing();
                    if self.overflow == Some(Bar::Markup) {
                        self.close_overflow();
                    }
                }
                self.markup_bar = !self.markup_bar;
                #[cfg(target_os = "macos")]
                if self.strip_laser_options {
                    self.laser.options_open = false;
                    self.strip_laser_options = false;
                }
                if !self.page_tools_pinned {
                    self.menu = None;
                }
                if self.markup_bar {
                    let signatures = if self.signatures.is_empty() {
                        load_signatures()
                    } else {
                        Task::none()
                    };
                    // The bar offers to apply redaction marks.
                    return Task::batch([signatures, self.load_notes()]);
                }
                if !self.markup_bar {
                    return self
                        .viewer_update(PdfMessage::Editing(EditMessage::SetTool(Tool::Select)));
                }
                Task::none()
            }
            Message::Menu(menu) => {
                #[cfg(target_os = "macos")]
                if matches!(menu, Some(Menu::Shapes | Menu::Signatures)) {
                    return self.markup_update(Message::ToolbarMenu(Bar::Markup, menu, false));
                }
                self.toggle_menu(menu)
            }
            Message::OpenColorPicker(palette, initial) => {
                if self
                    .color_picker
                    .as_ref()
                    .is_some_and(|(open, _)| *open == palette)
                {
                    self.color_picker = None;
                } else {
                    self.color_picker = Some((
                        palette,
                        crate::ui::color_picker::State::from_rgb(initial.channels()),
                    ));
                }
                Task::none()
            }
            Message::MarkupSwatchClicked(palette, index, rgb) => {
                if let Some((open_palette, picker)) = self.color_picker.as_mut()
                    && *open_palette == palette
                    && picker.replace_mode
                {
                    let picked = picker.rgb();
                    let hex = crate::ui::color_picker::format_hex(picked);
                    self.color_prefs
                        .palette_overrides
                        .entry(palette.key().to_owned())
                        .or_default()
                        .insert(index.to_string(), hex.clone());
                    self.color_prefs.push_recent(hex);
                    picker.replace_mode = false;
                    let apply = self.apply_palette_color(palette, Rgb::from_channels(picked));
                    let sync = Task::done(Message::ColorPrefsChanged(self.color_prefs.clone()));
                    return Task::batch([apply, sync]);
                }
                if let Some((open_palette, picker)) = self.color_picker.as_mut()
                    && *open_palette == palette
                {
                    picker.set_rgb(rgb.channels());
                }
                self.apply_palette_color(palette, rgb)
            }
            Message::ColorPickerAction(action) => {
                let Some((palette, picker)) = self.color_picker.as_mut() else {
                    return Task::none();
                };
                let palette = *palette;
                match picker.apply(action) {
                    crate::ui::color_picker::Outcome::None => Task::none(),
                    crate::ui::color_picker::Outcome::Preview(rgb) => {
                        self.apply_palette_color(palette, Rgb::from_channels(rgb))
                    }
                    crate::ui::color_picker::Outcome::Commit(rgb) => {
                        let hex = crate::ui::color_picker::format_hex(rgb);
                        self.color_prefs
                            .custom_swatches
                            .insert(palette.key().to_owned(), hex.clone());
                        self.color_prefs.push_recent(hex);
                        let apply = self.apply_palette_color(palette, Rgb::from_channels(rgb));
                        let sync = Task::done(Message::ColorPrefsChanged(self.color_prefs.clone()));
                        Task::batch([apply, sync])
                    }
                    crate::ui::color_picker::Outcome::StartEyedropper => {
                        #[cfg(target_os = "macos")]
                        {
                            let rx = crate::color_sampler_macos::start_sample();
                            Task::perform(
                                async move { rx.await.ok().flatten() },
                                Message::ColorEyedropperPicked,
                            )
                        }
                        #[cfg(not(target_os = "macos"))]
                        {
                            Task::none()
                        }
                    }
                    crate::ui::color_picker::Outcome::RestoreDefaults => {
                        self.color_prefs.palette_overrides.remove(palette.key());
                        Task::done(Message::ColorPrefsChanged(self.color_prefs.clone()))
                    }
                }
            }
            Message::ColorEyedropperPicked(picked) => {
                if let Some((palette, picker)) = self.color_picker.as_mut() {
                    let palette = *palette;
                    picker.sampling = false;
                    let Some(rgb) = picked else {
                        return Task::none();
                    };
                    picker.set_rgb(rgb);
                    let hex = crate::ui::color_picker::format_hex(rgb);
                    self.color_prefs
                        .custom_swatches
                        .insert(palette.key().to_owned(), hex.clone());
                    self.color_prefs.push_recent(hex);
                    let apply = self.apply_palette_color(palette, Rgb::from_channels(rgb));
                    let sync = Task::done(Message::ColorPrefsChanged(self.color_prefs.clone()));
                    return Task::batch([apply, sync]);
                }
                if let Some((page, id, picker)) = self.note_custom_picker.as_mut() {
                    let (page, id) = (*page, id.clone());
                    picker.sampling = false;
                    let Some(rgb) = picked else {
                        return Task::none();
                    };
                    picker.set_rgb(rgb);
                    let hex = crate::ui::color_picker::format_hex(rgb);
                    self.color_prefs
                        .custom_swatches
                        .insert(ColorPalette::Note.key().to_owned(), hex.clone());
                    self.color_prefs.push_recent(hex);
                    let apply = self.apply_note_color(page, id, Rgb::from_channels(rgb));
                    let sync = Task::done(Message::ColorPrefsChanged(self.color_prefs.clone()));
                    return Task::batch([apply, sync]);
                }
                Task::none()
            }
            Message::Edit(message) => {
                if let EditMessage::SetTool(tool) = message {
                    self.laser.deactivate();
                    if let Tool::Shape(shape) = tool {
                        self.last_shape = shape;
                    }
                }
                // Only standalone menus close on selection. More owns its flyouts.
                if matches!(
                    message,
                    EditMessage::SetTool(_) | EditMessage::Delete | EditMessage::PlaceStamp { .. }
                ) && self.overflow.is_none()
                {
                    self.close_overflow();
                    self.menu = None;
                }
                self.viewer_update(PdfMessage::Editing(message))
            }
            Message::NotesLoaded(generation, edits, notes) => {
                if generation != self.viewer_generation {
                    return Task::none();
                }
                if !self
                    .viewer()
                    .is_some_and(|viewer| viewer.edits_sent() == edits)
                {
                    return Task::none();
                }
                self.notes_current_at = Some(edits);
                self.expanded_notes.retain(|(page, id)| {
                    notes.iter().any(|(index, annotations)| {
                        index == page && annotations.iter().any(|note| &note.id == id)
                    })
                });
                self.notes = notes;
                Task::none()
            }
            Message::ShowAnnotation(page, id) => self.show_annotation(page, &id),
            Message::DeleteNote(page, id) => self.delete_note(page, id),
            Message::FocusNoteTitle => operation::focus(self.note_title_id.clone()),
            Message::FocusNoteBody => operation::focus(self.text_editor_id.clone()),
            Message::SubmitNoteTitle if self.modifiers.logo() => {
                self.viewer_update(PdfMessage::Editing(EditMessage::CommitText))
            }
            Message::SubmitNoteTitle => operation::focus(self.text_editor_id.clone()),
            Message::ToggleNoteExpanded(page, id) => {
                let key = (page, id);
                if self.modifiers.command() {
                    if !self.expanded_notes.remove(&key) {
                        self.expanded_notes.insert(key);
                    }
                } else if self.modifiers.shift() {
                    let ordered: Vec<(usize, String)> = self
                        .notes
                        .iter()
                        .flat_map(|(p, notes)| {
                            notes
                                .iter()
                                .filter(|a| Self::note_in_sidebar(a))
                                .map(move |n| (*p, n.id.clone()))
                        })
                        .collect();
                    let target_idx = ordered.iter().position(|entry| entry == &key);
                    let anchor_idx = ordered
                        .iter()
                        .position(|entry| self.expanded_notes.contains(entry));
                    if let (Some(a), Some(b)) = (anchor_idx, target_idx) {
                        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                        self.expanded_notes.clear();
                        for entry in &ordered[lo..=hi] {
                            self.expanded_notes.insert(entry.clone());
                        }
                    } else {
                        self.expanded_notes.clear();
                        self.expanded_notes.insert(key);
                    }
                } else {
                    let was_only =
                        self.expanded_notes.len() == 1 && self.expanded_notes.contains(&key);
                    self.expanded_notes.clear();
                    if !was_only {
                        self.expanded_notes.insert(key.clone());
                    }
                    if let Some(viewer) = self.viewer_mut()
                        && viewer.edit.selected.as_ref().is_some_and(|sel| sel != &key)
                    {
                        viewer.edit.selected = None;
                    }
                }
                Task::none()
            }
            Message::ToggleNoteColorStrip(page, id) => {
                let key = (page, id);
                if self.note_color_strip.as_ref() == Some(&key) {
                    self.note_color_strip = None;
                    self.note_custom_picker = None;
                } else {
                    self.note_color_strip = Some(key);
                    self.note_custom_picker = None;
                }
                Task::none()
            }
            Message::CloseNoteColorStrip => {
                self.note_color_strip = None;
                self.note_custom_picker = None;
                Task::none()
            }
            Message::SetNoteColor(page, id, color) => {
                self.note_color_strip = None;
                self.note_custom_picker = None;
                self.color_prefs
                    .push_recent(crate::ui::color_picker::format_hex(color.channels()));
                let apply = self.apply_note_color(page, id, color);
                let sync = Task::done(Message::ColorPrefsChanged(self.color_prefs.clone()));
                Task::batch([apply, sync])
            }
            Message::NoteColorReady {
                page,
                id,
                color,
                ticket,
                annotation,
            } => {
                self.pending_note_colors = self.pending_note_colors.saturating_sub(1);
                let is_latest = self
                    .latest_note_color
                    .get(&(page, id.clone()))
                    .is_some_and(|&(latest_ticket, _)| latest_ticket == ticket);
                let mut tasks = Vec::new();
                if is_latest
                    && self
                        .viewer()
                        .is_some_and(|v| !v.page_change_pending() && page < v.page_count())
                {
                    if self
                        .viewer()
                        .and_then(|v| v.annotation(page, &id))
                        .is_some()
                    {
                        tasks.push(self.viewer_update(PdfMessage::Editing(
                            EditMessage::SetNoteColor { page, id, color },
                        )));
                    } else if let Some(annotation) = annotation
                        && annotation.id == id
                    {
                        let task = self.viewer_mut().unwrap().set_note_color_loaded(
                            page,
                            *annotation,
                            color,
                        );
                        tasks.push(self.viewer_task(task));
                    }
                }
                if self.pending_note_colors == 0 {
                    if std::mem::take(&mut self.pending_save_after_note_colors) {
                        tasks.push(self.save_everything());
                    }
                    let exports = std::mem::take(&mut self.pending_exports_after_note_colors);
                    for (export, target) in exports {
                        tasks.push(self.run_export_with(export, target));
                    }
                    if std::mem::take(&mut self.pending_print_after_note_colors) {
                        tasks.push(self.print());
                    }
                }
                Task::batch(tasks)
            }
            Message::OpenNoteCustomColor(page, id, initial) => {
                self.note_color_strip = Some((page, id.clone()));
                self.note_custom_picker = Some((
                    page,
                    id,
                    crate::ui::color_picker::State::from_rgb(initial.channels()),
                ));
                Task::none()
            }
            Message::NoteCustomColorAction(action) => {
                let Some((page, id, picker)) = self.note_custom_picker.as_mut() else {
                    return Task::none();
                };
                let (page, id) = (*page, id.clone());
                match picker.apply(action) {
                    crate::ui::color_picker::Outcome::None => Task::none(),
                    crate::ui::color_picker::Outcome::Preview(rgb) => {
                        self.apply_note_color(page, id, Rgb::from_channels(rgb))
                    }
                    crate::ui::color_picker::Outcome::Commit(rgb) => {
                        let hex = crate::ui::color_picker::format_hex(rgb);
                        self.color_prefs
                            .custom_swatches
                            .insert(ColorPalette::Note.key().to_owned(), hex.clone());
                        self.color_prefs.push_recent(hex);
                        let apply = self.apply_note_color(page, id, Rgb::from_channels(rgb));
                        let sync = Task::done(Message::ColorPrefsChanged(self.color_prefs.clone()));
                        Task::batch([apply, sync])
                    }
                    crate::ui::color_picker::Outcome::StartEyedropper => {
                        #[cfg(target_os = "macos")]
                        {
                            let rx = crate::color_sampler_macos::start_sample();
                            Task::perform(
                                async move { rx.await.ok().flatten() },
                                Message::ColorEyedropperPicked,
                            )
                        }
                        #[cfg(not(target_os = "macos"))]
                        {
                            Task::none()
                        }
                    }
                    crate::ui::color_picker::Outcome::RestoreDefaults => Task::none(),
                }
            }
            Message::EditSidebarNote(page, id) => self.edit_sidebar_note(page, id),
            Message::SidebarNoteReady {
                page,
                id,
                edit_count,
                annotation,
            } => {
                if self.tab_active
                    && let Some(viewer) = self.viewer_mut()
                    && viewer.edits_sent() == edit_count
                    && viewer
                        .edit
                        .selected
                        .as_ref()
                        .is_some_and(|(selected, key)| *selected == page && key == &id)
                    && viewer.edit.text.is_none()
                    && viewer.edit.field.is_none()
                    && let Some(annotation) = annotation
                {
                    viewer.open_text(page, &annotation);
                    return operation::focus(self.text_editor_id.clone());
                }
                Task::none()
            }
            Message::SignaturesLoaded(signatures) => {
                self.signatures = signatures;
                Task::none()
            }
            Message::PlaceSignature(index) => {
                let Some(loaded) = self.signatures.get(index) else {
                    return Task::none();
                };
                let image = Arc::clone(&loaded.bitmap);
                self.menu = None;
                self.viewer_update(PdfMessage::Editing(EditMessage::PlaceStamp {
                    image,
                    // Saved in the file, so it stays in English.
                    subject: "Signature".into(),
                }))
            }
            Message::RemoveSignature(index) => {
                let Some(loaded) = self.signatures.get(index).cloned() else {
                    return Task::none();
                };
                Task::perform(
                    spawn(move || {
                        let store = SignatureStore::default_location()
                            .ok_or_else(|| crate::fl!("signature-no-data-folder"))?;
                        store
                            .remove(&loaded.signature)
                            .map_err(|error| error.to_string())
                    }),
                    |result| {
                        Message::SignatureSaved(
                            result
                                .unwrap_or_else(|_| Err(crate::fl!("signature-removing-stopped"))),
                        )
                    },
                )
            }
            Message::NewSignature => {
                self.menu = None;
                self.signature_dialog = Some(SignatureDialog {
                    tab: SignatureTab::Draw,
                    strokes: Vec::new(),
                    typed: String::new(),
                    image: None,
                    description: String::new(),
                    error: None,
                    saving: false,
                    pen_width: signature::PEN_WIDTH,
                    ink: signature::INK,
                    text: DialogText::new(),
                });
                Task::none()
            }
            Message::SignatureTab(tab) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.tab = tab;
                    dialog.error = None;
                }
                Task::none()
            }
            Message::SignatureStroke(stroke) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.strokes.push(stroke);
                }
                Task::none()
            }
            Message::ClearSignature => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    match dialog.tab {
                        SignatureTab::Draw => dialog.strokes.clear(),
                        SignatureTab::Type => dialog.typed.clear(),
                        SignatureTab::Image => dialog.image = None,
                    }
                }
                Task::none()
            }
            Message::SignatureText(text) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.typed = text;
                }
                Task::none()
            }
            Message::SignaturePenWidth(width) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.pen_width = width;
                }
                Task::none()
            }
            Message::SignatureInk(ink) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.ink = ink;
                }
                Task::none()
            }
            Message::SignatureDescription(text) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.description = text;
                }
                Task::none()
            }
            Message::ChooseSignatureImage => {
                Task::perform(dialog::open_files(), Message::SignatureImageChosen)
            }
            Message::SignatureImageChosen(result) => {
                match result {
                    Ok(paths) => {
                        let Some(path) = paths.into_iter().next() else {
                            return Task::none();
                        };
                        Task::perform(
                            spawn(move || {
                                let format = match crate::filetype::detect_path(&path) {
                                    Ok(Some(crate::filetype::FileKind::Image(format))) => format,
                                    _ => return Err(crate::fl!("signature-not-an-image")),
                                };
                                let decoded = prev_image::decode::decode_file(&path, format)
                                    .map_err(|error| error.describe())?;
                                let frame = decoded
                                    .frames
                                    .into_iter()
                                    .next()
                                    .ok_or_else(|| crate::fl!("signature-no-frames"))?;
                                let bitmap = Bitmap {
                                    width: frame.width,
                                    height: frame.height,
                                    pixels: frame.pixels.to_vec(),
                                };
                                signature::from_image(&bitmap)
                                    .ok_or_else(|| crate::fl!("signature-not-found"))
                            }),
                            |result| {
                                Message::SignatureImageMade(result.unwrap_or_else(|_| {
                                    Err(crate::fl!("signature-reading-stopped"))
                                }))
                            },
                        )
                    }
                    Err(error) => {
                        if let Some(dialog) = self.signature_dialog.as_mut() {
                            dialog.error = Some(error);
                        }
                        Task::none()
                    }
                }
            }
            Message::SignatureImageMade(result) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    match result {
                        Ok(png) => {
                            let handle = ImageHandle::from_bytes(png.clone());
                            dialog.image = Some((png, handle));
                            dialog.error = None;
                        }
                        Err(error) => dialog.error = Some(error),
                    }
                }
                Task::none()
            }
            Message::SaveSignature => {
                let Some(dialog) = self.signature_dialog.as_mut() else {
                    return Task::none();
                };
                let png = match dialog.tab {
                    SignatureTab::Draw => {
                        signature::from_strokes(&dialog.strokes, dialog.pen_width, dialog.ink)
                    }
                    SignatureTab::Type => signature::from_text(&dialog.typed, dialog.ink),
                    SignatureTab::Image => dialog.image.as_ref().map(|(png, _)| png.clone()),
                };
                let Some(png) = png else {
                    dialog.error = Some(crate::fl!("signature-sign-first"));
                    return Task::none();
                };
                let description = match dialog.description.trim() {
                    "" if dialog.tab == SignatureTab::Type => dialog.typed.trim().to_owned(),
                    "" => {
                        let number = self.signatures.len() + 1;
                        crate::fl!("signature-default-name", number = number)
                    }
                    description => description.to_owned(),
                };
                dialog.saving = true;
                Task::perform(
                    spawn(move || {
                        let store = SignatureStore::default_location()
                            .ok_or_else(|| crate::fl!("signature-no-data-folder"))?;
                        store
                            .add(&description, &png)
                            .map(|_| ())
                            .map_err(|error| error.to_string())
                    }),
                    |result| {
                        Message::SignatureSaved(
                            result.unwrap_or_else(|_| Err(crate::fl!("signature-saving-stopped"))),
                        )
                    },
                )
            }
            Message::SignatureSaved(result) => {
                match result {
                    Ok(()) => {
                        let placing = self.signature_dialog.take().is_some();
                        let reload = load_signatures();
                        if placing {
                            // Show the library with the new signature to place.
                            self.markup_bar = true;
                            self.menu = Some(Menu::Signatures);
                        }
                        return reload;
                    }
                    Err(error) => match self.signature_dialog.as_mut() {
                        Some(dialog) => {
                            dialog.saving = false;
                            dialog.error = Some(error);
                        }
                        None => {
                            self.notice = Some(crate::fl!("signature-change-failed", error = error))
                        }
                    },
                }
                Task::none()
            }
            Message::CancelSignature => {
                self.signature_dialog = None;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Reloads the notes sidebar when it shows.
    pub(super) fn load_notes(&self) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        // Listing every page's annotations can be slow, so only while
        // something shows them: the notes sidebar, the markup bar with
        // its count of redaction marks, or the Page Tools submenu.
        if self.sidebar != Some(Sidebar::Notes)
            && !self.markup_bar
            && self.menu != Some(Menu::Pages)
        {
            return Task::none();
        }
        let edits = viewer.edits_sent();
        let generation = self.viewer_generation;
        let receiver = viewer.handle.all_annotations();
        Task::perform(receiver, move |result| {
            match prev_pdf::worker::flatten(result) {
                Ok(notes) => Message::NotesLoaded(generation, edits, notes),
                Err(error) => Message::NotesLoadFailed(generation, error.describe()),
            }
        })
    }

    pub(super) fn markup_toolbar<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        #[cfg(target_os = "macos")]
        if !self.image_mode {
            if self.customizing.is_some() {
                return space().width(Fill).height(arranging::HEIGHT).into();
            }
            return container(iced::widget::responsive(move |size| {
                self.markup_bar_at(viewer, size.width)
            }))
            .width(Fill)
            .height(arranging::HEIGHT)
            .align_y(Center)
            .style(bar::paper)
            .into();
        }
        component::secondary_toolbar(
            iced::widget::responsive(move |size| self.markup_bar_at(viewer, size.width)),
            MARKUP_BAR_HEIGHT,
        )
    }

    /// The markup bar at `width`, with groups that do not fit in "More".
    fn markup_bar_at<'a>(&'a self, viewer: &'a PdfViewer, width: f32) -> Element<'a, Message> {
        #[cfg(target_os = "macos")]
        if !self.image_mode {
            return self.reading_marking_row(viewer, width);
        }

        let tool = viewer.edit.tool;
        let tool_button = |glyph: Icon, label: String, this: Tool| {
            component::toggle_tool(glyph, label, tool == this, edit(EditMessage::SetTool(this)))
        };
        let menu_button = |glyph: Icon,
                           label: String,
                           menu: Menu,
                           selected: bool,
                           entries: Vec<Entry<Message>>| {
            Element::from(
                dropdown::icon_menu(glyph, entries)
                    .size(button::Size::Small)
                    .selected(selected)
                    .tip(label)
                    // Signatures take the width they are given.
                    .menu_width(if menu == Menu::Signatures { 300.0 } else { 0.0 })
                    .open(self.menu == Some(menu), move |open| {
                        Message::Menu(open.then_some(menu))
                    }),
            )
        };
        let shape_tool = if let Tool::Shape(shape) = tool {
            Some(shape)
        } else {
            None
        };
        let shapes = Self::shape_entries(tool);
        let highlight_tool = match tool {
            Tool::Highlight(style) => Some(style),
            _ => None,
        };
        let markup_style = highlight_tool.unwrap_or_else(|| viewer.edit.highlight_style());
        let markup_palette: &[(Rgb, &str)] = if markup_style == TextMarkup::Highlight {
            &HIGHLIGHT_COLORS
        } else {
            &palette::LINES
        };
        let mut highlight: Vec<Entry<Message>> = [
            TextMarkup::Highlight,
            TextMarkup::Underline,
            TextMarkup::StrikeOut,
            TextMarkup::Squiggly,
        ]
        .into_iter()
        .map(|style| {
            let (label, glyph) = markup_label(style);
            Entry::item(label, edit(EditMessage::SetTool(Tool::Highlight(style))))
                .icon(glyph)
                .checked(highlight_tool == Some(style))
        })
        .collect();
        highlight.push(Entry::heading(crate::fl!("markup-menu-color")));
        highlight.push(
            Entry::swatches(
                markup_palette
                    .iter()
                    .map(|(color, _)| {
                        swatch(
                            Some(*color),
                            viewer.edit.highlight_color(markup_style) == *color,
                            edit(EditMessage::ToolSetting(
                                ToolSetting::HighlightColor(markup_style, *color),
                                false,
                            )),
                        )
                    })
                    .collect(),
                HIGHLIGHT_COLORS.len(),
            )
            .keep_open(),
        );

        let (style, text_style) = Self::marking_styles(viewer);
        let border_colors = Self::shape_colors(style.color, StyleChange::Color);
        let fill_colors = Self::shape_colors(style.fill, StyleChange::Fill);
        let text_menu = Self::text_options(text_style, true);
        let signatures = self.signature_menu();
        // Styles stay open to try a few.
        let mut line_style: Vec<Entry<Message>> = LINE_WIDTHS
            .iter()
            .map(|width| {
                let width: f32 = *width;
                Entry::item(
                    crate::fl!("markup-line-width", width = width),
                    edit(EditMessage::Style(StyleChange::LineWidth(width))),
                )
                .icon(Icon::LineWeight)
                .checked(style.line_width == width)
                .keep_open()
            })
            .collect();
        line_style.push(
            Entry::item(
                crate::fl!("markup-dashed"),
                edit(EditMessage::Style(StyleChange::Dashed(!style.dashed))),
            )
            .icon(Icon::LineStyle)
            .checked(style.dashed)
            .keep_open(),
        );
        // The menus above read in the interface's direction; the bar does
        // not mirror.
        let _fixed = crate::ui::dir::fixed();
        let redactions = self.redaction_count();
        let history = &viewer.edit.history;
        use component::{DIVIDER_WIDTH, TOOL_WIDTH};
        let tools = |count: f32| count * TOOL_WIDTH + (count - 1.0) * 4.0;
        let group = |items: Vec<Element<'a, Message>>| -> Element<'a, Message> {
            row(items).spacing(4).align_y(Center).into()
        };
        let mut drawing_tools = vec![
            tool_button(
                Icon::Gesture,
                crate::fl!("markup-tool-sketch"),
                Tool::Sketch,
            ),
            tool_button(Icon::Draw, crate::fl!("markup-tool-draw"), Tool::Draw),
            menu_button(
                shape_tool.map_or(Icon::Shapes, shape_icon),
                crate::fl!("markup-tool-shapes"),
                Menu::Shapes,
                shape_tool.is_some(),
                shapes,
            ),
            tool_button(
                Icon::TextFields,
                crate::fl!("markup-tool-text-box"),
                Tool::TextBox,
            ),
        ];
        // Images have no text to highlight.
        if !self.image_mode {
            let eraser = iced::widget::button(
                container(ui::reading::MarkGlyph::Eraser.image()).center(TOOL_WIDTH),
            )
            .padding(0)
            .style(move |theme, status| {
                ui::reading::choice_style(theme, status, tool == Tool::Eraser)
            })
            .on_press(edit(EditMessage::SetTool(Tool::Eraser)));
            drawing_tools.insert(2, component::tip(eraser, crate::fl!("markup-tool-eraser")));
            drawing_tools.push(menu_button(
                highlight_tool.map_or(Icon::InkHighlighter, markup_icon),
                crate::fl!("markup-tool-highlight"),
                Menu::Highlight,
                highlight_tool.is_some(),
                highlight,
            ));
        }
        drawing_tools.push(tool_button(
            Icon::StickyNote,
            crate::fl!("markup-tool-note"),
            Tool::Note,
        ));
        let drawing_tools_count = drawing_tools.len() as f32;
        // Each slot: its content, its width, when it moves into "More", and
        // whether a divider goes before it in the bar.
        let mut slots: Vec<(Element<'a, Message>, f32, Option<u8>, bool)> = vec![
            if self.image_mode {
                (
                    tool_button(
                        Icon::ArrowSelector,
                        crate::fl!("markup-tool-select"),
                        Tool::Select,
                    ),
                    tools(1.0),
                    None,
                    false,
                )
            } else {
                (
                    group(vec![
                        tool_button(
                            Icon::ArrowSelector,
                            crate::fl!("markup-tool-select"),
                            Tool::Select,
                        ),
                        tool_button(
                            Icon::HighlightAlt,
                            crate::fl!("markup-tool-area"),
                            Tool::Area,
                        ),
                    ]),
                    tools(2.0),
                    None,
                    false,
                )
            },
            (
                group(drawing_tools),
                tools(drawing_tools_count) + DIVIDER_WIDTH + 4.0,
                Some(1),
                true,
            ),
            (
                menu_button(
                    Icon::Signature,
                    crate::fl!("markup-tool-sign"),
                    Menu::Signatures,
                    false,
                    signatures,
                ),
                DIVIDER_WIDTH + TOOL_WIDTH + 4.0,
                Some(2),
                true,
            ),
            (
                group(if redactions > 0 {
                    vec![
                        tool_button(
                            Icon::RemoveSelection,
                            crate::fl!("markup-tool-redact"),
                            Tool::Redact,
                        ),
                        component::tip(
                            ui::button(ButtonKind::Tonal, crate::fl!("markup-apply"))
                                .size(button::Size::ExtraSmall)
                                .on_press(Message::ConfirmRedactions(true)),
                            crate::fl!("markup-apply-redactions"),
                        ),
                    ]
                } else {
                    vec![tool_button(
                        Icon::RemoveSelection,
                        crate::fl!("markup-tool-redact"),
                        Tool::Redact,
                    )]
                }),
                DIVIDER_WIDTH + TOOL_WIDTH + 4.0 + if redactions > 0 { 68.0 } else { 0.0 },
                Some(2),
                true,
            ),
            (
                group(vec![
                    menu_button(
                        Icon::LineWeight,
                        crate::fl!("markup-shape-style"),
                        Menu::LineStyle,
                        false,
                        line_style,
                    ),
                    menu_button(
                        Icon::BorderColor,
                        crate::fl!("markup-border-color"),
                        Menu::BorderColor,
                        false,
                        border_colors,
                    ),
                    menu_button(
                        Icon::FormatColorFill,
                        crate::fl!("markup-fill-color"),
                        Menu::FillColor,
                        false,
                        fill_colors,
                    ),
                    menu_button(
                        Icon::TextFormat,
                        crate::fl!("markup-text-style"),
                        Menu::TextStyle,
                        false,
                        text_menu,
                    ),
                ]),
                DIVIDER_WIDTH + tools(4.0) + 4.0,
                Some(0),
                true,
            ),
            (
                group(vec![
                    component::tool(
                        Icon::Delete,
                        crate::fl!("markup-delete"),
                        viewer
                            .edit
                            .selected
                            .is_some()
                            .then(|| edit(EditMessage::Delete)),
                    ),
                    component::toolbar_divider(),
                    component::tool(
                        Icon::Undo,
                        crate::fl!("markup-undo"),
                        history
                            .can_undo()
                            .then_some(Message::ReadingShortcut(Action::Undo)),
                    ),
                    component::tool(
                        Icon::Redo,
                        crate::fl!("markup-redo"),
                        history
                            .can_redo()
                            .then_some(Message::ReadingShortcut(Action::Redo)),
                    ),
                ]),
                tools(3.0) + DIVIDER_WIDTH + 4.0,
                None,
                false,
            ),
        ];
        // An image's markup is burned in on export; redacting means
        // drawing a filled box.
        if self.image_mode {
            slots.remove(REDACT_SLOT);
        }
        let widths: Vec<(f32, Option<u8>)> = slots
            .iter()
            .map(|(_, width, order, _)| (*width, *order))
            .collect();
        let shown = component::fitting_slots(width, &widths);
        let last = slots.len() - 1;
        let mut bar = crate::line![].spacing(4).align_y(Center);
        let mut hidden = Vec::new();
        for (index, ((element, _, _, divider), shown)) in slots.into_iter().zip(shown).enumerate() {
            // Delete, undo and redo sit on the right.
            if index == last {
                bar = bar.push(space::horizontal());
            }
            if shown {
                if divider {
                    bar = bar.push(component::toolbar_divider());
                }
                bar = bar.push(element);
            } else {
                hidden.push(element);
            }
        }
        if !hidden.is_empty() {
            let open = self.overflow == Some(Bar::Markup);
            bar = bar.push(component::overflow(
                hidden,
                open,
                Message::Overflow((!open).then_some(Bar::Markup)),
                Message::Overflow(None),
            ));
        }
        container(bar).height(Fill).align_y(Center).into()
    }

    fn marking_styles(viewer: &PdfViewer) -> (Style, Style) {
        let selected = viewer
            .selected_annotation()
            .map(|(_, annotation)| annotation);
        let style = selected.map_or(viewer.edit.style, |annotation| annotation.style);
        let text_style = selected
            .filter(|annotation| annotation.kind == Kind::FreeText)
            .map_or(viewer.edit.text_style, |annotation| annotation.style);
        (style, text_style)
    }

    fn shape_colors(
        current: Option<Rgb>,
        make: fn(Option<Rgb>) -> StyleChange,
    ) -> Vec<Entry<Message>> {
        let none = swatch(
            None,
            current.is_none(),
            edit(EditMessage::Style(make(None))),
        );
        let swatches = std::iter::once(none)
            .chain(SWATCHES.iter().map(|(color, _)| {
                swatch(
                    Some(*color),
                    current == Some(*color),
                    edit(EditMessage::Style(make(Some(*color)))),
                )
            }))
            .collect();
        vec![Entry::swatches(swatches, 6).keep_open()]
    }

    fn text_options(text_style: Style, include_size_and_color: bool) -> Vec<Entry<Message>> {
        // Font names, not translated.
        let fonts = [
            (Font::Helvetica, "Helvetica"),
            (Font::Times, "Times"),
            (Font::Courier, "Courier"),
        ];
        let mut text_menu = vec![Entry::heading(crate::fl!("markup-menu-font"))];
        text_menu.extend(fonts.into_iter().map(|(font, label)| {
            Entry::item(label, edit(EditMessage::Style(StyleChange::Font(font))))
                .checked(text_style.font == font)
                .keep_open()
        }));
        if include_size_and_color {
            text_menu.push(Entry::heading(crate::fl!("markup-menu-size")));
            text_menu.push(
                Entry::segments(
                    FONT_SIZES
                        .iter()
                        .map(|size| Segment {
                            icon: None,
                            label: format!("{size}"),
                            selected: text_style.font_size == *size,
                            message: edit(EditMessage::Style(StyleChange::FontSize(*size))),
                        })
                        .collect(),
                )
                .keep_open(),
            );
            text_menu.push(Entry::heading(crate::fl!("markup-menu-color")));
            text_menu.push(
                Entry::swatches(
                    SWATCHES
                        .iter()
                        .map(|(color, _)| {
                            swatch(
                                Some(*color),
                                text_style.text_color == *color,
                                edit(EditMessage::Style(StyleChange::TextColor(*color))),
                            )
                        })
                        .collect(),
                    8,
                )
                .keep_open(),
            );
        }
        text_menu.push(Entry::heading(crate::fl!("markup-menu-alignment")));
        text_menu.push(
            Entry::segments(
                [
                    (Align::Left, Icon::FormatAlignLeft),
                    (Align::Center, Icon::FormatAlignCenter),
                    (Align::Right, Icon::FormatAlignRight),
                ]
                .into_iter()
                .map(|(align, glyph)| Segment {
                    icon: Some(glyph),
                    label: String::new(),
                    selected: text_style.align == align,
                    message: edit(EditMessage::Style(StyleChange::Align(align))),
                })
                .collect(),
            )
            .keep_open(),
        );
        text_menu
    }

    fn shape_entries(tool: Tool) -> Vec<Entry<Message>> {
        let shape_tool = match tool {
            Tool::Shape(shape) => Some(shape),
            _ => None,
        };
        Shape::ALL
            .iter()
            .map(|shape| {
                Entry::item(
                    crate::shortcuts::hint(shape.label(), Action::Tool(crate::shortcuts::ToolKey::Draw(*shape))),
                    edit(EditMessage::SetTool(Tool::Shape(*shape))),
                )
                .icon(shape_icon(*shape))
                .checked(shape_tool == Some(*shape))
            })
            .collect()
    }

    fn signature_menu(&self) -> Vec<Entry<Message>> {
        let mut entries = Vec::new();
        if self.signatures.is_empty() {
            entries.push(Entry::note(crate::fl!("signature-menu-empty")));
        }
        for (index, loaded) in self.signatures.iter().enumerate() {
            entries.push(
                Entry::picture(
                    loaded.handle.clone(),
                    &loaded.signature.description,
                    Message::PlaceSignature(index),
                )
                .action(
                    Icon::Delete,
                    crate::fl!("signature-delete"),
                    Message::RemoveSignature(index),
                ),
            );
        }
        entries.push(Entry::divider());
        entries.push(
            Entry::item(crate::fl!("signature-create"), Message::NewSignature).icon(Icon::Add),
        );
        entries
    }

    /// Editors floating over the page: a text box or note being typed, a
    /// form field being filled in, or a drop-down's choices.
    pub(super) fn page_editors<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Option<Element<'a, Message>> {
        let scale = layout::points_to_pixels(viewer.layout.zoom);
        let to_view = |page: usize, point: prev_pdf::geometry::Point| {
            let (x, y) = viewer.layout.to_document(page, point)?;
            Some((x - viewer.view.x, y - viewer.view.y))
        };
        let placed = |element: Element<'a, Message>, (x, y): (f32, f32)| -> Element<'a, Message> {
            pin(element)
                .x(x.max(0.0))
                .y(y.max(0.0))
                .width(Fill)
                .height(Fill)
                .into()
        };
        if let Some(edit) = &viewer.edit.text {
            let annotation = &edit.annotation;
            if annotation.kind == Kind::Note {
                let page_visible = viewer
                    .layout
                    .visible_pages(&viewer.view)
                    .contains(&edit.page);
                let origin = if page_visible {
                    to_view(
                        edit.page,
                        prev_pdf::geometry::Point::new(annotation.rect.x0, annotation.rect.y0),
                    )
                } else {
                    None
                };
                let editor_id = self.text_editor_id.clone();
                let title_id = self.note_title_id.clone();
                return Some(
                    responsive(move |size| {
                        let colors_open = viewer.edit.note_colors_open;
                        let editor = text_editor(&edit.content)
                            .id(editor_id.clone())
                            .on_action(|action| Message::Edit(EditMessage::TextAction(action)))
                            .key_binding(move |press| note_key(press, colors_open));
                        let card_height = NOTE_CARD_HEIGHT + if colors_open { 26.0 } else { 0.0 };
                        let (x, y) = if let Some(origin) = origin {
                            let beside = origin.0
                                + annotation.rect.width().min(crate::pdf::markup::NOTE_SIZE)
                                    * scale
                                + 8.0;
                            let x = if beside + NOTE_CARD_WIDTH <= size.width {
                                beside
                            } else {
                                (origin.0 - NOTE_CARD_WIDTH - 8.0).max(0.0)
                            };
                            let y = origin.1.clamp(0.0, (size.height - card_height).max(0.0));
                            (x, y)
                        } else {
                            // Editing an off-screen note from the sidebar: anchor right
                            // beside the sidebar edge without scrolling the reading page.
                            (12.0, 16.0_f32.min((size.height - card_height).max(0.0)))
                        };
                        mouse_area(placed(
                            opaque(note_card(
                                editor,
                                &viewer.edit.note_title_content,
                                title_id.clone(),
                                annotation.style.color.unwrap_or(Rgb::CREAM_CORAL),
                                colors_open,
                            )),
                            (x, y),
                        ))
                        .on_press(Message::Edit(EditMessage::CommitText))
                        .into()
                    })
                    .into(),
                );
            }
            let origin = to_view(
                edit.page,
                prev_pdf::geometry::Point::new(annotation.rect.x0, annotation.rect.y0),
            )?;
            let face = page_face(annotation.style.font);
            let font = face.font;
            let text_color = to_color(annotation.style.text_color);
            // The editor's text sits where the page draws it: inside
            // twice the border, as MuPDF insets it, with its lines 1.2
            // sizes apart and its first baseline where MuPDF's falls.
            let size = annotation.style.font_size * scale;
            let border = if annotation.style.color.is_some() {
                annotation.style.line_width
            } else {
                0.0
            };
            let inset = 2.0 * border * scale;
            // Rich text is laid out as HTML, which places its first
            // line as the editor does, by the font's ascent; plain
            // text at a fixed 0.8 sizes. (Measured: the box and its
            // editor then fall within a pixel of each other.)
            let page_baseline = if prev_pdf::rich::is_styled(&edit.runs) {
                MUPDF_SANS_ASCENT
            } else {
                MUPDF_PLAIN_BASELINE
            };
            let drop = (page_baseline - face.ascent) * size;
            let field_width =
                (annotation.rect.width() * scale - 2.0 * inset).max(0.0) + 2.0 * EDITOR_PAD;
            let field_height =
                (annotation.rect.height() * scale).max(size * LINE_HEIGHT + 2.0 * EDITOR_PAD);
            let field_pos = (
                origin.0 + inset - EDITOR_PAD,
                origin.1 + inset - EDITOR_PAD + drop,
            );
            let editor_id = self.text_editor_id.clone();
            return Some(
                responsive(move |viewport| {
                    let lines = crate::pdf::rich_editor::Lines::new(&edit.runs, font);
                    let editor = text_editor(&edit.content)
                        .id(editor_id.clone())
                        .on_action(|action| Message::Edit(EditMessage::TextAction(action)))
                        .key_binding(|press| {
                            // Ctrl+B and Ctrl+I style the selection, as in a
                            // word processor; other keys do what they always do.
                            let change = match press.key.as_ref() {
                                iced::keyboard::Key::Character("b")
                                    if press.modifiers.command() =>
                                {
                                    Some(RunChange::Bold)
                                }
                                iced::keyboard::Key::Character("i")
                                    if press.modifiers.command() =>
                                {
                                    Some(RunChange::Italic)
                                }
                                _ => None,
                            };
                            match change {
                                Some(change) => Some(iced::widget::text_editor::Binding::Custom(
                                    Message::Edit(EditMessage::TextRun(change)),
                                )),
                                None => iced::widget::text_editor::Binding::from_key_press(press),
                            }
                        })
                        .highlight_with::<crate::pdf::rich_editor::RunHighlighter>(
                            lines,
                            crate::pdf::rich_editor::format,
                        );
                    let field = container(
                        editor
                            .font(font)
                            .size(size)
                            .line_height(iced::widget::text::LineHeight::Relative(LINE_HEIGHT))
                            .padding(EDITOR_PAD)
                            .height(Length::Shrink)
                            .style(move |theme: &Theme, _status| {
                                let scheme = Scheme::of(theme);
                                iced::widget::text_editor::Style {
                                    background: Color::WHITE.into(),
                                    border: iced::Border {
                                        color: scheme.primary,
                                        width: 2.0,
                                        radius: 2.0.into(),
                                    },
                                    placeholder: scheme.outline,
                                    value: text_color,
                                    selection: crate::ui::faded(scheme.primary, 0.3),
                                }
                            }),
                    )
                    .width(field_width);
                    let bar_pos =
                        text_run_bar_position(field_pos.0, field_pos.1, field_height, viewport);
                    stack![
                        placed(field.into(), field_pos),
                        placed(text_run_bar(), bar_pos),
                    ]
                    .into()
                })
                .into(),
            );
        }
        if let Some(edit) = &viewer.edit.field {
            let field = &edit.field;
            let origin = to_view(
                edit.page,
                prev_pdf::geometry::Point::new(field.rect.x0, field.rect.y0),
            )?;
            let size = if field.font_size > 0.0 {
                field.font_size
            } else {
                (field.rect.height() * 0.65).clamp(8.0, 14.0)
            };
            let secure = matches!(field.kind, FieldKind::Text { password: true, .. });
            let input = text_input("", &edit.value)
                .id(self.field_input_id.clone())
                .on_input(|value| Message::Edit(EditMessage::FieldInput(value)))
                .on_submit(Message::Edit(EditMessage::CommitField))
                .secure(secure)
                .size(size * scale)
                .padding([0.0, 2.0 * scale])
                .width(field.rect.width() * scale)
                .style(|theme: &Theme, _| {
                    let scheme = Scheme::of(theme);
                    iced::widget::text_input::Style {
                        background: Color::WHITE.into(),
                        border: iced::Border {
                            color: scheme.primary,
                            width: 2.0,
                            radius: 2.0.into(),
                        },
                        icon: scheme.on_surface_variant,
                        placeholder: scheme.outline,
                        value: Color::BLACK,
                        selection: crate::ui::faded(scheme.primary, 0.3),
                    }
                });
            let input = container(input)
                .height(field.rect.height() * scale)
                .align_y(Center);
            return Some(placed(input.into(), origin));
        }
        if let Some((page, field)) = &viewer.edit.choice {
            let FieldKind::Choice { options, .. } = &field.kind else {
                return None;
            };
            let origin = to_view(
                *page,
                prev_pdf::geometry::Point::new(field.rect.x0, field.rect.y1),
            )?;
            let menu = dropdown::surface(
                options
                    .iter()
                    .map(|option| {
                        Entry::item(
                            option.as_str(),
                            Message::Edit(EditMessage::Choose(option.clone())),
                        )
                        .checked(field.value == *option)
                    })
                    .collect(),
                (field.rect.width() * scale).max(160.0),
            );
            return Some(placed(menu, (origin.0, origin.1 + 2.0)));
        }
        None
    }

    pub(super) fn delete_note(&mut self, page: usize, id: String) -> Task<Message> {
        if self.rename_in_progress() {
            return Task::none();
        }
        let known = self
            .notes
            .iter()
            .any(|(p, notes)| *p == page && notes.iter().any(|note| note.id == id));
        let Some(viewer) = self.viewer_mut() else {
            return Task::none();
        };
        if viewer.page_change_pending() {
            return Task::none();
        }
        if viewer
            .edit
            .text
            .as_ref()
            .is_some_and(|edit| edit.page == page && edit.annotation.id == id)
        {
            viewer.edit.selected = Some((page, id));
            return self.update(Message::Edit(EditMessage::Delete));
        }
        if known
            || viewer
                .annotation(page, &id)
                .is_some_and(|a| a.kind.is_editable())
        {
            let task = viewer.remove_annotation(page, &id);
            return self.viewer_task(task);
        }
        Task::none()
    }

    /// Both note menus can start editing without a press on the canvas.
    /// Cancel Find at the user's choice, before a sidebar lookup can wait.
    fn begin_note_edit(&mut self, page: usize, id: &str) -> Option<Task<Message>> {
        let viewer = self.viewer_mut()?;
        viewer.search.cancel_pending_jump();
        let edit = viewer.edit.text.as_ref()?;
        (edit.page == page && edit.annotation.id == id)
            .then(|| operation::focus(self.text_editor_id.clone()))
    }

    #[cfg(target_os = "macos")]
    pub(super) fn edit_page_note(&mut self, page: usize, id: &str) -> Task<Message> {
        if let Some(focus) = self.begin_note_edit(page, id) {
            return focus;
        }
        let commit = self.commit_typing();
        let Some(viewer) = self.viewer_mut() else {
            return commit;
        };
        if let Some(annotation) = viewer.annotation(page, id).cloned()
            && viewer.open_text(page, &annotation)
        {
            self.search_focused = false;
            return Task::batch([commit, operation::focus(self.text_editor_id.clone())]);
        }
        commit
    }

    pub(super) fn note_in_sidebar(annotation: &Annotation) -> bool {
        annotation.kind.is_editable()
    }

    fn show_annotation(&mut self, page: usize, id: &str) -> Task<Message> {
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        let point = viewer
            .annotation(page, id)
            .or_else(|| {
                self.notes
                    .iter()
                    .find(|(index, _)| *index == page)
                    .and_then(|(_, notes)| notes.iter().find(|note| note.id == id))
            })
            .map(|note| prev_pdf::geometry::Point::new(0., (note.rect.y0 - 72.).max(0.)));
        self.expanded_notes.clear();
        self.expanded_notes.insert((page, id.to_owned()));
        if let Some(viewer) = self.viewer_mut() {
            viewer.edit.selected = Some((page, id.to_owned()));
        }
        self.viewer_update(PdfMessage::GoTo { page, point })
    }

    fn apply_note_color(&mut self, page: usize, id: String, color: Rgb) -> Task<Message> {
        if self.rename_in_progress()
            || !self
                .viewer()
                .is_some_and(|viewer| !viewer.page_change_pending() && page < viewer.page_count())
        {
            return Task::none();
        }
        self.note_color_ticket = self.note_color_ticket.wrapping_add(1);
        let ticket = self.note_color_ticket;
        self.latest_note_color
            .insert((page, id.clone()), (ticket, color));
        // Optimistically reflect the chosen colour in the sidebar snapshot immediately.
        if let Some((_, notes)) = self.notes.iter_mut().find(|(p, _)| *p == page)
            && let Some(note) = notes.iter_mut().find(|n| n.id == id)
        {
            note.style.color = Some(color);
        }
        if self
            .viewer()
            .and_then(|viewer| viewer.annotation(page, &id))
            .is_some()
        {
            return self.viewer_update(PdfMessage::Editing(EditMessage::SetNoteColor {
                page,
                id,
                color,
            }));
        }
        // Off-screen page not cached yet: ask the PDF worker for the exact annotation,
        // and count this accepted edit as pending until NoteColorReady lands so Close,
        // Quit, Export, Print and native Share all wait for it.
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        let markup = viewer.handle.markup(page);
        self.pending_note_colors += 1;
        Task::perform(
            async move {
                let annotation = prev_pdf::worker::flatten(markup.await)
                    .ok()
                    .and_then(|markup| markup.annotations.into_iter().find(|note| note.id == id));
                Message::NoteColorReady {
                    page,
                    id,
                    color,
                    ticket,
                    annotation: annotation.map(Box::new),
                }
            },
            |message| message,
        )
    }

    fn edit_sidebar_note(&mut self, page: usize, id: String) -> Task<Message> {
        if self.rename_in_progress()
            || !self
                .viewer()
                .is_some_and(|viewer| !viewer.page_change_pending() && page < viewer.page_count())
        {
            return Task::none();
        }
        self.note_color_strip = None;
        self.note_custom_picker = None;
        if let Some(focus) = self.begin_note_edit(page, &id) {
            return focus;
        }
        let commit = self.commit_typing();
        // Edit in place without jumping or scrolling the user away from their reading page.
        self.expanded_notes.clear();
        self.expanded_notes.insert((page, id.clone()));
        let Some(viewer) = self.viewer_mut() else {
            return commit;
        };
        viewer.edit.selected = Some((page, id.clone()));
        if !viewer.has_edits_in_flight()
            && let Some(annotation) = viewer.annotation(page, &id).cloned()
        {
            viewer.open_text(page, &annotation);
            return Task::batch([commit, operation::focus(self.text_editor_id.clone())]);
        }
        // The sidebar's document-wide snapshot is for display. Ask the
        // worker for the current annotation before opening an unloaded page.
        let edit_count = viewer.edits_sent();
        let markup = viewer.handle.markup(page);
        let open = Task::perform(
            async move {
                let annotation = prev_pdf::worker::flatten(markup.await)
                    .ok()
                    .and_then(|markup| markup.annotations.into_iter().find(|note| note.id == id));
                Message::SidebarNoteReady {
                    page,
                    id,
                    edit_count,
                    annotation: annotation.map(Box::new),
                }
            },
            |message| message,
        );
        Task::batch([commit, open])
    }

    pub(super) fn notes_view<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        let all_notes: Vec<_> = self
            .notes
            .iter()
            .flat_map(|(page, notes)| {
                notes
                    .iter()
                    .filter(|annotation| Self::note_in_sidebar(annotation))
                    .map(move |note| (*page, note))
            })
            .collect();
        let total_count = all_notes.len();
        if total_count == 0 && self.note_folders.is_empty() {
            return component::empty_state(
                Icon::StickyNote,
                crate::fl!("markup-notes-empty"),
                crate::fl!("markup-notes-empty-hint"),
            );
        }
        let notes: Vec<_> = all_notes
            .iter()
            .copied()
            .filter(|(_, note)| self.note_filter.matches(&note.kind))
            .collect();
        let shown_count = notes.len();
        let card = |page, annotation: &'a Annotation| {
            let id = annotation.id.clone();
            let expanded = self.expanded_notes.contains(&(page, id.clone()));
            let mode = if self.is_note_dragged(page, &id) {
                NoteCardMode::Dimmed
            } else {
                NoteCardMode::Normal
            };
            let card = note_entry(self, viewer, (page, id.clone()), annotation, expanded, mode);
            #[cfg(target_os = "macos")]
            let card = crate::pdf::context_macos::area(
                card,
                self.modifiers,
                Message::SidebarContext(super::ContextTarget::Note(page, id)),
            );
            card
        };
        let mut rows = column![].spacing(4);
        let mut filed = std::collections::HashSet::new();
        for folder in &self.note_folders {
            let entries: Vec<_> = notes
                .iter()
                .copied()
                .filter(|(_, note)| {
                    note.named && folder.notes.contains(&note.id) && filed.insert(note.id.as_str())
                })
                .collect();
            if self.note_filter != super::NoteFilter::All && entries.is_empty() {
                continue;
            }
            rows = rows.push(self.note_folder_header(folder, entries.len()));
            if !folder.collapsed {
                rows = rows.extend(entries.into_iter().map(|(page, note)| {
                    container(card(page, note))
                        .padding(iced::Padding::ZERO.left(14))
                        .width(Fill)
                        .into()
                }));
            }
        }
        rows = rows.extend(
            notes
                .into_iter()
                .filter(|(_, note)| !note.named || !filed.contains(note.id.as_str()))
                .map(|(page, note)| card(page, note)),
        );
        if shown_count == 0 && self.note_filter != super::NoteFilter::All {
            let clear_filter = iced::widget::button(
                container(text("Show All").size(12))
                    .padding([4, 10])
                    .align_y(Center),
            )
            .padding(0)
            .on_press(Message::SetNoteFilter(super::NoteFilter::All))
            .style(|theme, status| bar::choice_style(theme, status, false));
            rows = rows.push(
                container(
                    column![
                        text(format!("No {} on this PDF", self.note_filter.label().to_lowercase()))
                            .size(12)
                            .style(|t| text::Style {
                                color: Some(bar::paper_hint(t)),
                            }),
                        clear_filter,
                    ]
                    .spacing(8)
                    .align_x(Center),
                )
                .width(Fill)
                .padding([24, 12])
                .center_x(Fill),
            );
        }
        if let Some(target) = self.note_drop_outside_folder() {
            rows = rows.push(target);
        }
        // The filter and its count, once: "All Markup (2)".
        let filter_label = if self.note_filter == super::NoteFilter::All {
            format!("{} ({total_count})", self.note_filter.label())
        } else {
            format!("{} ({shown_count})", self.note_filter.label())
        };
        let filter_trigger = iced::widget::button(
            row![
                text(filter_label)
                    .size(12)
                    .wrapping(text::Wrapping::None)
                    .font(iced::Font {
                        weight: iced::font::Weight::Medium,
                        ..ui::font::TEXT
                    }),
                bar::sf_symbol(
                    "chevron.down",
                    Icon::ExpandMore,
                    9.5,
                    12,
                    true,
                    bar::SymbolTint::Hint,
                ),
            ]
            .height(Fill)
            .spacing(6)
            .align_y(Center),
        )
        .height(NOTE_ACTION_SIZE)
        .padding([0, 8])
        .on_press(Message::ToggleNoteFilter)
        .style(|theme, status| {
            let mut style = bar::menu_row_style(theme, status, false);
            style.text_color = bar::title(theme);
            style
        });
        let filter_menu = self.note_filter_open.then(|| {
            let mut menu_col = column![].spacing(2).width(196);
            for option in super::NoteFilter::ALL {
                let count_for = all_notes
                    .iter()
                    .filter(|(_, note)| option.matches(&note.kind))
                    .count();
                let active = self.note_filter == option;
                let check: Element<'_, Message> = if active {
                    bar::sf_symbol(
                        "checkmark",
                        Icon::Check,
                        11.0,
                        14,
                        true,
                        bar::SymbolTint::Active,
                    )
                } else {
                    space().width(14).into()
                };
                let item_row = iced::widget::button(
                    row![
                        container(check).center_x(16).center_y(16),
                        text(option.label()).size(12.5),
                        space::horizontal(),
                        text(format!("{count_for}")).size(11).style(|t| text::Style {
                            color: Some(bar::paper_hint(t)),
                        }),
                    ]
                    .height(Fill)
                    .spacing(6)
                    .align_y(Center),
                )
                .width(Fill)
                .height(28)
                .padding([0, 8])
                .style(move |theme, status| bar::menu_row_style(theme, status, active))
                .on_press(Message::SetNoteFilter(option));
                menu_col = menu_col.push(item_row);
            }
            container(menu_col)
                .padding(5)
                .style(bar::menu_surface)
                .into()
        });
        let filter = ui::popover::popover(filter_trigger, filter_menu, Message::ToggleNoteFilter);
        // New Folder and Delete All live in one "…" menu at the row's end,
        // so deleting everything is never a button in plain view.
        let actions: Option<Element<'_, Message>> =
            (!self.image_mode).then(|| self.note_actions_button(total_count));
        let utility = container(
            row![filter, space::horizontal()]
                .push(actions.unwrap_or_else(|| space().into()))
                .width(Fill)
                .align_y(Center),
        )
        .width(Fill)
        .height(NOTE_UTILITY_ROW)
        .align_y(Center)
        .padding(iced::Padding {
            top: 4.0,
            right: 8.0,
            bottom: 0.0,
            left: 6.0,
        });
        let list =
            self.sidebar_scroll(component::scroll(rows.padding(12).width(Fill)).height(Fill));
        column![utility, list].into()
    }

    /// The Notes sidebar's 28-point "…" button and its Markup Actions menu:
    /// "New Folder…", a divider, then "Delete All…", which still asks for
    /// confirmation before removing anything.
    fn note_actions_button(&self, total_count: usize) -> Element<'_, Message> {
        let open = self.note_actions_open;
        let anchor = iced::widget::button(
            container(bar::sf_symbol(
                "ellipsis",
                Icon::MoreVert,
                13.0,
                16,
                false,
                bar::SymbolTint::Ink,
            ))
            .center(NOTE_ACTION_SIZE),
        )
        .width(NOTE_ACTION_SIZE)
        .height(NOTE_ACTION_SIZE)
        .padding(0)
        .on_press(Message::NoteActions(!open))
        .style(move |theme, status| bar::menu_row_style(theme, status, open));
        let anchor = bar::hover(anchor, crate::fl!("markup-actions"));
        let menu = open.then(|| {
            let item = |label: String, message: Option<Message>| -> Element<'_, Message> {
                iced::widget::button(
                    container(text(label).size(13).wrapping(text::Wrapping::None))
                        .height(Fill)
                        .align_y(Center),
                )
                .width(Fill)
                .height(28)
                .padding([0, 8])
                .on_press_maybe(message)
                .style(|theme, status| bar::menu_row_style(theme, status, false))
                .into()
            };
            let divider = container(
                container(space().width(Fill).height(1))
                    .style(|t| container::Style::default().background(bar::hairline(t))),
            )
            .padding([4, 8]);
            container(
                column![
                    item(
                        crate::fl!("markup-actions-new-folder"),
                        Some(Message::NewNoteFolder)
                    ),
                    divider,
                    item(
                        crate::fl!("markup-actions-delete-all"),
                        (total_count > 0).then_some(Message::ClearNotes)
                    ),
                ]
                .width(Fill),
            )
            .padding(6)
            .width(Fill)
            .style(bar::menu_surface)
            .into()
        });
        bar::popover::anchored_popover(
            anchor,
            menu,
            bar::popover::Placement::BelowEnd { width: 200. },
            true,
            Message::NoteActions(false),
        )
    }

    pub(super) fn signature_dialog_view<'a>(
        &'a self,
        base: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some(dialog) = &self.signature_dialog else {
            return base;
        };
        let tab = |label: &'a str, which: SignatureTab| component::Tab {
            label,
            icon: None,
            selected: dialog.tab == which,
            on_press: Message::SignatureTab(which),
        };
        let surface: Element<'a, Message> = match dialog.tab {
            SignatureTab::Draw => column![
                signature_pad(&dialog.strokes, PAD, Message::SignatureStroke)
                    .scale(self.device_scale)
                    .pen(dialog.pen_width, dialog.ink),
                ui::aligned(
                    ui::styled(crate::fl!("signature-draw-hint"), Type::BodySmall)
                        .style(style::on_surface_variant)
                ),
                pen_controls(dialog, true),
            ]
            .spacing(8)
            .into(),
            SignatureTab::Type => column![
                component::text_field(
                    &dialog.text.your_name,
                    &dialog.typed,
                    Backdrop::ContainerHigh,
                    |input| { input.on_input(Message::SignatureText) }
                ),
                container(
                    text(if dialog.typed.is_empty() {
                        dialog.text.your_name.clone()
                    } else {
                        dialog.typed.clone()
                    })
                    .font(crate::pdf::signature::FONT)
                    .size(48)
                    .color(if dialog.typed.is_empty() {
                        Color::from_rgb(0.7, 0.7, 0.7)
                    } else {
                        Color::from_rgb8(dialog.ink[0], dialog.ink[1], dialog.ink[2])
                    })
                    .wrapping(text::Wrapping::None)
                )
                .center_x(Fill)
                .center_y(110)
                .clip(true)
                .style(|_| iced::widget::container::Style {
                    background: Some(Color::WHITE.into()),
                    border: iced::border::rounded(shape::MEDIUM),
                    ..Default::default()
                }),
                pen_controls(dialog, false),
            ]
            .spacing(8)
            .width(PAD.width)
            .into(),
            SignatureTab::Image => {
                let preview: Element<'a, Message> = match &dialog.image {
                    Some((_, handle)) => image(handle.clone())
                        .content_fit(iced::ContentFit::Contain)
                        .height(120)
                        .into(),
                    None => ui::aligned(
                        ui::styled(crate::fl!("signature-image-hint"), Type::BodyMedium).style(
                            |_| iced::widget::text::Style {
                                color: Some(Color::from_rgb(0.4, 0.4, 0.4)),
                            },
                        ),
                    ),
                };
                column![
                    container(preview)
                        .center_x(PAD.width)
                        .center_y(PAD.height)
                        .style(|_| iced::widget::container::Style {
                            background: Some(Color::WHITE.into()),
                            border: iced::border::rounded(shape::MEDIUM),
                            ..Default::default()
                        }),
                    ui::with_icon(
                        ButtonKind::Tonal,
                        Icon::Upload,
                        crate::fl!("signature-choose-image"),
                    )
                    .on_press(Message::ChooseSignatureImage),
                ]
                .spacing(8)
                .into()
            }
        };
        let mut body = column![
            ui::styled(crate::fl!("signature-dialog-title"), Type::HeadlineSmall),
            component::tabs(vec![
                tab(&dialog.text.draw, SignatureTab::Draw),
                tab(&dialog.text.type_, SignatureTab::Type),
                tab(&dialog.text.image, SignatureTab::Image),
            ]),
            surface,
            component::text_field(
                &dialog.text.description,
                &dialog.description,
                Backdrop::ContainerHigh,
                |input| input.on_input(Message::SignatureDescription)
            ),
        ]
        .spacing(16)
        .width(PAD.width);
        if let Some(error) = &dialog.error {
            body = body.push(ui::aligned(
                ui::styled(error.as_str(), Type::BodyMedium).style(style::error_text),
            ));
        }
        body = body.push(
            row![
                ui::button(ButtonKind::Text, crate::fl!("signature-clear"))
                    .on_press(Message::ClearSignature),
                space::horizontal(),
                ui::button(ButtonKind::Text, crate::fl!("common-cancel"))
                    .on_press(Message::CancelSignature),
                ui::button(ButtonKind::Filled, crate::fl!("common-save"))
                    .on_press_maybe((!dialog.saving).then_some(Message::SaveSignature)),
            ]
            .spacing(8),
        );
        let card = container(body).padding(24).style(style::dialog);
        stack![
            base,
            iced::widget::opaque(
                container(ui::enter::grow(card))
                    .center(Fill)
                    .style(style::scrim)
            )
        ]
        .into()
    }
}

/// Ink swatches and, for drawing, a pen width slider.
fn pen_controls<'a>(dialog: &SignatureDialog, width: bool) -> Element<'a, Message> {
    let inks = row(signature::INKS.iter().map(|(ink, _)| {
        component::swatch(
            Some(Color::from_rgb8(ink[0], ink[1], ink[2])),
            dialog.ink == *ink,
            Message::SignatureInk(*ink),
        )
    }))
    .spacing(2)
    .align_y(Center);
    let mut controls = crate::line![
        ui::styled(crate::fl!("signature-ink"), Type::LabelLarge).style(style::on_surface_variant),
        inks
    ]
    .spacing(8)
    .align_y(Center);
    if width {
        let backdrop = |theme: &Theme, status| {
            style::slider(Backdrop::ContainerHigh.color(&Scheme::of(theme)))(theme, status)
        };
        controls = controls.push(space::horizontal()).push(
            row![
                ui::styled(crate::fl!("signature-thickness"), Type::LabelLarge)
                    .style(style::on_surface_variant),
                iced::widget::slider(
                    signature::PEN_WIDTHS,
                    dialog.pen_width,
                    Message::SignaturePenWidth
                )
                .step(0.5_f32)
                .width(120)
                .height(style::SLIDER_HEIGHT)
                .style(backdrop),
            ]
            .spacing(8)
            .align_y(Center),
        );
    }
    controls.width(PAD.width).into()
}

const NOTE_CARD_WIDTH: f32 = 320.0;
const NOTE_CARD_HEIGHT: f32 = 196.0;

fn note_key(
    press: text_editor::KeyPress,
    _colors_open: bool,
) -> Option<text_editor::Binding<Message>> {
    use iced::keyboard::{Key, Modifiers, key::Named};
    use text_editor::{Binding, Status};
    if matches!(press.status, Status::Focused { .. }) {
        if press.modifiers == Modifiers::LOGO && press.key == Key::Named(Named::Enter) {
            return Some(Binding::Custom(edit(EditMessage::CommitText)));
        }
        if press.modifiers.is_empty() && press.key == Key::Named(Named::Escape) {
            return Some(Binding::Custom(Message::EscapeNoteEdit));
        }
        if press.modifiers == Modifiers::SHIFT && press.key == Key::Named(Named::Tab) {
            return Some(Binding::Custom(Message::FocusNoteTitle));
        }
    }
    Binding::from_key_press(press)
}

fn note_title_key(
    press: text_editor::KeyPress,
    _colors_open: bool,
) -> Option<text_editor::Binding<Message>> {
    use iced::keyboard::{Key, Modifiers, key::Named};
    use text_editor::{Binding, Status};
    if matches!(press.status, Status::Focused { .. }) {
        if press.modifiers == Modifiers::LOGO && press.key == Key::Named(Named::Enter) {
            return Some(Binding::Custom(edit(EditMessage::CommitText)));
        }
        if press.modifiers.is_empty() && press.key == Key::Named(Named::Escape) {
            return Some(Binding::Custom(Message::EscapeNoteEdit));
        }
        if (press.modifiers.is_empty() && press.key == Key::Named(Named::Enter))
            || (press.modifiers.is_empty() && press.key == Key::Named(Named::Tab))
        {
            return Some(Binding::Custom(Message::SubmitNoteTitle));
        }
        if press.modifiers == Modifiers::SHIFT && press.key == Key::Named(Named::Tab) {
            return Some(Binding::Sequence(Vec::new()));
        }
    }
    Binding::from_key_press(press)
}

fn note_card<'a>(
    editor: iced::widget::TextEditor<'a, iced::advanced::text::highlighter::PlainText, Message>,
    title_content: &'a text_editor::Content,
    title_id: Id,
    color: Rgb,
    colors_open: bool,
) -> Element<'a, Message> {
    use crate::ui::reading as bar;
    use iced::widget::button as action;
    let hint = |theme: &Theme| text::Style {
        color: Some(bar::paper_hint(theme)),
    };
    let dot = palette::color_cell(
        move |theme| palette::note_dot(color, theme),
        colors_open,
        10.0,
        22.0,
        1.5,
        false,
        edit(EditMessage::ToggleNoteColors),
        crate::fl!("markup-note-color"),
    );
    let delete = action(container(icon::icon(Icon::Delete, 14)).center(22))
        .padding(0)
        .on_press(edit(EditMessage::Delete))
        .style(|theme, status| action::Style {
            text_color: if matches!(status, action::Status::Hovered | action::Status::Pressed) {
                Scheme::of(theme).error
            } else {
                bar::paper_hint(theme)
            },
            ..Default::default()
        });
    let done = action(container(text(crate::fl!("markup-note-done")).size(12)).center_y(26))
        .height(26)
        .padding([0, 12])
        .on_press(edit(EditMessage::CommitText))
        .style(move |theme, status| action::Style {
            background: Some(palette::note_button(color, theme, status).into()),
            text_color: palette::note_button_ink(color, theme),
            border: iced::border::rounded(7),
            ..Default::default()
        });
    let title_editor = text_editor(title_content)
        .id(title_id)
        .size(13)
        .line_height(text::LineHeight::Absolute(iced::Pixels(18.0)))
        .font(bar::name_font())
        .padding(0)
        .height(Length::Shrink)
        .max_height(54.0)
        .wrapping(text::Wrapping::WordOrGlyph)
        .placeholder(crate::fl!("markup-note-title-placeholder"))
        .on_action(|action| edit(EditMessage::NoteTitleAction(action)))
        .key_binding(move |press| note_title_key(press, colors_open))
        .style(|theme, _| text_editor::Style {
            background: Color::TRANSPARENT.into(),
            border: iced::Border::default(),
            placeholder: bar::field_hint(theme),
            value: bar::title(theme),
            selection: bar::accent(theme).scale_alpha(0.22),
        });
    let header = container(
        row![
            dot,
            space().width(6),
            container(title_editor)
                .width(Fill)
                .padding(iced::Padding::default().top(2)),
            space().width(4),
            component::tip(delete, note_delete_label(&Kind::Note)),
        ]
        .align_y(iced::Top),
    )
    .style(|_| container::Style::default());
    let divider = container(space())
        .width(Fill)
        .height(1)
        .style(|theme| container::Style::default().background(bar::ink(theme).scale_alpha(0.10)));
    let footer_dots = palette::NOTES.into_iter().map(|(rgb, name)| {
        palette::color_cell(
            move |theme| palette::note_dot(rgb, theme),
            color.channels() == rgb.channels(),
            14.0,
            20.0,
            1.5,
            false,
            edit(EditMessage::NoteColor(rgb)),
            name.into(),
        )
    });
    let footer = container(
        row![
            iced::widget::Row::with_children(footer_dots)
                .spacing(2)
                .align_y(Center),
            space::horizontal(),
            text(crate::fl!("markup-note-save-hint"))
                .size(10.5)
                .style(hint),
            space().width(6),
            done,
        ]
        .align_y(Center),
    )
    .height(36)
    .align_y(Center)
    .padding(iced::Padding::default().top(4));
    let mut content = column![header];
    if colors_open {
        let values = palette::NOTES.into_iter().map(|(rgb, name)| {
            palette::color_cell(
                move |theme| palette::note_dot(rgb, theme),
                color == rgb,
                18.0,
                24.0,
                1.5,
                false,
                edit(EditMessage::NoteColor(rgb)),
                name.into(),
            )
        });
        content = content.push(
            iced::widget::container(iced::widget::Row::with_children(values).spacing(2))
                .padding(iced::Padding::default().top(2)),
        );
    }
    container(
        content
            .push(
                editor
                    .height(116)
                    .size(13)
                    .padding([4, 0])
                    .placeholder(crate::fl!("markup-note-placeholder"))
                    .style(|theme, _| text_editor::Style {
                        background: Color::TRANSPARENT.into(),
                        border: iced::Border::default(),
                        placeholder: bar::field_hint(theme),
                        value: bar::title(theme),
                        selection: bar::accent(theme).scale_alpha(0.22),
                    }),
            )
            .push(divider)
            .push(footer),
    )
    .padding([10, 12])
    .width(NOTE_CARD_WIDTH)
    .style(|theme: &Theme| container::Style {
        background: Some(bar::menu_fill(theme).into()),
        border: iced::border::rounded(12)
            .width(1)
            .color(bar::hairline(theme)),
        shadow: iced::Shadow {
            color: Color::BLACK.scale_alpha(if theme.extended_palette().is_dark {
                0.45
            } else {
                0.14
            }),
            offset: iced::Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
        ..Default::default()
    })
    .into()
}

fn note_pin_color(annotation: &Annotation) -> Rgb {
    annotation.style.color.unwrap_or(Rgb::CREAM_CORAL)
}

fn note_row_tint(annotation: &Annotation, theme: &Theme) -> Color {
    annotation
        .style
        .color
        .map(to_color)
        .unwrap_or_else(|| Scheme::of(theme).on_surface_variant)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NoteCardMode {
    Normal,
    Dimmed,
    Ghost,
}

pub(super) fn note_entry<'a>(
    window: &'a PdfWindow,
    viewer: &'a PdfViewer,
    key: (usize, String),
    annotation: &'a Annotation,
    expanded: bool,
    mode: NoteCardMode,
) -> Element<'a, Message> {
    let (page, id) = key;
    let (glyph, fallback) = note_kind(&annotation.kind);
    let title = crate::pdf::viewer::editing::note_title(annotation);
    let titled = !title.is_empty();
    let marker: Element<'a, Message> = if annotation.kind == Kind::Note {
        let pin_rgb = note_pin_color(annotation);
        let pin = crate::pdf::overlay::note_glyph(pin_rgb);
        if mode == NoteCardMode::Ghost {
            pin
        } else {
            let strip_open = window
                .note_color_strip
                .as_ref()
                .is_some_and(|(p, nid)| *p == page && nid == &id);
            let picker_state = window
                .note_custom_picker
                .as_ref()
                .filter(|(p, nid, _)| *p == page && nid == &id)
                .map(|(_, _, s)| s);
            let dot_btn = bar::hover(
                iced::widget::button(container(pin).center_x(20).center_y(20))
                    .width(20)
                    .height(20)
                    .padding(0)
                    .style(|theme, status| bar::choice_style(theme, status, false))
                    .on_press(Message::ToggleNoteColorStrip(page, id.clone())),
                crate::fl!("notes-change-color"),
            );
            let strip_content = strip_open.then(|| {
                let mut cells: Vec<Element<'a, Message>> = palette::NOTES
                    .iter()
                    .enumerate()
                    .map(|(index, &(default_color, name))| {
                        let resolved =
                            window
                                .color_prefs
                                .resolved(ColorPalette::Note, index, default_color);
                        palette::color_cell(
                            move |theme| palette::note_dot(resolved, theme),
                            pin_rgb.channels() == resolved.channels(),
                            16.0,
                            24.0,
                            1.5,
                            false,
                            Message::SetNoteColor(page, id.clone(), resolved),
                            name.into(),
                        )
                    })
                    .collect();
                if let Some(custom) = window.color_prefs.custom(ColorPalette::Note) {
                    cells.push(palette::color_cell(
                        move |theme| palette::note_dot(custom, theme),
                        pin_rgb.channels() == custom.channels(),
                        16.0,
                        24.0,
                        1.5,
                        false,
                        Message::SetNoteColor(page, id.clone(), custom),
                        crate::ui::color_picker::format_hex(custom.channels()),
                    ));
                }
                let custom_dot = window
                    .color_prefs
                    .custom(ColorPalette::Note)
                    .map(Rgb::channels);
                cells.push(crate::ui::color_picker::spectrum_slot(
                    custom_dot,
                    picker_state.is_some(),
                    24.0,
                    16.0,
                    Message::OpenNoteCustomColor(page, id.clone(), pin_rgb),
                ));
                let mut panel = iced::widget::Column::new().spacing(8).push(
                    iced::widget::Row::with_children(cells)
                        .spacing(2)
                        .align_y(Center),
                );
                if let Some(state) = picker_state {
                    panel = panel.push(crate::ui::color_picker::popover_card(
                        state,
                        &window.color_prefs.recent_colors,
                        false,
                        false,
                        Message::NoteCustomColorAction,
                    ));
                }
                container(panel)
                    .padding(8)
                    .style(|theme| {
                        let mut style = bar::menu_surface(theme);
                        style.border.radius = 12.0.into();
                        style
                    })
                    .into()
            });
            ui::popover::popover(dot_btn, strip_content, Message::CloseNoteColorStrip)
        }
    } else {
        icon::icon(glyph, 16)
            .style(move |theme| text::Style {
                color: Some(note_row_tint(annotation, theme)),
            })
            .into()
    };
    let body: Element<'_, Message> = if annotation.contents.trim().is_empty() {
        snippet_line(fallback, titled)
            .style(|theme| text::Style {
                color: Some(bar::paper_hint(theme)),
            })
            .into()
    } else if expanded {
        snippet_line(annotation.contents.as_str(), titled)
            .wrapping(text::Wrapping::WordOrGlyph)
            .into()
    } else {
        responsive(move |size| {
            iced::widget::lazy(
                (
                    &annotation.contents,
                    size.width.to_bits(),
                    titled,
                    crate::fl!("reading-note-more"),
                ),
                move |_| note_snippet(&annotation.contents, size.width, titled),
            )
            .into()
        })
        .width(Fill)
        .height(Length::Shrink)
        .into()
    };
    let body: Element<'_, Message> = if titled {
        column![
            note_line(title)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                })
                .wrapping(text::Wrapping::Word),
            body
        ]
        .into()
    } else {
        body
    };
    let selected = viewer
        .edit
        .selected
        .as_ref()
        .is_some_and(|(index, selected)| *index == page && selected == &id);
    if mode == NoteCardMode::Ghost {
        let page = text(crate::fl!(
            "markup-notes-page",
            page = viewer.page_label(page)
        ))
        .size(11)
        .style(|theme| text::Style {
            color: Some(bar::paper_hint(theme)),
        });
        return container(
            row![
                marker,
                column![body, container(page).center_y(22).padding([0, 6])]
                    .width(Fill)
                    .spacing(2)
            ]
            .spacing(10),
        )
        .padding(iced::Padding {
            top: 8.,
            right: 6.,
            bottom: 8.,
            left: 10.,
        })
        .width(Fill)
        .into();
    }
    let actions = sidebar_cards::Actions::default();
    let edit = match annotation.kind {
        Kind::Note => Some(crate::fl!("reading-edit-note")),
        Kind::FreeText => Some(crate::fl!("reading-edit-text")),
        _ => None,
    }
    .map_or_else(
        || space().width(22).into(),
        |tip| {
            actions.icon(
                Icon::Edit,
                tip,
                Message::EditSidebarNote(page, id.clone()),
                22.,
            )
        },
    );
    let page_label = viewer.page_label(page);
    let chevron = std::rc::Rc::new(std::cell::Cell::new(false));
    let show_chevron = chevron.clone();
    let link = component::tip(
        iced::widget::button(
            row![
                text(crate::fl!("markup-notes-page", page = page_label.as_str())).size(11),
                icon::icon(Icon::ChevronRight, 10).style(move |theme| text::Style {
                    color: Some(bar::accent(theme).scale_alpha(if chevron.get() {
                        1.
                    } else {
                        0.
                    })),
                }),
            ]
            .spacing(2)
            .align_y(Center),
        )
        .on_press(Message::ShowAnnotation(page, id.clone()))
        .padding(iced::Padding {
            top: 2.0,
            right: 6.0,
            bottom: 2.0,
            left: 0.0,
        })
        .style(move |theme, status| {
            show_chevron.set(status != iced::widget::button::Status::Active);
            let mut style = sidebar_cards::control_style(theme, status, true);
            style.text_color = if status == iced::widget::button::Status::Active {
                bar::paper_hint(theme)
            } else {
                bar::accent(theme)
            };
            style
        }),
        crate::fl!("reading-go-to-note-page", page = page_label),
    );
    let delete = actions.icon(
        Icon::Close,
        note_delete_label(&annotation.kind),
        Message::DeleteNote(page, id.clone()),
        22.,
    );
    let meta = sidebar_cards::meta(link, edit, delete);
    let content = row![marker, column![body, meta].width(Fill).spacing(2)].spacing(10);
    let content: Element<'_, Message> = if annotation.named {
        note_folders_ui::note_gesture(content.into(), page, id.clone())
    } else {
        content.into()
    };
    let content = actions.card(
        content,
        expanded || selected,
        expanded || selected,
        Some(Message::ToggleNoteExpanded(page, id)),
    );
    if mode == NoteCardMode::Dimmed {
        let veil = container(space()).width(Fill).height(Fill).style(|theme| {
            container::Style::default()
                .background(Scheme::of(theme).chrome.scale_alpha(0.55))
                .border(iced::border::rounded(8))
        });
        stack![content, veil].into()
    } else {
        content
    }
}

pub(super) fn note_kind(kind: &Kind) -> (Icon, String) {
    match kind {
        Kind::Markup { style, .. } => {
            let (label, glyph) = markup_label(*style);
            (glyph, label)
        }
        Kind::Note => (Icon::StickyNote, crate::fl!("markup-kind-note")),
        Kind::FreeText => (Icon::TextFields, crate::fl!("markup-kind-text-box")),
        Kind::Stamp => (Icon::Signature, crate::fl!("markup-kind-stamp")),
        Kind::Redact => (Icon::RemoveSelection, crate::fl!("markup-kind-redaction")),
        _ => (Icon::Shapes, crate::fl!("markup-kind-shape")),
    }
}

pub(in crate::pdf) fn note_delete_label(kind: &Kind) -> String {
    crate::fl!("notes-delete", kind = note_kind(kind).1)
}

fn snippet_line<'a>(content: impl text::IntoFragment<'a>, titled: bool) -> text::Text<'a> {
    let line = note_line(content);
    if titled {
        line.size(12)
            .line_height(text::LineHeight::Absolute(iced::Pixels(17.)))
            .style(|theme| text::Style {
                color: Some(bar::ink(theme)),
            })
    } else {
        line
    }
}

fn note_line<'a>(content: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(content)
        .font(ui::font::TEXT)
        .size(13)
        .line_height(text::LineHeight::Absolute(iced::Pixels(18.)))
        .shaping(text::Shaping::Advanced)
}

const NOTE_LINES: usize = 4;
const MORE_GAP: f32 = 6.;
const FADE: [f32; 3] = [0.72, 0.48, 0.28];

fn note_width(s: &str) -> f32 {
    ui::font::measure(s, Type::BodySmall) * (13. / 12.)
}

fn cut_to_width(s: &str, width: f32, measure: impl Fn(&str) -> f32) -> &str {
    use unicode_segmentation::UnicodeSegmentation;
    let ends: Vec<_> = s.grapheme_indices(true).map(|(i, g)| i + g.len()).collect();
    let count = ends.partition_point(|&end| measure(&s[..end]) <= width);
    &s[..count.checked_sub(1).map_or(0, |i| ends[i])]
}

fn collapsed_note(
    contents: &str,
    width: f32,
    chip_width: f32,
    titled: bool,
) -> (Vec<String>, bool) {
    let limit = if titled { 2 } else { NOTE_LINES };
    let measure = |s: &str| note_width(s) * if titled { 12. / 13. } else { 1. };
    let mut lines = Vec::with_capacity(limit);
    let mut line = String::new();
    let mut overflow = false;
    for word in contents.split_whitespace() {
        if !line.is_empty() {
            let candidate = format!("{line} {word}");
            if measure(&candidate) <= width {
                line = candidate;
                continue;
            }
            lines.push(std::mem::take(&mut line));
            if lines.len() == limit {
                overflow = true;
                break;
            }
        }
        let visible = if measure(word) <= width {
            word
        } else {
            cut_to_width(word, width, measure)
        };
        line.push_str(visible);
        overflow |= visible.len() != word.len();
    }
    if lines.len() < limit && (!line.is_empty() || overflow) {
        lines.push(line);
    }
    if overflow && let Some(last) = lines.last_mut() {
        let available = (width - MORE_GAP - chip_width).max(0.);
        while measure(last) > available {
            if let Some((prefix, _)) = last.rsplit_once(' ') {
                last.truncate(prefix.len());
            } else {
                last.truncate(cut_to_width(last, available, measure).len());
                break;
            }
        }
    }
    (lines, overflow)
}

fn fade_words(line: &str) -> impl Iterator<Item = (&str, f32)> {
    let words = line.split_whitespace();
    let count = words.clone().count();
    words.enumerate().map(move |(index, word)| {
        let from_end = count - index;
        (
            word,
            if from_end <= FADE.len() {
                FADE[FADE.len() - from_end]
            } else {
                1.
            },
        )
    })
}

fn note_snippet(contents: &str, width: f32, titled: bool) -> Element<'static, Message> {
    let more = crate::fl!("reading-note-more");
    let chip_width = ui::font::measure(&more, Type::LabelSmall) * (10.5 / 11.) + 24.;
    let (mut lines, overflow) = collapsed_note(contents, width, chip_width, titled);
    let last = overflow.then(|| lines.pop()).flatten();
    let result = column(lines.into_iter().map(|line| {
        snippet_line(line, titled)
            .wrapping(text::Wrapping::None)
            .into()
    }));
    let Some(last) = last else {
        return result.into();
    };
    let chip = container(
        row![
            text(more)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                })
                .size(10.5),
            icon::icon(Icon::ChevronRight, 10),
        ]
        .spacing(2)
        .align_y(Center),
    )
    .padding([0, 6])
    .height(16)
    .align_y(Center)
    .style(|theme| {
        let accent = bar::accent(theme);
        container::Style::default()
            .color(accent)
            .background(accent.scale_alpha(if theme.extended_palette().is_dark {
                0.18
            } else {
                0.12
            }))
            .border(iced::border::rounded(8))
    });
    let mut words = row![];
    let plain = last.split_whitespace().count().saturating_sub(FADE.len());
    if plain > 0 {
        let start = last.split_whitespace().nth(plain).unwrap();
        let offset = start.as_ptr() as usize - last.as_ptr() as usize;
        words = words.push(
            snippet_line(last[..offset].trim_end().to_owned(), titled)
                .wrapping(text::Wrapping::None),
        );
    }
    for (index, (word, alpha)) in fade_words(&last).enumerate().skip(plain) {
        let word = snippet_line(word.to_owned(), titled)
            .wrapping(text::Wrapping::None)
            .style(move |theme| text::Style {
                color: Some(
                    (if titled {
                        bar::ink(theme)
                    } else {
                        bar::title(theme)
                    })
                    .scale_alpha(alpha),
                ),
            });
        if index > 0 {
            words = words.push(space().width(note_width("a a") - note_width("aa")));
        }
        words = words.push(word);
    }
    result
        .push(row![words, chip].spacing(MORE_GAP).align_y(Center))
        .into()
}

fn load_signatures() -> Task<Message> {
    Task::perform(
        spawn(|| {
            let Some(store) = SignatureStore::default_location() else {
                return Vec::new();
            };
            store
                .list()
                .into_iter()
                .filter_map(|signature| {
                    let png = store.read(&signature).ok()?;
                    let bitmap = signature::decode(&png)?;
                    Some(LoadedSignature {
                        handle: ImageHandle::from_bytes(png),
                        bitmap: Arc::new(bitmap),
                        signature,
                    })
                })
                .collect()
        }),
        |result| Message::SignaturesLoaded(result.unwrap_or_default()),
    )
}

#[cfg(test)]
mod note_card_tests {
    use super::*;
    use prev_pdf::geometry::Rect;

    #[test]
    fn sticky_note_row_uses_pdf_color_with_a_coral_fallback() {
        let mut note = Annotation::new("test", Kind::Note, Rect::new(0., 0., 10., 10.));
        note.style.color = Some(SWATCHES[3].0);
        let mut highlight = Annotation::new(
            "highlight",
            Kind::Markup {
                style: TextMarkup::Highlight,
                quads: vec![],
            },
            note.rect,
        );
        highlight.style.color = Some(HIGHLIGHT_COLORS[0].0);
        assert_eq!(note_pin_color(&note), SWATCHES[3].0);
        note.style.color = None;
        assert_eq!(note_pin_color(&note), Rgb::CREAM_CORAL);
        for theme in [Theme::Light, Theme::Dark] {
            assert_eq!(
                note_row_tint(&highlight, &theme),
                to_color(HIGHLIGHT_COLORS[0].0)
            );
        }
    }

    #[test]
    fn collapsed_notes_fit_four_lines_and_taper_the_last_three_words() {
        let width = 192.;
        let chip = 44.;
        let contents = "A complete explanation connects the original observation to the expected result.             The next step is to review the calculations, confirm the units and label the horizontal axis.             Compare each of the values again with the original reading before drawing a conclusion.";
        let (lines, more) = collapsed_note(contents, width, chip, false);
        assert_eq!(lines.len(), 4);
        assert!(more);
        assert!(lines[..3].iter().all(|line| note_width(line) <= width));
        let last = &lines[3];
        assert!(note_width(last) + MORE_GAP + chip <= width);
        let words: Vec<_> = fade_words(last).collect();
        assert!(words.len() >= 3);
        assert_eq!(
            words[words.len() - 3..]
                .iter()
                .map(|(_, alpha)| *alpha)
                .collect::<Vec<_>>(),
            FADE
        );
        assert_eq!(
            fade_words("two words").collect::<Vec<_>>(),
            [("two", 0.48), ("words", 0.28)]
        );
        assert_eq!(
            collapsed_note("One\n  short note", width, chip, false),
            (vec!["One short note".into()], false)
        );
        let (long, overflow) = collapsed_note(&"ñ".repeat(100), width, chip, false);
        assert!(overflow);
        assert_eq!(long[0].chars().count() % 2, 0);
    }

    #[test]
    fn text_run_bar_stays_inside_right_and_top_viewport_edges() {
        let viewport = iced::Size::new(900.0, 700.0);
        let width = text_run_bar_width();
        let (x, y) = text_run_bar_position(720.0, 560.0, 32.0, viewport);
        assert!(x >= TEXT_RUN_BAR_MARGIN);
        assert!(
            x + width <= viewport.width - TEXT_RUN_BAR_MARGIN + 0.01,
            "bar right edge {} exceeds viewport {}",
            x + width,
            viewport.width
        );
        assert!(y < 560.0);

        let (top_x, top_y) = text_run_bar_position(120.0, 12.0, 32.0, viewport);
        assert_eq!(top_x, 120.0);
        assert!(
            top_y >= 12.0 + 32.0,
            "bar near top edge should flip below the field, got {top_y}"
        );
        assert!(top_y + TEXT_RUN_BAR_HEIGHT <= viewport.height);
    }
}
