//! Mac PDF reading controls. All document actions go through the window's
//! existing messages. Only opening the existing native Share menu is new.
mod fullscreen;
mod page_field;

use super::*;
use crate::ui::reading::{self as bar, BarScale, Glyph};
use iced::widget::{button, text as label};

const POPOVER_GAP: f32 = 4.; // scramble-ui's gap below its anchor
/// Search's width with its ⌘F hint. Narrower, the hint is hidden.
const SEARCH_BASIS: f32 = 110.;
/// Search's narrowest width, still showing the word "Search".
const SEARCH_MIN: f32 = 90.;
const SEARCH_CAP: f32 = 160.;
/// The right edge of the green window button in AppKit's unified toolbar:
/// origin 65, diameter 14.
const GREEN_BUTTON_EDGE: f32 = 79.;
const NAME_FIRST: f32 = 100.;
const NAME_CAP: f32 = 240.;
const WIDE_NAME_CAP: f32 = 320.;
const HIDE_FIRST: [Glyph; 10] = [
    Glyph::Assistant,
    Glyph::Share,
    Glyph::Info,
    Glyph::Page,
    Glyph::Rotate,
    Glyph::Width,
    Glyph::Pen,
    Glyph::Sidebar,
    Glyph::Back,
    Glyph::Forward,
];
const RIGHT: [Glyph; 8] = [
    Glyph::Assistant,
    Glyph::Width,
    Glyph::Page,
    Glyph::Rotate,
    Glyph::Pen,
    Glyph::Info,
    Glyph::Share,
    Glyph::More,
];
const LEFT: [Glyph; 3] = [Glyph::Sidebar, Glyph::Back, Glyph::Forward];

struct OrdinaryBar {
    leading: f32,
    trailing: f32,
    gap: f32,
    tail: f32,
    hidden: &'static [Glyph],
    left_to_title: f32,
    title_width: f32,
    search_width: f32,
    between: f32,
    remaining: f32,
}

impl OrdinaryBar {
    fn fit(width: f32, fullscreen: bool, scale: BarScale, natural: f32, title_floor: f32) -> Self {
        let wide = ((width - 900.) / 600.).clamp(0., 1.);
        let (small_gap, large_gap) = match scale {
            BarScale::Standard => (17., 32.),
            BarScale::Windowed => (23., 43.),
        };
        let gap = ((small_gap + wide * (large_gap - small_gap)) * 2.).round() / 2.;
        let margin: f32 = if width < 320. { 2. } else { 8. };
        let more_with_gap = Glyph::More.width_at(scale) + gap;
        let more_width = more_with_gap.max(scale.points(component::TOOL_WIDTH));
        let tail = more_width - more_with_gap;
        let trailing = (margin - tail).max(if width < 320. { 2. } else { 5. });
        // Sidebar's ink sits one icon gap from the green button, as in the
        // mock: the button supplies half a gap on either side of its ink.
        // In a bar too narrow for that, More keeps its full width instead.
        let leading = if fullscreen {
            margin
        } else {
            (GREEN_BUTTON_EDGE + gap / 2.)
                .min(width - trailing - more_width)
                .max(bar::NATIVE_BUTTON_ROOM)
        };
        let inner = width - leading - trailing - more_width;
        let free = |hidden: &[Glyph]| {
            inner
                - LEFT
                    .iter()
                    .chain(&RIGHT[..7])
                    .filter(|g| !hidden.contains(g))
                    .map(|g| g.width_at(scale) + gap)
                    .sum::<f32>()
        };
        // The first right button supplies half an icon gap on Search's right.
        let room_for_text = |hidden: &[Glyph]| free(hidden) - 12. + gap / 2.;
        let mut count = 0;
        // Buttons leave before Search hits its narrowest or the filename loses
        // room for a readable prefix plus extension alongside the page line.
        let title_min = title_floor.max(76.);
        while count < 7 && room_for_text(&HIDE_FIRST[..count]) < title_min + SEARCH_MIN + 32. {
            count += 1;
        }
        let has_search = room_for_text(&HIDE_FIRST[..count]) >= title_floor + SEARCH_MIN + 32.;
        let has_title = has_search || free(&HIDE_FIRST[..count]) >= title_floor + 12.;
        while count < HIDE_FIRST.len() && free(&HIDE_FIRST[..count]) < 0. {
            count += 1;
        }
        let hidden = &HIDE_FIRST[..count];
        let left_to_title = if has_title { 12. } else { 0. };
        let available = (free(hidden) - left_to_title).max(0.);
        let optical = available + gap / 2.;
        let min_gap = ((optical - title_floor - SEARCH_BASIS) / 2.).clamp(16., 28.);
        let text_room = optical - 2. * min_gap;
        let title_first = natural.min(NAME_FIRST).max(title_floor);
        let title_cap = if gap == large_gap {
            WIDE_NAME_CAP
        } else {
            NAME_CAP
        };
        // Width goes, in order, to: the buttons; the name's first 100
        // points (Search may be 90 here, without ⌘F); Search to 110 with
        // ⌘F; the name to 240; Search to 160; and, once the icon gaps are
        // at their widest, the name to 320.
        let (search_width, title_width) = if has_search {
            let search = (text_room - title_first).clamp(SEARCH_MIN, SEARCH_BASIS);
            let title = natural
                .min(NAME_CAP.max(title_floor))
                .min(text_room - search)
                .max(title_floor);
            let search = (text_room - title).clamp(search, SEARCH_CAP);
            let title = if gap == large_gap {
                natural
                    .min(WIDE_NAME_CAP)
                    .min(text_room - search)
                    .max(title)
            } else {
                title
            };
            (search, title)
        } else if has_title {
            (0., natural.min(title_cap).min(available))
        } else {
            (0., 0.)
        };
        let remaining = (available - title_width - search_width).max(0.);
        let between = (remaining / 2. + gap / 4.).min(remaining);
        Self {
            leading,
            trailing,
            gap,
            tail,
            hidden,
            left_to_title,
            title_width,
            search_width,
            between,
            remaining,
        }
    }
}

fn named(name: String, action: Option<Action>) -> String {
    match action.and_then(crate::shortcuts::label) {
        Some(key) => format!("{name}  {key}"),
        None => name,
    }
}
fn tip(glyph: Glyph) -> String {
    let (name, action) = match glyph {
        Glyph::Sidebar => (crate::fl!("pdf-sidebar"), None),
        Glyph::Back => (crate::fl!("menu-back"), Some(Action::Back)),
        Glyph::Forward => (crate::fl!("menu-forward"), Some(Action::Forward)),
        Glyph::OneColumn => (crate::fl!("reading-one-page"), None),
        Glyph::TwoPages => (crate::fl!("reading-two-pages"), None),
        Glyph::Bookmark | Glyph::Bookmarked => {
            (crate::fl!("reading-bookmark"), Some(Action::ToggleBookmark))
        }
        Glyph::Notes => (crate::fl!("menu-notes"), Some(Action::NotesSidebar)),
        Glyph::Undo => (crate::fl!("pdf-undo"), Some(Action::Undo)),
        Glyph::Redo => (crate::fl!("pdf-redo"), Some(Action::Redo)),
        Glyph::Select => (crate::fl!("markup-tool-select"), None),
        Glyph::Hand => (crate::fl!("reading-move-page"), None),
        Glyph::ZoomOut => (crate::fl!("menu-zoom-out"), Some(Action::ZoomOut)),
        Glyph::ZoomIn => (crate::fl!("menu-zoom-in"), Some(Action::ZoomIn)),
        Glyph::RotateLeft => (crate::fl!("pdf-rotate-left"), Some(Action::RotateLeft)),
        Glyph::Search => (crate::fl!("pdf-search"), Some(Action::Find)),
        Glyph::Assistant => (crate::fl!("assistant-title"), None),
        Glyph::Width => (crate::fl!("pdf-fit-width"), None),
        Glyph::Page => (crate::fl!("pdf-fit-page"), Some(Action::ZoomToFit)),
        Glyph::Rotate => (crate::fl!("pdf-rotate-right"), Some(Action::RotateRight)),
        Glyph::Pen => (crate::fl!("pdf-markup"), Some(Action::ShowMarkup)),
        Glyph::Info => (crate::fl!("pdf-inspector"), Some(Action::Inspector)),
        Glyph::Share => (crate::fl!("menu-share"), None),
        Glyph::More => (ui::labels::get().more.to_string(), None),
    };
    named(name, action)
}
impl PdfWindow {
    fn bar_message(&self, viewer: &PdfViewer, glyph: Glyph) -> Option<Message> {
        Some(match glyph {
            Glyph::Sidebar => Message::ShowSidebar(if self.sidebar.is_some() {
                None
            } else {
                Some(Sidebar::Thumbnails)
            }),
            Glyph::Back => {
                return viewer
                    .can_go_back()
                    .then_some(Message::Viewer(PdfMessage::Back));
            }
            Glyph::Forward => {
                return viewer
                    .can_go_forward()
                    .then_some(Message::Viewer(PdfMessage::Forward));
            }
            Glyph::Width => Message::Viewer(PdfMessage::Zoom(Zoom::FitWidth)),
            Glyph::Page => Message::Viewer(PdfMessage::Zoom(Zoom::FitPage)),
            Glyph::Rotate => Message::PageAction(PageAction::RotateRight),
            Glyph::Pen => Message::ToggleMarkupBar,
            Glyph::Info => Message::ToggleInspector,
            Glyph::Share => Message::ShowShareMenu,
            Glyph::Assistant => Message::OpenReadingAssistant,
            Glyph::More => {
                Message::Overflow((self.overflow != Some(Bar::Main)).then_some(Bar::Main))
            }
            Glyph::OneColumn => Message::ModeSelected(ModeChoice(ViewMode::Continuous)),
            Glyph::TwoPages => Message::ModeSelected(ModeChoice(ViewMode::TwoPages)),
            Glyph::Bookmark | Glyph::Bookmarked => Message::ReadingShortcut(Action::ToggleBookmark),
            Glyph::Notes => Message::ShowSidebar(
                (self.sidebar != Some(Sidebar::Notes)).then_some(Sidebar::Notes),
            ),
            Glyph::Undo => {
                return viewer
                    .edit
                    .history
                    .can_undo()
                    .then_some(Message::ReadingShortcut(Action::Undo));
            }
            Glyph::Redo => {
                return viewer
                    .edit
                    .history
                    .can_redo()
                    .then_some(Message::ReadingShortcut(Action::Redo));
            }
            Glyph::Select => Message::Edit(EditMessage::SetTool(crate::pdf::markup::Tool::Select)),
            Glyph::Hand => Message::ChooseReadingHand,
            Glyph::ZoomOut => Message::ReadingShortcut(Action::ZoomOut),
            Glyph::ZoomIn => Message::ReadingShortcut(Action::ZoomIn),
            Glyph::RotateLeft => Message::PageAction(PageAction::RotateLeft),
            Glyph::Search => return None,
        })
    }

    /// Full screen keeps the window's larger controls, so entering it
    /// does not change their size.
    fn bar_scale(&self) -> BarScale {
        if self.image_mode {
            BarScale::Standard
        } else {
            BarScale::Windowed
        }
    }

    pub(super) fn reading_bar_height(&self) -> f32 {
        match self.bar_scale() {
            BarScale::Standard => 46.,
            BarScale::Windowed => crate::title_bar_macos::PDF_BAR_HEIGHT,
        }
    }

    fn reading_button<'a>(
        &self,
        viewer: &PdfViewer,
        glyph: Glyph,
        gap: f32,
    ) -> Element<'a, Message> {
        let active =
            Self::reading_active(viewer, glyph) || (glyph == Glyph::Pen && self.markup_bar);
        bar::glyph_button_with_tail(
            glyph,
            tip(glyph),
            self.bar_message(viewer, glyph),
            active,
            gap,
            0.,
            self.bar_scale(),
        )
    }

    fn reading_active(viewer: &PdfViewer, glyph: Glyph) -> bool {
        (glyph == Glyph::Width && viewer.fit == Fit::Width)
            || (glyph == Glyph::Page && viewer.fit == Fit::Page)
            || (glyph == Glyph::OneColumn && viewer.mode == ViewMode::Continuous)
            || (glyph == Glyph::TwoPages && viewer.mode == ViewMode::TwoPages)
            || glyph == Glyph::Bookmarked
            || (viewer.edit.tool == crate::pdf::markup::Tool::Select
                && match glyph {
                    Glyph::Select => !viewer.hand_active(),
                    Glyph::Hand => viewer.hand_active(),
                    _ => false,
                })
    }
    pub(super) fn toolbar<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        container(iced::widget::responsive(move |size| {
            self.toolbar_at(viewer, size.width)
        }))
        .width(Fill)
        .height(self.reading_bar_height())
        .align_y(Center)
        .style(bar::paper)
        .into()
    }
    pub(super) fn toolbar_at<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
    ) -> Element<'a, Message> {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let page = viewer.page_label(viewer.current);
        let current = self.page_input.as_deref().unwrap_or(&page);
        let scale = self.bar_scale();
        let title_floor = PageLine::new(
            &crate::fl!("reading-page"),
            current,
            &crate::fl!("pdf-page-of", count = viewer.page_count()),
            scale,
        )
        .width
        .ceil();
        let natural = name_width(&name, name_size(scale)).ceil().max(title_floor);
        if self.fullscreen
            && !self.image_mode
            && let Some(row) = self.expanded_bar(viewer, width, &name, &page, natural)
        {
            return row;
        }
        viewer
            .reading_pointer
            .set(super::super::viewer::ReadingPointer::Hidden);
        let OrdinaryBar {
            leading,
            trailing,
            gap,
            tail,
            hidden,
            left_to_title,
            title_width,
            search_width,
            between,
            remaining,
        } = OrdinaryBar::fit(width, self.fullscreen, scale, natural, title_floor);
        let mut buttons = iced::widget::Row::new().align_y(Center);
        for key in LEFT.into_iter().filter(|g| !hidden.contains(g)) {
            buttons = buttons.push(self.reading_button(viewer, key, gap));
        }
        let mut row = iced::widget::Row::new()
            .align_y(Center)
            .push(iced::widget::opaque(buttons))
            .push(space().width(left_to_title))
            .push(if title_width > 0. {
                self.reading_heading(viewer, &name, &page, title_width, false)
            } else {
                space().into()
            })
            .push(space().width(between))
            .push(if search_width > 0. {
                iced::widget::opaque(self.reading_search(viewer, search_width))
            } else {
                space().into()
            })
            .push(space().width(remaining - between));
        for key in RIGHT.into_iter().filter(|g| !hidden.contains(g)) {
            if key == Glyph::More {
                row = row.push(self.more_button(viewer, hidden, gap, tail));
            } else {
                row = row.push(self.reading_button(viewer, key, gap));
            }
        }
        let controls = container(row)
            .padding(iced::Padding::default().left(leading).right(trailing))
            .height(Fill)
            .align_y(Center);
        iced::widget::stack![self.reading_title_surface(), controls].into()
    }

    fn reading_heading<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        name: &str,
        page: &str,
        title_width: f32,
        align_to_box: bool,
    ) -> Element<'a, Message> {
        let size = name_size(self.bar_scale());
        let shown = fit_text(name, size, title_width);
        // Right alignment uses advances. Reserve the final glyph's overhang
        // inside the same box, even when the full-screen heading is flush right.
        let trailing = if align_to_box {
            name_width(&shown, size) - measure(&shown, size, semibold())
        } else {
            0.
        };
        let title = label(shown)
            .font(semibold())
            .size(size)
            .shaping(text::Shaping::Advanced)
            .wrapping(text::Wrapping::None)
            .style(|t| text::Style {
                color: Some(bar::title(t)),
            });
        // Short names and ellipses keep their trailing edge beside the layout box.
        let title = if align_to_box {
            title
                .width((title_width - trailing).max(0.))
                .align_x(iced::alignment::Horizontal::Right)
        } else {
            title
        };
        iced::widget::column![title, self.page_subtitle(viewer, page)]
            .clip(true)
            .width(title_width)
            .into()
    }

    pub(super) fn reading_title_surface(&self) -> Element<'_, Message> {
        // Controls see the press first. Leave the outermost five points
        // free for AppKit’s top and corner resize hit regions.
        let background = iced::widget::mouse_area(space().width(Fill).height(Fill));
        let background = if self.fullscreen {
            background
        } else {
            background.on_press(Message::ReadingBarPressed)
        };
        container(background)
            .padding(iced::Padding::default().top(5).left(5).right(5))
            .width(Fill)
            .height(Fill)
            .into()
    }

    fn page_subtitle<'a>(&'a self, viewer: &PdfViewer, page: &str) -> Element<'a, Message> {
        let current = self.page_input.as_deref().unwrap_or(page);
        let scale = self.bar_scale();
        let (before, after) = (
            crate::fl!("reading-page"),
            crate::fl!("pdf-page-of", count = viewer.page_count()),
        );
        let line = PageLine::new(&before, current, &after, scale);
        let small = |s| {
            label(s)
                .size(page_size(scale))
                .wrapping(text::Wrapping::None)
                .style(|t| text::Style {
                    color: Some(bar::paper_hint(t)),
                })
        };
        let number = text_input("", current)
            .size(page_size(scale))
            .padding(0)
            .width(line.number_width)
            .id(self.page_input_id.clone())
            .on_input(Message::PageInputChanged)
            .on_submit(Message::PageInputSubmitted)
            .style(|t, s| {
                let mut style = input_style(t, s);
                style.value = bar::paper_hint(t);
                style
            });
        // "of" is placed by its ink, so it may sit over the editable
        // number's spare cursor room; text does not take presses.
        let number = page_field::leaving(number, Message::PageInputLeft);
        bar::hover(
            iced::widget::stack![
                iced::widget::row![small(before), space().width(line.gap_before), number]
                    .align_y(Center),
                iced::widget::row![space().width(line.after_x), small(after)].align_y(Center),
            ]
            .width(line.width),
            named(crate::fl!("menu-go-to-page"), Some(Action::GoToPage)),
        )
    }
    fn reading_search<'a>(&'a self, viewer: &'a PdfViewer, width: f32) -> Element<'a, Message> {
        let scale = self.bar_scale();
        let search = &viewer.search;
        let input = text_input(
            crate::i18n::lasting(crate::fl!("pdf-search")),
            &search.query,
        )
        .id(self.search_id.clone())
        .size(scale.points(11.5))
        .padding(0)
        .width(Fill)
        .align_x(ui::dir::input_align(&search.query))
        .on_input(|q| Message::Viewer(PdfMessage::SearchChanged(q)))
        .on_submit(Message::Viewer(PdfMessage::NextMatch))
        .style(input_style);
        let input = page_field::watching(input, self.search_focused, Message::SearchFocusChanged);
        let mut row = iced::widget::row![Glyph::Search.image_at(scale), input]
            .align_y(Center)
            .spacing(5);
        if search.query.trim().is_empty() {
            if width >= SEARCH_BASIS
                && let Some(keys) = crate::shortcuts::label(Action::Find)
            {
                row = row.push(label(keys).size(scale.points(10.5)));
            }
        } else {
            let total = search.matches.len();
            let current = search.current.map_or(0, |i| i + 1);
            let status = match (total, search.finished) {
                (0, true) => crate::fl!("pdf-search-not-found"),
                (0, false) => crate::fl!("pdf-searching"),
                (_, true) => crate::fl!("pdf-search-match", current = current, total = total),
                (_, false) => crate::fl!("pdf-search-match-more", current = current, total = total),
            };
            if width >= 195. {
                row = row.push(label(status).size(scale.points(10.)));
            }
            for (icon, action, msg) in [
                (
                    Icon::KeyboardArrowUp,
                    Action::FindPrevious,
                    PdfMessage::PreviousMatch,
                ),
                (
                    Icon::KeyboardArrowDown,
                    Action::FindNext,
                    PdfMessage::NextMatch,
                ),
            ] {
                row = row.push(bar::hover(
                    bar::find_arrow(
                        icon::icon(icon, scale.points(14.)).into(),
                        (total > 0).then_some(Message::Viewer(msg)),
                        scale,
                    ),
                    named(
                        if action == Action::FindNext {
                            crate::fl!("menu-find-next")
                        } else {
                            crate::fl!("menu-find-previous")
                        },
                        Some(action),
                    ),
                ));
            }
        }
        let focused = self.search_focused;
        bar::hover(
            container(row)
                .width(width)
                .clip(true)
                .height(scale.points(28.))
                .align_y(Center)
                .padding([0, 8])
                .style(move |t| {
                    let (border_width, border_color) = if focused {
                        (1.5, bar::search_focus_ring(t))
                    } else {
                        (1., bar::search_outline(t))
                    };
                    container::Style::default()
                        .background(bar::field(t))
                        .color(bar::field_hint(t))
                        .border(
                            iced::border::rounded(scale.points(8.))
                                .width(border_width)
                                .color(border_color),
                        )
                }),
            tip(Glyph::Search),
        )
    }

    fn more_button<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        hidden: &'a [Glyph],
        gap: f32,
        tail: f32,
    ) -> Element<'a, Message> {
        let key = Glyph::More;
        let anchor = bar::glyph_button_with_tail(
            key,
            tip(key),
            self.bar_message(viewer, key),
            false,
            gap,
            tail,
            self.bar_scale(),
        );
        let height = self.reading_bar_height();
        // Anchor the menu to the whole bar and scroll it in the remaining height.
        let anchor = container(anchor).center_y(height);
        let menu = (self.overflow == Some(Bar::Main)).then(|| {
            iced::widget::responsive(move |viewport| {
                container(self.reading_menu(viewer, hidden))
                    .max_height((viewport.height - height - POPOVER_GAP).max(0.))
                    .into()
            })
            .width(Length::Shrink)
            .height(Length::Shrink)
            .into()
        });
        ui::popover::popover(anchor, menu, Message::Overflow(None))
            .close_on_choice()
            .into()
    }

    fn reading_menu<'a>(&'a self, viewer: &'a PdfViewer, hidden: &[Glyph]) -> Element<'a, Message> {
        let mode_row = iced::widget::Row::with_children(MODES.into_iter().map(|mode| {
            let (glyph, name) = match mode.0 {
                ViewMode::Continuous | ViewMode::SinglePage => {
                    (Glyph::OneColumn, crate::fl!("reading-one-page"))
                }
                ViewMode::TwoPages => (Glyph::TwoPages, crate::fl!("pdf-view-two-pages")),
            };
            let selected = viewer.mode == mode.0;
            let icon = container(glyph.image())
                .width(glyph.width() / 2.)
                .height(13.);
            let face =
                iced::widget::row![icon, label(name).size(10.5).wrapping(text::Wrapping::None)]
                    .align_y(Center)
                    .spacing(4);
            Element::from(
                button(container(face).center_x(Fill))
                    .width(Fill)
                    .padding([4, 1])
                    .style(move |t, s| {
                        let mut style = bar::choice_style(t, s, selected);
                        if selected {
                            style.background = Some(bar::tone(t, 0xfffdfa, 0x44372f).into());
                        }
                        style
                    })
                    .on_press(Message::ModeSelected(mode)),
            )
        }))
        .align_y(Center);
        let modes = container(mode_row.width(Fill)).padding(2).style(|t| {
            container::Style::default()
                .background(bar::field(t))
                .border(iced::border::rounded(9))
        });
        let divider = || {
            container(space())
                .width(Fill)
                .height(1)
                .style(|t| container::Style::default().background(bar::tone(t, 0xefe6dc, 0x433a33)))
        };
        let mut items = iced::widget::column![
            label(crate::fl!("reading-pages"))
                .size(10)
                .style(|t| text::Style {
                    color: Some(bar::paper_hint(t))
                }),
            modes,
            divider()
        ]
        // Wide enough that every command fits on one line.
        .width(236)
        .spacing(3);
        let history = &viewer.edit.history;
        let commands = [
            (
                Icon::Undo,
                crate::fl!("pdf-undo"),
                Action::Undo,
                history
                    .can_undo()
                    .then_some(Message::ReadingShortcut(Action::Undo)),
            ),
            (
                Icon::Redo,
                crate::fl!("pdf-redo"),
                Action::Redo,
                history
                    .can_redo()
                    .then_some(Message::ReadingShortcut(Action::Redo)),
            ),
            (
                Icon::RotateLeft,
                crate::fl!("pdf-rotate-left"),
                Action::RotateLeft,
                Some(Message::PageAction(PageAction::RotateLeft)),
            ),
            (
                Icon::Bookmark,
                crate::fl!("reading-bookmark"),
                Action::ToggleBookmark,
                Some(Message::ReadingShortcut(Action::ToggleBookmark)),
            ),
            (
                Icon::Print,
                crate::fl!("menu-print"),
                Action::Print,
                Some(Message::Print),
            ),
            (
                Icon::FileExport,
                crate::fl!("menu-export"),
                Action::Export,
                Some(Message::PageAction(PageAction::Export)),
            ),
        ];
        for (glyph, name, action, message) in commands {
            if action == Action::Print {
                items = items.push(divider());
            }
            let key = crate::shortcuts::label(action).unwrap_or_default();
            items = items.push(ui::bound::Bound::new(
                action,
                menu_row(icon::icon(glyph, 15), name, label(key).size(10.5))
                    .on_press_maybe(message),
            ));
        }
        // These page-management commands have no equivalent in the Mac menu
        // bar. The original Pages submenu supplies its state and exact actions.
        items = items.push(divider()).push(self.page_tools(viewer));
        for &glyph in hidden {
            items = items.push(ui::bound::Bound::new(
                glyph,
                menu_row(glyph.image(), tip(glyph), space())
                    .on_press_maybe(self.bar_message(viewer, glyph)),
            ));
        }
        items = items.push(
            menu_row(
                icon::icon(Icon::TopPanelClose, 15),
                crate::fl!("reading-other-toolbars"),
                space(),
            )
            .on_press(Message::ToggleFloatingBars),
        );
        // Auto-hide remains a preference for the other document views.
        // Its toggle is still directly available under Settings > Appearance.
        // A short window scrolls the menu; the scrollbar then takes its own
        // room beside the rows instead of covering the shortcut hints.
        let scroll = scrollable(items)
            .height(Length::Shrink)
            .spacing(3)
            .style(|theme, status| {
                let mut style = style::scrollbar(theme, status);
                super::reading_scroll::transparent(&mut style);
                style
            });
        container(super::reading_scroll::decorate(
            scroll,
            super::reading_scroll::Kind::Page,
        ))
        .padding(9)
        .style(|t| {
            container::Style::default()
                .background(bar::tone(t, 0xfffdfa, 0x302a26))
                .color(bar::ink(t))
                .border(
                    iced::border::rounded(12)
                        .width(1)
                        .color(bar::tone(t, 0xe4d9ce, 0x51463e)),
                )
                .shadow(iced::Shadow {
                    color: Color::from_rgba8(50, 34, 26, 0.18),
                    offset: iced::Vector::new(0., 4.),
                    blur_radius: 12.,
                })
        })
        .into()
    }
}
impl PdfWindow {
    /// The Pages menu as one row of the reading menu: the same icon, size
    /// and left edge as the rows above it. It opens the original Pages
    /// entries, which send exactly the page actions the old menu sent.
    fn page_tools<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        let open = self.menu == Some(Menu::Pages);
        let anchor = menu_row(
            icon::icon(Icon::Stacks, 15),
            crate::fl!("reading-page-tools"),
            icon::icon(Icon::ChevronRight, 15),
        )
        .on_press(Message::Menu((!open).then_some(Menu::Pages)));
        ui::popover::popover(
            anchor,
            open.then(|| ui::dropdown::surface(self.page_entries(viewer), 0.)),
            Message::Menu(None),
        )
        .close_on_choice()
        .into()
    }
}
/// One row of the reading menu: a 15-point icon, its name in 12 points and
/// anything trailing (a shortcut or an arrow) at the right edge.
fn menu_row<'a>(
    icon: impl Into<Element<'a, Message>>,
    name: String,
    trailing: impl Into<Element<'a, Message>>,
) -> iced::widget::Button<'a, Message> {
    let icon = container(icon.into()).width(15).center_x(15);
    button(
        iced::widget::row![
            icon,
            label(name).size(12).wrapping(text::Wrapping::None),
            space::horizontal(),
            trailing.into()
        ]
        .align_y(Center)
        .height(Fill)
        .spacing(7),
    )
    .width(Fill)
    .height(23.5)
    .padding([0, 5])
    .style(|t, s| bar::choice_style(t, s, false))
}
fn input_style(theme: &iced::Theme, status: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: Color::TRANSPARENT.into(),
        border: Default::default(),
        icon: bar::field_hint(theme),
        placeholder: bar::field_hint(theme),
        value: bar::title(theme),
        ..text_input::default(theme, status)
    }
}
/// The file name's face: the interface family at the bundled weight 600.
fn semibold() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Semibold,
        ..ui::font::TEXT
    }
}
/// Five points of visible paper on each side of the editable page number.
struct PageLine {
    gap_before: f32,
    number_width: f32,
    after_x: f32,
    width: f32,
}

impl PageLine {
    fn new(before: &str, number: &str, after: &str, scale: BarScale) -> Self {
        let size = page_size(scale);
        let font = ui::font::TEXT;
        let space = 5.;
        let before_advance = measure(before, size, font);
        let before_ink = ink(before, size, font).map_or(before_advance, |(_, right)| right);
        let (number_left, number_right) = ink(number, size, font).unwrap_or((0., 0.));
        let after_left = ink(after, size, font).map_or(0., |(left, _)| left);
        let gap_before = (space - (before_advance - before_ink) - number_left).max(0.);
        let number_x = before_advance + gap_before;
        let number_width = page_number_width(number, scale);
        let after_x = number_x + number_right + space - after_left;
        Self {
            gap_before,
            number_width,
            after_x,
            width: (after_x + measure(after, size, font)).max(number_x + number_width),
        }
    }
}

/// The horizontal extent of the text's ink from its layout origin, read
/// from the glyph outlines.
fn ink(s: &str, px: f32, font: iced::Font) -> Option<(f32, f32)> {
    use iced::advanced::graphics::text::{Paragraph, cosmic_text, font_system};
    use iced::advanced::text::{self, Paragraph as _};
    type InkCache = std::collections::HashMap<(String, u32, u16), Option<(f32, f32)>>;
    thread_local! {
        static INK: std::cell::RefCell<InkCache> = Default::default();
    }
    let key = (s.to_owned(), px.to_bits(), font.weight as u16);
    if let Some(found) = INK.with_borrow(|cache| cache.get(&key).copied()) {
        return found;
    }
    let paragraph = Paragraph::with_text(text::Text {
        content: s,
        bounds: iced::Size::INFINITE,
        size: iced::Pixels(px),
        line_height: Default::default(),
        font,
        align_x: Default::default(),
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    });
    let mut swash = cosmic_text::SwashCache::new();
    let mut system = font_system().write().expect("Write font system");
    let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
    for run in paragraph.buffer().layout_runs() {
        for glyph in run.glyphs {
            let key = glyph.physical((0., 0.), 1.).cache_key;
            let origin = glyph.x + glyph.x_offset;
            for command in swash
                .get_outline_commands(system.raw(), key)
                .unwrap_or_default()
            {
                use cosmic_text::Command;
                let points = match *command {
                    Command::MoveTo(p) | Command::LineTo(p) => vec![p],
                    Command::QuadTo(a, b) => vec![a, b],
                    Command::CurveTo(a, b, c) => vec![a, b, c],
                    Command::Close => vec![],
                };
                for p in points {
                    left = left.min(origin + p.x);
                    right = right.max(origin + p.x);
                }
            }
        }
    }
    let found = (left <= right).then_some((left, right));
    INK.with_borrow_mut(|cache| {
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(key, found);
    });
    found
}

/// The file name: 15 points and semibold in windowed and full-screen views.
fn name_size(scale: BarScale) -> f32 {
    match scale {
        BarScale::Standard => 12.5,
        BarScale::Windowed => 15.,
    }
}

/// The page line and its editable number: 12.5 points, regular.
fn page_size(scale: BarScale) -> f32 {
    match scale {
        BarScale::Standard => 10.5,
        BarScale::Windowed => 12.5,
    }
}

fn page_number_width(current: &str, scale: BarScale) -> f32 {
    // iced scrolls the text as the caret comes within five points of the
    // right edge. Keep that room inside the field so editing cannot move
    // the digits away from their measured position between the two labels.
    (measure(current, page_size(scale), ui::font::TEXT) + 5.)
        .ceil()
        .clamp(scale.points(5.), scale.points(70.))
}

fn name_width(name: &str, size: f32) -> f32 {
    let advance = measure(name, size, semibold());
    // Advances position the next character. The ink can reach farther, and
    // the final antialiased edge can cover one more Retina pixel.
    ink(name, size, semibold()).map_or(advance, |(_, right)| advance.max(right + 0.5))
}

/// Keep both ends of the filename, including its PDF extension. Break only
/// between displayed characters, so a combining mark or emoji stays intact.
fn fit_text(content: &str, px: f32, room: f32) -> String {
    use unicode_segmentation::UnicodeSegmentation;

    let fits = |text: &str| name_width(text, px) <= room;
    if fits(content) {
        return content.to_owned();
    }
    if !fits("…") {
        return String::new();
    }
    let boundaries: Vec<_> = content
        .grapheme_indices(true)
        .map(|(start, _)| start)
        .chain(std::iter::once(content.len()))
        .collect();
    let count = boundaries.len() - 1;
    let extension = content
        .rfind('.')
        .filter(|&dot| dot > 0 && dot + 1 < content.len())
        .and_then(|dot| boundaries.binary_search(&dot).ok())
        .map_or(0, |stem| count - stem);
    let stem_end = count - extension;
    // Keep up to three stem characters in addition to the whole extension.
    let suffix_floor = extension + stem_end.min(3);
    let elide = |kept: usize| {
        let end = (kept / 2).max(suffix_floor);
        let prefix = content[..boundaries[kept - end]].trim_end();
        let suffix = content[boundaries[count - end]..].trim_start();
        format!("{prefix}…{suffix}")
    };
    let mut low = suffix_floor;
    let mut high = count.saturating_sub(1);
    if low > high || !fits(&elide(low)) {
        return "…".into();
    }
    while low < high {
        let middle = (low + high).div_ceil(2);
        if fits(&elide(middle)) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    elide(low)
}
fn measure(s: &str, px: f32, font: iced::Font) -> f32 {
    use iced::advanced::graphics::text::Paragraph;
    use iced::advanced::text::{self, Paragraph as _};
    Paragraph::with_text(text::Text {
        content: s,
        bounds: iced::Size::INFINITE,
        size: iced::Pixels(px),
        line_height: Default::default(),
        font,
        align_x: Default::default(),
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    })
    .min_width()
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    use iced::advanced::graphics::text::cosmic_text;

    #[test]
    fn long_names_keep_their_first_and_last_graphemes_and_pdf_extension() {
        load_fonts();
        let font = semibold();
        let name = "Dana Reed, Morgan Lane, and Avery Brooks - Illustrated Guide to Coastal Ecology, Eighth Edition.pdf";
        for room in [59., 84., 100., 200., 240., 320.] {
            let shown = fit_text(name, 12.5, room);
            let (start, end) = shown.split_once('…').unwrap();
            assert!(name.starts_with(start) && name.ends_with(end));
            assert!(!start.is_empty() || name_width("D…ion.pdf", 12.5) > room);
            assert!(end.ends_with("ion.pdf") && measure(&shown, 12.5, font) <= room);
            if room >= 200. {
                assert!(end.ends_with("Edition.pdf"));
            }
        }
        let name = "👩‍🏫é assignments from the spring semester.PDF";
        let shown = fit_text(name, 12.5, 100.);
        assert!(shown.starts_with("👩‍🏫é") && shown.ends_with(".PDF"));
        assert_eq!(fit_text(name, 12.5, 950.), name);
        assert_eq!(fit_text(name, 12.5, 0.), "");
    }

    fn load_fonts() {
        for file in ui::reading::fonts() {
            iced::advanced::graphics::text::font_system()
                .write()
                .unwrap()
                .load_font(file);
        }
    }
    const SHORT: &str = "Coastal survey.pdf";
    const LONG: &str = "Dana Reed, Morgan Lane, and Avery Brooks - Illustrated Guide to Coastal Ecology, Eighth Edition.pdf";
    fn floor(scale: BarScale) -> f32 {
        PageLine::new("Page", "1", "of 12", scale).width.ceil()
    }

    #[test]
    fn the_name_and_search_yield_before_each_button_and_more_always_fits() {
        let mut last = 0;
        for width in (114..=1728).rev() {
            let row = OrdinaryBar::fit(width as f32, false, BarScale::Windowed, 720., 58.);
            assert!(row.hidden.len() == last || row.hidden.len() == last + 1);
            assert!(!row.hidden.contains(&Glyph::More));
            assert!(
                row.search_width == 0. || (SEARCH_MIN..=SEARCH_CAP).contains(&row.search_width)
            );
            if row.search_width == 0. {
                assert!(row.hidden.len() >= 7);
            }
            if row.title_width == 0. {
                assert_eq!(row.search_width, 0.);
            }
            // A button leaves only after Search is at 90 and the name at its minimum width.
            if row.hidden.len() > last && last < 7 {
                let before =
                    OrdinaryBar::fit(width as f32 + 1., false, BarScale::Windowed, 720., 58.);
                assert!(
                    before.search_width <= SEARCH_MIN + 1. && before.title_width <= 77.,
                    "{width}"
                );
            }
            last = row.hidden.len();
        }
        assert_eq!(last, HIDE_FIRST.len());
    }

    #[test]
    fn search_narrows_to_ninety_before_the_name_drops_below_one_hundred() {
        load_fonts();
        let floor = floor(BarScale::Windowed);
        for name in [SHORT, LONG, "a.pdf"] {
            let natural = name_width(name, name_size(BarScale::Windowed))
                .ceil()
                .max(floor);
            let first = natural.min(NAME_FIRST);
            for width in 420..=1728 {
                let row = OrdinaryBar::fit(width as f32, false, BarScale::Windowed, natural, floor);
                if row.search_width == 0. {
                    continue;
                }
                assert!(row.search_width >= SEARCH_MIN, "{width}");
                // The name is short of its first 100 points only while Search is at 90.
                if row.title_width < first {
                    assert_eq!(row.search_width, SEARCH_MIN, "{name} at {width}");
                    assert!(row.title_width >= floor);
                }
                // Search is short of 110 (no ⌘F) only while the name keeps its first 100.
                if row.search_width < SEARCH_BASIS && row.search_width > SEARCH_MIN {
                    assert_eq!(row.title_width, first, "{name} at {width}");
                }
                // Search grows past 110 only once the name has 240 points, or all of it.
                if row.search_width > SEARCH_BASIS {
                    assert!(
                        row.title_width >= natural.min(NAME_CAP),
                        "{name} at {width}"
                    );
                }
                // The name is short of 240 only while Search is at most 110.
                if row.title_width < natural.min(NAME_CAP) {
                    assert!(row.search_width <= SEARCH_BASIS, "{name} at {width}");
                }
            }
        }
    }

    #[test]
    fn the_file_name_is_drawn_and_fitted_in_roboto_flex_semibold() {
        load_fonts();
        {
            let mut system = iced::advanced::graphics::text::font_system()
                .write()
                .unwrap();
            let db = system.raw().db();
            let query = cosmic_text::fontdb::Query {
                families: &[cosmic_text::fontdb::Family::Name("Roboto Flex")],
                weight: cosmic_text::fontdb::Weight(600),
                ..Default::default()
            };
            let face = db.face(db.query(&query).expect("semibold face")).unwrap();
            assert_eq!(face.weight, cosmic_text::fontdb::Weight(600));
        }
        let size = name_size(BarScale::Windowed);
        assert!(measure(SHORT, size, semibold()) > measure(SHORT, size, ui::font::TEXT) + 3.);
        let floor = floor(BarScale::Windowed);
        for name in [SHORT, LONG] {
            let natural = name_width(name, size).ceil().max(floor);
            for width in [613., 712., 900., 1512., 1728.] {
                let row = OrdinaryBar::fit(width, false, BarScale::Windowed, natural, floor);
                let shown = fit_text(name, size, row.title_width);
                assert!(
                    measure(&shown, size, semibold()) <= row.title_width,
                    "{name} at {width}"
                );
                assert!(shown.ends_with(".pdf"), "{shown}");
                if natural <= row.title_width {
                    assert_eq!(shown, name);
                } else {
                    assert!(shown.contains('…'));
                }
            }
        }
    }

    #[test]
    fn a_shortened_name_uses_the_ordinary_ellipsis_from_its_own_face() {
        use iced::advanced::text::{self, Paragraph as _};
        load_fonts();
        let size = name_size(BarScale::Windowed);
        let shown = fit_text("Exam 4 Study Guide for the Spring Semester.pdf", size, 110.);
        assert!(
            shown.contains('\u{2026}') && !shown.contains("..."),
            "{shown}"
        );
        let paragraph = iced::advanced::graphics::text::Paragraph::with_text(text::Text {
            content: shown.as_str(),
            bounds: iced::Size::INFINITE,
            size: iced::Pixels(size),
            line_height: Default::default(),
            font: semibold(),
            align_x: Default::default(),
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        });
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        let db = system.raw().db();
        for run in paragraph.buffer().layout_runs() {
            for glyph in run.glyphs {
                let face = db.face(glyph.font_id).unwrap();
                assert_eq!(face.weight, cosmic_text::fontdb::Weight(600), "{shown}");
                assert!(face.families.iter().any(|(name, _)| name == "Roboto Flex"));
            }
        }
    }

    #[test]
    fn the_page_number_has_five_points_of_paper_on_each_side() {
        load_fonts();
        for scale in [BarScale::Standard, BarScale::Windowed] {
            let size = page_size(scale);
            let font = ui::font::TEXT;
            for number in ["1", "7", "12", "123", "4381", "iv", ""] {
                for after in ["of 12", "of 4381"] {
                    let space = 5.;
                    let line = PageLine::new("Page", number, after, scale);
                    let page_right = ink("Page", size, font).unwrap().1;
                    let number_x = measure("Page", size, font) + line.gap_before;
                    let (left, right) = ink(number, size, font).unwrap_or((0., 0.));
                    let of_left = line.after_x + ink(after, size, font).unwrap().0;
                    let before = number_x + left - page_right;
                    let behind = of_left - (number_x + right);
                    assert!(
                        (before - space).abs() < 0.01,
                        "{number:?} before {before} space {space}"
                    );
                    assert!(
                        (behind - space).abs() < 0.01,
                        "{number:?} after {behind} space {space}"
                    );
                    assert!(line.width >= line.after_x + measure(after, size, font) - 0.01);
                }
            }
        }
    }

    #[test]
    fn the_sidebar_ink_is_one_icon_gap_from_the_green_button() {
        for (width, gap) in [
            (613., 23.),
            (712., 23.),
            (900., 23.),
            (1200., 33.),
            (1500., 43.),
            (1512., 43.),
            (1728., 43.),
        ] {
            let row = OrdinaryBar::fit(width, false, BarScale::Windowed, 144., 73.);
            assert_eq!(row.gap, gap);
            // Each button centres its ink in its own width plus one gap.
            assert_eq!(
                row.leading + row.gap / 2. - GREEN_BUTTON_EDGE,
                gap,
                "{width}"
            );
        }
        // Full screen has no window buttons and keeps its outer margin.
        assert_eq!(
            OrdinaryBar::fit(900., true, BarScale::Windowed, 144., 73.).leading,
            8.
        );
    }

    #[test]
    fn full_screen_pays_for_the_larger_controls_with_spacing() {
        load_fonts();
        let scale = BarScale::Windowed;
        let first = (1300..1512)
            .find(|&w| fullscreen::spacing(w as f32, NAME_FIRST, scale).is_some())
            .unwrap();
        println!("First expanded width: {first}");
        #[cfg(target_os = "macos")]
        assert_eq!(
            first, 1431,
            "the live page-layout symbol keeps the same pill width"
        );
        for name in [SHORT, LONG] {
            let natural = name_width(name, name_size(scale)).ceil();
            assert!(fullscreen::spacing((first - 1) as f32, natural, scale).is_none());
            let narrow = fullscreen::spacing(first as f32, natural, scale).unwrap();
            assert!((100. ..101.).contains(&narrow.title_width));
            for width in [1467., 1468., 1512., 1728.] {
                let row = fullscreen::spacing(width, natural, scale).unwrap();
                println!(
                    "{width} {name}: {:.1} points for the name, search {:.1}, gap {}",
                    row.title_width, row.search_width, row.gap
                );
                assert!(row.title_width >= 100. && row.title_width <= natural.min(200.));
                assert!((28. ..=34.).contains(&row.gap) && row.side + row.gap / 2. >= 65.);
                assert!(
                    (SEARCH_CAP..=fullscreen::FULLSCREEN_SEARCH_MAX).contains(&row.search_width)
                );
                if row.title_width < natural.min(200.) {
                    assert_eq!(
                        (row.gap, row.search_width, row.side + row.gap / 2.),
                        (28., SEARCH_CAP, 65.)
                    );
                }
                if row.search_width < fullscreen::FULLSCREEN_SEARCH_MAX {
                    assert!((row.side + row.gap / 2. - 65.).abs() < 0.01);
                }
                if width == 1728. || (width == 1512. && name == SHORT) {
                    assert_eq!(row.title_width, natural.min(200.));
                }
                if width == 1728. {
                    assert!(row.search_width > SEARCH_CAP);
                }
            }
        }
        // At 1512 and 1728 pt, spare room beyond the clear space grows Search up to 320 pt,
        // and any room past 320 pt splits evenly onto both sides.
        let short_natural = name_width(SHORT, name_size(scale)).ceil();
        let at_1512 = fullscreen::spacing(1512., short_natural, scale).unwrap();
        let at_1728 = fullscreen::spacing(1728., short_natural, scale).unwrap();
        let at_2100 = fullscreen::spacing(2100., short_natural, scale).unwrap();
        assert!(at_1512.search_width > SEARCH_CAP);
        assert!(at_1728.search_width >= at_1512.search_width);
        assert!(at_1728.search_width <= fullscreen::FULLSCREEN_SEARCH_MAX);
        assert_eq!(at_2100.search_width, fullscreen::FULLSCREEN_SEARCH_MAX);
        assert!(at_2100.side + at_2100.gap / 2. > 65.);
    }

    #[test]
    fn the_gap_ramp_then_the_two_heading_limits_control_width_allocation() {
        load_fonts();
        let scale = BarScale::Standard;
        let floor = floor(scale);
        let short = name_width(SHORT, name_size(scale)).ceil();
        let long = name_width(LONG, name_size(scale)).ceil();
        for (width, gap, short_title, short_search, long_title, long_search) in [
            (613., 17., 80., 90., 80., 90.),
            (712., 17., short, 119., 117., 110.),
            (800., 17., short, 160., 205., 110.),
            (900., 17., short, 160., 240., 160.),
            (1200., 24.5, short, 160., 240., 160.),
            (1512., 32., short, 160., 320., 160.),
            (1728., 32., short, 160., 320., 160.),
        ] {
            for (natural, title, search) in [
                (short, short_title, short_search),
                (long, long_title, long_search),
            ] {
                let row = OrdinaryBar::fit(width, false, scale, natural, floor);
                assert_eq!(row.gap, gap);
                assert_eq!(
                    (row.title_width, row.search_width),
                    (title, search),
                    "width {width}"
                );
                assert_eq!(row.between, row.remaining - row.between + gap / 2.);
            }
        }
    }

    #[test]
    fn enlarged_window_contents_keep_the_width_priorities() {
        load_fonts();
        let scale = BarScale::Windowed;
        let floor = floor(scale);
        let short = name_width(SHORT, name_size(scale)).ceil();
        assert_eq!((name_size(scale), page_size(scale)), (15., 12.5));
        // At 889 points (with AppKit unified toolbar button reserve):
        // the long name has 181 points and Search 110.
        for (width, gap, short_title, short_search, long_title, long_search, hidden) in [
            (613., 23., 90., 90., 90., 90., 4),
            (712., 23., 89., 90., 89., 90., 1),
            (800., 23., 100., 102., 100., 102., 0),
            (889., 23., short, 160., 181., 110., 0),
            (900., 23., short, 160., 192., 110., 0),
            (1200., 33., short, 160., 240., 160., 0),
            (1512., 43., short, 160., 320., 160., 0),
            (1728., 43., short, 160., 320., 160., 0),
        ] {
            for (name, title, search) in [
                (SHORT, short_title, short_search),
                (LONG, long_title, long_search),
            ] {
                let natural = name_width(name, name_size(scale)).ceil().max(floor);
                let row = OrdinaryBar::fit(width, false, scale, natural, floor);
                println!(
                    "{width} {name}: title {} search {} gap {} hidden {:?}",
                    row.title_width, row.search_width, row.gap, row.hidden
                );
                assert_eq!(
                    (row.title_width, row.search_width, row.gap),
                    (title, search, gap),
                    "{width} {name}"
                );
                assert_eq!(row.hidden, &HIDE_FIRST[..hidden]);
                assert_eq!(row.between, row.remaining - row.between + row.gap / 2.);
            }
        }
    }
}
