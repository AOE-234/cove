//! User settings, stored as TOML in `prev.toml` (`prev-dev.toml` for
//! development builds) in the folder [`paths`](crate::paths) names.
//! Settings kept in the older `prev/settings.toml` beside it are read when
//! the new file does not exist yet.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths;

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
    pub open_in_tabs: bool,
    /// Where Start opens two or more picked recent files when the person
    /// clicks Open Both (Open 3, …) or presses Return.
    #[serde(skip_serializing_if = "is_default")]
    pub open_several: OpenSeveral,
    pub show_recent_previews: bool,
    /// The recent files layout on the Start page.
    #[serde(alias = "start_view")]
    pub start_view: StartView,
    /// The interface's language, as a tag such as `he` or `pt-BR`, or
    /// `system` to follow the system's language.
    pub language: String,
    /// The language typed into text fields, as a tag, which sets the side
    /// an empty field starts on; or `system` to follow the keyboard layout
    /// in use.
    pub input_language: String,
    /// Follow the macOS accent color.
    #[serde(skip_serializing)]
    pub system_accent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colors: Option<ColorChoice>,
    /// Light-mode surface warmth when `colors` is `Cove` (Warm Cream default or Soft Stone).
    #[serde(skip_serializing_if = "is_default")]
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
    /// Shortcut overrides by action, such as `export = "Cmd+E"`, a list
    /// of shortcuts, or an empty list for none. The `macos` table takes precedence.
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
    pub assistant_mode: AssistantMode,
    /// Mac application activated by the reading bar.
    pub reading_assistant_app: Option<PathBuf>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub share_apps: Vec<PathBuf>,
    /// Ordered share menu item keys ("airdrop", "mail", "app:/Applications/...").
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub share_order: Vec<String>,
    /// Hidden share menu item keys switched off in Customize Share Menu.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub share_hidden: Vec<String>,
    /// Shared list of up to 8 recently picked custom colors ("#RRGGBB"), newest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent_colors: Vec<String>,
    /// Per-palette custom color slot ("pen", "highlight", "note", "line", "text", "accent").
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom_swatches: std::collections::BTreeMap<String, String>,
    /// Per-palette swatch overrides (palette -> slot index string -> "#RRGGBB").
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub palette_overrides:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// Tools on the PDF reading bar, by name, in order. Unknown names are skipped.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_reading_bar"
    )]
    pub reading_bar: Option<ReadingBar>,
    /// Tools on the wide full-screen PDF reading bar, by zone and name.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_full_screen_bar"
    )]
    pub reading_bar_full_screen: Option<FullScreenBar>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_markup_tools"
    )]
    pub markup_tools: Option<MarkupTools>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_markup_bar"
    )]
    pub markup_bar: Option<MarkupBar>,
    /// A named tool snapshot can appear in more than one toolbar layout.
    #[serde(
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "favorites::lenient_favorites"
    )]
    pub toolbar_favorites: Vec<Favorite>,
    /// Markdown body size in whole points. Invalid values use the default.
    #[serde(deserialize_with = "lenient_markdown_size")]
    pub markdown_text_size: u8,
    /// Read Markdown across the full page width.
    pub markdown_full_width: bool,
    /// Automatically recognize text in scanned PDF pages using on-device OCR.
    pub live_text_ocr: bool,
    /// Show a compact quick-actions pill beside selected text in PDFs and Markdown.
    pub selection_pill: bool,
    /// Ask before moving files to the Trash from Cove (File > Move to
    /// Trash, ⌘⌫, the Start screen's menu). The warning's "Don't ask
    /// again" turns it off.
    pub ask_before_trash: bool,
    /// Laser pointer color (RGB). Reading-side pointing only; never changes PDFs.
    pub laser_color: [u8; 3],
    /// Whether the laser pointer draws a fading trail (true) or a dot only (false).
    pub laser_tail: bool,
    pub laser_gravity: bool,
    pub scroll_speed: ScrollSpeed,
    pub linked_scroll_mode: LinkedScrollMode,
    /// How long the laser pointer trail lingers before fading out completely.
    pub laser_trail_duration: LaserTrailDuration,
    /// Laser pointer size (scales dot radius, wake width, and trail width).
    pub laser_size: LaserSize,
    /// Preferred Split View layout across PDF, Markdown, Photo, and SVG
    /// (`vertical` = side by side, `horizontal` = top and bottom).
    #[serde(skip_serializing_if = "is_default")]
    pub split_orientation: SplitOrientation,
    pub edge_split_delay: EdgeSplitDelay,
    /// The space beside PDF pages when they fit, including manual zoom.
    #[serde(skip_serializing_if = "is_default")]
    pub width_margins: WidthMargins,
    /// The paper a PDF or Markdown file starts on when it opens.
    #[serde(skip_serializing_if = "is_default")]
    pub default_paper: DefaultPaper,
    /// How a PDF with no remembered place, its own or its folder's, first
    /// lays out its pages.
    #[serde(skip_serializing_if = "is_default")]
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

/// Settings → Reading's PDF Page Layout.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PdfLayout {
    #[default]
    OnePage,
    TwoPages,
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

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SplitOrientation {
    #[default]
    Vertical,
    Horizontal,
}

impl SplitOrientation {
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

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartView {
    #[default]
    Grid,
    List,
}

fn lenient_markdown_size<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    Ok(toml::Value::deserialize(d)?
        .as_integer()
        .filter(|n| (10..=40).contains(n))
        .map_or(16, |n| n as u8))
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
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
            laser_color: [0xEA, 0x33, 0x23],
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

/// The names in each of a bar's `parts`, passing over anything else there;
/// `None` when it names none of them.
fn bar_parts<'de, D: serde::Deserializer<'de>, const N: usize>(
    deserializer: D,
    parts: [&str; N],
) -> Result<Option<[Vec<String>; N]>, D::Error> {
    let value = Option::<toml::Value>::deserialize(deserializer)?;
    let Some(toml::Value::Table(table)) = value else {
        return Ok(None);
    };
    let lists = parts.map(|part| table.get(part).and_then(toml::Value::as_array));
    Ok(lists.iter().any(Option::is_some).then(|| {
        lists.map(|list| {
            let names = list.into_iter().flatten().filter_map(toml::Value::as_str);
            names.map(str::to_owned).collect()
        })
    }))
}

fn lenient_reading_bar<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ReadingBar>, D::Error> {
    let parts = bar_parts(deserializer, ["left", "right"])?;
    Ok(parts.map(|[left, right]| ReadingBar { left, right }))
}

fn lenient_full_screen_bar<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<FullScreenBar>, D::Error> {
    let parts = bar_parts(deserializer, ["left", "middle", "right"])?;
    Ok(parts.map(|[left, middle, right]| FullScreenBar {
        left,
        middle,
        right,
    }))
}

/// Whether Cove asks before an agent's tool of each kind runs. Settings
/// saved with switches for tools since removed still load.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct AskBefore {
    pub reading: bool,
    pub viewing: bool,
    pub marking_up: bool,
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

/// Whether a file is only the start of one, or empty. Every Cove writes the
/// storage places, and the shortcuts in a table behind all plain settings.
fn cut_off(present: &toml::Table) -> bool {
    ["signatures", "versions", "bookmarks", "keys"]
        .iter()
        .any(|key| !present.contains_key(*key))
}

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
        let (settings, whole, _) = Self::at_start(path, legacy)?;
        if whole {
            return Ok(settings);
        }
        // Settings that were read stay in use when this write cannot be. The
        // next change writes them again, and says so if it cannot.
        let Ok(_guard) = crate::catalog_lock(path) else {
            return Ok(settings);
        };
        // Another Cove may have changed them meanwhile.
        let (settings, whole, damaged) = Self::at_start(path, legacy)?;
        if !whole && damaged.is_none_or(|bytes| crate::keep_unreadable(path, &bytes).is_ok()) {
            let _ = settings.save_to(path);
        }
        Ok(settings)
    }

    /// The settings at `path`, else those a new file starts from; whether the
    /// file has them all; and what it holds if that is only the start of one.
    fn at_start(
        path: &Path,
        legacy: Option<&Path>,
    ) -> Result<(Self, bool, Option<Vec<u8>>), LoadError> {
        if !path.exists() {
            let mut settings = match legacy {
                Some(legacy) => Self::load_from(legacy)?,
                None => Self::default(),
            };
            settings.import_preview_choice(path);
            return Ok((settings, false, None));
        }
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
        let whole = all.keys().all(|key| present.contains_key(key));
        let damaged = cut_off(&present).then(|| text.into_bytes());
        Ok((settings, whole, damaged))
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

    fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text).or_else(|_| Self::understood(text)?.try_into())
    }

    /// The settings in `text`, without any whose value this version does not
    /// know, such as a choice a later Cove added. Those alone go back to
    /// their defaults; every other setting and shortcut stays.
    fn understood(text: &str) -> Result<toml::Table, toml::de::Error> {
        let all: toml::Table = toml::from_str(text)?;
        if all.clone().try_into::<Self>().is_ok() {
            return Ok(all);
        }
        let mut known = toml::Table::new();
        for (key, value) in all {
            let mut with = known.clone();
            with.insert(key, value);
            if with.clone().try_into::<Self>().is_ok() {
                known = with;
            }
        }
        Ok(known)
    }

    /// A missing file yields the defaults.
    pub fn load_from(path: &Path) -> Result<Self, LoadError> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let mut settings = Self::parse(&text).map_err(LoadError::Parse)?;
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
        let current = match std::fs::read(path) {
            Ok(bytes) => {
                let text = std::str::from_utf8(&bytes).ok();
                let whole = text.filter(|text| {
                    let table = toml::from_str::<toml::Table>(text);
                    table.is_ok_and(|table| !cut_off(&table))
                });
                let current = whole.and_then(|text| Self::understood(text).ok());
                if current.is_none() {
                    // It may hold shortcuts written by hand, with a slip in one.
                    crate::keep_unreadable(path, &bytes)?;
                }
                current
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        // A missing or damaged file has no other copy's choices to merge.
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
        crate::write_toml(path, settings)
    }
}

#[cfg(test)]
mod color_tests;
#[cfg(test)]
mod markdown_preferences;
#[cfg(test)]
mod old_switches_tests;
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
    for damaged in [&b"selection_pill = ["[..], b"\xff\xfe"] {
        std::fs::write(&path, damaged).unwrap();
        Settings::save_changes(&path, &before, &after).unwrap();
        assert_eq!(Settings::load_from(&path).unwrap(), after);
        let kept = dir.path().join("settings.unreadable.toml");
        assert_eq!(std::fs::read(kept).unwrap(), damaged);
    }
}

/// Nothing at the start of a file tells that the rest is gone, so what is
/// there is kept beside it, at the start and when a choice changes.
#[test]
fn a_cut_off_settings_file_is_copied_before_it_is_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let copy = dir.path().join("settings.unreadable.toml");
    let base = Settings {
        laser_gravity: false,
        bookmarks: "/elsewhere/bookmarks.toml".into(),
        ..Settings::default()
    };
    base.save_to(&path).unwrap();
    assert_eq!(Settings::load_or_create(&path, None).unwrap(), base);
    assert!(!copy.exists(), "a whole file needs no copy");
    let whole = std::fs::read_to_string(&path).unwrap();
    let cut = &whole[..whole.find("bookmarks").unwrap()];

    std::fs::write(&path, cut).unwrap();
    Settings::load_or_create(&path, None).unwrap();
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), cut);
    // An empty file adds nothing to that copy.
    std::fs::write(&path, "").unwrap();
    Settings::load_or_create(&path, None).unwrap();
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), cut);

    std::fs::remove_file(&copy).unwrap();
    std::fs::write(&path, cut).unwrap();
    let mut after = base.clone();
    after.selection_pill = !base.selection_pill;
    Settings::save_changes(&path, &base, &after).unwrap();
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), cut);
    assert_eq!(Settings::load_from(&path).unwrap(), after);
}

#[test]
fn completing_the_settings_waits_for_another_cove() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let old = "appearance = \"dark\"\n";
    std::fs::write(&path, old).unwrap();
    let other = crate::catalog_lock(&path).unwrap();
    let settings = Settings::load_or_create(&path, None).unwrap();
    assert_eq!(settings.appearance, Appearance::Dark);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), old);
    drop(other);
    Settings::load_or_create(&path, None).unwrap();
    assert_ne!(std::fs::read_to_string(&path).unwrap(), old);
}
