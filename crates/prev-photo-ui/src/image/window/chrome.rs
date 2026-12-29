//! The shared reading bar and image-only controls, bound to the shown item.

use iced::widget::{button, canvas, column, container, image, mouse_area, row, space, stack, text};
use iced::{Center, Color, Element, Fill, Length, Task, Theme};
use prev_store::versions::{Version, VersionStore};
use std::cell::Cell;

use super::{Edit, Fit, ImageWindow, Message, Panel, Source, editor, spawn};
use crate::shortcuts::{self, Action};
pub(super) use crate::ui::reading::actions::CanvasBackdrop as Backdrop;
use crate::ui::reading::controls::{self, Panel as Group};
use crate::ui::reading::rename::RenameController;
use crate::ui::reading::{self as bar, Glyph, document as doc};
use crate::ui::{self, Icon};

/// Photo names under the filmstrip thumbnails: 11 pt, the library's smallest
/// label, to fit a name in 98 pt and draw it.
pub(crate) const FILMSTRIP_NAME_SIZE: f32 = 11.0;

pub(super) struct State {
    pub backdrop: Option<Backdrop>,
    pub hand: bool,
    pub pixel_grid: bool,
    pub name: Option<RenameController>,
    pub name_id: iced::widget::Id,
    pub search: super::search::Search,
    pub context: Option<iced::Point>,
    /// Whether the right-click menu shows its View, Share and Print submenu.
    pub context_drill: bool,
    pub filmstrip_context: Option<(usize, iced::Point)>,
    pub revert: Option<Version>,
    /// File ▸ Revert To's sheet.
    pub versions: Option<bar::versions::Sheet>,
    pub narrow: Cell<bool>,
    more_tools: doc::MoreTools<MoreBar, Tool>,
    /// The Sharpen panel, while it takes the place of the open ⋯ menu.
    pub(super) sharpen: Option<super::sharpen::Open>,
    pub filmstrip_overlay: bool,
    pub playing: Option<bool>,
    pub rename_target: Option<(usize, u64)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            backdrop: None,
            hand: false,
            pixel_grid: false,
            name: None,
            name_id: iced::widget::Id::unique(),
            search: Default::default(),
            context: None,
            context_drill: false,
            filmstrip_context: None,
            revert: None,
            versions: None,
            narrow: Cell::new(false),
            more_tools: Default::default(),
            sharpen: None,
            filmstrip_overlay: false,
            playing: None,
            rename_target: None,
        }
    }
}

impl State {
    pub(super) fn clear_more_tools(&self) {
        self.more_tools.clear();
    }
}

#[derive(PartialEq)]
struct MoreBar {
    width: f32,
    current: usize,
    filmstrip: bool,
    svg: bool,
    animated: bool,
    markup: bool,
    laser: bool,
    fullscreen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    FitWidth,
    Fit,
    /// Beside Rotate Right where the PDF bar shows both arrows.
    RotateLeft,
    /// Rotate Right, the one rotate button, as on the PDF bar.
    Rotate,
    Play,
    Laser,
    Markup,
    /// First among the right-hand tools, or a row in `…`
    /// when the bar has no room for it.
    Assistant,
    /// Last on the bar, before `…`.
    Share,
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

/// The bar's tools for `width`. `wide` adds Rotate Left where the PDF bar
/// would show its wide arrangement ([`crate::pdf::window::wide_bar_fits`]).
fn layout(
    width: f32,
    filmstrip: bool,
    svg: bool,
    animated: bool,
    laser_active: bool,
    fullscreen: bool,
    wide: bool,
) -> (Vec<Tool>, Vec<Tool>, f32, f32) {
    let leading = if filmstrip { doc::LEADING } else { 0. };
    let fixed = doc::leading_room(fullscreen) + leading + 8. + 2. * doc::PITCH + doc::END;
    let mut tools = vec![Tool::Assistant, Tool::FitWidth, Tool::Fit];
    if svg {
        tools.push(Tool::Backdrop);
    } else if animated {
        tools.push(Tool::Play);
    }
    if wide {
        tools.push(Tool::RotateLeft);
    }
    tools.push(Tool::Rotate);
    if laser_active {
        tools.push(Tool::Laser);
    }
    tools.push(Tool::Markup);
    tools.push(Tool::Share);
    let mut hidden = Vec::new();
    // Keep Rotate on narrow photo bars. Fit Width and Fit stay together in More.
    let hide_order = &[
        Tool::Laser,
        Tool::RotateLeft,
        Tool::Assistant,
        Tool::Share,
        if svg { Tool::Rotate } else { Tool::FitWidth },
        if svg { Tool::FitWidth } else { Tool::Fit },
        if svg { Tool::Fit } else { Tool::Rotate },
        Tool::Backdrop,
        Tool::Play,
        Tool::Markup,
    ];
    let mut room = width - fixed - tools.iter().map(|tool| tool.width()).sum::<f32>();
    let mut hide = |tool: &Tool, room: &mut f32| {
        if let Some(i) = tools.iter().position(|t| t == tool) {
            *room += tools.remove(i).width();
            hidden.push(*tool);
        }
    };
    // The smallest window keeps an SVG bar to its name and the Laser.
    if svg && width <= 420. {
        for tool in hide_order.iter().filter(|&&t| t != Tool::Laser) {
            hide(tool, &mut room);
        }
    }
    for tool in hide_order {
        if room >= doc::NAME_FIRST + doc::NAME_GAP {
            break;
        }
        hide(tool, &mut room);
    }
    let free = room.max(0.);
    let room = (room - doc::NAME_GAP.min((room - doc::NAME_FIRST).max(0.))).max(0.);
    (tools, hidden, room, free)
}

mod backdrop;
use backdrop::Check;
mod filmstrip;
mod toolbar;

impl ImageWindow {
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
                if open && self.chrome.rename_target.is_some() {
                    return Task::none();
                }
                self.overflow = false;
                // A Folder Options pop-up never reopens with the menu.
                self.folder.choosing = None;
                return RenameController::toggle(
                    &mut self.chrome.name,
                    open,
                    || &self.items[self.current].path,
                    self.chrome.name_id.clone(),
                );
            }
            Message::Pointer(hand) => {
                return self
                    .shortcut(Action::Pointer(hand))
                    .unwrap_or_else(Task::none);
            }
            Message::Tips(open) => {
                self.dismiss_sheets();
                self.tips = open;
                self.overflow = false;
            }
            Message::MoreTips(more) => self.tips_more = more,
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
                self.overflow = false;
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
                    self.notice = Some(
                        "This photo changed. Check the updated picture before editing it.".into(),
                    );
                    return self.load_item_now(index);
                }
                // Editing from the strip opens this picture even without
                // navigating away from the current one.
                self.items[index].visited = true;
                return self.edit_at(index, edit);
            }
            Message::Copied(copying, result) => {
                let copied = result.and_then(|png| {
                    crate::paste::copy_png(copying.path.as_deref(), &png, copying.turn)
                });
                if let Err(error) = copied {
                    self.notice = Some(error);
                }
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
                if self.is_svg() && self.edited() {
                    self.overflow = false;
                    return if self.markup().is_some_and(super::Markup::may_have_notes) {
                        self.export()
                    } else {
                        self.save_svg_copy()
                    };
                }
                if self.edited()
                    && self.can_edit_current()
                    && (self.save_format().is_none() || self.marked())
                {
                    self.overflow = false;
                    return self.export();
                }
                if (self.edited() && self.can_edit_current())
                    || self.has_unsaved_pixel_edits()
                    || self.has_unsaved_metadata()
                {
                    return self.flush();
                }
            }
            Message::ContextDrill(open) => {
                self.chrome.context_drill = open && self.chrome.context.is_some();
            }
            Message::Context(open) => {
                self.chrome.context = open;
                self.chrome.context_drill = false;
                self.chrome.filmstrip_context = None;
                self.overflow = false;
            }
            Message::FilmstripContext(open) => {
                self.chrome.context = None;
                self.overflow = false;
                self.chrome.filmstrip_context = open.filter(|(index, _)| *index < self.items.len());
            }
            Message::AskRevert(version) => {
                if self.can_revert() {
                    self.chrome.revert = Some(version);
                }
            }
            Message::CancelRevert => {
                if self.chrome.revert.take().is_none() && self.restoring.is_none() {
                    self.chrome.versions = None;
                }
            }
            _ => unreachable!(),
        }
        Task::none()
    }

    /// The versions Revert To's sheet shows, once listed.
    pub fn versions_shown(&self) -> Option<&[Version]> {
        self.chrome.versions.as_ref()?.versions()
    }

    /// Whether the versions sheet or its question is open.
    pub(super) fn reverting(&self) -> bool {
        self.chrome.revert.is_some() || self.chrome.versions.is_some()
    }

    /// File ▸ Revert To: the versions, once everything shown is in the file.
    pub(super) fn show_versions(&mut self) -> Task<Message> {
        if self.is_svg()
            || self.reverting()
            || self.chrome.rename_target.is_some()
            || self.items[self.current].markup_starting
        {
            return Task::none();
        }
        // An empty Mark up session just closes. Marks need the reader's choice.
        let close = if self.markup().is_some_and(|markup| !markup.has_content()) {
            self.toggle_markup()
        } else {
            Task::none()
        };
        if self.marked() {
            self.notice = Some(crate::fl!("image-revert-markup"));
            return close;
        }
        self.chrome.context = None;
        self.overflow = false;
        self.chrome.versions = Some(bar::versions::Sheet::Saving);
        Task::batch([close, self.flush()])
    }

    /// Lists the versions as soon as the photo's edits are written, or gives
    /// up when they could not be, which a notice already says.
    pub(super) fn list_versions(&mut self) -> Task<Message> {
        if self.chrome.versions != Some(bar::versions::Sheet::Saving) {
            return Task::none();
        }
        match self.save_state() {
            crate::saving::SaveState::Failed => {
                self.chrome.versions = None;
                return Task::none();
            }
            // A caption waits for the pixels, and is written after them.
            crate::saving::SaveState::Owed => return self.flush_rest(),
            _ => {}
        }
        if !self.can_revert() || self.has_unsaved_metadata() {
            return Task::none();
        }
        self.chrome.versions = Some(bar::versions::Sheet::Listing);
        let item = &self.items[self.current];
        let (load, path) = (item.load, item.path.clone());
        Task::perform(
            spawn(move || {
                VersionStore::default_location().map_or_else(Vec::new, |store| store.offered(&path))
            }),
            move |versions| Message::VersionsListed(load, versions.unwrap_or_default()),
        )
    }

    pub(super) fn can_revert(&self) -> bool {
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

    pub(super) fn update_name(&mut self, message: Message) -> Task<Message> {
        use prev_pdf::worker::RenameMove;
        match message {
            Message::ImageNamed(value) => RenameController::input(&mut self.chrome.name, value),
            Message::RevealFile => {
                self.chrome.filmstrip_context = None;
                RenameController::reveal(&mut self.chrome.name, &self.items[self.current].path);
            }
            Message::FilmstripReveal(index) => {
                self.chrome.filmstrip_context = None;
                if let Some(item) = self.items.get(index) {
                    crate::recents_macos::reveal(&item.path);
                }
            }
            Message::ImageRename => {
                if self
                    .shared_files
                    .get(&self.current)
                    .is_some_and(|file| file.shared())
                {
                    self.notice =
                        Some("Close the other tabs for this photo before renaming it.".into());
                    return Task::none();
                }
                if !self
                    .chrome
                    .name
                    .as_ref()
                    .is_some_and(|name| name.phase == bar::rename::RenamePhase::Editing)
                {
                    return Task::none();
                }
                if let Some(refusal) = self.file_refusal() {
                    self.notice = Some(refusal);
                    return Task::none();
                }
                if !self.can_revert() {
                    self.notice = Some(crate::fl!("rename-still-saving"));
                    return Task::none();
                }
                let index = self.current;
                let item = &self.items[index];
                let load = item.load;
                let opened = self
                    .shown()
                    .and_then(|shown| shown.image.revision.as_ref()?.snapshot());
                match RenameController::submit(
                    &mut self.chrome.name,
                    &item.path,
                    opened,
                    move |_, result, problem| Message::ImageRenamed(index, load, result, problem),
                ) {
                    Ok(Some(task)) => {
                        self.chrome.rename_target = Some((index, load));
                        self.metadata_running += 1;
                        return task;
                    }
                    Ok(None) => {}
                    Err(error) => self.notice = Some(error),
                }
            }
            Message::ImageRenamed(index, load, result, problem) => {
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
                            item.path = path;
                        }
                        if problem.is_some() {
                            self.notice = problem;
                        }
                    }
                    failed => self.notice = prev_chrome::alerts_macos::rename_problem(failed),
                }
            }
            _ => unreachable!(),
        }
        Task::none()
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
        self.with_image_context(layers.into())
    }

    /// Marked photos use a PDF canvas, but the menu still belongs to
    /// the photo. Copy, Share and Print must include its markup.
    pub(super) fn with_image_context<'a>(
        &self,
        canvas: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let content = doc::with_context(
            canvas,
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

    /// The image's right-click menu: copying what was clicked,
    /// then marking it up and editing it (or, for an SVG, exporting it; for
    /// an animation, playing it), and the view, sharing and printing in one
    /// named submenu at the foot, so the menu grows more advanced further
    /// down.
    fn context_menu<'a>(&self) -> Element<'a, Message> {
        use bar::context_menu::{action, command, view_row};
        let is_svg = self.is_svg();
        let share = Some(Message::Share);
        let view = view_row(
            self.chrome.context_drill,
            Message::ContextDrill,
            || {
                use super::Zoom;
                let zoom = |choice, enabled| {
                    let available = if let Some(markup) = self.markup() {
                        use crate::pdf::layout::{Fit, MAX_ZOOM, MIN_ZOOM};
                        let viewer = markup.window.viewer()?;
                        match choice {
                            Zoom::In => viewer.layout.zoom < MAX_ZOOM,
                            Zoom::Out => viewer.layout.zoom > MIN_ZOOM,
                            Zoom::ActualSize => {
                                viewer.fit
                                    != Fit::Zoom(markup.scale / prev_pdf::engine::zoom_to_scale(1.))
                            }
                            Zoom::FitWidth => viewer.fit != Fit::Width,
                            Zoom::FitPage => viewer.fit != Fit::Page,
                            _ => false,
                        }
                    } else {
                        !self.marked() && enabled
                    };
                    available.then_some(Message::ContextZoom(choice))
                };
                vec![
                    action(
                        Icon::ZoomIn,
                        crate::fl!("reading-zoom-in"),
                        Action::ZoomIn,
                        zoom(Zoom::In, self.zoom() < super::view::MAX_ZOOM),
                    ),
                    action(
                        Icon::ZoomOut,
                        crate::fl!("reading-zoom-out"),
                        Action::ZoomOut,
                        zoom(Zoom::Out, self.zoom() > super::view::MIN_ZOOM),
                    ),
                    action(
                        Icon::OneToOne,
                        crate::fl!("reading-actual-size"),
                        Action::ActualSize,
                        zoom(Zoom::ActualSize, self.fit != Fit::Zoom(1.)),
                    ),
                    action(
                        Icon::FitWidth,
                        crate::fl!("menu-fit-width"),
                        Action::FitWidth,
                        zoom(Zoom::FitWidth, self.fit != Fit::Width),
                    ),
                    action(
                        Icon::FitPage,
                        crate::fl!("reading-fit"),
                        Action::ZoomToFit,
                        zoom(Zoom::FitPage, self.fit != Fit::Fit),
                    ),
                ]
            },
            share,
            Some(Message::Print),
        );
        let copy_label = if is_svg {
            crate::fl!("svg-copy-png")
        } else {
            crate::fl!("reading-copy-image")
        };
        let loaded = self.shown().is_some();
        let copy = action(
            Icon::ContentCopy,
            copy_label,
            Action::Copy,
            (!self.is_early_preview() && loaded).then_some(Message::CopyImage),
        );
        let ask = command(
            Icon::SmartToy,
            doc::without_ellipsis(&self.ask_destination.label()),
            Message::OpenReadingAssistant,
        );
        let mut groups = vec![vec![ask, copy]];
        let rotations = || {
            let turn = self.can_rotate();
            vec![
                action(
                    Icon::RotateLeft,
                    crate::fl!("reading-rotate-left"),
                    Action::RotateLeft,
                    turn.then_some(Message::Edit(Edit::RotateLeft)),
                ),
                action(
                    Icon::RotateRight,
                    crate::fl!("reading-rotate-right"),
                    Action::RotateRight,
                    turn.then_some(Message::Edit(Edit::RotateRight)),
                ),
            ]
        };
        if is_svg {
            groups.push(vec![action(
                Icon::Edit,
                crate::fl!("reading-markup"),
                Action::ShowMarkup,
                self.can_mark_up().then_some(Message::ToggleMarkup),
            )]);
            groups.push(rotations());
            groups[0].push(command(
                Icon::ContentCopy,
                crate::fl!("svg-copy-source"),
                Message::CopySvg,
            ));
            let export = |label: String, message| {
                doc::menu_row(Icon::FileExport, label, "", loaded.then_some(message))
            };
            groups.push(vec![
                export(
                    doc::without_ellipsis(&crate::fl!("svg-export-png")),
                    Message::QuickExportSvg2x,
                ),
                export(
                    doc::without_ellipsis(&crate::fl!("reading-export-image")),
                    Message::Export,
                ),
            ]);
        } else if self.shown().is_some_and(|s| s.image.frames.len() > 1) {
            let (icon, label) = if self.chrome.playing.unwrap_or(true) {
                (Icon::Pause, crate::fl!("reading-pause"))
            } else {
                (Icon::PlayArrow, crate::fl!("reading-play"))
            };
            groups.push(vec![command(icon, label, Message::TogglePlayback)]);
        } else {
            let can_edit = self.can_edit_current();
            let editable = can_edit && !self.marked();

            // Marking up and cropping, the everyday edits, then the rarer.
            groups.push(vec![
                action(
                    Icon::Edit,
                    crate::fl!("reading-markup"),
                    Action::ShowMarkup,
                    can_edit.then_some(Message::ToggleMarkup),
                ),
                action(
                    Icon::Crop,
                    crate::fl!("reading-crop"),
                    Action::Crop,
                    editable.then_some(Message::StartCrop),
                ),
            ]);
            let mut transforms = rotations();
            transforms.push(action(
                bar::sharpen::ICON,
                crate::fl!("context-sharpen"),
                Action::Sharpen,
                editable.then_some(Message::OpenSharpen),
            ));
            if self.is_sharpened() {
                transforms.push(doc::menu_row(
                    Icon::History,
                    crate::fl!("context-sharpen-restore"),
                    "",
                    editable.then_some(Message::Edit(Edit::Sharpen(None))),
                ));
            }
            groups.push(transforms);
        }
        groups.push(vec![view]);
        doc::menu(doc::menu_groups(groups))
    }

    pub(super) fn with_reading_dialog<'a>(
        &'a self,
        base: Element<'a, Message>,
    ) -> Element<'a, Message> {
        if let Some(version) = &self.chrome.revert {
            let revert = self.can_revert().then(|| Message::Revert(version.clone()));
            bar::versions::confirm(base, Message::CancelRevert, revert)
        } else if let Some(sheet) = &self.chrome.versions {
            bar::versions::sheet(base, sheet, Message::AskRevert, Message::CancelRevert)
        } else if self.tips {
            let tips = bar::modal::Tips {
                sheet: tips_sheet(self.is_svg()),
                more: self.tips_more,
                toggle_more: Message::MoreTips(!self.tips_more),
                body_height: None,
            };
            bar::modal::tips(base, tips, Message::Tips(false))
        } else {
            base
        }
    }
}

/// The exact item and edit revision that a staged Share was requested for.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct ShareOrigin {
    item: usize,
    load: u64,
    pixels: u64,
    /// Which markup, and how many of its edits were sent by then.
    markup: (u64, u64),
    metadata: u64,
}

#[derive(Debug, Clone)]
pub struct ShareCopy {
    pub directory: std::sync::Arc<tempfile::TempDir>,
    pub path: std::path::PathBuf,
}

impl ImageWindow {
    fn share_origin(&self) -> ShareOrigin {
        ShareOrigin {
            item: self.current,
            load: self.items[self.current].load,
            pixels: self.shown().map_or(0, |s| {
                s.editor
                    .as_ref()
                    .map_or(s.shown_generation, |e| e.generation)
            }),
            markup: self
                .markup()
                .map_or((0, 0), |markup| (markup.id, markup.edits_sent())),
            metadata: self.items[self.current].metadata_revision,
        }
    }

    pub fn still_showing_share(&self, origin: ShareOrigin) -> bool {
        self.share_origin() == origin
            && !self
                .markup()
                .is_some_and(|markup| markup.window.is_typing())
            && !self.arrives_at(origin.item)
            && !self.has_unsaved_metadata()
            && self.metadata_running == 0
            && !self.share_status().stale
    }

    /// Whether the photo a copy was made of still shows and only changed
    /// since: the copy is then made anew, with what was marked meanwhile.
    pub fn share_lacks_changes(&self, origin: ShareOrigin) -> bool {
        let now = self.share_origin();
        (now.item, now.load) == (origin.item, origin.load)
            && now.metadata == origin.metadata
            && !self.has_unsaved_metadata()
    }

    /// File > Share uses the original when possible. When a marked-up or
    /// unwritable photo needs a rendered copy, prepare a private attachment.
    pub fn prepare_share(&mut self) -> Option<Task<Message>> {
        let needs_copy = self.turned_svg(self.current)
            || self.markup().is_some_and(super::Markup::has_content)
            || (self.edited() && self.save_format().is_none());
        if self.refuses_picture(self.current) {
            return Some(Task::none());
        }
        if !needs_copy {
            return None;
        }
        if let Some(refusal) = self.file_refusal() {
            self.notice = Some(refusal);
            return Some(Task::none());
        }
        if self.has_unsaved_metadata() || self.metadata_running > 0 {
            self.notice = Some(crate::fl!("reading-save-metadata-first"));
            return Some(Task::none());
        }
        let Some(frame) = self.printed_frame() else {
            return Some(Task::none());
        };
        let index = self.current;
        let commit = self.items[index]
            .markup
            .as_mut()
            .map_or_else(Task::none, |markup| {
                let (task, _) = markup.window.commit_markup_typing();
                task.map(super::markup::wrap(index))
            });
        // The document's thread draws the marks after every edit sent by now.
        let origin = self.share_origin();
        let revision = self.shown().and_then(|s| s.image.revision.clone());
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
                    editor::export_revision(
                        &original,
                        &painted,
                        &prev_store::atomic::ExportTarget::capture(path.clone()),
                        super::SaveFormat::Png,
                        revision.as_ref(),
                    )?;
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

/// Photo and SVG tips: four everyday ones first, the rest behind More Tips.
pub fn tips_sheet(svg: bool) -> bar::modal::TipSheet {
    use bar::modal::{Tip, TipIcon, TipSheet};
    macro_rules! tip {
        ($icon:expr, $title:literal, $line:literal) => {
            Tip::new($icon, crate::fl!($title), crate::fl!($line))
        };
    }
    let (glyph, icon) = (TipIcon::Glyph, TipIcon::Icon);
    let zoom = tip!(glyph(Glyph::ZoomIn), "tips-zoom", "tips-zoom-buttons")
        .keys(&[Action::ZoomIn, Action::ZoomOut]);
    let reading = (
        crate::fl!("tips-group-reading"),
        vec![
            Tip::step_files(),
            tip!(icon(Icon::LockOpen), "tips-locks", "tips-locks-line"),
            tip!(glyph(Glyph::Split), "tips-split", "tips-split-line")
                .keys(&[Action::ToggleSplitView]),
            tip!(glyph(Glyph::Laser), "tips-laser", "tips-laser-line")
                .keys(&[Action::LaserPointer]),
        ],
    );
    if svg {
        return TipSheet {
            everyday: vec![
                tip!(icon(Icon::Draft), "tips-backdrop", "tips-backdrop-line")
                    .keys(&[Action::CycleBackdrop(false)]),
                zoom,
                tip!(
                    icon(Icon::ContentCopy),
                    "tips-copy-png",
                    "tips-copy-png-line"
                ),
                tip!(
                    icon(Icon::GridOn),
                    "tips-pixel-grid",
                    "tips-pixel-grid-line"
                )
                .keys(&[Action::PixelGrid]),
            ],
            groups: vec![
                (
                    crate::fl!("tips-group-files"),
                    vec![
                        tip!(
                            icon(Icon::ContentCopy),
                            "tips-copy-svg",
                            "tips-copy-svg-line"
                        ),
                        tip!(
                            icon(Icon::FileExport),
                            "tips-export-png",
                            "tips-export-png-line"
                        ),
                    ],
                ),
                reading,
            ],
        };
    }
    TipSheet {
        everyday: vec![
            tip!(glyph(Glyph::Sidebar), "tips-browse", "tips-browse-line").caps(&["←", "→"]),
            zoom,
            tip!(
                icon(Icon::Crop),
                "tips-image-tools",
                "tips-image-tools-line"
            ),
            tip!(
                glyph(Glyph::Pen),
                "tips-photo-markup",
                "tips-photo-markup-line"
            )
            .keys(&[Action::ShowMarkup]),
        ],
        groups: vec![
            (
                crate::fl!("tips-group-editing"),
                vec![
                    tip!(
                        icon(Icon::Tune),
                        "tips-adjust-color",
                        "tips-adjust-color-line"
                    )
                    .keys(&[Action::AdjustColor]),
                    tip!(
                        icon(crate::ui::reading::sharpen::ICON),
                        "tips-sharpen",
                        "tips-sharpen-line"
                    ),
                    tip!(icon(Icon::AspectRatio), "tips-resize", "tips-resize-line"),
                    tip!(icon(Icon::History), "tips-versions", "tips-versions-line")
                        .keys(&[Action::Inspector]),
                    tip!(
                        icon(Icon::LocationOff),
                        "tips-location",
                        "tips-location-line"
                    ),
                ],
            ),
            reading,
        ],
    }
}

fn photo_save_help(exports_copy: bool) -> &'static str {
    if exports_copy {
        "Export a separate copy of the visible image. The original file stays unchanged."
    } else {
        "Save your changes to this file."
    }
}

#[cfg(test)]
#[path = "chrome/tests.rs"]
mod wording_tests;
