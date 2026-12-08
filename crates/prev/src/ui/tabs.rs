//! Cove's document tab strip. Geometry, hit regions and clipping use one
//! calculation so wheel scrolling and narrow windows agree with drawing.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::graphics::text::Paragraph;
use iced::advanced::text::{self, Paragraph as _};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, overlay, renderer};
use iced::widget::{canvas, container, responsive, space, text as label};
use iced::{
    Background, Border, Color, Element, Event, Fill, Length, Pixels, Point, Rectangle, Size, Theme,
    Vector, border, keyboard, mouse,
};
use prev::ui::{self, reading as bar};

use super::DocId;

pub(super) const HEIGHT: f32 = 32.0;
const INSET: f32 = 8.0;
const PLUS: f32 = 24.0;
const GAP: f32 = 2.0;
const SEPARATION: f32 = 4.0;
const MIN_WIDTH: f32 = 112.0;
const PILL_HEIGHT: f32 = 24.0;
const FADE: f32 = 20.0;
const FADE_TIME: Duration = Duration::from_millis(150);

#[derive(Debug, Clone)]
pub enum StripMessage {
    Select(DocId),
    Close(DocId),
    Context(DocId),
    #[allow(dead_code)]
    New(DocId),
    PlusHover(DocId, bool),
    PlusMenuHover(DocId, bool),
    PlusTogglePin(DocId),
    PlusClose(DocId),
    OpenRecent(DocId, std::path::PathBuf),
    OpenFinder(DocId),
    Scroll(DocId, f32),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum PlusMenu {
    #[default]
    Closed,
    Hover,
    Pinned,
}

#[derive(Debug, Default)]
pub(super) struct Strip {
    pub scroll: f32,
    pub follow_active: bool,
    appeared: Option<Instant>,
    pub bounds: Cell<Option<Rectangle>>,
    pub over: Cell<bool>,
    pub plus_menu: PlusMenu,
    pub plus_button_over: bool,
    pub plus_panel_over: bool,
    names: RefCell<HashMap<DocId, ShownName>>,
    pressed: Cell<Option<Press>>,
}

#[derive(Debug, Default)]
struct ShownName {
    original: String,
    shortened: String,
    width: f32,
    font: iced::Font,
}

impl Strip {
    pub fn reveal(&mut self) {
        self.appeared = Some(Instant::now());
        self.show_active();
    }

    pub fn show_active(&mut self) {
        self.follow_active = true;
    }

    pub fn forget(&mut self, doc: DocId) {
        self.names.get_mut().remove(&doc);
    }

    fn label(&self, pill: &Pill, width: f32, font: iced::Font) -> String {
        let mut names = self.names.borrow_mut();
        let name = names.entry(pill.doc).or_default();
        if name.width != width || name.font != font || name.original != pill.name {
            *name = ShownName {
                original: pill.name.clone(),
                shortened: bar::fit_tab_name(&pill.name, |name| measure(name, font) <= width),
                width,
                font,
            };
        }
        name.shortened.clone()
    }

    fn opacity(&self) -> f32 {
        if ui::motion::reduced() {
            return 1.0;
        }
        let progress = self.appeared.map_or(1.0, |start| {
            (start.elapsed().as_secs_f32() / FADE_TIME.as_secs_f32()).clamp(0.0, 1.0)
        });
        1.0 - (1.0 - progress).powi(3)
    }

    pub fn contains(&self, at: Point) -> bool {
        self.bounds.get().is_some_and(|bounds| bounds.contains(at))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Badge {
    None,
    Dirty,
    Failed,
}

#[derive(Clone, Debug)]
pub(super) struct Pill {
    pub doc: DocId,
    pub name: String,
    pub closing: bool,
    pub badge: Badge,
}

#[derive(Clone, Copy)]
struct Geometry {
    area: f32,
    pill: f32,
    scroll: f32,
    max_scroll: f32,
}

impl Geometry {
    fn new(width: f32, count: usize, active: usize, strip: &Strip) -> Self {
        let area = (width - (2.0 * INSET + PLUS + SEPARATION)).max(0.0);
        let gaps = GAP * count.saturating_sub(1) as f32;
        let pill = ((area - gaps) / count as f32).max(MIN_WIDTH);
        let max_scroll = (count as f32 * pill + gaps - area).max(0.0);
        let mut scroll = strip.scroll;
        if strip.follow_active {
            let left = active as f32 * (pill + GAP);
            let spare = if active == 0 || active + 1 == count {
                0.0
            } else {
                (FADE + 2.0).min(((area - pill) / 2.0).max(0.0))
            };
            let min = left + pill + spare - area;
            let max = left - spare;
            scroll = scroll.clamp(min.min(max), max);
        }
        Self {
            area,
            pill,
            scroll: scroll.clamp(0.0, max_scroll),
            max_scroll,
        }
    }

    fn row(self, at: Point) -> Rectangle {
        rect(at.x + INSET, at.y, self.area, HEIGHT)
    }

    fn pill(self, index: usize, at: Point) -> Rectangle {
        rect(
            at.x + INSET + index as f32 * (self.pill + GAP) - self.scroll,
            at.y + 4.0,
            self.pill,
            PILL_HEIGHT,
        )
    }

    fn plus(self, at: Point) -> Rectangle {
        rect(
            at.x + INSET + self.area + SEPARATION,
            at.y + 4.0,
            PLUS,
            PLUS,
        )
    }

    fn faded_left(self) -> bool {
        self.scroll > 0.01
    }

    fn faded_right(self) -> bool {
        self.scroll + 0.01 < self.max_scroll
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
    Rectangle {
        x,
        y,
        width,
        height,
    }
}

fn close_at(pill: Rectangle) -> Rectangle {
    rect(pill.x + 4.0, pill.y + 4.0, 16.0, 16.0)
}

pub(super) fn view(
    strip: &Strip,
    pills: Vec<Pill>,
    active: usize,
    recents: Vec<(String, std::path::PathBuf)>,
) -> Element<'_, StripMessage> {
    container(responsive(move |size| {
        let geometry = Geometry::new(size.width, pills.len(), active, strip);
        Element::new(Row::new(
            strip,
            pills.clone(),
            active,
            geometry,
            recents.clone(),
        ))
    }))
    .width(Fill)
    .height(HEIGHT)
    .into()
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Pill(usize),
    Close(usize),
    Plus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Press {
    Pill(DocId),
    Close(DocId),
    Plus(DocId),
}

#[derive(Default)]
struct Pointer {
    modifiers: keyboard::Modifiers,
    over_plus: bool,
}

struct Row<'a> {
    strip: &'a Strip,
    geometry: Geometry,
    pills: Vec<Pill>,
    active: usize,
    children: Vec<Element<'a, StripMessage>>,
}

impl<'a> Row<'a> {
    fn new(
        strip: &'a Strip,
        pills: Vec<Pill>,
        active: usize,
        geometry: Geometry,
        recents: Vec<(String, std::path::PathBuf)>,
    ) -> Self {
        let mut children = Vec::with_capacity(2 * pills.len() + 1);
        for (index, pill) in pills.iter().enumerate() {
            let active = index == active;
            let font = if active {
                bar::name_font()
            } else {
                ui::font::TEXT
            };
            let width = geometry.pill - 48.0;
            let shown = strip.label(pill, width, font);
            let shortened = shown != pill.name;
            let name = container(
                label(shown)
                    .font(font)
                    .size(12)
                    .shaping(text::Shaping::Advanced)
                    .wrapping(text::Wrapping::None),
            )
            .center_x(width)
            .center_y(PILL_HEIGHT)
            .clip(true);
            let name = if shortened {
                bar::hover_after(name, pill.name.clone(), 500)
            } else {
                name.into()
            };
            children.push(Element::from(ui::bound::Bound::new(pill.doc, name)));
            let badge: Element<'_, StripMessage> = if pill.badge == Badge::Failed {
                let symbol = symbol(true);
                bar::hover_after(symbol, prev::fl!("tab-save-failed"), 500)
            } else {
                space().into()
            };
            children.push(Element::from(ui::bound::Bound::new(pill.doc, badge)));
        }
        let active_doc = pills[active].doc;
        let plus_open = strip.plus_menu != PlusMenu::Closed;
        let plus_menu = plus_open.then(|| plus_recents_menu(active_doc, &recents));
        children.push(
            ui::popover::popover(
                symbol(false),
                plus_menu,
                StripMessage::PlusClose(active_doc),
            )
            .into(),
        );
        Self {
            strip,
            geometry,
            pills,
            active,
            children,
        }
    }

    fn hit(&self, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Hit> {
        let position = cursor.position_over(bounds)?;
        let at = bounds.position();
        if self.geometry.plus(at).contains(position) {
            return Some(Hit::Plus);
        }
        if !self.geometry.row(at).contains(position) {
            return None;
        }
        self.pills.iter().enumerate().find_map(|(index, _)| {
            let pill = self.geometry.pill(index, at);
            pill.contains(position).then(|| {
                if close_at(pill).contains(position) {
                    Hit::Close(index)
                } else {
                    Hit::Pill(index)
                }
            })
        })
    }

    fn active_doc(&self) -> DocId {
        self.pills[self.active].doc
    }
}

fn symbol<'a>(failed: bool) -> Element<'a, StripMessage> {
    let size = if failed { 12.0 } else { PLUS };
    container(bar::tab_symbol(failed))
        .center_x(size)
        .center_y(size)
        .into()
}

/// Compact recents dropdown anchored beneath the Tab `+` button (appears on
/// hover and stays pinned open when clicked, with an `"Open from Finder…"` row).
fn plus_recents_menu<'a>(
    doc: DocId,
    recents: &[(String, std::path::PathBuf)],
) -> Element<'a, StripMessage> {
    use iced::widget::{Column, Row as IcedRow, button, mouse_area};
    use iced::{Alignment, Padding};

    let mut items = Column::new().spacing(2).width(248);
    if !recents.is_empty() {
        items = items.push(
            container(
                label("Recent Files")
                    .size(11.0)
                    .font(iced::Font {
                        weight: iced::font::Weight::Semibold,
                        ..ui::font::TEXT
                    })
                    .style(|t| iced::widget::text::Style {
                        color: Some(bar::paper_hint(t)),
                    }),
            )
            .padding(Padding {
                top: 4.0,
                right: 8.0,
                bottom: 4.0,
                left: 8.0,
            }),
        );
        for (name, path) in recents.iter().take(7) {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let sf = match ext.as_str() {
                "pdf" => "doc.richtext",
                "md" | "markdown" | "txt" => "doc.text",
                "svg" | "png" | "jpg" | "jpeg" | "webp" | "heic" | "gif" | "tiff" => "photo",
                _ => "doc",
            };
            let display_name = bar::fit_tab_name(name, |candidate| {
                measure(candidate, ui::font::TEXT) <= 198.0
            });
            let row = button(
                IcedRow::new()
                    .height(Fill)
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(
                        container(bar::sf_symbol(
                            sf,
                            ui::Icon::Draft,
                            13.0,
                            16,
                            false,
                            bar::SymbolTint::Ink,
                        ))
                        .center_x(16)
                        .center_y(16),
                    )
                    .push(
                        label(display_name)
                            .size(12.5)
                            .shaping(text::Shaping::Advanced)
                            .wrapping(text::Wrapping::None),
                    ),
            )
            .width(Fill)
            .height(28)
            .padding([0, 8])
            .style(|theme, status| bar::menu_row_style(theme, status, false))
            .on_press(StripMessage::OpenRecent(doc, path.clone()));
            items = items.push(row);
        }
        items = items.push(
            container(space())
                .width(Fill)
                .height(1)
                .padding([4, 0])
                .style(|theme| container::Style::default().background(bar::hairline(theme))),
        );
    }

    let finder_label = if cfg!(target_os = "macos") {
        "Open from Finder…"
    } else {
        "Open File…"
    };
    let shortcut = prev::shortcuts::label(prev::shortcuts::Action::NewTab).unwrap_or_default();
    let finder_row = button(
        IcedRow::new()
            .height(Fill)
            .spacing(8)
            .align_y(Alignment::Center)
            .push(
                container(bar::sf_symbol(
                    "folder",
                    ui::Icon::FolderOpen,
                    13.0,
                    16,
                    false,
                    bar::SymbolTint::Ink,
                ))
                .center_x(16)
                .center_y(16),
            )
            .push(label(finder_label).size(12.5))
            .push(space::horizontal())
            .push(label(shortcut).size(10.5).style(|t| iced::widget::text::Style {
                color: Some(bar::paper_hint(t)),
            })),
    )
    .width(Fill)
    .height(30)
    .padding([0, 8])
    .style(|theme, status| bar::menu_row_style(theme, status, false))
    .on_press(StripMessage::OpenFinder(doc));
    items = items.push(finder_row);

    let panel = container(items).padding(6).style(bar::menu_surface);
    // Small top padding bridges the gap between `+` and the card so moving the
    // cursor straight down from `+` into the recents list never drops hover.
    mouse_area(container(panel).padding(Padding {
        top: 2.0,
        right: 6.0,
        bottom: 0.0,
        left: 0.0,
    }))
    .on_enter(StripMessage::PlusMenuHover(doc, true))
    .on_exit(StripMessage::PlusMenuHover(doc, false))
    .into()
}

fn measure(content: &str, font: iced::Font) -> f32 {
    Paragraph::with_text(text::Text {
        content,
        bounds: Size::INFINITE,
        size: Pixels(12.0),
        line_height: text::LineHeight::default(),
        font,
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    })
    .min_width()
}

impl Widget<StripMessage, Theme, iced::Renderer> for Row<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Pointer>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Pointer::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, HEIGHT.into())
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = limits.resolve(Fill, HEIGHT, Size::ZERO);
        let mut nodes = Vec::with_capacity(self.children.len());
        for (index, (children, states)) in self
            .children
            .chunks_mut(2)
            .zip(tree.children.chunks_mut(2))
            .enumerate()
        {
            if index == self.pills.len() {
                let bounds = self.geometry.plus(Point::ORIGIN);
                nodes.push(place(&mut children[0], &mut states[0], renderer, bounds));
                break;
            }
            let pill = self.geometry.pill(index, Point::ORIGIN);
            nodes.push(place(
                &mut children[0],
                &mut states[0],
                renderer,
                rect(pill.x + 24.0, pill.y, pill.width - 48.0, PILL_HEIGHT),
            ));
            nodes.push(place(
                &mut children[1],
                &mut states[1],
                renderer,
                rect(pill.x + pill.width - 20.0, pill.y + 6.0, 12.0, 12.0),
            ));
        }
        layout::Node::with_children(size, nodes)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let at = bounds.position();
        self.strip.bounds.set(bounds.intersection(viewport));
        let well = bar::tab_well(theme);
        let opacity = self.strip.opacity();
        quad(renderer, bounds, 0.0, well);
        let hit = self.hit(bounds, cursor);
        let held = self.strip.pressed.get();
        let row = self.geometry.row(at);
        let mut children = self
            .children
            .iter()
            .zip(&tree.children)
            .zip(layout.children());
        if let Some(clip) = row.intersection(viewport) {
            renderer.with_layer(clip, |renderer| {
                for (index, pill) in self.pills.iter().enumerate() {
                    let bounds = self.geometry.pill(index, at);
                    let hover = matches!(hit, Some(Hit::Pill(i) | Hit::Close(i)) if i == index);
                    if index == self.active {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds,
                                border: Border {
                                    color: bar::tab_outline(theme).scale_alpha(opacity),
                                    width: 1.0,
                                    radius: 7.0.into(),
                                },
                                ..renderer::Quad::default()
                            },
                            bar::tab_active(theme).scale_alpha(opacity),
                        );
                    }
                    if hover {
                        let press = held == Some(Press::Pill(pill.doc));
                        quad(
                            renderer,
                            bounds,
                            7.0,
                            bar::tab_hover(theme, press).scale_alpha(opacity),
                        );
                    }
                    if hover || index == self.active {
                        let close = close_at(bounds);
                        if hit == Some(Hit::Close(index)) && !pill.closing {
                            let press = held == Some(Press::Close(pill.doc));
                            quad(
                                renderer,
                                close,
                                8.0,
                                bar::tab_hover(theme, press).scale_alpha(opacity),
                            );
                        }
                        cross(
                            renderer,
                            close,
                            bar::ink(theme)
                                .scale_alpha(opacity * if pill.closing { 0.5 } else { 1.0 }),
                        );
                    }
                    let name = if index == self.active {
                        bar::title(theme)
                    } else {
                        bar::ink(theme)
                    };
                    let name = name.scale_alpha(opacity * if pill.closing { 0.5 } else { 1.0 });
                    for (((widget, state), layout), color) in children
                        .by_ref()
                        .take(2)
                        .zip([name, bar::accent(theme).scale_alpha(opacity)])
                    {
                        widget.as_widget().draw(
                            state,
                            renderer,
                            theme,
                            &renderer::Style { text_color: color },
                            layout,
                            cursor,
                            &clip,
                        );
                    }
                    if pill.badge == Badge::Dirty {
                        quad(
                            renderer,
                            rect(bounds.x + bounds.width - 14.0, bounds.y + 9.0, 6.0, 6.0),
                            3.0,
                            bar::accent(theme).scale_alpha(opacity),
                        );
                    }
                }
            });
            let fade_area = rect(row.x, row.y, row.width, HEIGHT - 1.0);
            if (self.geometry.faded_left() || self.geometry.faded_right())
                && let Some(fade_clip) = fade_area.intersection(viewport)
            {
                // Draw edge fades in a subsequent layer above the scrolling row
                // so they cover clipped tab text (which iced renders after quads
                // within the same layer) without touching the 1-pt bottom hairline.
                renderer.with_layer(fade_clip, |renderer| {
                    let width = FADE.min(row.width);
                    if self.geometry.faded_left() {
                        fade(
                            renderer,
                            rect(row.x, row.y, width, HEIGHT - 1.0),
                            well,
                            false,
                        );
                    }
                    if self.geometry.faded_right() {
                        fade(
                            renderer,
                            rect(row.x + row.width - width, row.y, width, HEIGHT - 1.0),
                            well,
                            true,
                        );
                    }
                });
            }
        } else {
            children.by_ref().take(self.pills.len() * 2).for_each(drop);
        }
        if hit == Some(Hit::Plus) || self.strip.plus_menu != PlusMenu::Closed {
            quad(
                renderer,
                self.geometry.plus(at),
                7.0,
                bar::tab_hover(
                    theme,
                    held == Some(Press::Plus(self.active_doc()))
                        || self.strip.plus_menu == PlusMenu::Pinned,
                )
                .scale_alpha(opacity),
            );
        }
        if let Some(((widget, state), layout)) = children.next() {
            widget.as_widget().draw(
                state,
                renderer,
                theme,
                &renderer::Style {
                    text_color: bar::ink(theme).scale_alpha(opacity),
                },
                layout,
                cursor,
                viewport,
            );
        }
        quad(
            renderer,
            rect(bounds.x, bounds.y + HEIGHT - 1.0, bounds.width, 1.0),
            0.0,
            bar::scrolled_edge(theme, 1.0),
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, StripMessage>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let position = cursor.position_over(bounds);
        let was_over = self.strip.over.replace(position.is_some());
        let row = self.geometry.row(bounds.position());
        let hit = self.hit(bounds, cursor);
        let state = tree.state.downcast_mut::<Pointer>();
        let mut publish = None;
        match event {
            Event::Window(iced::window::Event::RedrawRequested(_))
                if self.strip.opacity() < 1.0 =>
            {
                shell.request_redraw();
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let now_plus = hit == Some(Hit::Plus);
                if now_plus != state.over_plus {
                    state.over_plus = now_plus;
                    publish = Some(StripMessage::PlusHover(self.active_doc(), now_plus));
                }
                if was_over || position.is_some() {
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if position.is_some() => {
                let (x, y, factor) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (x, y, 32.0),
                    mouse::ScrollDelta::Pixels { x, y } => (x, y, 1.0),
                };
                let delta = if x.abs() > y.abs() { x } else { y };
                let next =
                    (self.geometry.scroll - delta * factor).clamp(0.0, self.geometry.max_scroll);
                if (next - self.geometry.scroll).abs() > 0.01 {
                    publish = Some(StripMessage::Scroll(self.active_doc(), next));
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) if position.is_some() => {
                let secondary = *button == mouse::Button::Right
                    || (cfg!(target_os = "macos") && state.modifiers.control());
                if secondary {
                    if let Some(Hit::Pill(index) | Hit::Close(index)) = hit {
                        publish = Some(StripMessage::Context(self.pills[index].doc));
                    }
                } else if *button == mouse::Button::Left {
                    match hit {
                        Some(Hit::Pill(index)) => {
                            let doc = self.pills[index].doc;
                            self.strip.pressed.set(Some(Press::Pill(doc)));
                            publish = Some(StripMessage::Select(doc));
                        }
                        Some(Hit::Close(index)) if !self.pills[index].closing => {
                            self.strip
                                .pressed
                                .set(Some(Press::Close(self.pills[index].doc)));
                        }
                        Some(Hit::Plus) => {
                            self.strip.pressed.set(Some(Press::Plus(self.active_doc())))
                        }
                        _ => {}
                    }
                }
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(press) = self.strip.pressed.take() {
                    publish = match (hit, press) {
                        (Some(Hit::Close(index)), Press::Close(doc))
                            if self.pills[index].doc == doc && !self.pills[index].closing =>
                        {
                            Some(StripMessage::Close(doc))
                        }
                        (Some(Hit::Plus), Press::Plus(doc)) if self.active_doc() == doc => {
                            Some(StripMessage::PlusTogglePin(doc))
                        }
                        _ => None,
                    };
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            _ => {}
        }
        if let Some(message) = publish {
            shell.publish(message);
        }
        let row_clip = row.intersection(viewport).unwrap_or_default();
        for (index, ((child, state), layout)) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
            .enumerate()
        {
            let plus = index == self.pills.len() * 2;
            let clip = if plus { *viewport } else { row_clip };
            let cursor = if cursor.is_over(clip) {
                cursor
            } else {
                mouse::Cursor::Unavailable
            };
            child.as_widget_mut().update(
                state, event, layout, cursor, renderer, clipboard, shell, &clip,
            );
        }
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &iced::Renderer,
    ) -> mouse::Interaction {
        if self.hit(layout.bounds(), cursor).is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, StripMessage, Theme, iced::Renderer>> {
        let row = self.geometry.row(layout.bounds().position());
        let clip = row.intersection(viewport).unwrap_or_default();
        let overlays: Vec<_> = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
            .enumerate()
            .filter_map(|(index, ((child, state), layout))| {
                let viewport = if index == self.pills.len() * 2 {
                    viewport
                } else {
                    &clip
                };
                child
                    .as_widget_mut()
                    .overlay(state, layout, renderer, viewport, translation)
            })
            .collect();
        (!overlays.is_empty()).then(|| overlay::Group::with_children(overlays).overlay())
    }
}

fn place(
    child: &mut Element<'_, StripMessage>,
    state: &mut Tree,
    renderer: &iced::Renderer,
    bounds: Rectangle,
) -> layout::Node {
    let size = bounds.size();
    child
        .as_widget_mut()
        .layout(state, renderer, &layout::Limits::new(size, size))
        .move_to(bounds.position())
}

fn quad(
    renderer: &mut iced::Renderer,
    bounds: Rectangle,
    radius: f32,
    color: impl Into<Background>,
) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border: border::rounded(radius),
            ..Default::default()
        },
        color,
    );
}

fn cross(renderer: &mut iced::Renderer, bounds: Rectangle, ink: Color) {
    let mut frame = canvas::Frame::new(renderer, bounds.size());
    for (from, to) in [
        (Point::new(4.0, 4.0), Point::new(12.0, 12.0)),
        (Point::new(12.0, 4.0), Point::new(4.0, 12.0)),
    ] {
        frame.stroke(
            &canvas::Path::line(from, to),
            canvas::Stroke::default().with_width(1.25).with_color(ink),
        );
    }
    renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
        renderer.draw_geometry(frame.into_geometry());
    });
}

fn fade(renderer: &mut iced::Renderer, bounds: Rectangle, well: Color, right: bool) {
    let (start, end) = if right {
        (well.scale_alpha(0.0), well)
    } else {
        (well, well.scale_alpha(0.0))
    };
    let gradient = iced::gradient::Linear::new(iced::Radians::PI.0 / 2.0)
        .add_stop(0.0, start)
        .add_stop(1.0, end);
    quad(renderer, bounds, 0.0, Background::Gradient(gradient.into()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_tabs_at_420_pin_plus_and_only_fade_clipped_edges() {
        let mut strip = Strip::default();
        strip.show_active();
        let start = Geometry::new(420.0, 12, 0, &strip);
        let middle = Geometry::new(420.0, 12, 6, &strip);
        let end = Geometry::new(420.0, 12, 11, &strip);
        assert_eq!(middle.pill, 112.0);
        assert_eq!(middle.area, 376.0);
        assert_eq!(middle.plus(Point::ORIGIN), start.plus(Point::ORIGIN));
        assert_eq!(middle.plus(Point::ORIGIN).x, 388.0);
        assert!(!start.faded_left() && start.faded_right());
        assert!(middle.faded_left() && middle.faded_right());
        assert!(end.faded_left() && !end.faded_right());
        let selected = middle.pill(6, Point::ORIGIN);
        assert!(selected.x >= 16.0 && selected.x + selected.width <= 376.0);
        let fit = Geometry::new(420.0, 2, 0, &strip);
        assert_eq!(fit.pill, 187.0);
        assert!(!fit.faded_left() && !fit.faded_right());
    }
}
