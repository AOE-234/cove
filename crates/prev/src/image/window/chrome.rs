//! The shared reading bar and image-only controls, bound to the shown item.

use iced::widget::{button, canvas, column, container, image, mouse_area, row, space, stack, text};
use iced::{Center, Color, Element, Fill, Length, Task, Theme};
use prev_store::versions::Version;
use std::cell::Cell;

use super::{Edit, Fit, ImageWindow, Message, Panel, Source, editor, spawn};
use crate::shortcuts::{self, Action};
use crate::ui::reading::controls::{self, Panel as Group};
use crate::ui::reading::{self as bar, Glyph, document as doc, popover};
use crate::ui::{self, Icon, component};

/// Photo names under the filmstrip thumbnails: 11 pt, the library's
/// smallest label, both when fitting a name into its 98 pt and when drawing it.
pub(crate) const FILMSTRIP_NAME_SIZE: f32 = 11.0;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Backdrop {
    #[default]
    Warm,
    Light,
    Dark,
    Check,
}

impl Backdrop {
    const ALL: [Self; 4] = [Self::Warm, Self::Light, Self::Dark, Self::Check];

    pub fn label(self) -> String {
        match self {
            Self::Warm => crate::fl!("reading-backdrop-warm"),
            Self::Light => crate::fl!("reading-backdrop-light"),
            Self::Dark => crate::fl!("reading-backdrop-dark"),
            Self::Check => crate::fl!("reading-backdrop-check"),
        }
    }

    fn tip(self) -> String {
        match self {
            Self::Warm => crate::fl!("reading-backdrop-warm-tip"),
            Self::Light => crate::fl!("reading-backdrop-light-tip"),
            Self::Dark => crate::fl!("reading-backdrop-dark-tip"),
            Self::Check => crate::fl!("reading-backdrop-check-tip"),
        }
    }

    fn color(self, theme: &Theme) -> Color {
        match self {
            Self::Warm => ui::Scheme::of(theme).surface,
            Self::Light | Self::Check => Color::WHITE,
            Self::Dark => bar::tone(theme, 0x141517, 0x141517),
        }
    }
}

pub(super) struct State {
    pub backdrop: Option<Backdrop>,
    pub pixel_grid: bool,
    pub name: Option<Name>,
    pub name_id: iced::widget::Id,
    pub tips: bool,
    pub context: Option<iced::Point>,
    pub filmstrip_context: Option<(usize, iced::Point)>,
    pub revert: Option<Version>,
    pub narrow: Cell<bool>,
    pub filmstrip_overlay: bool,
    pub playing: Option<bool>,
    #[cfg(target_os = "macos")]
    pub rename_target: Option<(usize, u64)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            backdrop: None,
            pixel_grid: false,
            name: None,
            name_id: iced::widget::Id::unique(),
            tips: false,
            context: None,
            filmstrip_context: None,
            revert: None,
            narrow: Cell::new(false),
            filmstrip_overlay: false,
            playing: None,
            #[cfg(target_os = "macos")]
            rename_target: None,
        }
    }
}

#[derive(Clone)]
pub(super) struct Name {
    #[cfg(target_os = "macos")]
    draft: String,
    #[cfg(target_os = "macos")]
    stamp: Option<prev_pdf::worker::FileStamp>,
    #[cfg(target_os = "macos")]
    waiting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Fit,
    Rotate,
    Play,
    Laser,
    Markup,
    Backdrop,
    Grid,
}

impl Tool {
    fn width(self) -> f32 {
        if self == Self::Backdrop {
            140.
        } else {
            doc::PITCH
        }
    }
}

fn layout(
    width: f32,
    filmstrip: bool,
    svg: bool,
    animated: bool,
    laser_active: bool,
) -> (Vec<Tool>, Vec<Tool>, f32, f32) {
    let leading = if filmstrip { doc::LEADING } else { 0. };
    let fixed = doc::TRAFFIC_LIGHT_ROOM + leading + 8. + 2. * doc::PITCH + doc::END;
    let mut tools = if svg {
        let mut tools = vec![Tool::Fit, Tool::Backdrop, Tool::Grid];
        if laser_active {
            tools.push(Tool::Laser);
        }
        tools
    } else {
        let mut tools = vec![Tool::Fit];
        if animated {
            tools.push(Tool::Play);
        }
        tools.push(Tool::Rotate);
        if laser_active {
            tools.push(Tool::Laser);
        }
        tools.push(Tool::Markup);
        tools
    };
    let mut hidden = Vec::new();
    let hide_order: &[_] = if svg {
        &[Tool::Grid, Tool::Fit, Tool::Backdrop, Tool::Laser]
    } else {
        &[Tool::Rotate, Tool::Fit, Tool::Play, Tool::Markup, Tool::Laser]
    };
    let mut room = width - fixed - tools.iter().map(|tool| tool.width()).sum::<f32>();
    for tool in hide_order {
        if room >= doc::NAME_FIRST + doc::NAME_GAP && !(svg && width <= 420. && *tool != Tool::Laser) {
            break;
        }
        if let Some(i) = tools.iter().position(|t| t == tool) {
            room += tools.remove(i).width();
            hidden.push(*tool);
        }
    }
    let free = room.max(0.);
    let room = (room - doc::NAME_GAP.min((room - doc::NAME_FIRST).max(0.))).max(0.);
    (tools, hidden, room, free)
}

impl ImageWindow {
    pub(super) fn is_svg(&self) -> bool {
        matches!(self.items[self.current].source, Source::Svg)
    }

    pub(super) fn transparent(&self) -> bool {
        self.is_svg() || self.shown().is_some_and(|shown| shown.image.transparent)
    }

    pub fn backdrop(&self) -> Backdrop {
        self.chrome.backdrop.unwrap_or_else(|| {
            if self.is_svg() {
                if self.shown().is_some_and(|s| s.image.svg_paints_background) {
                    // The drawing brings its own page, even a light one;
                    // around it is the window's own background.
                    Backdrop::Warm
                } else if self
                    .shown()
                    .and_then(|s| s.image.svg_ink_luminance)
                    .is_some_and(|lum| lum > 0.80)
                {
                    // Light marks on a clear canvas.
                    Backdrop::Dark
                } else {
                    Backdrop::Check
                }
            } else if self.transparent() {
                Backdrop::Check
            } else {
                Backdrop::Warm
            }
        })
    }

    pub(super) fn cycle_backdrop(&mut self, reverse: bool) {
        let current = self.backdrop();
        let idx = Backdrop::ALL
            .iter()
            .position(|&b| b == current)
            .unwrap_or(0);
        let next = if reverse {
            (idx + Backdrop::ALL.len() - 1) % Backdrop::ALL.len()
        } else {
            (idx + 1) % Backdrop::ALL.len()
        };
        self.chrome.backdrop = Some(Backdrop::ALL[next]);
    }

    pub(super) fn cancel_crop(&mut self) {
        self.selection = None;
        self.selecting = false;
        self.cropping = false;
    }

    fn crop(&self) -> Option<prev_image::edit::CropRect> {
        if !self.cropping || !self.can_edit_current() || self.marked() {
            return None;
        }
        editor::selection_to_crop(self.selection?, self.items[self.current].size?)
    }

    pub(super) fn edited(&self) -> bool {
        self.shown()
            .and_then(|shown| shown.editor.as_ref())
            .is_some_and(|editor| !editor.is_saved())
            || self.markup().is_some_and(super::Markup::unexported)
    }

    pub(super) fn update_chrome(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::StartCrop => {
                self.laser.deactivate();
                self.chrome.context = None;
                if self.can_edit_current() && !self.marked() {
                    self.cancel_crop();
                    let task = self.update(Message::ToggleSelecting);
                    self.cropping = self.selecting;
                    return task;
                }
            }
            Message::ApplyCrop => {
                if self.crop().is_some() {
                    let task = self.edit(Edit::Crop);
                    self.cancel_crop();
                    return task;
                }
            }
            Message::CancelCrop => self.cancel_crop(),
            Message::Backdrop(backdrop) => self.chrome.backdrop = Some(backdrop),
            Message::Named(open) => {
                self.overflow_open = false;
                self.chrome.name = open.then(|| Name {
                    #[cfg(target_os = "macos")]
                    draft: self.filename().to_owned(),
                    #[cfg(target_os = "macos")]
                    stamp: prev_pdf::worker::FileStamp::of_path(self.current_path()).ok(),
                    #[cfg(target_os = "macos")]
                    waiting: false,
                });
                if open {
                    return crate::ui::reading::document::focus_name_stem(
                        self.chrome.name_id.clone(),
                        self.filename(),
                    );
                }
            }
            Message::Tips(open) => {
                self.chrome.tips = open;
                self.overflow_open = false;
            }
            Message::CopySvg => {
                self.chrome.context = None;
                if self.is_svg()
                    && let Some(source) = self
                        .shown()
                        .and_then(|s| s.image.svg_source.as_ref())
                        .map(|s| (**s).clone())
                {
                    return iced::clipboard::write(source);
                }
            }
            Message::CopyImage => {
                return self.copy_image_at(self.current);
            }
            Message::FilmstripCopyImage(index) => {
                return self.copy_image_at(index);
            }
            Message::FilmstripEdit(index, edit) => {
                self.chrome.context = None;
                self.chrome.filmstrip_context = None;
                self.overflow_open = false;
                #[cfg(target_os = "macos")]
                if self.chrome.rename_target.is_some() {
                    return Task::none();
                }
                if index >= self.items.len()
                    || self.photo_position_of(index).is_none()
                    || self.item_is_svg(index)
                    || self.item_is_marked(index)
                    || self.restoring.is_some_and(|(i, _)| i == index)
                {
                    return Task::none();
                }
                // A command bound to an old thumbnail cannot be applied
                // to the new file without the reader seeing it first.
                if self.invalidate_stale_neighbor(index) {
                    self.notice = Some("This photo changed. Check the updated picture before editing it.".into());
                    return self.load_item_now(index);
                }
                // Editing from the strip opens this picture even without
                // navigating away from the current one.
                self.items[index].visited = true;
                if !self.take_edit_access(index) { return Task::none(); }
                if self.item_decoded(index) {
                    if !self.item_editable(index) {
                        return Task::none();
                    }
                    return self.edit_at(index, edit);
                }
                // A distant selection change may have unloaded the clicked
                // thumbnail before this bound command executed. Reload the
                // same verified file and apply the edit once decoded.
                if matches!(
                    self.items[index].state,
                    super::ItemState::Waiting | super::ItemState::Loading
                ) {
                    let expected = self.items[index].known_revision.clone();
                    let path = self.items[index].path.clone();
                    if expected
                        .as_ref()
                        .is_some_and(|revision| !revision.matches(&path))
                    {
                        self.items[index].save_failed = true;
                        self.notice = Some(crate::fl!(
                            "image-save-failed",
                            path = path.display().to_string(),
                            error = "the file changed on disk"
                        ));
                        return Task::none();
                    }
                    self.pending_filmstrip_edits.push((index, edit, expected));
                    return self.load_item_now(index);
                }
                return Task::none();
            }
            Message::Copied(file_path, result) => {
                self.notice = result
                    .and_then(|frame| {
                        crate::paste::copy_image_file(
                            file_path.as_deref(),
                            &prev_pdf::engine::Bitmap {
                                width: frame.width,
                                height: frame.height,
                                pixels: frame.pixels,
                            },
                        )
                    })
                    .err();
            }
            Message::TogglePlayback => {
                self.chrome.context = None;
                let playing = !self.chrome.playing.unwrap_or(true);
                self.chrome.playing = Some(playing);
                if playing {
                    return self.restart_animation();
                }
                self.next_frame = None;
            }
            Message::Save => {
                if self.edited()
                    && self.can_edit_current()
                    && (self.save_format().is_none() || self.marked())
                {
                    self.overflow_open = false;
                    return self.export();
                }
                if (self.edited() && self.can_edit_current()) || self.has_unsaved_pixel_edits() {
                    return self.flush();
                }
            }
            Message::Context(open) => {
                self.chrome.context = open;
                self.chrome.filmstrip_context = None;
                self.overflow_open = false;
            }
            Message::FilmstripContext(open) => {
                self.chrome.context = None;
                self.overflow_open = false;
                self.chrome.filmstrip_context = open.filter(|(index, _)| *index < self.items.len());
            }
            Message::AskRevert(version) => {
                if self.can_revert() {
                    self.chrome.revert = Some(version);
                }
            }
            Message::CancelRevert => self.chrome.revert = None,
            _ => unreachable!(),
        }
        Task::none()
    }

    pub(super) fn can_revert(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.chrome.rename_target.is_some() {
            return false;
        }
        !self.edited()
            && !self.marked()
            && self.saves_running.is_empty()
            && self.metadata_running == 0
            && !self.is_early_preview()
            && self.shown().is_some()
    }

    #[cfg(target_os = "macos")]
    pub(super) fn update_name(&mut self, message: Message) -> Task<Message> {
        use prev_pdf::worker::RenameMove;
        match message {
            Message::ImageNamed(value) => {
                if let Some(name) = self.chrome.name.as_mut().filter(|name| !name.waiting) {
                    name.draft = value;
                }
            }
            Message::RevealFile => {
                self.chrome.filmstrip_context = None;
                crate::recents_macos::reveal(self.current_path());
                self.chrome.name = None;
            }
            Message::FilmstripReveal(index) => {
                self.chrome.filmstrip_context = None;
                if let Some(item) = self.items.get(index) {
                    crate::recents_macos::reveal(&item.path);
                }
            }
            Message::ImageRename => {
                if self.shared_files.get(&self.current).is_some_and(|file| file.shared()) {
                    self.notice = Some("Close the other tabs for this photo before renaming it.".into());
                    return Task::none();
                }
                let Some(name) = self.chrome.name.as_ref().filter(|name| !name.waiting) else {
                    return Task::none();
                };
                if self.share_status().stale {
                    self.notice = Some(crate::fl!("rename-changed"));
                    return Task::none();
                }
                if !self.can_revert() {
                    self.notice = Some(crate::fl!("rename-still-saving"));
                    return Task::none();
                }
                match crate::rename::validate_name(&name.draft, self.filename()) {
                    Ok(crate::rename::NameChoice::Unchanged) => self.chrome.name = None,
                    Ok(crate::rename::NameChoice::Rename(new)) => {
                        let index = self.current;
                        let load = self.items[index].load;
                        if self.chrome.rename_target.is_some() {
                            return Task::none();
                        }
                        let from = self.current_path().to_path_buf();
                        let to = from.with_file_name(new);
                        let stamp = name.stamp;
                        if let Some(name) = &mut self.chrome.name {
                            name.waiting = true;
                        }
                        self.chrome.rename_target = Some((index, load));
                        self.metadata_running += 1;
                        return Task::perform(
                            spawn(move || crate::rename_macos::rename_file(&from, &to, stamp)),
                            move |result| {
                                Message::ImageRenamed(
                                    index,
                                    load,
                                    result.unwrap_or_else(|_| {
                                        RenameMove::Refused(crate::fl!("rename-failed"))
                                    }),
                                )
                            },
                        );
                    }
                    Err(error) => self.notice = Some(error),
                }
            }
            Message::ImageRenamed(index, load, result) => {
                if self.chrome.rename_target != Some((index, load)) {
                    return Task::none();
                }
                self.chrome.rename_target = None;
                self.metadata_running = self.metadata_running.saturating_sub(1);
                if self.current == index {
                    self.chrome.name = None;
                }
                match result {
                    RenameMove::Moved { path, .. } => {
                        if let Some(item) =
                            self.items.get_mut(index).filter(|item| item.load == load)
                        {
                            let original = std::mem::replace(&mut item.path, path);
                            if let Some(store) =
                                prev_store::versions::VersionStore::default_location()
                                && let Err(error) = store.relocate(&original, &item.path)
                            {
                                self.notice = Some(crate::fl!(
                                    "rename-versions-failed",
                                    error = error.to_string()
                                ));
                            }
                        }
                    }
                    RenameMove::Stopped(error) | RenameMove::Refused(error) => {
                        self.notice = Some(error)
                    }
                }
            }
            _ => unreachable!(),
        }
        Task::none()
    }

    fn filename(&self) -> &str {
        self.current_path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
    }

    fn tool(&self, tool: Tool, hidden: bool) -> Element<'_, Message> {
        let fit = self.fit == Fit::Fit;
        let editable = self.can_edit_current() && !self.marked();
        let (glyph, caption, message, active) = match tool {
            Tool::Fit => {
                let (label, key, action) = if fit {
                    (
                        crate::fl!("reading-actual-size"),
                        Action::ActualSize,
                        Message::ActualSize,
                    )
                } else {
                    (
                        crate::fl!("reading-fit"),
                        Action::ZoomToFit,
                        Message::FitToWindow,
                    )
                };
                let key = shortcuts::label(key);
                let factor = self
                    .markup()
                    .and_then(|markup| {
                        Some(prev_pdf::engine::zoom_to_scale(markup.window.zoom()?) / markup.scale)
                    })
                    .unwrap_or_else(|| self.zoom());
                let zoom = (factor * 100.).round() as u32;
                let now = crate::fl!("reading-now-zoom", percent = zoom);
                let tip = key.map_or_else(|| format!("{label}\n{now}"), |key| format!("{label} ({key})\n{now}"));
                if !fit {
                    return container(bar::document_tool(Icon::OneToOne, tip, false, Some(action)))
                        .width(doc::PITCH)
                        .align_x(Center)
                        .into();
                }
                (Glyph::Page, tip, Some(action), true)
            }
            Tool::Rotate => (
                Glyph::RotateLeft,
                shortcuts::hint(crate::fl!("reading-rotate-left"), Action::RotateLeft),
                editable.then_some(Message::Edit(Edit::RotateLeft)),
                false,
            ),
            Tool::Laser => {
                let tip = if self.laser.active {
                    crate::fl!("laser-options")
                } else {
                    crate::shortcuts::hint(crate::fl!("laser-pointer"), Action::LaserPointer)
                };
                if hidden {
                    return bar::boxed_glyph(
                        Glyph::Laser,
                        tip,
                        Some(Message::Laser(crate::pdf::window::laser::Event::Toggle)),
                        self.laser.active,
                        doc::PITCH,
                        bar::BarScale::Standard,
                    );
                }
                let btn = doc::tool(
                    Glyph::Laser,
                    tip,
                    Some(Message::Laser(crate::pdf::window::laser::Event::Button)),
                    self.laser.active,
                    doc::PITCH,
                );
                return popover::anchored_popover(
                    btn,
                    self.laser.options_open.then(|| {
                        crate::pdf::window::laser::options_card(&self.laser).map(Message::Laser)
                    }),
                    popover::Placement::AnchoredCenter { width: 236. },
                    true,
                    Message::Laser(crate::pdf::window::laser::Event::CloseOptions),
                );
            }
            Tool::Markup => (
                Glyph::Pen,
                shortcuts::hint(crate::fl!("reading-markup"), Action::ShowMarkup),
                self.can_edit_current().then_some(Message::ToggleMarkup),
                // Not active while the photo is still being prepared.
                self.markup_ready_shown(),
            ),
            Tool::Play => {
                let (icon, label) = if self.chrome.playing.unwrap_or(true) {
                    (Icon::Pause, crate::fl!("reading-pause"))
                } else {
                    (Icon::PlayArrow, crate::fl!("reading-play"))
                };
                return container(bar::document_tool(
                    icon,
                    label,
                    false,
                    Some(Message::TogglePlayback),
                ))
                .width(doc::PITCH)
                .align_x(Center)
                .into();
            }
            Tool::Backdrop => {
                return container(self.backdrop_control(false))
                    .padding([0, 6])
                    .into();
            }
            Tool::Grid => {
                // Named apart from the Checkerboard background: this grid
                // marks pixel edges, and only from 600% zoom.
                return container(bar::document_tool(
                    Icon::GridOn,
                    shortcuts::hint(crate::fl!("reading-pixel-grid"), Action::PixelGrid),
                    self.chrome.pixel_grid,
                    Some(Message::TogglePixelGrid),
                ))
                .width(doc::PITCH)
                .align_x(Center)
                .into();
            }
        };
        if hidden {
            bar::boxed_glyph(
                glyph,
                caption,
                message,
                active,
                doc::PITCH,
                bar::BarScale::Standard,
            )
        } else {
            doc::tool(glyph, caption, message, active, doc::PITCH)
        }
    }

    pub(super) fn toolbar(&self) -> Element<'_, Message> {
        let bar = container(iced::widget::responsive(move |size| {
            self.toolbar_at(size.width)
        }))
        .width(Fill)
        .height(doc::HEIGHT);
        ui::bound::Bound::new((self.current, self.items[self.current].load), bar).into()
    }

    pub(super) fn toolbar_at(&self, width: f32) -> Element<'_, Message> {
        let svg = self.is_svg();
        let multiple = self.order.len() > 1;
        let frames = self.shown().map_or(0, |shown| shown.image.frames.len());
        let split = self.active_split().is_some();
        let available = if split { width - doc::PITCH } else { width };
        let (tools, hidden, room, free) =
            layout(available, multiple, svg, frames > 1, self.laser.active);
        let leading = multiple.then(|| {
            doc::tool(
                Glyph::Sidebar,
                crate::fl!("reading-filmstrip"),
                Some(Message::ToggleSidebar),
                if self.chrome.narrow.get() {
                    self.chrome.filmstrip_overlay
                } else {
                    self.sidebar
                },
                doc::LEADING,
            )
        });
        // Wish #187: Zoom Out and Zoom In before the name once every tool
        // is on the bar and the three equal spaces keep `doc::ZOOM_SPACE`
        // with the name at its full width.
        let (zoom_left, zoom_right) = doc::zoom_margins();
        let margins = self.name_margin_before(multiple)
            + zoom_left
            + zoom_right
            + self.tool_margin(tools.first().copied());
        // The widest the name may be while each space keeps its room.
        let zoom_room = free - doc::ZOOM_PAIR + margins - 3. * doc::ZOOM_SPACE;
        let zoom = hidden.is_empty() && {
            let (_, second) = self.detail_line(f32::INFINITY, frames);
            let natural = doc::heading_fit(self.filename(), f32::INFINITY, second).width;
            zoom_room >= natural.min(doc::NAME_CAP)
        };
        let room = if zoom { room.min(zoom_room) } else { room };
        let (details, second) = self.detail_line(room, frames);
        let fit = doc::heading_fit(self.filename(), room, second);
        let name = doc::heading(
            self.filename(),
            details,
            &fit,
            Message::Named(self.chrome.name.is_none()),
            Some(Message::DragTitle),
            self.chrome.name.is_some(),
        );
        // Wish #145: with no Search here, the clear space before the name
        // equals the space after it, ink to ink, so the name sits centred
        // between the window buttons (or the filmstrip button) and the tools.
        let before = self.name_margin_before(multiple) + fit.ink.left;
        let after = fit.width - fit.ink.right + self.tool_margin(tools.first().copied());
        let (lead, to_name) = if zoom {
            let [lead, to_name, _] = doc::even_spaces(
                free - doc::ZOOM_PAIR - fit.width,
                [
                    self.name_margin_before(multiple) + zoom_left,
                    zoom_right + fit.ink.left,
                    after,
                ],
            );
            (lead, to_name)
        } else {
            let [lead, _] = doc::even_spaces(free - fit.width, [before, after]);
            (lead, 0.)
        };
        let name = popover::anchored_popover(
            name,
            self.name_panel(),
            popover::Placement::Name {
                bar_bottom: doc::HEIGHT,
            },
            true,
            Message::Named(false),
        );

        #[cfg(target_os = "macos")]
        let (share, drag) = (
            Some(Message::Share),
            (!self.fullscreen).then_some(Message::BarPressed),
        );
        #[cfg(not(target_os = "macos"))]
        let (share, drag) = (None, None);
        let more = doc::tool(
            Glyph::More,
            crate::fl!("reading-more"),
            Some(Message::ToggleOverflow),
            self.overflow_open,
            doc::PITCH,
        );
        let more = popover::anchored_popover(
            more,
            self.overflow_open.then(|| self.more(&hidden)),
            popover::Placement::DocumentMore,
            true,
            Message::CloseOverflow,
        );
        let split_button = split.then(|| {
            let button = doc::tool(
                Glyph::Split,
                bar::split::tip(true),
                Some(Message::Reading(controls::Control::SplitOptions(true))),
                true,
                doc::PITCH,
            );
            self.reading.split_options_card(button, Message::Reading, || self.more_panel(Group::Split))
        });
        let mut controls = doc::leading(leading, split_button).push(space().width(lead));
        if zoom {
            controls = controls
                .push(doc::zoom_pair(
                    Some(Message::ZoomOut),
                    Some(Message::ZoomIn),
                ))
                .push(space().width(to_name));
        }
        let controls = controls
            .push(name)
            .push(space().width(Fill))
            .extend(tools.iter().map(|tool| self.tool(*tool, false)))
            .push(doc::tool(
                Glyph::Share,
                crate::fl!("menu-share"),
                share,
                false,
                doc::PITCH,
            ))
            .push(more);
        doc::bar(controls, drag, false)
    }

    /// The room from the window buttons' ink (or the filmstrip button's
    /// symbol) to where the space before the name, or the zoom pair, starts.
    fn name_margin_before(&self, multiple: bool) -> f32 {
        let edge = if multiple {
            (doc::LEADING - Glyph::Sidebar.width_at(doc::SCALE)) / 2.
        } else if self.active_split().is_some() {
            doc::tool_margin(Glyph::Split)
        } else {
            doc::TRAFFIC_LIGHT_ROOM - doc::WINDOW_BUTTONS_INK
        };
        edge + 8.
    }

    /// The room between the first tool's edge and its symbol (`None`:
    /// Share). Fit counts its fitted symbol in both states, so the name stays
    /// put while zooming.
    fn tool_margin(&self, tool: Option<Tool>) -> f32 {
        match tool {
            None => doc::tool_margin(Glyph::Share),
            Some(Tool::Fit) => doc::tool_margin(Glyph::Page),
            // The bundled symbols drawn for Play and Grid.
            Some(Tool::Play | Tool::Grid) => (doc::PITCH - 20.) / 2.,
            Some(Tool::Rotate) => doc::tool_margin(Glyph::RotateLeft),
            Some(Tool::Laser) => doc::tool_margin(Glyph::Laser),
            Some(Tool::Markup) => doc::tool_margin(Glyph::Pen),
            // The background chooser's field, inside six points of padding.
            Some(Tool::Backdrop) => 6.,
        }
    }

    fn detail_line(
        &self,
        room: f32,
        frames: usize,
    ) -> (Element<'_, Message>, doc::SecondLine) {
        let format = match self.items[self.current].source {
            Source::Svg => "SVG".into(),
            Source::Raster(_) => self
                .current_path()
                .extension()
                .map_or_else(String::new, |ext| ext.to_string_lossy().to_uppercase()),
        };
        let mut details = Vec::new();
        let has_position = self.order.len() > 1;
        if has_position {
            details.push(crate::fl!(
                "image-position",
                current = (self.photo_position() + 1),
                total = self.order.len()
            ));
        }
        let declared_size = !self.is_svg()
            || self
                .shown()
                .and_then(|shown| shown.image.svg.as_ref())
                .is_some_and(prev_image::svg::Svg::declares_size);
        if let Some((width, height)) = self.items[self.current].size.filter(|_| declared_size) {
            details.push(crate::fl!(
                "image-dimensions",
                width = width,
                height = height
            ));
        } else if self.is_svg() {
            details.push(crate::fl!("reading-vector"));
        }
        details.push(format);
        if frames > 1 {
            details.push(crate::fl!(
                "image-frame-position",
                current = (self.frame + 1),
                total = frames
            ));
        }
        let edited = self.edited();
        let status = if self.is_early_preview() {
            crate::fl!("reading-preparing")
        } else if edited {
            crate::fl!("reading-edited")
        } else {
            String::new()
        };
        let font = ui::font::TEXT;
        // Keep the folder/filmstrip counter first and drop secondary details
        // from the right as the window narrows so "3 of 42" survives longest.
        let min_keep = usize::from(has_position);
        let max_keep = if self.chrome.narrow.get() && room < 155. && !self.is_svg() {
            min_keep
        } else {
            details.len()
        };
        let details = (min_keep..=max_keep)
            .rev()
            .find_map(|count| {
                let mut detail = details[..count].join(" · ");
                if !detail.is_empty() && !status.is_empty() {
                    detail.push_str(" · ");
                }
                (doc::measure(&format!("{detail}{status}"), 12.5, font) <= room
                    || count == min_keep)
                    .then_some(detail)
            })
            .unwrap_or_default();
        let second = doc::second_line(&[&details, &status]);
        let line = row![
            doc::subtitle(details),
            text(status)
                .size(12.5)
                .shaping(text::Shaping::Advanced)
                .wrapping(text::Wrapping::None)
                .style(move |t| text::Style {
                    color: Some(if edited {
                        doc::link(t)
                    } else {
                        bar::paper_hint(t)
                    }),
                }),
        ];
        (line.into(), second)
    }

    fn name_panel(&self) -> Option<Element<'_, Message>> {
        let name = self.chrome.name.as_ref()?;
        #[cfg(target_os = "macos")]
        {
            Some(doc::name_popover_card(
                self.current_path(),
                self.chrome.name_id.clone(),
                &name.draft,
                name.waiting,
                Message::ImageNamed,
                Message::ImageRename,
                Message::RevealFile,
            ))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = name;
            let (folder, _) = crate::rename::folder_labels(self.current_path());
            Some(
                container(
                    column![
                        text(self.filename()).size(15).font(bar::name_font()),
                        text(folder).size(11),
                    ]
                    .spacing(6),
                )
                .padding(12)
                .width(Fill)
                .style(bar::menu_surface)
                .into(),
            )
        }
    }

    fn backdrop_control(&self, labels: bool) -> Element<'_, Message> {
        let chosen = self.backdrop();
        let items: Vec<Element<'_, Message>> = Backdrop::ALL.into_iter().map(|backdrop| {
            let size = if labels { 12. } else { 14. };
            let chosen_here = backdrop == chosen;
            let chip: Element<'_, Message> = if backdrop == Backdrop::Check {
                canvas(Check {
                    tile: 3.5,
                    swatch: true,
                    ring: chosen_here,
                })
                .width(size)
                .height(size)
                .into()
            } else {
                container(space().width(size).height(size))
                    .style(move |theme| {
                        use iced::gradient::Linear;
                        let ring = bar::tone(theme, 0x000000, 0xffffff).scale_alpha(
                            if theme.extended_palette().is_dark {
                                0.3
                            } else {
                                0.12
                            },
                        );
                        // Chosen in dark mode, the swatch's own edge is the
                        // inner point of the 2-point accent ring.
                        let ring = if chosen_here && theme.extended_palette().is_dark {
                            bar::accent(theme)
                        } else {
                            ring
                        };
                        let style = container::Style::default()
                            .border(iced::border::rounded(8).width(1).color(ring));
                        if backdrop == Backdrop::Warm {
                            let warm = bar::tone(theme, 0xf2f1ee, 0xf2f1ee);
                            let dark = bar::tone(theme, 0x242529, 0x242529);
                            style.background(
                                Linear::new(iced::Degrees(135.))
                                    .add_stop(0., warm)
                                    .add_stop(0.499, warm)
                                    .add_stop(0.5, dark)
                                    .add_stop(1., dark),
                            )
                        } else {
                            style.background(backdrop.color(theme))
                        }
                    })
                    .into()
            };
            // In dark mode the chosen swatch also gets a 2-point accent ring:
            // the selected segment alone is too close to its well to see.
            // The outer point is drawn here, around one point of padding
            // (all the 30-point well has room for without squashing the
            // swatch); the inner point is the swatch's own edge, drawn in
            // the accent too.
            let chip: Element<'_, Message> = container(chip)
                .padding(1)
                .style(move |theme| {
                    let ring = chosen_here && theme.extended_palette().is_dark;
                    container::Style::default().border(
                        iced::border::rounded(9)
                            .width(if ring { 2 } else { 0 })
                            .color(if ring {
                                bar::accent(theme)
                            } else {
                                Color::TRANSPARENT
                            }),
                    )
                })
                .into();
            if labels {
                // In a menu: one 28-point row per background, its name at
                // 13 points and a check on the chosen one.
                let chosen = backdrop == chosen;
                let check: Element<'_, Message> = if chosen {
                    ui::icon(Icon::Check, 14.0)
                        .style(|theme| text::Style {
                            color: Some(bar::active_ink(theme)),
                        })
                        .into()
                } else {
                    space().width(14.0).into()
                };
                let help = match backdrop {
                    Backdrop::Warm => {
                        "Match the background to the window’s light or dark theme."
                    }
                    Backdrop::Light => "Preview the image against white.",
                    Backdrop::Dark => "Preview the image against a dark background.",
                    Backdrop::Check => "Use a checkerboard to see which parts are transparent.",
                };
                return controls::explain(
                    button(
                        row![
                            container(chip).center_x(16).center_y(16),
                            text(backdrop.label())
                                .size(13)
                                .wrapping(text::Wrapping::None)
                                .width(Fill),
                            check,
                        ]
                        .spacing(8)
                        .height(Fill)
                        .align_y(Center),
                    )
                    .width(Fill)
                    .height(28)
                    .padding([0, 7])
                    .on_press(Message::Backdrop(backdrop))
                    .style(|t, status| bar::menu_row_style(t, status, false)),
                    help,
                );
            }
            bar::hover(
                doc::segment(chip, backdrop == chosen, Message::Backdrop(backdrop)),
                shortcuts::hint(backdrop.tip(), Action::CycleBackdrop(false)),
            )
        }).collect();
        if labels {
            return iced::widget::Column::with_children(items).width(Fill).into();
        }
        let items = row(items).align_y(Center);
        ui::drag_region::no_drag(iced::widget::opaque(
            container(items)
                .width(Length::Fixed(128.))
                .height(30)
                .padding(2)
                .align_y(Center)
                .style(doc::field),
        ))
    }

    fn more(&self, hidden: &[Tool]) -> Element<'_, Message> {
        let commands = self.reading.commands(self.open_menu.is_open());
        let group = |panel, value: &str, enabled| {
            self.reading
                .flyout(panel, value, enabled, Message::Reading, |p| {
                    self.more_panel(p)
                })
        };
        let editable = self.can_edit_current() && !self.marked();
        let svg = self.is_svg();
        let loaded = self.shown().is_some();
        // Back to Start in one step, first in the menu.
        let mut menu = column![
            commands.row(
                Icon::GridView,
                crate::fl!("menu-start-screen"),
                "",
                Some(Message::StartScreen),
                "View recent documents and choose a file to open.",
            ),
            doc::divider(),
        ];
        let hidden_tools: Vec<_> = hidden
            .iter()
            .filter(|tool| **tool != Tool::Backdrop)
            .collect();
        if !hidden_tools.is_empty() {
            menu = menu
                .push(doc::menu_label(crate::fl!("reading-tools")))
                .push(
                    container(row(hidden_tools
                        .into_iter()
                        .map(|tool| self.tool(*tool, true))))
                    .width(Fill)
                    .padding(2)
                    .style(doc::field),
                )
                .push(doc::divider());
        }
        let copy_key = shortcuts::label(Action::Copy).unwrap_or_default();
        let save_key = shortcuts::label(Action::Save).unwrap_or_default();
        if !svg {
            let editor = self
                .shown()
                .and_then(|shown| shown.editor.as_ref())
                .filter(|_| editable);
            menu = menu
                .push(commands.pair(
                    (
                        Icon::Undo,
                        crate::fl!("image-undo"),
                        Action::Undo,
                        editor
                            .is_some_and(|e| e.stack.can_undo())
                            .then_some(Message::Edit(Edit::Undo)),
                    ),
                    (
                        Icon::Redo,
                        crate::fl!("image-redo"),
                        Action::Redo,
                        editor
                            .is_some_and(|e| e.stack.can_redo())
                            .then_some(Message::Edit(Edit::Redo)),
                    ),
                ))
                .push(doc::divider());
        }
        let fit = match self.fit {
            Fit::Fit => crate::fl!("menu-zoom-to-fit"),
            _ => String::new(),
        };
        menu = menu.push(group(Group::Display, &fit, true));
        menu = menu.push(group(Group::Backdrop, &self.backdrop().label(), true));
        #[cfg(target_os = "macos")]
        let assistant = Message::OpenReadingAssistant;
        #[cfg(not(target_os = "macos"))]
        let assistant = Message::ToggleAssistant;
        let split_active = self.active_split().is_some();
        let laser_active = self.laser.active;
        let laser_row = button(
            row![
                container(bar::laser_icon(
                    15,
                    if laser_active {
                        bar::SymbolTint::Active
                    } else {
                        bar::SymbolTint::Ink
                    },
                ))
                .width(15)
                .center_x(15)
                .center_y(15),
                text(crate::fl!("laser-pointer"))
                    .size(12)
                    .wrapping(text::Wrapping::None)
                    .style(move |t| text::Style {
                        color: Some(if laser_active {
                            bar::accent(t)
                        } else {
                            bar::ink(t)
                        }),
                    }),
                space().width(Fill),
                text(crate::shortcuts::label(crate::shortcuts::Action::LaserPointer).unwrap_or_default()).size(bar::MENU_SHORTCUT_SIZE).style(|t| text::Style {
                    color: Some(doc::menu_hint(t)),
                }),
            ]
            .spacing(7)
            .height(Fill)
            .align_y(Center),
        )
        .width(Fill)
        .height(26)
        .padding([0, 7])
        .style(move |t, status| bar::menu_row_style(t, status, laser_active))
        .on_press(Message::Laser(crate::pdf::window::laser::Event::Toggle));
        menu = menu
            .push(group(
                Group::Split,
                if split_active { "On" } else { "" },
                !self.marked(),
            ))
            .push(self.reading.locks_row(Message::Reading, true))
            .extend((!svg).then(|| group(Group::Tools, "", true)))
            .push(doc::divider())
            .push(commands.laser(laser_row, laser_active))
            .push(bar::open_menu::open_file_row(
                &self.open_menu,
                &self.recent_files,
                9.,
                Message::OpenMenu,
            ))
            .push(commands.row(
                Icon::SmartToy,
                crate::fl!("assistant-title"),
                "",
                Some(assistant),
                "Open or choose your reading assistant.",
            ))
            .push(doc::divider())
            .push(commands.row(
                Icon::ContentCopy,
                if svg {
                    "Copy as PNG @2x".to_owned()
                } else {
                    crate::fl!("reading-copy-image")
                },
                &copy_key,
                (!self.is_early_preview() && self.shown().is_some()).then_some(Message::CopyImage),
                if svg {
                    "Copy a PNG at twice the original width and height."
                } else {
                    "Copy the image so you can paste it elsewhere."
                },
            ));
        menu = if svg {
            menu.push(commands.row(
                Icon::ContentCopy,
                "Copy SVG Source",
                "",
                Some(Message::CopySvg),
                "Copy the original SVG code to the clipboard.",
            ))
            .push(doc::divider())
            .push(commands.row(
                Icon::FileExport,
                "Export PNG @2x…",
                "",
                loaded.then_some(Message::QuickExportSvg2x),
                "Save a PNG at twice the original width and height.",
            ))
        } else {
            menu.push(commands.row(
                Icon::Output,
                crate::fl!("reading-save"),
                &save_key,
                (self.edited() && self.can_edit_current()).then_some(Message::Save),
                "Save your changes to this file.",
            ))
        };
        let ready = loaded || self.is_early_preview();
        doc::menu(
            menu.push(commands.pair(
                (
                    Icon::FileExport,
                    if svg {
                        crate::fl!("reading-export-image")
                    } else {
                        crate::fl!("reading-export")
                    },
                    Action::Export,
                    ready.then_some(Message::Export),
                ),
                (
                    Icon::Print,
                    crate::fl!("reading-print"),
                    Action::Print,
                    ready.then_some(Message::Print),
                ),
            ))
            .push(doc::divider())
            .push(commands.footer(Message::Tips(true), Message::OpenSettings)),
        )
    }

    /// The image options beside the More menu.
    fn more_panel(&self, group: Group) -> Element<'_, Message> {
        let editable = self.can_edit_current() && !self.marked();
        let rows = match group {
            Group::Backdrop => column![self.backdrop_control(true)],
            Group::Display => {
                let free = !self.reading.locks.zoom;
                column![]
                    .push(controls::explain(
                        controls::choice_row(
                            Icon::FitPage,
                            crate::fl!("menu-zoom-to-fit"),
                            &shortcuts::label(Action::ZoomToFit).unwrap_or_default(),
                            self.fit == Fit::Fit,
                            free.then_some(Message::FitToWindow),
                        ),
                        "Show the entire image in the available space.",
                    ))
                    .push(controls::explain(
                        controls::choice_row(
                            Icon::OneToOne,
                            crate::fl!("menu-actual-size"),
                            &shortcuts::label(Action::ActualSize).unwrap_or_default(),
                            self.fit == Fit::Zoom(1.),
                            free.then_some(Message::ActualSize),
                        ),
                        "Return the image to its original size.",
                    ))
                    .push(doc::divider())
                    .push(controls::explain(
                        doc::menu_row(
                            Icon::Info,
                            crate::fl!("reading-image-details"),
                            &shortcuts::label(Action::Inspector).unwrap_or_default(),
                            Some(Message::TogglePanel(Panel::Inspector)),
                        ),
                        "Show or hide information about this image.",
                    ))
                    .push(doc::divider())
                    .push(self.reading.speed_section(Message::Reading))
            }
            Group::Tools => column![
                controls::explain(
                    doc::menu_row(
                        Icon::Crop,
                        crate::fl!("reading-crop"),
                        &shortcuts::label(Action::Crop).unwrap_or_default(),
                        editable.then_some(Message::StartCrop),
                    ),
                    "Choose which part of the picture to keep."
                ),
                controls::explain(
                    doc::menu_row(
                        Icon::Tune,
                        crate::fl!("reading-adjust-color"),
                        &shortcuts::label(Action::AdjustColor).unwrap_or_default(),
                        editable.then_some(Message::TogglePanel(Panel::AdjustColor)),
                    ),
                    "Adjust light and color in the photo."
                ),
                controls::explain(
                    doc::menu_row(
                        Icon::AspectRatio,
                        crate::fl!("reading-resize"),
                        &shortcuts::label(Action::ResizeImage).unwrap_or_default(),
                        editable.then_some(Message::TogglePanel(Panel::AdjustSize)),
                    ),
                    "Change the picture’s pixel dimensions."
                ),
                doc::divider(),
                doc::menu_label(crate::fl!("reading-rotate-flip")),
                container(
                    row![
                        controls::explain(
                            container(bar::boxed_glyph(
                                Glyph::RotateLeft,
                                shortcuts::hint(
                                    crate::fl!("reading-rotate-left"),
                                    Action::RotateLeft
                                ),
                                editable.then_some(Message::Edit(Edit::RotateLeft)),
                                false,
                                44.,
                                bar::BarScale::Standard
                            ))
                            .width(Fill)
                            .center_x(Fill),
                            "Turn the photo a quarter turn to the left."
                        ),
                        controls::explain(
                            container(bar::boxed_glyph(
                                Glyph::Rotate,
                                shortcuts::hint(
                                    crate::fl!("reading-rotate-right"),
                                    Action::RotateRight
                                ),
                                editable.then_some(Message::Edit(Edit::RotateRight)),
                                false,
                                44.,
                                bar::BarScale::Standard
                            ))
                            .width(Fill)
                            .center_x(Fill),
                            "Turn the photo a quarter turn to the right."
                        ),
                        controls::explain(
                            container(bar::document_tool(
                                Icon::Flip,
                                shortcuts::hint(
                                    crate::fl!("reading-flip-horizontal"),
                                    Action::FlipHorizontal
                                ),
                                false,
                                editable.then_some(Message::Edit(Edit::FlipHorizontal))
                            ))
                            .width(Fill)
                            .center_x(Fill),
                            "Mirror the photo from left to right."
                        ),
                        controls::explain(
                            container(bar::document_tool(
                                Icon::FlipVertical,
                                shortcuts::hint(
                                    crate::fl!("reading-flip-vertical"),
                                    Action::FlipVertical
                                ),
                                false,
                                editable.then_some(Message::Edit(Edit::FlipVertical))
                            ))
                            .width(Fill)
                            .center_x(Fill),
                            "Flip the photo from top to bottom."
                        ),
                    ]
                    .width(Fill)
                    .align_y(Center),
                )
                .padding(2)
                .style(doc::field),
            ],
            Group::Split => self.reading.split_rows(
                controls::SplitActions {
                    active: self.active_split(),
                    close: Message::ToggleSplitView,
                    orient: Message::ToggleSplitOrientation,
                    swap: Some(Message::Side(crate::ui::Outside::new(Action::SwapSides))),
                    link: (self.reading.paired || self.split_view_active()).then_some(Message::LinkScrolling),
                },
                Message::Reading,
            ),
            Group::Locks => unreachable!("shared reading controls own these rows"),
            Group::Layout | Group::Paper => column![],
        };
        controls::panel(group, rows)
    }

    pub(super) fn sidebar_view(&self) -> Element<'_, Message> {
        let entries = self.order.iter().map(|&index| {
            let item = &self.items[index];
            let key = (index, item.load, &item.path, item.size, item.source == Source::Svg,
                item.thumbnail.as_ref().map(|h| h.id()), index == self.current, ui::component::tooltips_suppressed());
            container(iced::widget::lazy(key, move |key| -> Element<'static, Message> {
                let (width, height) = item.size.map_or((98., 73.5), |(w, h)| {
                    let scale = 98. / w.max(h).max(1) as f32;
                    (w as f32 * scale, h as f32 * scale)
                });
                let picture: Element<'_, Message> = if let Some(handle) = &item.thumbnail {
                    image(handle.clone())
                        .width(width)
                        .height(height)
                        .border_radius(3)
                        .into()
                } else {
                    space().width(width).height(height).into()
                };
                let picture = if item.source == Source::Svg {
                    stack![
                        canvas(Check {
                            tile: 8.,
                            swatch: false,
                            ring: false,
                        })
                        .width(width)
                        .height(height),
                        picture
                    ]
                    .into()
                } else {
                    picture
                };
                let current = index == self.current;
                let framed = container(picture).style(move |theme| {
                    let color = if current {
                        bar::accent(theme)
                    } else {
                        Color::BLACK.scale_alpha(0.18)
                    };
                    container::Style::default()
                        .border(
                            iced::border::rounded(3)
                                .width(if current { 2. } else { 0.5 })
                                .color(color),
                        )
                        .shadow(iced::Shadow {
                            color: Color::BLACK.scale_alpha(0.14),
                            offset: iced::Vector::new(0., 1.),
                            blur_radius: 3.,
                        })
                });
                let stem = item
                    .path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default();
                let font = if current {
                    bar::name_font()
                } else {
                    ui::font::TEXT
                };
                let name = bar::fit_name(stem, |name| {
                    doc::measure(name, FILMSTRIP_NAME_SIZE, font) <= 98.
                });
                let shortened = name != stem;
                let label = text(name)
                    .size(FILMSTRIP_NAME_SIZE)
                    .font(font)
                    .wrapping(text::Wrapping::None)
                    .style(move |theme| text::Style {
                        color: Some(if current {
                            doc::link(theme)
                        } else {
                            bar::ink(theme)
                        }),
                    });
                let face = container(column![framed, label].align_x(Center).spacing(4))
                    .center_x(Fill)
                    .padding(iced::Padding {
                        top: 7.,
                        right: 7.,
                        bottom: 4.,
                        left: 7.,
                    })
                    .style(move |theme| {
                        let style = container::Style::default().border(iced::border::rounded(8));
                        if current {
                            style.background(doc::selected(theme))
                        } else {
                            style
                        }
                    });
                let entry = mouse_area(face)
                    .on_press(Message::SidebarPressed(index))
                    .interaction(iced::mouse::Interaction::Pointer);
                let entry = doc::on_context(entry.into(), move |at| {
                    Message::FilmstripContext(Some((index, at)))
                });
                let entry = if shortened && !key.7 {
                    let name = item.path.file_name().unwrap_or_default().to_string_lossy();
                    bar::file_reveal(entry, name.into_owned(), None, bar::FilePlacement::Beside)
                } else {
                    entry
                };
                Element::new(ui::bound::Bound::new((index, item.load), entry))
            })).width(Fill).into()
        });
        let list = mouse_area(column(entries).spacing(6).padding(10).width(Fill))
            .on_move(Message::SidebarMoved)
            .on_release(Message::SidebarReleased);
        let scroll = component::scroll(list)
            .id(self.sidebar_id.clone())
            .height(Fill)
            .into();
        let target = self
            .chrome
            .filmstrip_context
            .filter(|(index, _)| *index < self.items.len());
        doc::context_overlay(
            scroll,
            target.map(|(_, at)| at),
            || self.filmstrip_context_menu(target.map(|(index, _)| index)),
            Message::FilmstripContext(None),
        )
    }

    fn copy_image_at(&mut self, index: usize) -> Task<Message> {
        self.chrome.context = None;
        self.chrome.filmstrip_context = None;
        if index >= self.items.len() || self.item_is_early_preview(index) {
            return Task::none();
        }
        let commit = if index == self.current {
            self.cancel_crop();
            self.settle_edits()
        } else {
            Task::none()
        };
        let file_path = self
            .item_matches_clean_disk_file(index)
            .then(|| self.items[index].path.clone());
        let drawn = if let Some(svg) = self
            .item_shown(index)
            .and_then(|shown| shown.image.svg.clone())
        {
            Task::perform(
                spawn(move || {
                    let (w, h) = svg.size();
                    let max_side = w.max(h).max(1.0);
                    let scale = 2.0f32.min(4096.0 / max_side);
                    svg.render(scale)
                        .map_err(|error| crate::i18n::Describe::describe(&error))
                }),
                move |result| {
                    Message::Copied(
                        file_path,
                        result.unwrap_or_else(|_| Err(crate::fl!("image-loading-stopped"))),
                    )
                },
            )
        } else if let Some(frame) = self.printed_frame_at(index) {
            Task::perform(
                self.marked_frame(index, frame, crate::fl!("image-loading-stopped")),
                move |result| Message::Copied(file_path, result),
            )
        } else {
            Task::none()
        };
        Task::batch([commit, drawn])
    }

    fn filmstrip_context_menu<'a>(&self, target: Option<usize>) -> Element<'a, Message> {
        let Some(target) = target.filter(|&index| index < self.items.len()) else {
            return doc::menu(column![]);
        };
        let mut menu = column![];
        #[cfg(target_os = "macos")]
        {
            menu = menu.push(doc::menu_row(
                Icon::FolderOpen,
                crate::fl!("reading-reveal-file"),
                "",
                Some(Message::FilmstripReveal(target)),
            ));
        }
        menu = menu.push(doc::menu_row(
            Icon::ContentCopy,
            crate::fl!("reading-copy-image"),
            "",
            (!self.item_is_early_preview(target) && self.item_shown(target).is_some())
                .then_some(Message::FilmstripCopyImage(target)),
        ));
        let editable = self.item_editable(target) && !self.item_is_marked(target);
        if !self.item_is_svg(target) && editable {
            menu = menu
                .push(doc::divider())
                .push(doc::menu_row(
                    Icon::RotateLeft,
                    crate::fl!("reading-rotate-left"),
                    "",
                    Some(Message::FilmstripEdit(target, Edit::RotateLeft)),
                ))
                .push(doc::menu_row(
                    Icon::RotateRight,
                    crate::fl!("reading-rotate-right"),
                    "",
                    Some(Message::FilmstripEdit(target, Edit::RotateRight)),
                ));
        }
        doc::menu(menu)
    }

    pub(super) fn with_canvas_chrome<'a>(
        &self,
        canvas: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let backdrop = self.backdrop();
        let background: Element<'_, Message> = if backdrop == Backdrop::Check {
            iced::widget::canvas(Check {
                tile: 8.,
                swatch: false,
                ring: false,
            })
            .width(Fill)
            .height(Fill)
            .into()
        } else {
            container(space().width(Fill).height(Fill))
                .style(move |theme| container::Style::default().background(backdrop.color(theme)))
                .into()
        };
        let mut layers = stack![background, canvas];
        if self.cropping {
            layers = layers.push(self.crop_bar());
        }
        let content = doc::with_context(
            layers.into(),
            self.chrome.context,
            || self.context_menu(),
            Message::Context,
        );
        Element::new(ui::bound::Bound::new(
            (self.current, self.items[self.current].load),
            content,
        ))
    }

    fn crop_bar<'a>(&self) -> Element<'a, Message> {
        let crop = self.crop();
        let caption = crop.map_or_else(
            || crate::fl!("reading-crop-start"),
            |crop| {
                format!(
                    "{} × {}",
                    doc::grouped_number(crop.width),
                    doc::grouped_number(crop.height)
                )
            },
        );
        let control = |caption: String, primary: bool, message: Option<Message>| {
            let enabled = message.is_some();
            button(
                container(text(caption).size(12).font(if primary {
                    bar::name_font()
                } else {
                    ui::font::TEXT
                }))
                .center_y(28),
            )
            .padding([0, 10])
            .height(28)
            .on_press_maybe(message)
            .style(move |theme, status| {
                let background = if primary && enabled {
                    bar::cta_fill(theme, status)
                } else if enabled && status == button::Status::Pressed {
                    bar::tone(theme, 0xdcdfe4, 0x3f4248)
                } else {
                    bar::field(theme)
                };
                let foreground = if primary && enabled {
                    Color::WHITE
                } else if enabled {
                    bar::title(theme)
                } else {
                    bar::disabled_ink(theme)
                };
                button::Style {
                    background: Some(background.into()),
                    text_color: foreground,
                    border: iced::border::rounded(8),
                    ..Default::default()
                }
            })
        };
        let mut body = row![
            ui::icon(Icon::Crop, 15),
            text(caption).size(12).font(if crop.is_some() {
                bar::name_font()
            } else {
                ui::font::TEXT
            })
        ]
        .spacing(10)
        .align_y(Center);
        if crop.is_some() && self.view.2 >= 520. {
            body = body.push(text(crate::fl!("reading-crop-adjust")).size(12));
        }
        body = body
            .push(control(
                crate::fl!("reading-cancel"),
                false,
                Some(Message::CancelCrop),
            ))
            .push(control(
                crate::fl!("reading-crop-apply"),
                true,
                crop.map(|_| Message::ApplyCrop),
            ));
        container(
            container(body)
                .height(40)
                .align_y(Center)
                .padding(iced::Padding {
                    top: 0.,
                    right: 6.,
                    bottom: 0.,
                    left: 12.,
                })
                .style(bar::menu_surface),
        )
        .center_x(Fill)
        .padding(iced::padding::top(12))
        .into()
    }

    fn context_menu<'a>(&self) -> Element<'a, Message> {
        let is_svg = self.is_svg();
        let mut menu = column![doc::menu_row(
            Icon::ContentCopy,
            if is_svg {
                "Copy as PNG @2x".to_owned()
            } else {
                crate::fl!("reading-copy-image")
            },
            "",
            (!self.is_early_preview() && self.shown().is_some()).then_some(Message::CopyImage)
        )];
        let animated = self.shown().is_some_and(|s| s.image.frames.len() > 1);
        if is_svg {
            menu = menu
                .push(doc::menu_row(
                    Icon::ContentCopy,
                    "Copy SVG Source",
                    "",
                    Some(Message::CopySvg),
                ))
                .push(doc::divider())
                .push(doc::menu_row(
                    Icon::FileExport,
                    "Export PNG @2x…",
                    "",
                    self.shown().is_some().then_some(Message::QuickExportSvg2x),
                ))
                .push(doc::menu_row(
                    Icon::FileExport,
                    crate::fl!("reading-export-image"),
                    "",
                    self.shown().is_some().then_some(Message::Export),
                ));
        } else if animated {
            let playing = self.chrome.playing.unwrap_or(true);
            menu = menu.push(doc::divider()).push(doc::menu_row(
                if playing {
                    Icon::Pause
                } else {
                    Icon::PlayArrow
                },
                if playing {
                    crate::fl!("reading-pause")
                } else {
                    crate::fl!("reading-play")
                },
                "",
                Some(Message::TogglePlayback),
            ));
        } else {
            let editable = self.can_edit_current() && !self.marked();
            menu = menu
                .push(doc::divider())
                .push(doc::menu_row(
                    Icon::Tune,
                    "Sharpen Image",
                    "",
                    (editable && self.color.sharpness < 1.).then_some(Message::Edit(Edit::Sharpen)),
                ))
                .push(doc::menu_row(
                    Icon::RotateLeft,
                    crate::fl!("reading-rotate-left"),
                    &shortcuts::label(Action::RotateLeft).unwrap_or_default(),
                    editable.then_some(Message::Edit(Edit::RotateLeft)),
                ))
                .push(doc::menu_row(
                    Icon::RotateRight,
                    crate::fl!("reading-rotate-right"),
                    &shortcuts::label(Action::RotateRight).unwrap_or_default(),
                    editable.then_some(Message::Edit(Edit::RotateRight)),
                ))
                .push(doc::menu_row(
                    Icon::Crop,
                    crate::fl!("reading-crop"),
                    &shortcuts::label(Action::Crop).unwrap_or_default(),
                    editable.then_some(Message::StartCrop),
                ))
                .push(doc::menu_row(
                    Icon::Edit,
                    crate::fl!("reading-markup"),
                    &shortcuts::label(Action::ShowMarkup).unwrap_or_default(),
                    self.can_edit_current().then_some(Message::ToggleMarkup),
                ));
        }
        #[cfg(target_os = "macos")]
        let share = Some(Message::Share);
        #[cfg(not(target_os = "macos"))]
        let share = None;
        doc::menu(
            menu.push(doc::divider())
                .push(doc::menu_row(
                    Icon::FitPage,
                    crate::fl!("reading-fit"),
                    "",
                    Some(Message::FitToWindow),
                ))
                .push(doc::menu_row(
                    Icon::OneToOne,
                    crate::fl!("reading-actual-size"),
                    "",
                    Some(Message::ActualSize),
                ))
                .push(doc::menu_row(
                    Icon::ZoomIn,
                    crate::fl!("reading-zoom-in"),
                    "",
                    Some(Message::ZoomIn),
                ))
                .push(doc::menu_row(
                    Icon::ZoomOut,
                    crate::fl!("reading-zoom-out"),
                    "",
                    Some(Message::ZoomOut),
                ))
                .push(doc::divider())
                .push(doc::menu_row(
                    Icon::Upload,
                    crate::fl!("reading-share"),
                    "",
                    share,
                ))
                .push(doc::menu_row(
                    Icon::Print,
                    crate::fl!("reading-print"),
                    "",
                    Some(Message::Print),
                )),
        )
    }

    pub(super) fn with_reading_dialog<'a>(
        &self,
        base: Element<'a, Message>,
    ) -> Element<'a, Message> {
        if let Some(version) = &self.chrome.revert {
            component::dialog(
                base,
                Some(Icon::History),
                crate::fl!("reading-revert-version"),
                crate::fl!("reading-revert-confirm"),
                vec![
                    doc::menu_row(
                        Icon::Close,
                        crate::fl!("reading-cancel"),
                        "",
                        Some(Message::CancelRevert),
                    ),
                    doc::menu_row(
                        Icon::History,
                        crate::fl!("reading-revert"),
                        "",
                        self.can_revert()
                            .then_some(Message::Revert(version.clone())),
                    ),
                ],
            )
        } else if self.chrome.tips {
            component::dialog(
                base,
                Some(Icon::Lightbulb),
                crate::fl!("reading-cove-tips"),
                if self.is_svg() {
                    crate::fl!("reading-svg-tips")
                } else {
                    crate::fl!("reading-photo-tips")
                },
                vec![doc::menu_row(
                    Icon::Close,
                    crate::fl!("reading-done"),
                    "",
                    Some(Message::Tips(false)),
                )],
            )
        } else {
            base
        }
    }
}

struct Check {
    tile: f32,
    swatch: bool,
    /// The chosen backdrop swatch: in dark mode, its edge is drawn in the
    /// accent as the inner point of its ring.
    ring: bool,
}

impl canvas::Program<Message> for Check {
    type State = (canvas::Cache, Cell<Option<(Color, Color, Option<Color>)>>);

    fn draw(
        &self,
        (cache, colors): &Self::State,
        renderer: &iced::Renderer,
        theme: &Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let (base, alternate) = if self.swatch {
            (Color::WHITE, bar::tone(theme, 0xbcc0c7, 0xbcc0c7))
        } else {
            (
                bar::tone(theme, 0xffffff, 0x2e3035),
                bar::tone(theme, 0xd9dce1, 0x1f2024),
            )
        };
        let edge = (self.ring && theme.extended_palette().is_dark).then(|| bar::accent(theme));
        // The pattern moves neither with the image nor with scrolling.
        if colors.replace(Some((base, alternate, edge))) != Some((base, alternate, edge)) {
            cache.clear();
        }
        vec![cache.draw(renderer, bounds.size(), |frame| {
            frame.fill_rectangle(iced::Point::ORIGIN, bounds.size(), base);
            let columns = (bounds.width / self.tile).ceil() as usize;
            let rows = (bounds.height / self.tile).ceil() as usize;
            for y in 0..rows {
                for x in (1 - y % 2..columns).step_by(2) {
                    frame.fill_rectangle(
                        iced::Point::new(x as f32 * self.tile, y as f32 * self.tile),
                        iced::Size::new(self.tile, self.tile),
                        alternate,
                    );
                }
            }
            if let Some(edge) = edge {
                frame.stroke(
                    &canvas::Path::rectangle(
                        iced::Point::new(0.5, 0.5),
                        iced::Size::new(bounds.width - 1., bounds.height - 1.),
                    ),
                    canvas::Stroke::default().with_width(1.).with_color(edge),
                );
            }
        })]
    }
}

/// The exact item and edit revision that a staged Share was requested for.
#[cfg(target_os = "macos")]
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct ShareOrigin {
    item: usize,
    load: u64,
    pixels: u64,
    markup: u64,
    metadata: u64,
}

#[cfg(target_os = "macos")]
#[derive(Debug, Clone)]
pub struct ShareCopy {
    pub directory: std::sync::Arc<tempfile::TempDir>,
    pub path: std::path::PathBuf,
}

#[cfg(target_os = "macos")]
impl ImageWindow {
    fn share_origin(&self) -> ShareOrigin {
        ShareOrigin {
            item: self.current,
            load: self.items[self.current].load,
            pixels: self
                .shown()
                .and_then(|s| s.editor.as_ref())
                .map_or(0, |editor| editor.generation),
            markup: self.markup().map_or(0, |markup| markup.window.edits()),
            metadata: self.items[self.current].metadata_revision,
        }
    }

    pub fn still_showing_share(&self, origin: ShareOrigin) -> bool {
        self.share_origin() == origin
            && !self
                .markup()
                .is_some_and(|markup| markup.window.is_typing())
            && !self.has_unsaved_metadata()
            && self.metadata_running == 0
            && !self.share_status().stale
    }

    /// File > Share uses the original when possible. When a marked-up or
    /// unwritable photo needs a rendered copy, prepare a private attachment.
    pub fn prepare_share(&mut self) -> Option<Task<Message>> {
        let needs_copy = self.markup().is_some_and(super::Markup::has_content)
            || (self.edited() && self.save_format().is_none());
        if !needs_copy {
            return None;
        }
        if self.share_status().stale {
            self.notice = Some(crate::fl!("rename-changed"));
            return Some(Task::none());
        }
        if self.has_unsaved_metadata() || self.metadata_running > 0 {
            self.notice = Some(crate::fl!("reading-save-metadata-first"));
            return Some(Task::none());
        }
        let Some(frame) = self.printed_frame() else {
            return Some(Task::none());
        };
        let mut origin = self.share_origin();
        let commit = self.items[self.current]
            .markup
            .as_mut()
            .map_or_else(Task::none, |markup| {
                let (task, typing) = markup.window.commit_markup_typing();
                origin.markup += typing;
                task.map(super::markup::wrap(origin.item))
            });
        let painted = self.marked_frame(origin.item, frame, crate::fl!("export-stopped"));
        let original = self.current_path().to_path_buf();
        let task = Task::perform(
            async move {
                let painted = painted.await?;
                spawn(move || {
                    let directory = tempfile::Builder::new()
                        .prefix("cove-share-")
                        .tempdir()
                        .map_err(|error| error.to_string())?;
                    let path = directory.path().join(editor::export_name(&original, "png"));
                    editor::export(&original, &painted, &path, super::SaveFormat::Png)?;
                    Ok(ShareCopy {
                        directory: std::sync::Arc::new(directory),
                        path,
                    })
                })
                .await
                .unwrap_or_else(|_| Err(crate::fl!("export-stopped")))
            },
            move |result| Message::SharePrepared(origin, result),
        );
        Some(Task::batch([commit, task]))
    }
}
