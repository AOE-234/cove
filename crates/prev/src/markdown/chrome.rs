use iced::keyboard::{Key, Modifiers, key::Named};
use iced::widget::{
    Id, button, column, container, mouse_area, operation, row, scrollable, space, stack, text,
    text_input,
};
use iced::{Center, Element, Fill, Task, Theme};

use super::{Action, MarkdownWindow, Message, position, step_size};
use crate::ui::reading::{self as bar, Glyph, document as doc, popover};
use crate::ui::{self, Icon};

const OUTLINE_WIDTH: f32 = 232.;
const OUTLINE_MIN: f32 = 640.;
const STEPPER: f32 = 88.;

#[derive(Debug, Clone)]
pub struct Name {
    #[cfg(target_os = "macos")]
    draft: String,
    #[cfg(target_os = "macos")]
    stamp: Option<prev_pdf::worker::FileStamp>,
    #[cfg(target_os = "macos")]
    saving: bool,
}

#[derive(Debug, Clone)]
pub struct Selection {
    pub block: usize,
    pub range: std::ops::Range<usize>,
    pub text: String,
}

pub(super) fn highlight_selection(
    spans: super::find::Spans,
    selected: &std::ops::Range<usize>,
    color: iced::Color,
) -> super::find::Spans {
    let mut from = 0;
    let mut output = Vec::new();
    for span in spans {
        let to = from + span.text.len();
        let start = selected.start.clamp(from, to) - from;
        let end = selected.end.clamp(from, to) - from;
        if start < end && span.text.is_char_boundary(start) && span.text.is_char_boundary(end) {
            for (range, selected) in [
                (0..start, false),
                (start..end, true),
                (end..span.text.len(), false),
            ] {
                if range.is_empty() {
                    continue;
                }
                let mut part = span.clone();
                part.text = span.text[range].to_owned().into();
                if selected {
                    part.highlight = Some(iced::advanced::text::Highlight {
                        background: color.into(),
                        border: iced::border::rounded(3),
                    });
                }
                output.push(part);
            }
        } else {
            output.push(span);
        }
        from = to;
    }
    output
}

pub struct State {
    pub font_draft: Option<String>,
    font_id: Id,
    pub more: bool,
    pub search: bool,
    outline: bool,
    pub outline_overlay: bool,
    narrow: std::cell::Cell<bool>,
    pub name: Option<Name>,
    name_id: Id,
    pub hover_code: Option<usize>,
    pub copied_code: bool,
    copy_ticket: u64,
    pub context: Option<iced::Point>,
    context_link: Option<String>,
    context_code: Option<String>,
    pub selection: Option<Selection>,
    pub hovered_link: Option<(usize, String)>,
    pub tips: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            font_draft: None,
            font_id: Id::unique(),
            more: false,
            search: false,
            outline: false,
            outline_overlay: false,
            narrow: std::cell::Cell::new(false),
            name: None,
            name_id: Id::unique(),
            hover_code: None,
            copied_code: false,
            copy_ticket: 0,
            context: None,
            context_link: None,
            context_code: None,
            selection: None,
            hovered_link: None,
            tips: false,
        }
    }
}

impl State {
    pub fn valid_size(&self, old: u8) -> u8 {
        self.font_draft
            .as_deref()
            .and_then(|s| s.parse::<u8>().ok())
            .map_or(old, |size| size.clamp(10, 40))
    }
}

#[derive(Debug, PartialEq)]
struct Layout {
    search_width: f32,
    stepper: bool,
    name_width: f32,
}

fn layout(width: f32, outline: bool, active_search: bool) -> Layout {
    let lead = if outline { doc::LEADING } else { 0. };
    let available = width - (doc::TRAFFIC_LIGHT_ROOM + lead + 8. + 3. * doc::PITCH + doc::END);
    let mut room = available - doc::NAME_FIRST - doc::NAME_GAP - STEPPER - 10. - 8.;
    let stepper = room >= doc::PITCH;
    if !stepper {
        room += STEPPER + 18.;
    }
    let search_width = if active_search && room >= 262. {
        262.
    } else if room >= 216. {
        216.
    } else if room >= 122. {
        room.min(215.)
    } else {
        doc::PITCH
    };
    let after_name = (available - search_width - if stepper { STEPPER + 18. } else { 0. }).max(0.);
    let name_width =
        (after_name - doc::NAME_GAP.min((after_name - doc::NAME_FIRST).max(0.))).max(0.);
    Layout {
        search_width,
        stepper,
        name_width,
    }
}

impl MarkdownWindow {
    pub fn scroll_key(&self, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
        #[cfg(target_os = "macos")]
        if modifiers.control()
            && modifiers.logo()
            && matches!(key.as_ref(), Key::Character("d" | "D"))
            && self.chrome.selection.is_some()
        {
            return Some(Task::done(Message::LookUpSelected));
        }
        if modifiers.intersects(Modifiers::COMMAND | Modifiers::CTRL | Modifiers::ALT)
            || self.export_open()
            || self.chrome.name.is_some()
            || self.chrome.tips
        {
            return None;
        }
        let page = (self.geometry.viewport - 32.).max(160.);
        let by = match key {
            Key::Named(Named::ArrowUp) => -40.,
            Key::Named(Named::ArrowDown) => 40.,
            Key::Named(Named::PageUp) => -page,
            Key::Named(Named::PageDown) => page,
            Key::Named(Named::Space) => {
                if modifiers.shift() {
                    -page
                } else {
                    page
                }
            }
            Key::Named(Named::Home) => return Some(self.to_y(0.)),
            Key::Named(Named::End) => return Some(self.to_y(f32::MAX)),
            _ => return None,
        };
        Some(operation::scroll_by(
            self.scroll_id.clone(),
            scrollable::AbsoluteOffset { x: 0., y: by },
        ))
    }

    pub(super) fn to_y(&self, y: f32) -> Task<Message> {
        operation::scroll_to(
            self.scroll_id.clone(),
            scrollable::AbsoluteOffset { x: 0., y },
        )
    }

    fn measure_geometry(&self) -> Task<position::Geometry> {
        iced::advanced::widget::operate(position::Measure::new(
            self.scroll_id.clone(),
            &self.blocks,
        ))
    }

    pub(super) fn restore(&self, anchor: position::Anchor) -> Task<Message> {
        if self.blocks.is_empty() {
            return Task::none();
        }
        self.measure_geometry()
            .map(move |geometry| Message::Restore(geometry, anchor))
    }

    pub(super) fn item_key(&self, index: usize) -> Option<String> {
        let preferences = super::settings(&Theme::Light, 16.);
        let item = self.items.get(index)?;
        let key: String = match item {
            iced::widget::markdown::Item::Heading(_, text)
            | iced::widget::markdown::Item::Paragraph(text) => text
                .spans(preferences.style)
                .iter()
                .flat_map(|span| span.text.chars())
                .take(40)
                .collect(),
            iced::widget::markdown::Item::CodeBlock { code, .. } => code.chars().take(40).collect(),
            iced::widget::markdown::Item::Image { url, .. } => url.chars().take(40).collect(),
            _ => format!("{item:?}").chars().take(40).collect(),
        };
        Some(key)
    }

    pub(super) fn headings(&self) -> impl Iterator<Item = (usize, u8, String)> + '_ {
        use iced::widget::markdown::{HeadingLevel, Item};
        let preferences = super::settings(&Theme::Light, 16.);
        self.items.iter().enumerate().filter_map(move |(i, item)| {
            let Item::Heading(level, text) = item else {
                return None;
            };
            let level = match level {
                HeadingLevel::H1 => 1,
                HeadingLevel::H2 => 2,
                HeadingLevel::H3 => 3,
                _ => return None,
            };
            let title = text
                .spans(preferences.style)
                .iter()
                .map(|fragment| fragment.text.as_ref())
                .collect();
            Some((i, level, title))
        })
    }

    pub(super) fn hide_outline(&mut self) -> Task<Message> {
        if self.chrome.outline_overlay {
            self.chrome.outline_overlay = false;
            return Task::none();
        }
        if self.chrome.outline {
            let anchor = self.geometry.anchor();
            self.chrome.outline = false;
            return self.restore(anchor);
        }
        Task::none()
    }

    fn hovered_code_source(&self) -> Option<String> {
        let wanted = self.chrome.hover_code?;
        self.items
            .iter()
            .filter_map(|item| match item {
                iced::widget::markdown::Item::CodeBlock { code, .. } => Some(code.as_str()),
                _ => None,
            })
            .nth(wanted)
            .map(str::to_owned)
    }

    pub(super) fn update_chrome(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::TextSizeBegin => {
                self.chrome.font_draft = Some(self.font_size.to_string());
                let id = self.chrome.font_id.clone();
                Task::batch([operation::focus(id.clone()), operation::select_all(id)])
            }
            Message::TextSizeInput(input) => {
                if input.len() <= 2 && input.bytes().all(|b| b.is_ascii_digit()) {
                    self.chrome.font_draft = Some(input);
                }
                Task::none()
            }
            Message::TextSizeCommit => self.set_font(self.chrome.valid_size(self.font_size)),
            Message::TextSizeCancel => {
                self.chrome.font_draft = None;
                unfocus()
            }
            Message::More(open) => {
                self.chrome.more = open;
                self.chrome.name = None;
                self.chrome.context = None;
                if open {
                    Task::none()
                } else {
                    self.update(Message::TextSizeCommit)
                }
            }
            Message::Outline => {
                if self.chrome.narrow.get() {
                    self.chrome.outline_overlay = !self.chrome.outline_overlay;
                    Task::none()
                } else {
                    let anchor = self.geometry.anchor();
                    self.chrome.outline = !self.chrome.outline;
                    self.chrome.outline_overlay = false;
                    self.restore(anchor)
                }
            }
            Message::JumpTo(i) => {
                self.chrome.outline_overlay = false;
                self.geometry
                    .blocks
                    .get(i)
                    .copied()
                    .flatten()
                    .map_or_else(Task::none, |(y, _)| self.to_y((y - 24.).max(0.)))
            }
            Message::Scrolled(viewport) => {
                self.geometry.y = viewport.absolute_offset().y;
                self.geometry.viewport = viewport.bounds().height;
                self.geometry.extent =
                    (viewport.content_bounds().height - viewport.bounds().height).max(0.);
                self.measure_geometry().map(Message::Measured)
            }
            Message::Measured(geometry) => {
                self.geometry = geometry;
                Task::none()
            }
            Message::Restore(geometry, anchor) => {
                let y = geometry.restore(anchor);
                self.geometry = geometry;
                self.geometry.y = y;
                self.to_y(y)
            }
            Message::FocusSearch => {
                self.chrome.search = true;
                self.chrome.name = None;
                self.chrome.more = false;
                Task::batch([
                    operation::focus(self.search_id.clone()),
                    operation::select_all(self.search_id.clone()),
                ])
            }
            Message::DismissSearch => {
                self.chrome.search = false;
                self.query.clear();
                self.current = None;
                unfocus()
            }
            Message::Name(open) => {
                self.chrome.more = false;
                self.chrome.name = open.then(|| Name {
                    #[cfg(target_os = "macos")]
                    draft: self.filename().to_owned(),
                    #[cfg(target_os = "macos")]
                    stamp: prev_pdf::worker::FileStamp::of_path(&self.path).ok(),
                    #[cfg(target_os = "macos")]
                    saving: false,
                });
                Task::none()
            }
            Message::CopySource => {
                self.chrome.context = None;
                iced::clipboard::write(self.source.clone())
            }
            Message::HoverCode(index) => {
                if self.chrome.hover_code != index {
                    self.chrome.hover_code = index;
                    self.chrome.copied_code = false;
                    self.chrome.copy_ticket = self.chrome.copy_ticket.wrapping_add(1);
                }
                Task::none()
            }
            Message::CopyBlock(code) => {
                self.chrome.context = None;
                self.chrome.copied_code = true;
                self.chrome.copy_ticket = self.chrome.copy_ticket.wrapping_add(1);
                let ticket = self.chrome.copy_ticket;
                Task::batch([
                    iced::clipboard::write(code),
                    Task::perform(
                        crate::image::editor::spawn(|| {
                            std::thread::sleep(std::time::Duration::from_millis(1200))
                        }),
                        move |_| Message::Copied(ticket),
                    ),
                ])
            }
            Message::Copied(ticket) => {
                if self.chrome.copy_ticket == ticket {
                    self.chrome.copied_code = false;
                }
                Task::none()
            }
            Message::Context(point) => {
                self.chrome.context = point;
                self.chrome.context_link = None;
                self.chrome.context_code = point.and_then(|_| self.hovered_code_source());
                Task::none()
            }
            Message::LinkHovered(block, link) => {
                if let Some(url) = link {
                    self.chrome.hovered_link = Some((block, url));
                } else if self
                    .chrome
                    .hovered_link
                    .as_ref()
                    .is_some_and(|(hovered, _)| *hovered == block)
                {
                    self.chrome.hovered_link = None;
                }
                Task::none()
            }
            Message::LinkContext(url) => {
                self.chrome.context_link = Some(url);
                Task::none()
            }
            Message::CodeContext(code) => {
                self.chrome.context_code = Some(code);
                Task::none()
            }
            Message::TextSelected(selection) => {
                self.chrome.selection = selection;
                Task::none()
            }
            Message::CopySelected => {
                self.chrome.context = None;
                self.chrome
                    .selection
                    .as_ref()
                    .map_or_else(Task::none, |selection| {
                        iced::clipboard::write(selection.text.clone())
                    })
            }
            Message::CopyLink(url) => {
                self.chrome.context = None;
                iced::clipboard::write(url)
            }
            Message::Tips(open) => {
                self.chrome.tips = open;
                self.chrome.more = false;
                Task::none()
            }
            _ => unreachable!(),
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn update_name(&mut self, message: Message) -> Task<Message> {
        use prev_pdf::worker::RenameMove;
        match message {
            Message::RenameInput(draft) => {
                if let Some(name) = &mut self.chrome.name
                    && !name.saving
                {
                    name.draft = draft;
                }
            }
            Message::RevealFile => {
                crate::recents_macos::reveal(&self.path);
                self.chrome.name = None;
            }
            Message::Rename => {
                let Some(name) = self.chrome.name.as_ref().filter(|name| !name.saving) else {
                    return Task::none();
                };
                match crate::rename::validate_name(&name.draft, self.filename()) {
                    Ok(crate::rename::NameChoice::Unchanged) => self.chrome.name = None,
                    Ok(crate::rename::NameChoice::Rename(new)) => {
                        let from = self.path.clone();
                        let to = from.with_file_name(new);
                        let stamp = name.stamp;
                        if let Some(name) = &mut self.chrome.name {
                            name.saving = true;
                        }
                        return Task::perform(
                            crate::image::editor::spawn(move || {
                                crate::rename_macos::rename_file(&from, &to, stamp)
                            }),
                            |result| {
                                Message::Renamed(result.unwrap_or_else(|_| {
                                    RenameMove::Refused(crate::fl!("rename-failed"))
                                }))
                            },
                        );
                    }
                    Err(error) => self.notice = Some(error),
                }
            }
            Message::Renamed(RenameMove::Moved { path, .. }) => {
                use std::sync::{
                    Arc,
                    atomic::{AtomicBool, Ordering},
                };
                self.watching.store(false, Ordering::Relaxed);
                self.watching = Arc::new(AtomicBool::new(true));
                self.path = path.clone();
                self.chrome.name = None;
                return Task::run(super::watch(path, Arc::clone(&self.watching)), |()| {
                    Message::FileChanged
                });
            }
            Message::Renamed(RenameMove::Stopped(error) | RenameMove::Refused(error)) => {
                self.notice = Some(error);
                self.chrome.name = None;
            }
            _ => unreachable!(),
        }
        Task::none()
    }

    fn filename(&self) -> &str {
        self.path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
    }

    fn name_panel(&self) -> Option<Element<'_, Message>> {
        let _name = self.chrome.name.as_ref()?;
        let (folder, _) = crate::rename::folder_labels(&self.path);
        let mut content = column![
            text(self.filename()).size(15).font(bar::name_font()),
            text(folder).size(11)
        ]
        .spacing(6);
        #[cfg(target_os = "macos")]
        {
            content = content
                .push(
                    text_input(&crate::fl!("reading-rename-file"), &_name.draft)
                        .id(self.chrome.name_id.clone())
                        .size(13)
                        .on_input_maybe((!_name.saving).then_some(Message::RenameInput))
                        .on_submit_maybe((!_name.saving).then_some(Message::Rename)),
                )
                .push(doc::menu_row(
                    Icon::Edit,
                    crate::fl!("reading-rename-confirm"),
                    "",
                    (!_name.saving).then_some(Message::Rename),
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

    pub(super) fn toolbar(&self, width: f32, tabs: bool) -> Element<'_, Message> {
        let has_headings = self.headings().next().is_some();
        let layout = layout(width, has_headings, !self.query.is_empty());
        let narrow = width < OUTLINE_MIN;
        self.chrome.narrow.set(narrow);
        let leading = has_headings.then(|| {
            doc::tool(
                Glyph::Sidebar,
                crate::fl!("reading-outline"),
                Some(Message::Outline),
                if narrow {
                    self.chrome.outline_overlay
                } else {
                    self.chrome.outline
                },
                doc::LEADING,
            )
        });
        let label_width = doc::measure(self.filename(), 15., bar::name_font());
        let room = layout.name_width.min(label_width.max(doc::NAME_FIRST) + 2.);
        let name = doc::heading(
            self.filename(),
            doc::subtitle(word_count(self.counts.0)),
            room,
            Message::Name(self.chrome.name.is_none()),
            self.chrome.name.is_some(),
        );
        let name = popover::anchored_popover(
            name,
            self.name_panel(),
            popover::Placement::Name {
                bar_bottom: doc::HEIGHT,
            },
            true,
            Message::Name(false),
        );
        let compact = layout.search_width == doc::PITCH;
        let search = if compact {
            let tool = doc::tool(
                Glyph::SearchTool,
                crate::fl!("markdown-search"),
                Some(if self.chrome.search {
                    Message::DismissSearch
                } else {
                    Message::FocusSearch
                }),
                self.chrome.search,
                doc::PITCH,
            );
            popover::anchored_popover(
                tool,
                self.chrome.search.then(|| {
                    container(self.search_pill(262.))
                        .padding(5)
                        .style(|t| bar::search_drop_surface(t, doc::SCALE))
                        .into()
                }),
                popover::Placement::Search,
                true,
                Message::DismissSearch,
            )
        } else {
            self.search_pill(layout.search_width)
        };
        let more = doc::tool(
            Glyph::More,
            crate::fl!("reading-more"),
            Some(Message::More(!self.chrome.more)),
            self.chrome.more,
            doc::PITCH,
        );
        let more = popover::anchored_popover(
            more,
            self.chrome.more.then(|| self.more(layout.stepper)),
            popover::Placement::DocumentMore,
            true,
            Message::More(false),
        );
        let controls = doc::leading(leading)
            .push(name)
            .push(space().width(Fill))
            .push(search)
            .push(space().width(Fill));
        let controls = if layout.stepper {
            controls
                .push(space().width(8))
                .push(self.stepper(false))
                .push(space().width(10))
        } else {
            controls
        };
        #[cfg(target_os = "macos")]
        let (assistant, share, drag) = (
            Message::OpenReadingAssistant,
            Some(Message::Share),
            (!self.fullscreen).then_some(Message::BarPressed),
        );
        #[cfg(not(target_os = "macos"))]
        let (assistant, share, drag) = (Message::ToggleAssistant, None, None);
        let controls = controls
            .push(doc::tool(
                Glyph::Assistant,
                crate::fl!("assistant-title"),
                Some(assistant),
                self.assistant_shown,
                doc::PITCH,
            ))
            .push(doc::tool(
                Glyph::Share,
                crate::fl!("menu-share"),
                share,
                false,
                doc::PITCH,
            ))
            .push(more);
        doc::bar(controls, drag, self.geometry.y > 0. && !tabs)
    }

    pub(super) fn search_accepts_return(&self) -> bool {
        self.chrome.search
            && self.chrome.font_draft.is_none()
            && self.chrome.name.is_none()
            && !self.chrome.more
            && !self.chrome.outline_overlay
            && self.chrome.context.is_none()
            && !self.chrome.tips
            && !self.export_open()
    }

    fn search_pill(&self, width: f32) -> Element<'_, Message> {
        let empty = self.query.trim().is_empty();
        let focused = self.chrome.search;
        let count = self.found.get();
        let glyph = Glyph::Search.image_at(doc::SCALE);
        let input: Element<'_, Message> = if focused {
            let input = text_input(&crate::fl!("markdown-search"), &self.query)
                .size(15.5)
                .padding(0)
                .width(Fill)
                .id(self.search_id.clone())
                .style(bar::search_input_style);
            ui::text_field::search(
                input,
                !self.query.is_empty(),
                Message::SearchChanged,
                None,
                ui::text_field::SearchKeys {
                    next: Message::SearchReturn { previous: false },
                    previous: Message::SearchReturn { previous: true },
                    dismiss: None,
                    enabled: self.search_accepts_return(),
                },
            )
        } else {
            button(text(crate::fl!("markdown-search")).size(15.5))
                .width(Fill)
                .padding(0)
                .on_press(Message::FocusSearch)
                .style(|t, _| button::Style {
                    text_color: bar::field_hint(t),
                    ..Default::default()
                })
                .into()
        };
        let mut parts = row![glyph, input].spacing(7).align_y(Center);
        if empty && width >= 216. {
            parts = parts
                .push(text(crate::shortcuts::label(Action::Find).unwrap_or_default()).size(14));
        } else if !empty {
            let count_label = if count == 0 {
                crate::fl!("reading-no-matches")
            } else {
                crate::fl!(
                    "markdown-match",
                    current = (self.current.unwrap_or_default().min(count - 1) + 1usize),
                    total = count
                )
            };
            if width >= 168. {
                parts = parts.push(text(count_label).size(13.5).wrapping(text::Wrapping::None));
            }
            if width >= 216. {
                parts = parts
                    .push(bar::find_arrow(
                        ui::icon(Icon::KeyboardArrowUp, 18).into(),
                        (count > 0).then_some(Message::PreviousMatch),
                        doc::SCALE,
                    ))
                    .push(bar::find_arrow(
                        ui::icon(Icon::KeyboardArrowDown, 18).into(),
                        (count > 0).then_some(Message::NextMatch),
                        doc::SCALE,
                    ));
            }
            parts = parts.push(doc::tool(
                Glyph::ClearSearch,
                crate::fl!("reading-clear-search"),
                Some(Message::DismissSearch),
                false,
                20.,
            ));
        }
        container(parts)
            .width(width)
            .height(37.8)
            .align_y(Center)
            .padding([0, 11])
            .clip(true)
            .style(move |t| {
                doc::field(t).color(bar::field_hint(t)).border(
                    iced::border::rounded(11)
                        .width(if focused { 2. } else { 1. })
                        .color(if focused {
                            bar::search_focus_ring(t)
                        } else {
                            bar::search_outline(t)
                        }),
                )
            })
            .into()
    }

    fn stepper(&self, menu: bool) -> Element<'_, Message> {
        let editing = self.chrome.font_draft.is_some();
        let digit_font = iced::Font {
            weight: iced::font::Weight::Medium,
            ..ui::font::TEXT
        };
        let size = if menu { 13. } else { 12.5 };
        let edit: Element<'_, Message> = if let Some(draft) = &self.chrome.font_draft {
            text_input("", draft)
                .id(self.chrome.font_id.clone())
                .width(21)
                .align_x(Center)
                .size(size)
                .font(digit_font)
                .padding(0)
                .on_input(Message::TextSizeInput)
                .on_submit(Message::TextSizeCommit)
                .style(|t, status| text_input::Style {
                    selection: bar::selection_fill(t),
                    ..bar::search_input_style(t, status)
                })
                .into()
        } else {
            button(text(self.font_size.to_string()).size(size).font(digit_font))
                .on_press(Message::TextSizeBegin)
                .padding(0)
                .style(|t, _| button::Style {
                    text_color: bar::title(t),
                    ..Default::default()
                })
                .into()
        };
        let value = bar::hover(
            container(
                row![
                    edit,
                    text(crate::fl!("reading-point-unit"))
                        .size(if menu { 11. } else { 10.5 })
                        .style(|t| text::Style {
                            color: Some(bar::field_hint(t))
                        })
                ]
                .align_y(Center),
            )
            .center_x(34),
            crate::fl!("reading-text-size-tip"),
        );
        let step = |higher| {
            let message = if higher {
                Message::ZoomIn
            } else {
                Message::ZoomOut
            };
            let tip = if higher {
                crate::fl!("reading-larger-text-tip")
            } else {
                crate::fl!("reading-smaller-text-tip")
            };
            let face = container(text(if higher { "+" } else { "−" }).size(13))
                .center_x(Fill)
                .center_y(Fill);
            bar::hover(
                button(face)
                    .width(if menu { 28 } else { 24 })
                    .height(if menu { 26 } else { 24 })
                    .on_press_maybe(
                        (step_size(self.font_size, higher) != self.font_size).then_some(message),
                    )
                    .padding(0)
                    .style(|t, status| bar::menu_row_style(t, status, false)),
                tip,
            )
        };
        let mut row = row![step(false)].align_y(Center);
        if menu {
            row = row.push(space().width(Fill));
        }
        row = row.push(value);
        if menu {
            row = row.push(space().width(Fill));
        }
        row = row.push(step(true));
        let stepper = container(row)
            .height(30)
            .align_y(Center)
            .padding([0, 3])
            .style(move |t| {
                doc::field(t).border(
                    iced::border::rounded(if menu { 9. } else { 8. })
                        .width(if editing {
                            1.5
                        } else if menu {
                            0.
                        } else {
                            1.
                        })
                        .color(if editing {
                            bar::search_focus_ring(t)
                        } else {
                            bar::search_outline(t)
                        }),
                )
            });
        let stepper = if menu {
            stepper.width(Fill)
        } else {
            stepper.width(STEPPER)
        };
        if editing {
            doc::commit_on_outside(
                stepper.into(),
                Message::TextSizeCommit,
                Message::TextSizeCancel,
            )
        } else {
            stepper.into()
        }
    }

    fn more(&self, inline_stepper: bool) -> Element<'_, Message> {
        let mut items = column![];
        if !inline_stepper {
            items = items
                .push(doc::menu_label(crate::fl!("reading-text-size")))
                .push(self.stepper(true))
                .push(space().height(6));
        }
        let width = container(row![
            doc::segment(
                text(crate::fl!("reading-width-focused")).size(10.5),
                !self.full_width,
                if self.full_width {
                    Message::ToggleFullWidth
                } else {
                    Message::More(true)
                }
            ),
            doc::segment(
                text(crate::fl!("reading-width-full")).size(10.5),
                self.full_width,
                if self.full_width {
                    Message::More(true)
                } else {
                    Message::ToggleFullWidth
                }
            ),
        ])
        .padding(2)
        .style(doc::field);
        let has_text = !self.items.is_empty();
        let inspector_key = crate::shortcuts::label(Action::Inspector).unwrap_or_default();
        let export_key = crate::shortcuts::label(Action::Export).unwrap_or_default();
        let print_key = crate::shortcuts::label(Action::Print).unwrap_or_default();
        doc::menu(
            items
                .push(doc::menu_label(crate::fl!("reading-width-label")))
                .push(width)
                .push(doc::divider())
                .push(doc::menu_row(
                    Icon::Info,
                    crate::fl!("markdown-inspector"),
                    &inspector_key,
                    Some(Message::ToggleInspector),
                ))
                .push(doc::menu_row(
                    Icon::ContentCopy,
                    crate::fl!("reading-copy-markdown"),
                    "",
                    Some(Message::CopySource),
                ))
                .push(doc::divider())
                .push(doc::menu_row(
                    Icon::FileExport,
                    crate::fl!("reading-export-image"),
                    &export_key,
                    has_text.then_some(Message::Export),
                ))
                .push(doc::menu_row(
                    Icon::Print,
                    crate::fl!("menu-print"),
                    &print_key,
                    has_text.then_some(Message::Print),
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

    pub(super) fn reading_page_width(&self, window: f32) -> f32 {
        if window >= OUTLINE_MIN && self.chrome.outline && self.headings().next().is_some() {
            window - OUTLINE_WIDTH
        } else {
            window
        }
    }

    pub(super) fn with_outline<'a>(
        &self,
        page: Element<'a, Message>,
        width: f32,
    ) -> Element<'a, Message> {
        if (width >= OUTLINE_MIN && !self.chrome.outline)
            || (width < OUTLINE_MIN && !self.chrome.outline_overlay)
        {
            return page;
        }
        let current = self.geometry.y + self.geometry.viewport * 0.25;
        let headings: Vec<_> = self.headings().collect();
        if headings.is_empty() {
            return page;
        }
        let selected = headings
            .iter()
            .rev()
            .find(|(i, _, _)| {
                self.geometry
                    .blocks
                    .get(*i)
                    .copied()
                    .flatten()
                    .is_some_and(|(top, _)| top <= current)
            })
            .or_else(|| headings.first())
            .map(|(i, _, _)| *i);
        let entries = column(headings.into_iter().map(|(i, level, label)| {
            let active = selected == Some(i);
            let indent = f32::from(level - 1) * 14. + 10.;
            let font = if active {
                bar::name_font()
            } else {
                ui::font::TEXT
            };
            let label = bar::fit_name(&label, |s| doc::measure(s, 13., font) <= 192. - indent);
            button(
                text(label)
                    .size(13)
                    .font(font)
                    .wrapping(text::Wrapping::None),
            )
            .on_press(Message::JumpTo(i))
            .width(Fill)
            .height(30)
            .padding(iced::Padding::default().left(indent).right(5))
            .style(move |t, status| button::Style {
                text_color: if active {
                    doc::link(t)
                } else if level == 1 {
                    bar::title(t)
                } else {
                    bar::ink(t)
                },
                ..bar::sidebar_row_style(t, status, active)
            })
            .into()
        }));
        let sidebar = container(scrollable(entries).height(Fill))
            .width(OUTLINE_WIDTH)
            .height(Fill)
            .padding(10);
        if width >= OUTLINE_MIN {
            row![sidebar.style(bar::paper), page].height(Fill).into()
        } else {
            stack![
                mouse_area(page).on_press(Message::Outline),
                sidebar.style(bar::menu_surface)
            ]
            .into()
        }
    }

    pub(super) fn with_context<'a>(&'a self, page: Element<'a, Message>) -> Element<'a, Message> {
        let page = Element::new(ui::bound::Bound::new((), page).observe(move |event, _, _| {
            if matches!(
                event,
                iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left))
            ) && self.chrome.selection.is_some()
            {
                return Some((Message::TextSelected(None), false));
            }
            #[cfg(target_os = "macos")]
            if matches!(
                event,
                iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                    iced::mouse::Button::Other(winit::platform::force_click::BUTTON)
                ))
            ) && self.chrome.selection.is_some()
            {
                return Some((Message::LookUpSelected, true));
            }
            None
        }));
        doc::with_context(
            page,
            self.chrome.context,
            || {
                let mut items = column![];
                if let Some(selection) = &self.chrome.selection {
                    items = items.push(doc::menu_row(
                        Icon::ContentCopy,
                        crate::fl!("reading-copy"),
                        "",
                        Some(Message::CopySelected),
                    ));
                    #[cfg(target_os = "macos")]
                    {
                        let excerpt: String = selection.text.chars().take(20).collect();
                        let excerpt = if selection.text.chars().count() > 20 {
                            format!("{excerpt}…")
                        } else {
                            excerpt
                        };
                        items = items.push(doc::menu_row(
                            Icon::Search,
                            crate::fl!("pdf-look-up", text = excerpt),
                            "",
                            Some(Message::LookUpSelected),
                        ));
                    }
                }
                if let Some(link) = &self.chrome.context_link {
                    items = items
                        .push(doc::menu_row(
                            Icon::Link,
                            crate::fl!("reading-open-link"),
                            "",
                            Some(Message::LinkClicked(link.clone())),
                        ))
                        .push(doc::menu_row(
                            Icon::ContentCopy,
                            crate::fl!("reading-copy-link"),
                            "",
                            Some(Message::CopyLink(link.clone())),
                        ))
                        .push(doc::divider());
                }
                if let Some(code) = &self.chrome.context_code {
                    items = items.push(doc::menu_row(
                        Icon::ContentCopy,
                        crate::fl!("reading-copy-code"),
                        "",
                        Some(Message::CopyBlock(code.clone())),
                    ));
                }
                #[cfg(target_os = "macos")]
                let share = Some(Message::Share);
                #[cfg(not(target_os = "macos"))]
                let share = None;
                let has_text = !self.items.is_empty();
                if self.chrome.selection.is_none() {
                    items = items.push(doc::menu_row(
                        Icon::ContentCopy,
                        crate::fl!("reading-copy-all-markdown"),
                        "",
                        Some(Message::CopySource),
                    ));
                }
                doc::menu(
                    items
                        .push(doc::divider())
                        .push(doc::menu_row(
                            Icon::ZoomIn,
                            crate::fl!("reading-larger-text"),
                            "",
                            Some(Message::ZoomIn),
                        ))
                        .push(doc::menu_row(
                            Icon::ZoomOut,
                            crate::fl!("reading-smaller-text"),
                            "",
                            Some(Message::ZoomOut),
                        ))
                        .push(doc::menu_row(
                            Icon::OneToOne,
                            crate::fl!("reading-actual-size"),
                            "",
                            Some(Message::ActualSize),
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
                            has_text.then_some(Message::Print),
                        )),
                )
            },
            Message::Context,
        )
    }

    #[cfg(target_os = "macos")]
    pub(super) fn look_up_selected(&mut self) -> Task<Message> {
        let position = self
            .chrome
            .context
            .take()
            .map(|point| (f64::from(point.x), f64::from(point.y)))
            .or_else(crate::lookup_macos::pointer_in_key_window);
        if let Some((text, position)) = self.chrome.selection.as_ref().zip(position) {
            crate::lookup_macos::show(&text.text, position, f64::from(self.font_size));
        }
        Task::none()
    }

    #[cfg(target_os = "macos")]
    pub(super) fn look_up_word(&mut self, word: &str) -> Task<Message> {
        if let Some(at) = crate::lookup_macos::pointer_in_key_window() {
            crate::lookup_macos::show(word, at, f64::from(self.font_size));
        }
        Task::none()
    }

    pub(super) fn with_tips<'a>(&self, base: Element<'a, Message>) -> Element<'a, Message> {
        if self.chrome.tips {
            let content = container(
                column![
                    text(crate::fl!("reading-cove-tips"))
                        .size(18)
                        .font(bar::name_font()),
                    text(crate::fl!("reading-markdown-tips")).size(13),
                    doc::menu_row(
                        Icon::Close,
                        crate::fl!("reading-done"),
                        "",
                        Some(Message::Tips(false))
                    ),
                ]
                .spacing(8),
            )
            .width(310)
            .padding(12)
            .style(bar::menu_surface);
            stack![base, container(content).center_x(Fill).center_y(Fill)].into()
        } else {
            base
        }
    }
}

fn unfocus() -> Task<Message> {
    iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::unfocus())
}

fn word_count(words: usize) -> String {
    if words == 1 {
        crate::fl!("reading-one-word")
    } else {
        crate::fl!("reading-word-count", count = doc::grouped_number(words))
    }
}

#[cfg(target_os = "macos")]
pub(super) fn lookup_event(event: &iced::Event) -> bool {
    match event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            modifiers.control()
                && modifiers.logo()
                && matches!(key.as_ref(), Key::Character("d" | "D"))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Other(
            winit::platform::force_click::BUTTON,
        ))) => true,
        _ => false,
    }
}

#[cfg(target_os = "macos")]
pub(super) fn word_at(text: &str, offset: usize) -> &str {
    let boundary = |c: char| !c.is_alphanumeric() && c != '’' && c != '-';
    let Some((before, after)) = text.split_at_checked(offset) else {
        return "";
    };
    let start = before
        .char_indices()
        .rev()
        .find(|(_, c)| boundary(*c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let end = offset + after.find(boundary).unwrap_or(after.len());
    &text[start..end]
}
