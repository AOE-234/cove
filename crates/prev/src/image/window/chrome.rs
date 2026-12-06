//! The shared reading bar and image-only controls, bound to the shown item.

use iced::widget::{button, canvas, column, container, image, mouse_area, row, space, stack, text};
use iced::{Center, Color, Element, Fill, Length, Task, Theme};
use prev_store::versions::Version;
use std::cell::Cell;

use super::{Edit, Fit, ImageWindow, Message, Panel, Source, editor, spawn};
use crate::shortcuts::{self, Action};
use crate::ui::reading::{self as bar, Glyph, document as doc, popover};
use crate::ui::{self, Icon, component};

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

    fn label(self) -> String {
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
            Self::Warm => bar::tone(theme, 0xefe7dd, 0x2d2824),
            Self::Light | Self::Check => Color::WHITE,
            Self::Dark => bar::tone(theme, 0x141211, 0x141211),
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    pub backdrop: Option<Backdrop>,
    pub name: Option<Name>,
    pub tips: bool,
    pub context: Option<iced::Point>,
    pub revert: Option<Version>,
    pub narrow: Cell<bool>,
    pub filmstrip_overlay: bool,
    pub playing: Option<bool>,
    #[cfg(target_os = "macos")]
    pub rename_target: Option<(usize, u64)>,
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
    Markup,
    Backdrop,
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

fn layout(width: f32, filmstrip: bool, svg: bool, animated: bool) -> (Vec<Tool>, Vec<Tool>, f32) {
    let leading = if filmstrip { doc::LEADING } else { 0. };
    let fixed = doc::TRAFFIC_LIGHT_ROOM + leading + 8. + 2. * doc::PITCH + doc::END;
    let mut tools = if svg {
        vec![Tool::Fit, Tool::Backdrop]
    } else {
        let mut tools = vec![Tool::Fit];
        if animated {
            tools.push(Tool::Play);
        }
        tools.extend([Tool::Rotate, Tool::Markup]);
        tools
    };
    let mut hidden = Vec::new();
    let hide_order: &[_] = if svg {
        &[Tool::Fit, Tool::Backdrop]
    } else {
        &[Tool::Rotate, Tool::Fit, Tool::Play, Tool::Markup]
    };
    let mut room = width - fixed - tools.iter().map(|tool| tool.width()).sum::<f32>();
    for tool in hide_order {
        if room >= doc::NAME_FIRST + doc::NAME_GAP && !(svg && width <= 420.) {
            break;
        }
        if let Some(i) = tools.iter().position(|t| t == tool) {
            room += tools.remove(i).width();
            hidden.push(*tool);
        }
    }
    let room = (room - doc::NAME_GAP.min((room - doc::NAME_FIRST).max(0.))).max(0.);
    (tools, hidden, room)
}

impl ImageWindow {
    fn is_svg(&self) -> bool {
        matches!(self.items[self.current].source, Source::Svg)
    }

    pub(super) fn transparent(&self) -> bool {
        self.is_svg() || self.shown().is_some_and(|shown| shown.image.transparent)
    }

    pub(super) fn backdrop(&self) -> Backdrop {
        self.chrome.backdrop.unwrap_or_else(|| {
            if self.transparent() {
                Backdrop::Check
            } else {
                Backdrop::Warm
            }
        })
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

    fn edited(&self) -> bool {
        self.shown()
            .and_then(|shown| shown.editor.as_ref())
            .is_some_and(|editor| !editor.is_saved())
            || self.markup().is_some_and(super::Markup::unexported)
    }

    pub(super) fn update_chrome(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::StartCrop => {
                self.overflow_open = false;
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
            }
            Message::Tips(open) => {
                self.chrome.tips = open;
                self.overflow_open = false;
            }
            Message::CopySvg => {
                self.chrome.context = None;
                if self.is_svg() {
                    let path = self.current_path().to_path_buf();
                    return Task::perform(
                        spawn(move || std::fs::read_to_string(path).ok()),
                        |read| read.ok().flatten(),
                    )
                    .then(|read| read.map_or_else(Task::none, iced::clipboard::write));
                }
            }
            Message::CopyImage => {
                self.chrome.context = None;
                if self.is_early_preview() {
                    return Task::none();
                }
                let commit = self.settle_tab();
                let drawn = if let Some(svg) =
                    self.shown().and_then(|shown| shown.image.svg.clone())
                {
                    Task::perform(
                        spawn(move || {
                            svg.render(1.)
                                .map_err(|error| crate::i18n::Describe::describe(&error))
                        }),
                        |result| {
                            Message::Copied(
                                result.unwrap_or_else(|_| Err(crate::fl!("image-loading-stopped"))),
                            )
                        },
                    )
                } else if let Some(frame) = self.printed_frame() {
                    Task::perform(
                        self.marked_frame(self.current, frame, crate::fl!("image-loading-stopped")),
                        Message::Copied,
                    )
                } else {
                    Task::none()
                };
                return Task::batch([commit, drawn]);
            }
            Message::Copied(result) => {
                self.notice = result
                    .and_then(|frame| {
                        crate::paste::copy_image(&prev_pdf::engine::Bitmap {
                            width: frame.width,
                            height: frame.height,
                            pixels: frame.pixels,
                        })
                    })
                    .err();
            }
            Message::TogglePlayback => {
                let playing = !self.chrome.playing.unwrap_or(true);
                self.chrome.playing = Some(playing);
                if playing {
                    return self.restart_animation();
                }
                self.next_frame = None;
            }
            Message::Save => {
                if self.edited() && self.can_edit_current() {
                    if self.save_format().is_none() || self.marked() {
                        self.overflow_open = false;
                        return self.export();
                    }
                    return self.flush();
                }
            }
            Message::Context(open) => {
                self.chrome.context = open;
                self.overflow_open = false;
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
                crate::recents_macos::reveal(self.current_path());
                self.chrome.name = None;
            }
            Message::ImageRename => {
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
                let key = shortcuts::label(key).unwrap_or_default();
                let factor = self
                    .markup()
                    .and_then(|markup| {
                        Some(prev_pdf::engine::zoom_to_scale(markup.window.zoom()?) / markup.scale)
                    })
                    .unwrap_or_else(|| self.zoom());
                let zoom = (factor * 100.).round() as u32;
                let now = crate::fl!("reading-now-zoom", percent = zoom);
                let tip = format!("{label} ({key})\n{now}");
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
                crate::fl!("reading-rotate-left"),
                editable.then_some(Message::Edit(Edit::RotateLeft)),
                false,
            ),
            Tool::Markup => (
                Glyph::Pen,
                crate::fl!("reading-markup"),
                self.can_edit_current().then_some(Message::ToggleMarkup),
                self.markup_shown(),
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
        let multiple = self.items.len() > 1;
        let frames = self.shown().map_or(0, |shown| shown.image.frames.len());
        let (tools, hidden, room) = layout(width, multiple, svg, frames > 1);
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
        let name = doc::heading(
            self.filename(),
            self.detail_line(room, frames),
            room,
            Message::Named(self.chrome.name.is_none()),
            self.chrome.name.is_some(),
        );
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
        let controls = doc::leading(leading)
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

    fn detail_line(&self, room: f32, frames: usize) -> Element<'_, Message> {
        let format = match self.items[self.current].source {
            Source::Svg => "SVG".into(),
            Source::Raster(_) => self
                .current_path()
                .extension()
                .map_or_else(String::new, |ext| ext.to_string_lossy().to_uppercase()),
        };
        let mut details = Vec::new();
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
        let dimensions = !details.is_empty();
        details.push(format);
        if frames > 1 {
            details.push(crate::fl!(
                "image-frame-position",
                current = (self.frame + 1),
                total = frames
            ));
        }
        let optional = usize::from(dimensions) + 1 + usize::from(frames > 1);
        if self.items.len() > 1 {
            details.push(crate::fl!(
                "image-position",
                current = (self.current + 1),
                total = self.items.len()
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
        let first = if self.chrome.narrow.get() && room < 155. && !self.is_svg() {
            optional
        } else {
            0
        };
        let details = (first..=optional)
            .find_map(|i| {
                let mut detail = details[i..].join(" · ");
                if !detail.is_empty() && !status.is_empty() {
                    detail.push_str(" · ");
                }
                (doc::measure(&format!("{detail}{status}"), 12.5, font) <= room || i == optional)
                    .then_some(detail)
            })
            .unwrap_or_default();
        row![
            doc::subtitle(details),
            text(status)
                .size(12.5)
                .wrapping(text::Wrapping::None)
                .style(move |t| text::Style {
                    color: Some(if edited {
                        doc::link(t)
                    } else {
                        bar::paper_hint(t)
                    }),
                }),
        ]
        .into()
    }

    fn name_panel(&self) -> Option<Element<'_, Message>> {
        let _name = self.chrome.name.as_ref()?;
        let (folder, _) = crate::rename::folder_labels(self.current_path());
        let mut content = column![
            text(self.filename()).size(15).font(bar::name_font()),
            text(folder).size(11)
        ]
        .spacing(6);
        #[cfg(target_os = "macos")]
        {
            content = content
                .push(
                    iced::widget::text_input(&crate::fl!("reading-rename-file"), &_name.draft)
                        .size(13)
                        .on_input_maybe((!_name.waiting).then_some(Message::ImageNamed))
                        .on_submit_maybe((!_name.waiting).then_some(Message::ImageRename)),
                )
                .push(doc::menu_row(
                    Icon::Edit,
                    crate::fl!("reading-rename-file"),
                    "",
                    (!_name.waiting).then_some(Message::ImageRename),
                ))
                .push(doc::menu_row(
                    Icon::FolderOpen,
                    crate::fl!("reading-reveal-file"),
                    "",
                    Some(Message::RevealFile),
                ));
        }
        Some(
            container(content)
                .padding(12)
                .width(Fill)
                .style(bar::menu_surface)
                .into(),
        )
    }

    fn backdrop_control(&self, labels: bool) -> Element<'_, Message> {
        let chosen = self.backdrop();
        let items = row(Backdrop::ALL.into_iter().map(|backdrop| {
            let size = if labels { 12. } else { 14. };
            let chip: Element<'_, Message> = if backdrop == Backdrop::Check {
                canvas(Check {
                    tile: 3.5,
                    swatch: true,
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
                        let style = container::Style::default()
                            .border(iced::border::rounded(8).width(1).color(ring));
                        if backdrop == Backdrop::Warm {
                            let warm = bar::tone(theme, 0xefe7dd, 0xefe7dd);
                            let dark = bar::tone(theme, 0x4a3f38, 0x4a3f38);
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
            let face: Element<'_, Message> = if labels {
                row![chip, text(backdrop.label()).size(10.5)]
                    .spacing(4)
                    .align_y(Center)
                    .into()
            } else {
                chip
            };
            let segment = doc::segment(face, backdrop == chosen, Message::Backdrop(backdrop));
            if labels {
                segment
            } else {
                bar::hover(segment, backdrop.tip())
            }
        }))
        .align_y(Center);
        container(items)
            .width(if labels {
                Length::Fill
            } else {
                Length::Fixed(128.)
            })
            .height(30)
            .padding(2)
            .align_y(Center)
            .style(doc::field)
            .into()
    }

    fn more(&self, hidden: &[Tool]) -> Element<'_, Message> {
        let editable = self.can_edit_current() && !self.marked();
        let svg = self.is_svg();
        let loaded = self.shown().is_some();
        let mut menu = column![];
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
                );
        }
        if !svg || hidden.contains(&Tool::Backdrop) {
            menu = menu
                .push(doc::menu_label(crate::fl!("reading-backdrop")))
                .push(self.backdrop_control(true))
                .push(doc::divider());
        }
        if !svg {
            let editor = self
                .shown()
                .and_then(|shown| shown.editor.as_ref())
                .filter(|_| editable);
            menu = menu
                .push(doc::menu_row(
                    Icon::Undo,
                    crate::fl!("image-undo"),
                    "⌘Z",
                    editor
                        .is_some_and(|e| e.stack.can_undo())
                        .then_some(Message::Edit(Edit::Undo)),
                ))
                .push(doc::menu_row(
                    Icon::Redo,
                    crate::fl!("image-redo"),
                    "⇧⌘Z",
                    editor
                        .is_some_and(|e| e.stack.can_redo())
                        .then_some(Message::Edit(Edit::Redo)),
                ))
                .push(doc::menu_row(
                    Icon::Crop,
                    crate::fl!("reading-crop"),
                    "",
                    editable.then_some(Message::StartCrop),
                ))
                .push(doc::menu_row(
                    Icon::Tune,
                    crate::fl!("reading-adjust-color"),
                    "",
                    editable.then_some(Message::TogglePanel(Panel::AdjustColor)),
                ))
                .push(doc::menu_row(
                    Icon::AspectRatio,
                    crate::fl!("reading-resize"),
                    "",
                    editable.then_some(Message::TogglePanel(Panel::AdjustSize)),
                ))
                .push(doc::menu_label(crate::fl!("reading-rotate-flip")))
                .push(
                    container(
                        row![
                            bar::boxed_glyph(
                                Glyph::RotateLeft,
                                crate::fl!("reading-rotate-left"),
                                editable.then_some(Message::Edit(Edit::RotateLeft)),
                                false,
                                56.,
                                bar::BarScale::Standard
                            ),
                            bar::boxed_glyph(
                                Glyph::Rotate,
                                crate::fl!("reading-rotate-right"),
                                editable.then_some(Message::Edit(Edit::RotateRight)),
                                false,
                                56.,
                                bar::BarScale::Standard
                            ),
                            bar::document_tool(
                                Icon::Flip,
                                crate::fl!("reading-flip-horizontal"),
                                false,
                                editable.then_some(Message::Edit(Edit::FlipHorizontal))
                            ),
                            bar::document_tool(
                                Icon::FlipVertical,
                                crate::fl!("reading-flip-vertical"),
                                false,
                                editable.then_some(Message::Edit(Edit::FlipVertical))
                            ),
                        ]
                        .width(Fill)
                        .align_y(Center),
                    )
                    .padding(2)
                    .style(doc::field),
                )
                .push(doc::divider());
        }
        #[cfg(target_os = "macos")]
        let assistant = Message::OpenReadingAssistant;
        #[cfg(not(target_os = "macos"))]
        let assistant = Message::ToggleAssistant;
        menu = menu
            .push(doc::menu_row(
                Icon::SmartToy,
                crate::fl!("assistant-title"),
                "",
                Some(assistant),
            ))
            .push(doc::menu_row(
                Icon::Info,
                crate::fl!("reading-inspector"),
                "⌘I",
                Some(Message::TogglePanel(Panel::Inspector)),
            ))
            .push(doc::divider());
        menu = if svg {
            menu.push(doc::menu_row(
                Icon::ContentCopy,
                crate::fl!("reading-copy-svg"),
                "",
                Some(Message::CopySvg),
            ))
            .push(doc::divider())
        } else {
            menu.push(doc::menu_row(
                Icon::Output,
                crate::fl!("reading-save"),
                "⌘S",
                (self.edited() && self.can_edit_current()).then_some(Message::Save),
            ))
        };
        doc::menu(
            menu.push(doc::menu_row(
                Icon::FileExport,
                if svg {
                    crate::fl!("reading-export-image")
                } else {
                    crate::fl!("reading-export")
                },
                "⇧⌘S",
                (loaded || self.is_early_preview()).then_some(Message::Export),
            ))
            .push(doc::menu_row(
                Icon::Print,
                crate::fl!("reading-print"),
                "⌘P",
                (loaded || self.is_early_preview()).then_some(Message::Print),
            ))
            .push(doc::divider())
            .push(doc::menu_row(
                Icon::Lightbulb,
                crate::fl!("reading-cove-tips"),
                "",
                Some(Message::Tips(true)),
            )),
        )
    }

    pub(super) fn sidebar_view(&self) -> Element<'_, Message> {
        let entries = self.items.iter().enumerate().map(|(index, item)| {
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
                        swatch: false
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
            let name = item
                .path
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            let font = if current {
                bar::name_font()
            } else {
                ui::font::TEXT
            };
            let name = bar::fit_name(name, |name| doc::measure(name, 10.5, font) <= 98.);
            let label = text(name)
                .size(10.5)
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
            Element::new(ui::bound::Bound::new((index, item.load), entry))
        });
        let list = mouse_area(column(entries).spacing(6).padding(10).width(Fill))
            .on_move(Message::SidebarMoved)
            .on_release(Message::SidebarReleased);
        component::scroll(list)
            .id(self.sidebar_id.clone())
            .height(Fill)
            .into()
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
            button(text(caption).size(12).font(if primary {
                bar::name_font()
            } else {
                ui::font::TEXT
            }))
            .padding([0, 10])
            .height(28)
            .on_press_maybe(message)
            .style(move |theme, status| {
                let background = if primary && enabled {
                    bar::accent(theme)
                } else {
                    bar::field(theme)
                };
                let foreground = if primary && enabled {
                    doc::on_accent(theme)
                } else if enabled {
                    bar::title(theme)
                } else {
                    bar::tone(theme, 0xc9bcb0, 0x5c524a)
                };
                button::Style {
                    background: Some(
                        if status == button::Status::Pressed {
                            background.scale_alpha(0.8)
                        } else {
                            background
                        }
                        .into(),
                    ),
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
        let mut menu = column![doc::menu_row(
            Icon::ContentCopy,
            crate::fl!("reading-copy-image"),
            "",
            (!self.is_early_preview() && self.shown().is_some()).then_some(Message::CopyImage)
        )];
        if self.is_svg() {
            menu = menu.push(doc::menu_row(
                Icon::ContentCopy,
                crate::fl!("reading-copy-svg"),
                "",
                Some(Message::CopySvg),
            ));
        } else {
            let editable = self.can_edit_current() && !self.marked();
            menu = menu
                .push(doc::divider())
                .push(doc::menu_row(
                    Icon::RotateLeft,
                    crate::fl!("reading-rotate-left"),
                    "",
                    editable.then_some(Message::Edit(Edit::RotateLeft)),
                ))
                .push(doc::menu_row(
                    Icon::RotateRight,
                    crate::fl!("reading-rotate-right"),
                    "",
                    editable.then_some(Message::Edit(Edit::RotateRight)),
                ))
                .push(doc::menu_row(
                    Icon::Crop,
                    crate::fl!("reading-crop"),
                    "",
                    editable.then_some(Message::StartCrop),
                ))
                .push(doc::menu_row(
                    Icon::Edit,
                    crate::fl!("reading-markup"),
                    "",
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
                    Icon::OneToOne,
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
                    Icon::FileExport,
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
                crate::fl!("reading-photo-tips"),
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
}

impl canvas::Program<Message> for Check {
    type State = (canvas::Cache, Cell<Option<(Color, Color)>>);

    fn draw(
        &self,
        (cache, colors): &Self::State,
        renderer: &iced::Renderer,
        theme: &Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let (base, alternate) = if self.swatch {
            (Color::WHITE, bar::tone(theme, 0xbdb6ae, 0xbdb6ae))
        } else {
            (
                bar::tone(theme, 0xffffff, 0x3a3633),
                bar::tone(theme, 0xe9e4de, 0x2c2926),
            )
        };
        // The pattern moves neither with the image nor with scrolling.
        if colors.replace(Some((base, alternate))) != Some((base, alternate)) {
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
        let needs_copy = self
            .markup()
            .is_some_and(|markup| markup.window.has_annotations() || markup.window.is_typing())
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
