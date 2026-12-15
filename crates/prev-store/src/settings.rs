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
    /// How see-through floating toolbars are, in percent, 0 to 90.
    pub overlay_transparency: f32,
    /// Interface motion: panels, pages, menus and dialogs. Off, or the
    /// system's reduced motion setting, makes changes happen at once. On in
    /// a new download (wish 272). A settings file that does not say is an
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
    #[default]
    Small,
    Wide,
    ExtraWide,
}

impl WidthMargins {
    fn is_default(&self) -> bool {
        *self == Self::Small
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
            start_view: StartView::Grid,
            language: SYSTEM_LANGUAGE.to_owned(),
            input_language: SYSTEM_LANGUAGE.to_owned(),
            system_accent: true,
            colors: None,
            cove_tone: CoveTone::default(),
            accent_color: None,
            auto_hide_toolbar: false,
            corner_radius: DEFAULT_CORNER_RADIUS,
            overlay_transparency: 25.0,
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
        !cfg!(target_os = "macos") || self.assistant_mode == AssistantMode::SidePanel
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
            let settings = Self::load_from(path)?;
            // Every setting shows in the file, so a file missing some, such
            // as one from before a setting existed, gets them. This also
            // pins the storage paths once.
            let text = std::fs::read_to_string(path).map_err(LoadError::Io)?;
            let present = toml::from_str::<toml::Table>(&text).map_err(LoadError::Parse)?;
            let all = toml::Table::try_from(&settings)
                .map_err(|error| LoadError::Io(io::Error::other(error)))?;
            if all.keys().any(|key| !present.contains_key(key)) {
                settings.save_to(path).map_err(LoadError::Io)?;
            }
            return Ok(settings);
        }
        let settings = match legacy {
            Some(legacy) => Self::load_from(legacy)?,
            None => Self::default(),
        };
        settings.save_to(path).map_err(LoadError::Io)?;
        Ok(settings)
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
mod tests {
    use super::*;

    #[test]
    fn start_view_defaults_to_grid_and_persists_list() {
        assert_eq!(
            toml::from_str::<Settings>("").unwrap().start_view,
            StartView::Grid
        );
        for value in ["\"gallery\"", "3", "{ mode = \"list\" }"] {
            let settings = toml::from_str::<Settings>(&format!("start-view = {value}")).unwrap();
            assert_eq!(settings.start_view, StartView::Grid);
        }
        let settings = Settings {
            start_view: StartView::List,
            ..Settings::default()
        };
        let text = toml::to_string(&settings).unwrap();
        assert!(text.contains("start-view = \"list\""));
        assert_eq!(
            toml::from_str::<Settings>(&text).unwrap().start_view,
            StartView::List
        );
    }

    #[test]
    fn assistant_mode_defaults_for_existing_settings_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            r#"
reading-assistant-app = "/Applications/Claude.app"
assistant-model = "saved-model"
"#,
        )
        .unwrap();
        let mut settings = Settings::load_from(&path).unwrap();
        assert_eq!(settings.assistant_mode, AssistantMode::ExternalApp);
        for (mode, value) in [
            (AssistantMode::SidePanel, "side-panel"),
            (AssistantMode::ExternalApp, "external-app"),
        ] {
            settings.assistant_mode = mode;
            settings.save_to(&path).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.contains(&format!("assistant-mode = {value:?}")));
            let read = Settings::load_from(&path).unwrap();
            assert_eq!(read.assistant_mode, mode);
            assert_eq!(
                read.reading_assistant_app.as_deref(),
                Some(Path::new("/Applications/Claude.app"))
            );
            assert_eq!(read.assistant_model.as_deref(), Some("saved-model"));
        }
    }

    #[test]
    fn choosing_pdf_margins_round_trips_without_changing_other_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, "open-in-tabs = false\n").unwrap();
        let mut settings = Settings::load_from(&path).unwrap();
        assert_eq!(settings.width_margins, WidthMargins::Small);
        for choice in [
            WidthMargins::Edge,
            WidthMargins::Wide,
            WidthMargins::ExtraWide,
            WidthMargins::Small,
        ] {
            settings.width_margins = choice;
            settings.save_to(&path).unwrap();
            let read = Settings::load_from(&path).unwrap();
            assert_eq!(read.width_margins, choice);
            assert!(!read.open_in_tabs);
        }
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = Settings::load_from(&dir.path().join("settings.toml")).unwrap();
        assert_eq!(loaded, Settings::default());
    }

    #[test]
    fn models_from_before_sharing_are_read_until_moved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prev.toml");
        let text = "assistant-model = \"ollama-a\"\n\n[[assistant-models]]\nid = \"ollama-a\"\nprovider = \"ollama\"\nmodel = \"a\"\n";
        std::fs::write(&path, text).unwrap();
        let mut loaded = Settings::load_or_create(&path, None).unwrap();
        assert_eq!(loaded.assistant_models.len(), 1);
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("[[assistant-models]]")
        );
        loaded.assistant_models.clear();
        loaded.save_to(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("assistant-models"));
        assert!(saved.contains("assistant-model = \"ollama-a\""));
    }

    #[test]
    fn asking_before_the_trash_is_on_by_default_and_turning_it_off_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        // A settings file from before the setting existed keeps asking.
        std::fs::write(&path, "appearance = \"dark\"\n").unwrap();
        assert!(Settings::load_from(&path).unwrap().ask_before_trash);
        assert!(Settings::default().ask_before_trash);
        let settings = Settings {
            ask_before_trash: false,
            ..Settings::default()
        };
        settings.save_to(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("ask-before-trash = false"), "{text}");
        assert!(!Settings::load_from(&path).unwrap().ask_before_trash);
    }

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("settings.toml");
        let settings = Settings {
            appearance: Appearance::Dark,
            system_accent: false,
            colors: Some(ColorChoice::Cove),
            auto_hide_toolbar: true,
            signatures: PathBuf::from("/srv/signatures"),
            allowed_agents: vec!["claude-code".to_owned()],
            assistant_model: Some("ollama-qwen3.8".to_owned()),
            ..Settings::default()
        };
        settings.save_to(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("appearance = \"dark\""), "{text}");
        assert!(!text.contains("system-accent ="), "{text}");
        assert!(text.contains("auto-hide-toolbar = true"), "{text}");
        assert!(text.contains("corner-radius = 20"), "{text}");
        assert!(text.contains("animations = true"), "{text}");
        assert!(text.contains("outside-control = true"), "{text}");
        assert!(text.contains("[ask-before]"), "{text}");
        assert!(text.contains("signing = true"), "{text}");
        assert!(!text.contains("[[assistant-models]]"), "{text}");
        assert_eq!(Settings::load_from(&path).unwrap(), settings);
        assert!(
            text.contains("allowed-agents = [\"claude-code\"]"),
            "{text}"
        );
        assert!(text.contains("overlay-transparency = 25"), "{text}");
        assert!(text.contains("signatures = \"/srv/signatures\""), "{text}");
        assert!(text.contains("versions = "), "{text}");
        assert!(text.contains("bookmarks = "), "{text}");
        assert_eq!(Settings::load_from(&path).unwrap(), settings);
    }

    #[test]
    fn printing_asks_in_settings_saved_before_it_could() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prev.toml");
        std::fs::write(&path, "[ask-before]\nsigning = false\nexporting = true\n").unwrap();
        let ask = Settings::load_from(&path).unwrap().ask_before;
        assert!(!ask.signing && ask.exporting && ask.printing);
    }

    /// Wish 272: only a download with no settings file yet starts with
    /// Animations on, and the file it writes says so.
    #[test]
    fn a_new_download_starts_with_animations_on_and_keeps_the_choice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prev.toml");
        let no_legacy = dir.path().join("prev").join("settings.toml");
        assert!(!path.exists() && !no_legacy.exists());
        let mut settings = Settings::load_or_create(&path, Some(&no_legacy)).unwrap();
        assert!(settings.animations);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("animations = true"), "{text}");
        // The next start reads that file, and turning it off is kept.
        settings = Settings::load_or_create(&path, Some(&no_legacy)).unwrap();
        assert!(settings.animations);
        settings.animations = false;
        settings.save_to(&path).unwrap();
        for _ in 0..2 {
            let again = Settings::load_or_create(&path, Some(&no_legacy)).unwrap();
            assert!(!again.animations);
        }
    }

    /// Wish 272: whoever has a settings file already keeps what they had.
    /// Saved off stays off, saved on stays on, and a file that does not say
    /// (or the older file it was moved from) stays off, then and on every
    /// later start.
    #[test]
    fn an_upgrade_never_turns_animations_on() {
        for (text, expected) in [
            ("", false),
            ("appearance = \"dark\"\n", false),
            ("appearance = \"dark\"\nanimations = false\n", false),
            ("animations = true\n", true),
        ] {
            for legacy in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("prev.toml");
                let old = dir.path().join("settings.toml");
                std::fs::write(if legacy { &old } else { &path }, text).unwrap();
                for start in 1..=3 {
                    let settings = Settings::load_or_create(&path, Some(&old)).unwrap();
                    assert_eq!(
                        settings.animations, expected,
                        "{text:?} legacy={legacy}, start {start}"
                    );
                }
                let saved = std::fs::read_to_string(&path).unwrap();
                assert!(
                    saved.contains(&format!("animations = {expected}")),
                    "{saved}"
                );
            }
        }
    }

    #[test]
    fn keys_are_kept_when_saving() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prev.toml");
        std::fs::write(
            &path,
            "animations = false\n\n[keys]\nexport = \"Ctrl+E\"\nfind-next = [\"Ctrl+G\", \"F3\"]\n\n[keys.macos]\nexport = \"Cmd+Shift+E\"\n",
        )
        .unwrap();
        let settings = Settings::load_or_create(&path, None).unwrap();
        assert_eq!(settings.keys["export"].as_str(), Some("Ctrl+E"));
        assert!(!settings.animations);
        settings.save_to(&path).unwrap();
        let again = Settings::load_from(&path).unwrap();
        assert_eq!(again.keys, settings.keys);
        assert_eq!(again.keys["macos"]["export"].as_str(), Some("Cmd+Shift+E"));
    }

    #[test]
    fn paths_under_home_use_a_tilde() {
        let home = crate::paths::home().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prev.toml");
        let versions = home.join("Archive").join("versions");
        let settings = Settings {
            versions: versions.clone(),
            ..Settings::default()
        };
        settings.save_to(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        // Written from the tilde, with the system's own separators.
        let table: toml::Table = toml::from_str(&text).unwrap();
        let written = Path::new("~").join("Archive").join("versions");
        assert_eq!(table["versions"].as_str(), written.to_str(), "{text}");
        assert_eq!(Settings::load_from(&path).unwrap().versions, versions);
    }

    #[test]
    fn a_new_file_takes_over_the_legacy_one_and_lists_everything() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("prev").join("settings.toml");
        std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        std::fs::write(&legacy, "appearance = \"dark\"\n").unwrap();
        let path = dir.path().join("prev.toml");
        let loaded = Settings::load_or_create(&path, Some(&legacy)).unwrap();
        assert_eq!(loaded.appearance, Appearance::Dark);
        let text = std::fs::read_to_string(&path).unwrap();
        for key in ["appearance", "signatures", "versions", "bookmarks"] {
            assert!(text.contains(key), "{key} missing from {text}");
        }
        // A file without the storage paths gets them, keeping the rest.
        std::fs::write(&path, "appearance = \"dark\"\n").unwrap();
        Settings::load_or_create(&path, None).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("appearance = \"dark\"") && text.contains("versions"),
            "{text}"
        );
        // Once it exists, the new file wins.
        std::fs::write(&legacy, "appearance = \"light\"\n").unwrap();
        let again = Settings::load_or_create(&path, Some(&legacy)).unwrap();
        assert_eq!(again.appearance, Appearance::Dark);
    }

    #[test]
    fn partial_and_unknown_keys_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, "appearance = \"light\"\nfuture-option = 3\n").unwrap();
        let loaded = Settings::load_from(&path).unwrap();
        assert_eq!(loaded.appearance, Appearance::Light);
        assert!(loaded.system_accent);
        assert!(!loaded.auto_hide_toolbar);
    }

    #[test]
    fn accent_color_round_trips_and_may_be_absent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        Settings::default().save_to(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("accent-color"), "{text}");
        let settings = Settings {
            accent_color: Some("#E53935".into()),
            ..Settings::default()
        };
        settings.save_to(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("accent-color = \"#E53935\""), "{text}");
        assert_eq!(Settings::load_from(&path).unwrap(), settings);
    }

    #[test]
    fn omarchy_palette_is_read_as_system_accent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, "omarchy-palette = false\n").unwrap();
        assert!(!Settings::load_from(&path).unwrap().system_accent);
    }

    #[test]
    fn invalid_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, "appearance = \"sepia\"\n").unwrap();
        assert!(matches!(
            Settings::load_from(&path),
            Err(LoadError::Parse(_))
        ));
    }

    #[test]
    fn language_follows_the_system_unless_chosen() {
        let mut settings = Settings::default();
        assert_eq!(settings.language, SYSTEM_LANGUAGE);
        assert_eq!(settings.chosen_language(), None);
        settings.language = "he".into();
        assert_eq!(settings.chosen_language(), Some("he"));
        settings.language = String::new();
        assert_eq!(settings.chosen_language(), None);
        let text = toml::to_string(&Settings::default()).unwrap();
        assert!(text.contains("language = \"system\""), "{text}");
    }

    #[test]
    fn input_language_follows_the_keyboard_unless_chosen() {
        let mut settings = Settings::default();
        assert_eq!(settings.chosen_input_language(), None);
        settings.input_language = "ar".into();
        assert_eq!(settings.chosen_input_language(), Some("ar"));
        let text = toml::to_string(&Settings::default()).unwrap();
        assert!(text.contains("input-language = \"system\""), "{text}");
    }
}

#[cfg(test)]
mod reading_bar_tests {
    use super::*;

    #[test]
    fn existing_settings_file_loads_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prev-dev.toml");
        // Include every field written by the previous settings schema.
        Settings::default().save_to(&path).unwrap();
        let mut before = b"# Keep this comment and the file bytes\n".to_vec();
        before.extend(std::fs::read(&path).unwrap());
        std::fs::write(&path, &before).unwrap();
        assert_eq!(
            Settings::load_or_create(&path, None).unwrap().reading_bar,
            None
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn damaged_reading_bar_never_fails_loading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("testing.toml");
        for (value, expected) in [
            ("reading-bar = 3", None),
            ("reading-bar = \"x\"", None),
            ("[reading-bar]\nleft = 5", None),
            (
                "[reading-bar]\nleft = 5\nright = [\"share\", 7, \"nonsense\", \"more\", \"share\"]",
                Some(ReadingBar {
                    left: vec![],
                    right: ["share", "nonsense", "more", "share"]
                        .map(str::to_owned)
                        .to_vec(),
                }),
            ),
        ] {
            std::fs::write(&path, format!("appearance = \"dark\"\n{value}")).unwrap();
            let settings = Settings::load_or_create(&path, None).unwrap();
            assert_eq!(settings.appearance, Appearance::Dark);
            assert_eq!(settings.reading_bar, expected);
        }
    }

    #[test]
    fn custom_layout_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("testing.toml");
        let custom = Settings {
            reading_bar: Some(ReadingBar {
                left: vec!["forward".into(), "back".into()],
                right: vec!["bookmark".into(), "fit-width".into()],
            }),
            ..Settings::default()
        };
        custom.save_to(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[reading-bar]"));
        assert_eq!(Settings::load_or_create(&path, None).unwrap(), custom);
    }

    #[test]
    fn standard_layout_writes_no_key() {
        let text = toml::to_string(&Settings::default()).unwrap();
        assert!(!text.contains("reading-bar"));
    }
}

#[cfg(test)]
mod color_tests {
    use super::*;

    #[test]
    fn color_choice_migrates_without_writing_the_old_switch() {
        for (legacy, expected) in [
            ("system-accent = true", ColorChoice::Cove),
            ("system-accent = false", ColorChoice::Cove),
            (
                r##"system-accent = false
accent-color = "#43A047""##,
                ColorChoice::Custom,
            ),
            (
                r##"system-accent = true
accent-color = "#43A047""##,
                ColorChoice::Cove,
            ),
        ] {
            let mut settings: Settings = toml::from_str(legacy).unwrap();
            assert_eq!(settings.color_choice(), expected);
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("settings.toml");
            settings.save_to(&path).unwrap();
            assert_eq!(Settings::load_from(&path).unwrap().color_choice(), expected);
            let original_accent = settings.accent_color.clone();
            for choice in [ColorChoice::Cove, ColorChoice::System, ColorChoice::Custom] {
                settings.set_color_choice(choice);
                let saved = toml::to_string(&settings).unwrap();
                let reopened: Settings = toml::from_str(&saved).unwrap();
                assert_eq!(reopened.color_choice(), choice);
                assert_eq!(reopened.accent_color, original_accent);
                assert!(!saved.contains("system-accent = "));
            }
        }
    }

    #[test]
    fn unknown_colors_value_preserves_other_settings() {
        for raw in [
            r#"
colors = "ocean"
language = "fr"
open-in-tabs = false
"#,
            r#"
colors = 42
language = "fr"
open-in-tabs = false
"#,
        ] {
            let mut settings: Settings = toml::from_str(raw).unwrap();
            assert_eq!(settings.colors, None);
            assert_eq!(settings.color_choice(), ColorChoice::Cove);
            assert_eq!(settings.language, "fr");
            assert!(!settings.open_in_tabs);

            settings.animations = !settings.animations;
            let saved = toml::to_string(&settings).unwrap();
            let reopened: Settings = toml::from_str(&saved).unwrap();
            assert_eq!(reopened.language, "fr");
            assert!(!reopened.open_in_tabs);
            assert_eq!(reopened.color_choice(), ColorChoice::Cove);
        }
    }
}

#[cfg(test)]
mod markdown_preferences {
    use super::*;

    #[test]
    fn accepts_whole_points_and_ignores_unknown_values() {
        let valid: Settings = toml::from_str(
            "appearance = \"dark\"\nmarkdown-text-size = 17\nmarkdown-full-width = true",
        )
        .unwrap();
        assert_eq!(valid.appearance, Appearance::Dark);
        assert_eq!(valid.markdown_text_size, 17);
        assert!(valid.markdown_full_width);
        let encoded = toml::to_string(&valid).unwrap();
        assert_eq!(toml::from_str::<Settings>(&encoded).unwrap(), valid);
        for supplied in ["false", "\"large\"", "3", "100", "12.5", "[16]"] {
            let invalid: Settings = toml::from_str(&format!(
                "appearance = \"dark\"\nmarkdown-text-size = {supplied}\nmarkdown-full-width = \"unknown\"",
            )).unwrap();
            assert_eq!(invalid.appearance, Appearance::Dark);
            assert_eq!(invalid.markdown_text_size, 16);
            assert!(!invalid.markdown_full_width);
        }
    }

    #[test]
    fn reading_motion_defaults_and_round_trip() {
        let mut prefs: Settings = toml::from_str("").unwrap();
        assert!(prefs.laser_gravity);
        assert_eq!(prefs.scroll_speed, ScrollSpeed::Normal);
        assert_eq!(prefs.linked_scroll_mode, LinkedScrollMode::EqualDistance);
        assert_eq!(prefs.edge_split_delay, EdgeSplitDelay::BriefHold);
        for (name, value) in [
            ("brief-hold", EdgeSplitDelay::BriefHold),
            ("instant", EdgeSplitDelay::Instant),
            ("off", EdgeSplitDelay::Off),
        ] {
            let raw = format!("edge-split-delay = \"{name}\"");
            let setting: Settings = toml::from_str(&raw).unwrap();
            assert_eq!(setting.edge_split_delay, value);
            assert!(toml::to_string(&setting).unwrap().contains(&raw));
        }
        prefs.edge_split_delay = EdgeSplitDelay::Instant;
        prefs.laser_gravity = false;
        prefs.linked_scroll_mode = LinkedScrollMode::MatchPagePosition;
        for speed in [ScrollSpeed::Slow, ScrollSpeed::Normal, ScrollSpeed::Fast] {
            prefs.scroll_speed = speed;
            let saved = toml::to_string(&prefs).unwrap();
            assert_eq!(toml::from_str::<Settings>(&saved).unwrap(), prefs);
            assert!(!saved.contains("view-lock"));
        }
    }

    #[test]
    fn migrates_legacy_laser_red_to_notability_red_and_preserves_other_colors() {
        let legacy: Settings = toml::from_str("laser-color = [255, 45, 32]\n").unwrap();
        assert_eq!(legacy.laser_color, [0xEA, 0x33, 0x23]);

        let green: Settings = toml::from_str("laser-color = [40, 205, 65]\n").unwrap();
        assert_eq!(green.laser_color, [0x28, 0xCD, 0x41]);

        let default_settings: Settings = toml::from_str("").unwrap();
        assert_eq!(default_settings.laser_color, [0xEA, 0x33, 0x23]);
    }
}
