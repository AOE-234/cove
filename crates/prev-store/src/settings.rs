//! User settings, stored as TOML in `$XDG_CONFIG_HOME/prev.toml`
//! (`prev-dev.toml` for development builds). Settings kept in the older
//! `$XDG_CONFIG_HOME/prev/settings.toml` are read when the new file does
//! not exist yet.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{atomic, paths};

mod favorites;
mod markup;
mod markup_bar;
pub use favorites::{Favorite, FavoriteFont, FavoriteStyle};
use markup::lenient_markup_tools;
pub use markup::{
    CREAM_CORAL, CircleSize, EraserMode, GRADING_RED, HighlightStyle, MarkupTools, RedactFill,
    SUN_YELLOW,
};
use markup_bar::lenient_markup_bar;
pub use markup_bar::{MarkupBar, MarkupItem, ReadingTool};

const LEGACY_FILE_NAME: &str = "settings.toml";
/// The `language` and `input-language` setting that follows the system.
pub const SYSTEM_LANGUAGE: &str = "system";
/// M3's extra large corner, which dialogs use.
pub const DEFAULT_CORNER_RADIUS: f32 = 20.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Settings {
    pub appearance: Appearance,
    #[serde(rename = "open-in-tabs", default = "default_true")]
    pub open_in_tabs: bool,
    /// Where Start opens two or more picked recent files when the person
    /// clicks Open Both (Open 3, …) or presses Return.
    #[serde(
        default,
        skip_serializing_if = "OpenSeveral::is_default",
        deserialize_with = "lenient_open_several"
    )]
    pub open_several: OpenSeveral,
    pub show_recent_previews: bool,
    /// The recent files layout on the Start page.
    #[serde(alias = "start_view", deserialize_with = "lenient_start_view")]
    pub start_view: StartView,
    /// The interface's language, as a tag such as `he` or `pt-BR`, or
    /// `system` to follow the system's language.
    pub language: String,
    /// The language typed into text fields, as a tag, which sets the side
    /// an empty field starts on; or `system` to follow the keyboard layout
    /// in use.
    pub input_language: String,
    /// Build the colors from the system's accent: the Omarchy theme's on
    /// Omarchy, else the desktop's, Windows' or macOS's. Older settings
    /// files call it `omarchy-palette`.
    #[serde(alias = "omarchy-palette", skip_serializing)]
    pub system_accent: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_colors"
    )]
    pub colors: Option<ColorChoice>,
    /// Light-mode surface warmth when `colors` is `Cove` (Warm Cream default or Soft Stone).
    #[serde(default, skip_serializing_if = "CoveTone::is_default")]
    pub cove_tone: CoveTone,
    /// The color picked for the scheme, as "#RRGGBB", used when the system
    /// accent is off or the system has none; prev's blue when unset.
    pub accent_color: Option<String>,
    /// Float the toolbar over the document and hide it while the pointer
    /// is outside the window.
    pub auto_hide_toolbar: bool,
    /// Corner radius of dialogs and floating toolbars, 0 to 32 pixels.
    pub corner_radius: f32,
    /// Interface motion: panels, pages, menus and dialogs. Off, or the
    /// system's reduced motion setting, makes changes happen at once. On in
    /// a new download. A settings file that does not say is an
    /// earlier user's, for whom it has always been off: it stays off.
    #[serde(default)]
    pub animations: bool,
    /// Let programs such as AI agents control prev over its control
    /// channel, through `prev --mcp`.
    pub outside_control: bool,
    /// The agents, by the names they give, that the user allowed to
    /// control prev. Others are asked about on their first connection.
    pub allowed_agents: Vec<String>,
    /// Folder of the signature library.
    #[serde(with = "home_path")]
    pub signatures: PathBuf,
    /// Folder of the version history kept for Revert To.
    #[serde(with = "home_path")]
    pub versions: PathBuf,
    /// File of page bookmarks.
    #[serde(with = "home_path")]
    pub bookmarks: PathBuf,
    /// Keyboard shortcuts replacing the defaults: an action's name, such
    /// as `export`, set to a shortcut such as "Ctrl+E", a list of them, or
    /// an empty list for none; and the same in `linux`, `windows` and
    /// `macos` tables, which apply only on that system. prev reads it; the
    /// Settings dialog does not show it.
    pub keys: toml::Table,
    /// The kinds of tool prev asks the user about before an agent's call
    /// runs.
    pub ask_before: AskBefore,
    /// Models set up before the apps shared them, which prev moves to the
    /// shared file as it starts; kept here only until they are there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub assistant_models: Vec<toml::Table>,
    /// The id of the model the panel uses, of those in the file the
    /// apps share.
    pub assistant_model: Option<String>,
    #[serde(default)]
    pub assistant_mode: AssistantMode,
    /// Mac application activated by the reading bar.
    pub reading_assistant_app: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub share_apps: Vec<PathBuf>,
    /// Ordered share menu item keys ("airdrop", "mail", "app:/Applications/...").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub share_order: Vec<String>,
    /// Hidden share menu item keys switched off in Customize Share Menu.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub share_hidden: Vec<String>,
    /// Shared list of up to 8 recently picked custom colors ("#RRGGBB"), newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_colors: Vec<String>,
    /// Per-palette custom color slot ("pen", "highlight", "note", "line", "text", "accent").
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom_swatches: std::collections::BTreeMap<String, String>,
    /// Per-palette swatch overrides (palette -> slot index string -> "#RRGGBB").
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub palette_overrides:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// Tools on the PDF reading bar, by name, in order. Unknown names are skipped.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_reading_bar"
    )]
    pub reading_bar: Option<ReadingBar>,
    /// Tools on the wide full-screen PDF reading bar, by zone and name.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_full_screen_bar"
    )]
    pub reading_bar_full_screen: Option<FullScreenBar>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_markup_tools"
    )]
    pub markup_tools: Option<MarkupTools>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_markup_bar"
    )]
    pub markup_bar: Option<MarkupBar>,
    /// A named tool snapshot can appear in more than one toolbar layout.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "favorites::lenient_favorites"
    )]
    pub toolbar_favorites: Vec<Favorite>,
    /// Markdown body size in whole points. Invalid values use the default.
    #[serde(deserialize_with = "lenient_markdown_size")]
    pub markdown_text_size: u8,
    /// Read Markdown across the full page width.
    #[serde(deserialize_with = "lenient_markdown_width")]
    pub markdown_full_width: bool,
    /// Automatically recognize text in scanned PDF pages using on-device OCR.
    #[serde(default = "default_true")]
    pub live_text_ocr: bool,
    /// Show a compact quick-actions pill beside selected text in PDFs and Markdown.
    #[serde(default = "default_true")]
    pub selection_pill: bool,
    /// Ask before moving files to the Trash from Cove (File > Move to
    /// Trash, ⌘⌫, the Start screen's menu). The warning's "Don't ask
    /// again" turns it off.
    #[serde(default = "default_true")]
    pub ask_before_trash: bool,
    /// Laser pointer color (RGB). Reading-side pointing only; never changes PDFs.
    #[serde(
        default = "default_laser_color",
        deserialize_with = "deserialize_laser_color"
    )]
    pub laser_color: [u8; 3],
    /// Whether the laser pointer draws a fading trail (true) or a dot only (false).
    #[serde(default = "default_true")]
    pub laser_tail: bool,
    #[serde(default = "default_true")]
    pub laser_gravity: bool,
    #[serde(default)]
    pub scroll_speed: ScrollSpeed,
    #[serde(default)]
    pub linked_scroll_mode: LinkedScrollMode,
    /// How long the laser pointer trail lingers before fading out completely.
    #[serde(default)]
    pub laser_trail_duration: LaserTrailDuration,
    /// Laser pointer size (scales dot radius, wake width, and trail width).
    #[serde(default)]
    pub laser_size: LaserSize,
    /// Preferred Split View layout across PDF, Markdown, Photo, and SVG
    /// (`vertical` = side by side, `horizontal` = top and bottom).
    #[serde(default, skip_serializing_if = "SplitOrientation::is_default")]
    pub split_orientation: SplitOrientation,
    #[serde(default)]
    pub edge_split_delay: EdgeSplitDelay,
    /// The space beside PDF pages when they fit, including manual zoom.
    #[serde(default, skip_serializing_if = "WidthMargins::is_default")]
    pub width_margins: WidthMargins,
    /// The paper a PDF or Markdown file starts on when it opens.
    #[serde(
        default,
        skip_serializing_if = "DefaultPaper::is_default",
        deserialize_with = "lenient_default_paper"
    )]
    pub default_paper: DefaultPaper,
    /// How a PDF with no remembered place, its own or its folder's, first
    /// lays out its pages.
    #[serde(
        default,
        skip_serializing_if = "PdfLayout::is_default",
        deserialize_with = "lenient_pdf_layout"
    )]
    pub pdf_layout: PdfLayout,
}

/// Settings → Reading's Default Paper.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DefaultPaper {
    #[default]
    Original,
    Night,
    Hearth,
}

impl DefaultPaper {
    fn is_default(&self) -> bool {
        *self == Self::Original
    }
}

fn lenient_default_paper<'de, D: serde::Deserializer<'de>>(d: D) -> Result<DefaultPaper, D::Error> {
    Ok(match toml::Value::deserialize(d)?.as_str() {
        Some("night") => DefaultPaper::Night,
        Some("hearth") => DefaultPaper::Hearth,
        _ => DefaultPaper::Original,
    })
}

/// Settings → Reading's PDF Page Layout.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PdfLayout {
    #[default]
    OnePage,
    TwoPages,
}

impl PdfLayout {
    fn is_default(&self) -> bool {
        *self == Self::OnePage
    }
}

fn lenient_pdf_layout<'de, D: serde::Deserializer<'de>>(d: D) -> Result<PdfLayout, D::Error> {
    Ok(match toml::Value::deserialize(d)?.as_str() {
        Some("two-pages") => PdfLayout::TwoPages,
        _ => PdfLayout::OnePage,
    })
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EdgeSplitDelay {
    #[default]
    BriefHold,
    Instant,
    Off,
}

impl EdgeSplitDelay {
    /// No timer or target when disabled. A zero timer means instant split.
    pub fn duration(self) -> Option<std::time::Duration> {
        match self {
            Self::BriefHold => Some(std::time::Duration::from_millis(380)),
            Self::Instant => Some(std::time::Duration::ZERO),
            Self::Off => None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LinkedScrollMode {
    #[default]
    EqualDistance,
    MatchPagePosition,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScrollSpeed {
    Slow,
    #[default]
    Normal,
    Fast,
}

impl ScrollSpeed {
    pub fn multiplier(self) -> f32 {
        match self {
            Self::Slow => 0.65,
            Self::Normal => 1.,
            Self::Fast => 1.5,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidthMargins {
    Edge,
    Small,
    /// The default since the page-fill scale (95%).
    #[default]
    Medium,
    Wide,
    ExtraWide,
}

impl WidthMargins {
    fn is_default(&self) -> bool {
        *self == Self::Medium
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SplitOrientation {
    #[default]
    Vertical,
    Horizontal,
}

impl SplitOrientation {
    fn is_default(&self) -> bool {
        *self == Self::Vertical
    }

    pub const fn toggled(self) -> Self {
        match self {
            Self::Vertical => Self::Horizontal,
            Self::Horizontal => Self::Vertical,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaserTrailDuration {
    Short,
    #[default]
    Medium,
    Long,
}

impl LaserTrailDuration {
    pub const ALL: [Self; 3] = [Self::Short, Self::Medium, Self::Long];

    pub const fn millis(self) -> u64 {
        match self {
            Self::Short => 700,
            Self::Medium => 1500,
            Self::Long => 3000,
        }
    }

    pub const fn duration(self) -> std::time::Duration {
        std::time::Duration::from_millis(self.millis())
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaserSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl LaserSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    /// Visual scale multiplier relative to the default Medium laser (`6.0 pt` dot radius).
    pub const fn scale(self) -> f32 {
        match self {
            Self::Small => 0.75,
            Self::Medium => 1.0,
            Self::Large => 1.4,
        }
    }

    pub const fn dot_radius(self) -> f32 {
        6.0 * self.scale()
    }
}

/// Where several recent files picked on Start open together.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OpenSeveral {
    #[default]
    Tabs,
    /// Side by side in one window; only for exactly two files.
    SplitView,
    SeparateWindows,
}

impl OpenSeveral {
    fn is_default(&self) -> bool {
        *self == Self::Tabs
    }
}

fn lenient_open_several<'de, D: serde::Deserializer<'de>>(d: D) -> Result<OpenSeveral, D::Error> {
    Ok(match toml::Value::deserialize(d)?.as_str() {
        Some("split-view") => OpenSeveral::SplitView,
        Some("separate-windows") => OpenSeveral::SeparateWindows,
        _ => OpenSeveral::Tabs,
    })
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartView {
    #[default]
    Grid,
    List,
}

fn lenient_start_view<'de, D: serde::Deserializer<'de>>(d: D) -> Result<StartView, D::Error> {
    Ok(match toml::Value::deserialize(d)?.as_str() {
        Some("list") => StartView::List,
        _ => StartView::Grid,
    })
}

fn lenient_markdown_size<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    Ok(toml::Value::deserialize(d)?
        .as_integer()
        .filter(|n| (10..=40).contains(n))
        .map_or(16, |n| n as u8))
}

fn lenient_markdown_width<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(toml::Value::deserialize(d)?.as_bool().unwrap_or(false))
}

fn default_true() -> bool {
    true
}

const LEGACY_LASER_RED: [u8; 3] = [0xFF, 0x2D, 0x20];
const NOTABILITY_LASER_RED: [u8; 3] = [0xEA, 0x33, 0x23];

fn default_laser_color() -> [u8; 3] {
    NOTABILITY_LASER_RED
}

fn deserialize_laser_color<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[u8; 3], D::Error> {
    let rgb = <[u8; 3]>::deserialize(d)?;
    Ok(if rgb == LEGACY_LASER_RED {
        NOTABILITY_LASER_RED
    } else {
        rgb
    })
}

impl Default for Settings {
    fn default() -> Self {
        let locations = paths::Locations::defaults().unwrap_or(paths::Locations {
            signatures: PathBuf::from("signatures"),
            versions: PathBuf::from("versions"),
            bookmarks: PathBuf::from("bookmarks.toml"),
            note_folders: PathBuf::from("note-folders.toml"),
        });
        Self {
            appearance: Appearance::System,
            open_in_tabs: true,
            open_several: OpenSeveral::default(),
            show_recent_previews: true,
            start_view: StartView::Grid,
            language: SYSTEM_LANGUAGE.to_owned(),
            input_language: SYSTEM_LANGUAGE.to_owned(),
            system_accent: true,
            colors: None,
            cove_tone: CoveTone::default(),
            accent_color: None,
            auto_hide_toolbar: false,
            corner_radius: DEFAULT_CORNER_RADIUS,
            animations: true,
            outside_control: true,
            allowed_agents: Vec::new(),
            signatures: locations.signatures,
            versions: locations.versions,
            bookmarks: locations.bookmarks,
            keys: toml::Table::new(),
            ask_before: AskBefore::default(),
            assistant_models: Vec::new(),
            assistant_model: None,
            assistant_mode: AssistantMode::default(),
            reading_assistant_app: None,
            share_apps: Vec::new(),
            share_order: Vec::new(),
            share_hidden: Vec::new(),
            recent_colors: Vec::new(),
            custom_swatches: std::collections::BTreeMap::new(),
            palette_overrides: std::collections::BTreeMap::new(),
            reading_bar: None,
            reading_bar_full_screen: None,
            markup_tools: None,
            markup_bar: None,
            toolbar_favorites: Vec::new(),
            markdown_text_size: 16,
            markdown_full_width: false,
            live_text_ocr: true,
            selection_pill: true,
            ask_before_trash: true,
            laser_color: default_laser_color(),
            laser_tail: true,
            laser_gravity: true,
            scroll_speed: ScrollSpeed::Normal,
            linked_scroll_mode: LinkedScrollMode::EqualDistance,
            laser_trail_duration: LaserTrailDuration::default(),
            laser_size: LaserSize::default(),
            split_orientation: SplitOrientation::default(),
            edge_split_delay: EdgeSplitDelay::default(),
            width_margins: WidthMargins::default(),
            default_paper: DefaultPaper::default(),
            pdf_layout: PdfLayout::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AssistantMode {
    #[default]
    ExternalApp,
    SidePanel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColorChoice {
    Cove,
    System,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CoveTone {
    #[default]
    WarmCream,
    SoftStone,
}

impl CoveTone {
    fn is_default(&self) -> bool {
        *self == Self::WarmCream
    }
}

impl Settings {
    pub fn color_choice(&self) -> ColorChoice {
        self.colors
            .unwrap_or(if self.accent_color.is_some() && !self.system_accent {
                ColorChoice::Custom
            } else {
                ColorChoice::Cove
            })
    }

    pub fn set_color_choice(&mut self, choice: ColorChoice) {
        self.colors = Some(choice);
        self.system_accent = choice == ColorChoice::System;
    }

    pub fn uses_assistant_panel(&self) -> bool {
        self.assistant_mode == AssistantMode::SidePanel
    }
}

/// The PDF reading bar's arrangement. An absent table means standard.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ReadingBar {
    pub left: Vec<String>,
    pub right: Vec<String>,
}

/// The wide full-screen PDF reading bar's arrangement. An absent table means standard.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct FullScreenBar {
    pub left: Vec<String>,
    pub middle: Vec<String>,
    pub right: Vec<String>,
}

fn lenient_colors<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ColorChoice>, D::Error> {
    let value = Option::<toml::Value>::deserialize(deserializer)?;
    Ok(match value.as_ref().and_then(toml::Value::as_str) {
        Some("cove") => Some(ColorChoice::Cove),
        Some("system") => Some(ColorChoice::System),
        Some("custom") => Some(ColorChoice::Custom),
        _ => None,
    })
}

fn lenient_reading_bar<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ReadingBar>, D::Error> {
    let value = Option::<toml::Value>::deserialize(deserializer)?;
    let Some(toml::Value::Table(table)) = value else {
        return Ok(None);
    };
    let (left, right) = (
        table.get("left").and_then(toml::Value::as_array),
        table.get("right").and_then(toml::Value::as_array),
    );
    let names = |values: Option<&Vec<toml::Value>>| {
        values
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    Ok((left.is_some() || right.is_some()).then(|| ReadingBar {
        left: names(left),
        right: names(right),
    }))
}

fn lenient_full_screen_bar<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<FullScreenBar>, D::Error> {
    let value = Option::<toml::Value>::deserialize(deserializer)?;
    let Some(toml::Value::Table(table)) = value else {
        return Ok(None);
    };
    let (left, middle, right) = (
        table.get("left").and_then(toml::Value::as_array),
        table.get("middle").and_then(toml::Value::as_array),
        table.get("right").and_then(toml::Value::as_array),
    );
    let names = |values: Option<&Vec<toml::Value>>| {
        values
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    Ok(
        (left.is_some() || middle.is_some() || right.is_some()).then(|| FullScreenBar {
            left: names(left),
            middle: names(middle),
            right: names(right),
        }),
    )
}

/// Whether prev asks before an agent's tool of each kind runs. Signing,
/// applying redactions and printing ask at first, as Undo cannot take
/// them back; printing asks for the assistant too, as paper is spent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct AskBefore {
    pub reading: bool,
    pub viewing: bool,
    pub marking_up: bool,
    pub editing: bool,
    pub signing: bool,
    pub redacting: bool,
    pub exporting: bool,
    pub printing: bool,
}

impl AskBefore {
    /// Asking before nothing: for the assistant, which acts on what the
    /// user asks it.
    pub fn never() -> Self {
        Self {
            reading: false,
            viewing: false,
            marking_up: false,
            editing: false,
            signing: false,
            redacting: false,
            exporting: false,
            printing: false,
        }
    }
}

impl Default for AskBefore {
    fn default() -> Self {
        Self {
            reading: false,
            viewing: false,
            marking_up: false,
            editing: false,
            signing: true,
            redacting: true,
            exporting: false,
            printing: true,
        }
    }
}

impl Settings {
    /// The chosen language's tag, or `None` to follow the system.
    pub fn chosen_language(&self) -> Option<&str> {
        let tag = self.language.trim();
        (!tag.is_empty() && tag != SYSTEM_LANGUAGE).then_some(tag)
    }

    /// The chosen input language's tag, or `None` to follow the keyboard
    /// layout.
    pub fn chosen_input_language(&self) -> Option<&str> {
        let tag = self.input_language.trim();
        (!tag.is_empty() && tag != SYSTEM_LANGUAGE).then_some(tag)
    }

    /// Where the stores keep their files.
    pub fn locations(&self) -> paths::Locations {
        paths::Locations {
            signatures: self.signatures.clone(),
            versions: self.versions.clone(),
            bookmarks: self.bookmarks.clone(),
            note_folders: self.bookmarks.with_file_name("note-folders.toml"),
        }
    }
}

/// Paths written with `~` for the home folder, and read back expanded.
mod home_path {
    use std::path::PathBuf;

    use serde::{Deserialize, Deserializer, Serializer};

    use crate::paths;

    pub fn serialize<S: Serializer>(
        path: &std::path::Path,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&paths::abbreviate_home(path).to_string_lossy())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(paths::expand_home(&PathBuf::from(text)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug)]
pub enum LoadError {
    Io(io::Error),
    Parse(toml::de::Error),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "cannot read settings: {error}"),
            Self::Parse(error) => write!(formatter, "invalid settings: {error}"),
        }
    }
}

impl std::error::Error for LoadError {}

pub fn default_path() -> Option<PathBuf> {
    paths::config_file()
}

/// Where settings were kept before `default_path`.
pub fn legacy_path() -> Option<PathBuf> {
    paths::config_dir().map(|dir| dir.join(LEGACY_FILE_NAME))
}

impl Settings {
    /// Loads `path`, or when it does not exist yet, `legacy`, then writes
    /// `path` so it lists every setting, the storage paths included.
    pub fn load_or_create(path: &Path, legacy: Option<&Path>) -> Result<Self, LoadError> {
        if path.exists() {
            let mut settings = Self::load_from(path)?;
            // Every setting shows in the file, so a file missing some, such
            // as one from before a setting existed, gets them. This also
            // pins the storage paths once.
            let text = std::fs::read_to_string(path).map_err(LoadError::Io)?;
            let present = toml::from_str::<toml::Table>(&text).map_err(LoadError::Parse)?;
            if !present.contains_key("show-recent-previews") {
                settings.import_preview_choice(path);
            }
            let all = toml::Table::try_from(&settings)
                .map_err(|error| LoadError::Io(io::Error::other(error)))?;
            if all.keys().any(|key| !present.contains_key(key)) {
                settings.save_to(path).map_err(LoadError::Io)?;
            }
            return Ok(settings);
        }
        let mut settings = match legacy {
            Some(legacy) => Self::load_from(legacy)?,
            None => Self::default(),
        };
        settings.import_preview_choice(path);
        settings.save_to(path).map_err(LoadError::Io)?;
        Ok(settings)
    }

    // The old Mac preference was a tiny regular file beside the settings.
    // Once saved, the TOML value wins even if that file is still present.
    fn import_preview_choice(&mut self, path: &Path) {
        let switch = path.with_file_name("recent-previews");
        self.show_recent_previews = match paths::read_regular(&switch, 16) {
            Ok(bytes) => std::str::from_utf8(&bytes).is_ok_and(|s| s.trim() == "on"),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(_) => false,
        };
    }

    /// A missing file yields the defaults.
    pub fn load_from(path: &Path) -> Result<Self, LoadError> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let mut settings: Self = toml::from_str(&text).map_err(LoadError::Parse)?;
                if let Some(choice) = settings.colors {
                    settings.set_color_choice(choice);
                }
                Ok(settings)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(LoadError::Io(error)),
        }
    }

    /// Only apply top-level choices changed by this instance. The last
    /// successful local snapshot is the baseline, not an older disk copy.
    pub fn save_changes(path: &Path, before: &Self, after: &Self) -> io::Result<()> {
        let _guard = crate::catalog_lock(path)?;
        let readable = |bytes| {
            let text = String::from_utf8(bytes).ok()?;
            toml::from_str::<Self>(&text).ok()?;
            toml::from_str::<toml::Table>(&text).ok()
        };
        let current = match std::fs::read(path) {
            Ok(bytes) => readable(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        // A missing or damaged file has no other copy's choices to keep.
        let Some(mut current) = current else {
            return after.save_to(path);
        };
        let old = toml::Table::try_from(before).map_err(io::Error::other)?;
        let new = toml::Table::try_from(after).map_err(io::Error::other)?;
        for key in old.keys().filter(|k| !new.contains_key(*k)) {
            current.remove(key);
        }
        current.extend(new.into_iter().filter(|(k, v)| old.get(k) != Some(v)));
        let merged: Self = current.try_into().map_err(io::Error::other)?;
        merged.save_to(path)
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        // Before anything is made, even the folder.
        paths::refuse_real_folder_in_tests(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Migrate a legacy custom seed before omitting the old switch.
        let migrated;
        let settings = if self.colors.is_none() && !self.system_accent {
            let mut copy = self.clone();
            copy.set_color_choice(self.color_choice());
            migrated = copy;
            &migrated
        } else {
            self
        };
        let text = toml::to_string(settings).map_err(io::Error::other)?;
        atomic::write(path, text.as_bytes())
    }
}

#[cfg(test)]
mod color_tests;
#[cfg(test)]
mod markdown_preferences;
#[cfg(test)]
mod reading_bar_tests;
#[cfg(test)]
mod tests;

#[test]
fn another_copy_changing_the_pill_keeps_the_laser_choice() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let base = Settings::default();
    base.save_to(&path).unwrap();
    let mut a = base.clone();
    a.laser_gravity = !base.laser_gravity;
    let mut b = base.clone();
    b.selection_pill = !base.selection_pill;
    Settings::save_changes(&path, &base, &a).unwrap();
    Settings::save_changes(&path, &base, &b).unwrap();
    let read = Settings::load_from(&path).unwrap();
    assert_eq!(
        (read.laser_gravity, read.selection_pill),
        (a.laser_gravity, b.selection_pill)
    );
}

/// Nothing in a missing or damaged file can be merged, so every choice in use
/// replaces it, not only the one just changed.
#[test]
fn a_damaged_settings_file_can_be_saved_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let mut before = Settings::default();
    before.laser_gravity = !before.laser_gravity;
    let mut after = before.clone();
    after.selection_pill = !before.selection_pill;
    Settings::save_changes(&path, &before, &after).unwrap();
    assert_eq!(Settings::load_from(&path).unwrap(), after);
    for damaged in [
        &b"selection_pill = ["[..],
        b"selection-pill = 5",
        b"\xff\xfe",
    ] {
        std::fs::write(&path, damaged).unwrap();
        Settings::save_changes(&path, &before, &after).unwrap();
        assert_eq!(Settings::load_from(&path).unwrap(), after);
    }
}
