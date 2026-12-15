//! The four spots at a document's edges that split the view (wish 273). Hold
//! on one and that same box grows to show the half the file will open in,
//! while everything else steps aside. There is only ever one box for a side:
//! nothing else shows where the file would go.
//!
//! Where a hold counts, and when it is done, is the app's to say. This only
//! draws what it says, moving there.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, image, renderer, text};
use iced::mouse::Cursor;
use iced::{
    Color, Element, Event, Length, Pixels, Point, Rectangle, Shadow, Size, Theme, alignment, window,
};
use std::cell::RefCell;
use std::time::Duration;

use super::aside;
use super::motion::{self, Glide};
use super::reading as bar;
use crate::pdf::window::{card_paint, line_width};

/// How long the chosen spot takes to fill its half, and to come back.
pub const GROW: f32 = 0.24;
/// How long its colours and words take to change.
const CHANGE: f32 = 0.14;
/// How long it takes to settle back from its size while held.
const SETTLE: f32 = 0.2;
/// How much larger a spot is while held.
const HELD_SCALE: f32 = 1.04;
/// The corners of the spots, as of the drop cards.
pub const RADIUS: f32 = 14.0;
pub const READY: &str = "Release to open here";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    /// Where it rests, and the half it grows to fill.
    pub rest: Rectangle,
    pub half: Rectangle,
    /// Its picture's SF Symbol.
    pub symbol: &'static str,
    pub name: &'static str,
}

/// What the pointer does with the spots: rests on none of them, holds on one
/// that is chosen after so long, or has chosen one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Held {
    None,
    Holding(usize, Duration),
    Chosen(usize),
}

pub struct EdgeSpots {
    /// Each with what it says at rest and once chosen.
    spots: [(Spot, Label, Label); 4],
    held: Held,
}

pub fn edge_spots(spots: [Spot; 4], held: Held) -> EdgeSpots {
    let names = spots.map(|spot| {
        // Both sides say their names the same way, as do top and bottom.
        let pair = spots
            .iter()
            .filter(|other| other.upright() == spot.upright());
        let way = pair.map(Spot::naming).max().unwrap_or_default();
        spot.name_label(way)
    });
    let mut names = names.into_iter();
    EdgeSpots {
        spots: spots.map(|spot| {
            let name = names.next().expect("a name for each spot");
            (spot, name, spot.ready_label())
        }),
        held,
    }
}

/// How far a spot is, each from 0 to 1: on its way to its half, toward the
/// accent, to its size while held, from its name to [`READY`], and into view.
#[derive(Clone, Copy)]
struct Moves {
    grow: Glide,
    heat: Glide,
    lift: Glide,
    words: Glide,
    shown: Glide,
}

impl Moves {
    fn new() -> Self {
        Self {
            grow: Glide::new(0.0),
            heat: Glide::new(0.0),
            lift: Glide::new(0.0),
            words: Glide::new(0.0),
            shown: Glide::new(1.0),
        }
    }

    fn aim(&mut self, spot: usize, held: Held) {
        let (grow, heat, lift, words, shown) = match held {
            Held::Chosen(chosen) if chosen == spot => (1.0, 1.0, 0.0, 1.0, 1.0),
            Held::Chosen(_) => (0.0, 0.0, 0.0, 0.0, 0.0),
            Held::Holding(over, _) if over == spot => (0.0, 1.0, 1.0, 0.0, 1.0),
            Held::Holding(..) | Held::None => (0.0, 0.0, 0.0, 0.0, 1.0),
        };
        // Holding, it takes as long as the hold to reach the accent.
        let hold = match held {
            Held::Holding(over, hold) if over == spot => Some(hold.as_secs_f32()),
            _ => None,
        };
        self.grow.go_to(grow, GROW);
        self.heat.go_to(heat, hold.unwrap_or(CHANGE));
        self.lift.go_to(lift, hold.unwrap_or(SETTLE));
        self.words.go_to(words, CHANGE);
        self.shown.go_to(shown, aside::SECONDS);
    }

    fn advance(&mut self, now: std::time::Instant) -> bool {
        let mut moving = false;
        for glide in [
            &mut self.grow,
            &mut self.heat,
            &mut self.lift,
            &mut self.words,
            &mut self.shown,
        ] {
            moving |= glide.advance(now);
        }
        moving
    }
}

type Picture = (&'static str, bool, [u8; 4], Option<image::Handle>);

struct State {
    moves: [Moves; 4],
    /// The pictures drawn so far, so a frame never makes one again.
    pictures: RefCell<Vec<Picture>>,
}

/// A spot's picture: its square, and its point size.
const SMALL: (usize, f64) = (18, 16.0);
const LARGE: (usize, f64) = (36, 28.0);

impl State {
    fn picture(&self, symbol: &'static str, large: bool, color: Color) -> Option<image::Handle> {
        let ink = color.into_rgba8();
        let mut pictures = self.pictures.borrow_mut();
        if let Some((.., handle)) = pictures
            .iter()
            .find(|(name, size, made, _)| *name == symbol && *size == large && *made == ink)
        {
            return handle.clone();
        }
        // A theme switched under a drag leaves only its own behind.
        if pictures.len() >= 16 {
            pictures.clear();
        }
        let (side, point) = if large { LARGE } else { SMALL };
        let handle = bar::symbols_macos::tinted_sf_symbol_medium(symbol, point, side, color);
        pictures.push((symbol, large, ink, handle.clone()));
        handle
    }
}

/// What a spot says, set out around its middle: its picture's side and the
/// room after it, beside the words or above them, and the words in lines.
#[derive(Debug, Clone, PartialEq)]
struct Label {
    side: f32,
    gap: f32,
    beside: bool,
    lines: Vec<&'static str>,
    size: f32,
    width: f32,
}

impl Label {
    fn line(&self) -> f32 {
        self.size * 1.25
    }

    fn extent(&self) -> Size {
        let words = self.lines.len() as f32 * self.line();
        let gap = if self.lines.is_empty() { 0.0 } else { self.gap };
        if self.beside {
            Size::new(self.side + gap + self.width, self.side.max(words))
        } else {
            Size::new(self.side.max(self.width), self.side + gap + words)
        }
    }

    fn fits(&self, room: Size) -> bool {
        let extent = self.extent();
        extent.width <= room.width && extent.height <= room.height
    }

    fn new(large: bool, beside: bool, lines: &[&'static str], size: f32) -> Self {
        let width = lines
            .iter()
            .map(|line| line_width(line, size, bar::name_font()))
            .fold(0.0, f32::max);
        let (side, _) = if large { LARGE } else { SMALL };
        Self {
            side: side as f32,
            gap: match (large, beside) {
                (true, _) => 10.0,
                (false, true) => 7.0,
                (false, false) => 6.0,
            },
            beside,
            lines: lines.to_vec(),
            size,
            width,
        }
    }
}

impl Spot {
    fn upright(&self) -> bool {
        self.rest.height > self.rest.width
    }

    /// Its name in one line or, at a side, in two, or just its picture.
    fn name_label(&self, way: usize) -> Label {
        let words = match way {
            0 => vec![self.name],
            1 if self.upright() => self.name.split(' ').collect(),
            _ => vec![],
        };
        Label::new(false, !(self.upright() || words.is_empty()), &words, 12.0)
    }

    /// The first way its name fits whole.
    fn naming(&self) -> usize {
        let room = self.rest.size();
        let room = Size::new(room.width - 12.0, room.height - 4.0);
        (0..2)
            .find(|way| {
                let label = self.name_label(*way);
                !label.lines.is_empty() && label.fits(room)
            })
            .unwrap_or(2)
    }

    fn ready_label(&self) -> Label {
        let room = self.half.size();
        let room = Size::new(room.width - 20.0, room.height - 12.0);
        const ONE: &[&str] = &[READY];
        const TWO: &[&str] = &["Release to", "open here"];
        const THREE: &[&str] = &["Release", "to open", "here"];
        [
            (true, ONE, 16.0),
            (true, TWO, 16.0),
            (true, TWO, 13.0),
            (false, TWO, 12.0),
            (false, THREE, 12.0),
        ]
        .into_iter()
        .map(|(large, lines, size)| Label::new(large, false, lines, size))
        .find(|label| label.fits(room))
        .unwrap_or_else(|| Label::new(false, false, &[], 12.0))
    }
}

fn mix(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

fn mix_bounds(from: Rectangle, to: Rectangle, t: f32) -> Rectangle {
    Rectangle {
        x: mix(from.x, to.x, t),
        y: mix(from.y, to.y, t),
        width: mix(from.width, to.width, t),
        height: mix(from.height, to.height, t),
    }
}

impl EdgeSpots {
    fn draw_label(
        renderer: &mut iced::Renderer,
        label: &Label,
        (middle, clip): (Point, Rectangle),
        ink: Color,
        pictures: [(Option<image::Handle>, f32); 2],
    ) {
        use iced::advanced::image::Renderer as _;
        use iced::advanced::text::Renderer as _;
        let extent = label.extent();
        let corner = Point::new(
            motion::snap(middle.x - extent.width / 2.0),
            motion::snap(middle.y - extent.height / 2.0),
        );
        let picture = if label.beside {
            Point::new(
                corner.x,
                corner.y + motion::snap((extent.height - label.side) / 2.0),
            )
        } else {
            Point::new(
                corner.x + motion::snap((extent.width - label.side) / 2.0),
                corner.y,
            )
        };
        let picture = Rectangle::new(picture, Size::new(label.side, label.side));
        for (handle, share) in pictures {
            if let Some(handle) = handle.filter(|_| share > 0.0) {
                renderer.draw_image(
                    image::Image::new(handle)
                        .filter_method(image::FilterMethod::Linear)
                        .opacity(share),
                    picture,
                    clip,
                );
            }
        }
        let words = label.lines.len() as f32 * label.line();
        let (x, top) = if label.beside {
            (
                corner.x + label.side + label.gap + label.width / 2.0,
                corner.y + (extent.height - words) / 2.0,
            )
        } else {
            (
                corner.x + extent.width / 2.0,
                corner.y + extent.height - words,
            )
        };
        for (row, line) in label.lines.iter().enumerate() {
            renderer.fill_text(
                text::Text {
                    content: (*line).to_owned(),
                    bounds: Size::new(f32::INFINITY, label.line()),
                    size: Pixels(label.size),
                    line_height: text::LineHeight::Absolute(Pixels(label.line())),
                    font: bar::name_font(),
                    align_x: text::Alignment::Center,
                    align_y: alignment::Vertical::Top,
                    shaping: text::Shaping::Advanced,
                    wrapping: text::Wrapping::None,
                },
                Point::new(x, motion::snap(top + row as f32 * label.line())),
                ink,
                clip,
            );
        }
    }

    fn draw_spot(
        renderer: &mut iced::Renderer,
        theme: &Theme,
        state: &State,
        (spot, name_label, ready_label): &(Spot, Label, Label),
        moves: &Moves,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let shown = moves.shown.value();
        if shown <= 0.0 {
            return;
        }
        let (grow, heat) = (moves.grow.value(), moves.heat.value());
        let paint = card_paint(theme);
        let accent = bar::accent(theme);
        let bounds = mix_bounds(spot.rest, spot.half, grow);
        let larger = mix(1.0, HELD_SCALE, moves.lift.value()) - 1.0;
        let bounds = Rectangle {
            x: bounds.x - bounds.width * larger / 2.0,
            y: bounds.y - bounds.height * larger / 2.0,
            width: bounds.width * (1.0 + larger),
            height: bounds.height * (1.0 + larger),
        };
        let blend = bar::find_marks::mix;
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: iced::border::rounded(RADIUS)
                    .width(1.0 + heat)
                    .color(blend(paint.edge, accent, heat).scale_alpha(shown)),
                // It lies flat once it is the half of the window.
                shadow: Shadow {
                    color: paint.shadow.color.scale_alpha(shown * (1.0 - grow)),
                    ..paint.shadow
                },
                snap: true,
            },
            // Opaque throughout, so the page never reads through it.
            blend(paint.fill, paint.chosen_spot, heat).scale_alpha(shown),
        );
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        let at = (bounds.center(), clip);
        let ink = bar::title(theme);
        // Its name is gone before the other words come, so that the two
        // never run through each other.
        let words = moves.words.value();
        let name = shown * (1.0 - 2.0 * words).max(0.0);
        if name > 0.0 {
            Self::draw_label(
                renderer,
                name_label,
                at,
                blend(ink, accent, heat).scale_alpha(name),
                [(ink, 1.0 - heat), (accent, heat)]
                    .map(|(ink, share)| (state.picture(spot.symbol, false, ink), name * share)),
            );
        }
        let ready = shown * (2.0 * words - 1.0).max(0.0);
        if ready > 0.0 {
            let large = ready_label.side > SMALL.0 as f32;
            let draw = |renderer: &mut iced::Renderer| {
                Self::draw_label(
                    renderer,
                    ready_label,
                    at,
                    accent.scale_alpha(ready),
                    [
                        (state.picture(spot.symbol, large, accent), ready),
                        (None, 0.0),
                    ],
                );
            };
            // While the box is still too small for them, it cuts them off.
            if ready_label.fits(bounds.size()) {
                draw(renderer);
            } else {
                renderer.with_layer(clip, draw);
            }
        }
    }
}

impl<M> Widget<M, Theme, iced::Renderer> for EdgeSpots {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            moves: [Moves::new(); 4],
            pictures: RefCell::default(),
        })
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    /// What each spot says, where it says it once it is there.
    fn operate(
        &mut self,
        _: &mut Tree,
        _: Layout<'_>,
        _: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        for (index, (spot, name, ready)) in self.spots.iter().enumerate() {
            let (label, words, place) = match self.held {
                Held::Chosen(chosen) if chosen == index => (ready, READY, spot.half),
                Held::Chosen(_) => continue,
                _ => (name, spot.name, spot.rest),
            };
            if !label.lines.is_empty() {
                let extent = label.extent();
                let middle = place.center();
                let corner = Point::new(
                    middle.x - extent.width / 2.0,
                    middle.y - extent.height / 2.0,
                );
                operation.text(None, Rectangle::new(corner, extent), words);
            }
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        _: Cursor,
        _: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let state = tree.state.downcast_mut::<State>();
            let mut moving = false;
            for (index, moves) in state.moves.iter_mut().enumerate() {
                moves.aim(index, self.held);
                moving |= moves.advance(*now);
            }
            if moving {
                shell.request_redraw();
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        _: Layout<'_>,
        _: Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        // The one that is or was a half of the window lies over the others.
        let mut order = [0, 1, 2, 3];
        order.sort_by(|a, b| {
            let size = |spot: &usize| state.moves[*spot].grow.value();
            size(a).total_cmp(&size(b))
        });
        for index in order {
            renderer.with_layer(*viewport, |renderer| {
                Self::draw_spot(
                    renderer,
                    theme,
                    state,
                    &self.spots[index],
                    &state.moves[index],
                    viewport,
                );
            });
        }
    }
}

impl<'a, M: 'a> From<EdgeSpots> for Element<'a, M> {
    fn from(spots: EdgeSpots) -> Self {
        Element::new(spots)
    }
}
