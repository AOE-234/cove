//! Eases the pages from where they were drawn to where they are.
//!
//! The viewer's layout, scroll position, current page and orientation are
//! final the moment a command is given, and everything that acts on a page
//! (clicks, saves, page commands, which pages are in view and drawn ahead)
//! reads those. This only decides where the pages are *painted* for the next
//! fifth of a second. The canvas remembers where it last painted them; a
//! press, a wheel or a pinch ends the glide so nobody works on a moving page.
//! A redraw can run again before the paint, and still one change is one move.

use super::super::layout::Area;
use super::super::viewer::{PageMove, PdfViewer};
use crate::ui::motion::{self, Glide};
use iced::{Point, Rectangle, Size, Vector, window};
use prev_chrome::rotation::{self, Pose};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

/// A page as it is painted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Placed {
    pub page: usize,
    /// Its place in the layout it was rendered for.
    pub area: Area,
    /// Where it shows now, in the canvas's own coordinates. While it turns,
    /// the rectangle before turning it by `angle` about its middle.
    pub rect: Rectangle,
    /// Its size beside the size it will have.
    pub scale: f32,
    /// Clockwise, in radians.
    pub angle: f32,
}

/// What was painted last, so a move can start from it.
#[derive(Debug, Clone)]
struct Seen {
    pages: Vec<Option<Area>>,
    /// The part of the document shown.
    view: Area,
    /// The pane's place in the window.
    pane: Rectangle,
    panels: u8,
    moves: u64,
    turns: HashMap<usize, i32>,
}

#[derive(Debug, Clone)]
struct Under {
    progress: Glide,
    /// Where each page was, in the window.
    from: Vec<Option<Pose>>,
    from_pane: Rectangle,
    to_pane: Rectangle,
    kind: Kind,
}

#[derive(Debug, Clone)]
enum Kind {
    /// Each page goes straight from its old place to its new one.
    Straight,
    /// Too far to show the way: what was in view leaves by `by` as what is
    /// in view now arrives from the other side.
    Far { by: Vector, left: Box<Seen> },
}

/// Kept in the canvas's state.
#[derive(Default)]
pub(super) struct Pages {
    seen: RefCell<Option<Seen>>,
    under: Option<Under>,
}

/// The longest way, beside the pane's height, a jump is shown in full.
const FULL_WAY: f32 = 1.25;
/// How far pages travel in a jump longer than that.
const SHORT_WAY: f32 = 0.22;

fn to_window(area: &Area, view: &Area, pane: Rectangle) -> Rectangle {
    Rectangle::new(
        Point::new(pane.x + area.x - view.x, pane.y + area.y - view.y),
        Size::new(area.width, area.height),
    )
}

fn mix(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

fn between(from: Rectangle, to: Rectangle, t: f32) -> Rectangle {
    Rectangle {
        x: mix(from.x, to.x, t),
        y: mix(from.y, to.y, t),
        width: mix(from.width, to.width, t),
        height: mix(from.height, to.height, t),
    }
}

impl Pages {
    pub fn moving(&self) -> bool {
        self.under.is_some()
    }

    /// Ends a glide where it is going. Returns whether there was one.
    pub fn land(&mut self) -> bool {
        self.under.take().is_some()
    }

    /// Looks for a move since the last frame and goes on with the one under
    /// way. `pane` is the canvas's part of the window, `panels` which panels
    /// and rows stand around it. Returns whether another frame is needed.
    pub fn advance(
        &mut self,
        viewer: &PdfViewer,
        view: Area,
        pane: Rectangle,
        panels: u8,
        now: Instant,
    ) -> bool {
        let moves = viewer.page_moves();
        if motion::reduced() || viewer.holds_still() {
            self.under = None;
            return false;
        }
        let seen = self.seen.get_mut();
        if let Some(last) = seen.as_mut()
            && (last.panels != panels || last.moves != moves)
        {
            let kind = viewer.last_page_move();
            let comparable = last.pages.len() == viewer.layout.pages.len();
            let panel = last.panels != panels;
            let stepped = last.moves != moves && *kind != PageMove::Still;
            if comparable && (panel || stepped) {
                // From where the pages show now, which may be part of the
                // way through the move before.
                let turn = stepped && matches!(kind, PageMove::Turned { .. });
                let from = (0..last.pages.len())
                    .map(|page| {
                        let area = last.pages[page]?;
                        let there = to_window(&area, &last.view, last.pane);
                        let pose = self
                            .under
                            .as_ref()
                            .map_or(Pose::settled(there), |under| under.at(page, there));
                        let delta = if turn {
                            let total = viewer.page_turns.get(&page).copied().unwrap_or_default();
                            total.wrapping_sub(last.turns.get(&page).copied().unwrap_or_default())
                        } else {
                            0
                        };
                        Some(pose.retarget(delta))
                    })
                    .collect();
                let from_pane = self
                    .under
                    .as_ref()
                    .map_or(last.pane, |under| under.pane(last.pane));
                let progress = if turn {
                    rotation::progress()
                } else {
                    let mut glide = Glide::new(0.);
                    glide.go_to(1., if panel { Glide::PANEL } else { Glide::PAGE });
                    glide
                };
                let kind = if panel || turn {
                    Kind::Straight
                } else {
                    far(viewer, last, view, pane).unwrap_or(Kind::Straight)
                };
                self.under = Some(Under {
                    progress,
                    from,
                    from_pane,
                    to_pane: pane,
                    kind,
                });
            } else {
                self.under = None;
            }
            last.panels = panels;
            last.moves = moves;
            last.turns.clone_from(&viewer.page_turns);
        }
        let Some(under) = &mut self.under else {
            return false;
        };
        if under.to_pane != pane || under.from.len() != viewer.layout.pages.len() {
            // The window or a divider is being dragged, or pages came or
            // went: nothing to ease towards.
            self.under = None;
            return false;
        }
        if !under.progress.advance(now) {
            self.under = None;
            return false;
        }
        true
    }

    /// The pane as it shows now.
    pub fn pane(&self, pane: Rectangle) -> Rectangle {
        self.under.as_ref().map_or(pane, |under| under.pane(pane))
    }

    /// The pages to paint, in passes: what leaves first, and how strongly
    /// each shows. `None` when nothing moves.
    pub fn painted(
        &self,
        viewer: &PdfViewer,
        view: Area,
        pane: Rectangle,
    ) -> Option<Vec<(f32, Vec<Placed>)>> {
        let under = self.under.as_ref()?;
        let t = under.progress.value();
        let shown = under.pane(pane);
        let placed = |page: usize, area: Area, rect: Rectangle, angle: f32| {
            let reach = if angle == 0.0 {
                rect
            } else {
                rect.rotate(iced::Radians(angle))
            };
            reach.intersects(&shown).then(|| Placed {
                page,
                area,
                rect,
                scale: rect.width / area.width.max(0.01),
                angle,
            })
        };
        let areas = |pages: &[Option<Area>]| {
            pages
                .iter()
                .enumerate()
                .filter_map(|(page, area)| Some((page, (*area)?)))
                .collect::<Vec<_>>()
        };
        let here = areas(&viewer.layout.pages);
        Some(match &under.kind {
            Kind::Straight => vec![(
                1.0,
                here.into_iter()
                    .filter_map(|(page, area)| {
                        let pose = under.at(page, to_window(&area, &view, pane));
                        placed(page, area, pose.rect, pose.angle)
                    })
                    .collect(),
            )],
            Kind::Far { by, left } => {
                let leaving = areas(&left.pages)
                    .into_iter()
                    .filter_map(|(page, area)| {
                        let rect = to_window(&area, &left.view, left.pane) - *by * t;
                        placed(page, area, rect, 0.0)
                    })
                    .collect();
                let arriving = here
                    .into_iter()
                    .filter_map(|(page, area)| {
                        let rect = to_window(&area, &view, pane) + *by * (1.0 - t);
                        placed(page, area, rect, 0.0)
                    })
                    .collect();
                vec![(1.0 - t, leaving), (t, arriving)]
            }
        })
    }

    /// Notes what this frame paints.
    pub fn painted_at(&self, viewer: &PdfViewer, view: Area, pane: Rectangle, panels: u8) {
        let mut seen = self.seen.borrow_mut();
        match seen.as_mut() {
            Some(seen) => {
                if seen.pages != viewer.layout.pages {
                    seen.pages.clone_from(&viewer.layout.pages);
                }
                if seen.moves != viewer.page_moves() && seen.turns != viewer.page_turns {
                    seen.turns.clone_from(&viewer.page_turns);
                }
                seen.moves = viewer.page_moves();
                seen.panels = panels;
                seen.view = view;
                seen.pane = pane;
            }
            None => {
                *seen = Some(Seen {
                    pages: viewer.layout.pages.clone(),
                    view,
                    pane,
                    panels,
                    moves: viewer.page_moves(),
                    turns: viewer.page_turns.clone(),
                });
            }
        }
    }
}

impl Under {
    /// Where a page bound for `to` shows now.
    fn at(&self, page: usize, to: Rectangle) -> Pose {
        match self.from.get(page).copied().flatten() {
            Some(from) => from.toward(to, self.progress.value()),
            None => Pose::settled(to),
        }
    }

    fn pane(&self, to: Rectangle) -> Rectangle {
        between(self.from_pane, to, self.progress.value())
    }
}

/// Whether the way from `last` to the view now is too long to show.
fn far(viewer: &PdfViewer, last: &Seen, view: Area, pane: Rectangle) -> Option<Kind> {
    let page = viewer.current;
    let to = viewer.layout.pages.get(page).copied().flatten()?;
    let to = to_window(&to, &view, pane);
    let way = match last.pages.get(page).copied().flatten() {
        Some(area) => to_window(&area, &last.view, last.pane).y - to.y,
        // Pages shown one at a time: it was not there at all.
        None => {
            let before = last.pages.iter().position(Option::is_some)?;
            if before < page {
                f32::INFINITY
            } else {
                f32::NEG_INFINITY
            }
        }
    };
    (way.abs() > FULL_WAY * pane.height).then(|| Kind::Far {
        by: Vector::new(0.0, way.signum() * SHORT_WAY * pane.height),
        left: Box::new(last.clone()),
    })
}

/// Whether `event` is someone taking hold of the page.
pub(super) fn takes_hold(event: &iced::Event) -> bool {
    use iced::{mouse, touch};
    matches!(
        event,
        iced::Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. })
            | iced::Event::Touch(touch::Event::FingerPressed { .. })
            | iced::Event::Window(window::Event::Resized(_))
    )
}

/// A one-pixel picture of `color`: quads cannot turn, pictures can.
pub(super) fn swatch(color: iced::Color) -> iced::widget::image::Handle {
    type Handles = Vec<([u8; 4], iced::widget::image::Handle)>;
    thread_local! {
        static HANDLES: RefCell<Handles> = const { RefCell::new(Vec::new()) };
    }
    let key = color.into_rgba8();
    HANDLES.with_borrow_mut(|handles| {
        if let Some((_, handle)) = handles.iter().find(|(known, _)| *known == key) {
            return handle.clone();
        }
        if handles.len() > 16 {
            handles.clear();
        }
        let handle = iced::widget::image::Handle::from_rgba(1, 1, key.to_vec());
        handles.push((key, handle.clone()));
        handle
    })
}

/// `rect`, a part of `page`, once the page is turned by `angle`: the part's
/// middle goes round the page's.
pub(super) fn turned(rect: Rectangle, page: Rectangle, angle: f32) -> Rectangle {
    if angle == 0.0 {
        return rect;
    }
    let (sin, cos) = angle.sin_cos();
    let away = rect.center() - page.center();
    let middle =
        page.center() + Vector::new(away.x * cos - away.y * sin, away.x * sin + away.y * cos);
    Rectangle::new(
        Point::new(middle.x - rect.width / 2.0, middle.y - rect.height / 2.0),
        rect.size(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_399_pdf_tracks_turns_between_frames_and_reverses_from_the_visible_angle() {
        use iced::futures::{StreamExt, executor::block_on};
        use std::time::Duration;
        let (_dir, mut viewer) = super::super::lookup_tests::two_page_pdf_with_word();
        let turn = |v: &mut PdfViewer, quarters| {
            let mut replies = iced_runtime::task::into_stream(v.rotate_pages(quarters)).unwrap();
            while let Some(action) = block_on(replies.next()) {
                if let iced_runtime::Action::Output(message) = action {
                    let _ = v.update(message);
                }
            }
        };
        let pane = Rectangle::with_size(Size::new(700., 600.));
        let mut canvas = Pages::default();
        canvas.painted_at(&viewer, viewer.view, pane, 0);
        let now = Instant::now();
        let mut frame = |v: &PdfViewer, ms| {
            let now = now + Duration::from_millis(ms);
            canvas.advance(v, v.view, pane, 0, now);
            let moving = canvas.advance(v, v.view, pane, 0, now);
            canvas.painted_at(v, v.view, pane, 0);
            let pages = canvas.painted(v, v.view, pane);
            assert_eq!(moving, pages.is_some());
            pages.map(|passes| {
                passes[0]
                    .1
                    .iter()
                    .find(|p| p.page == 0)
                    .unwrap()
                    .angle
                    .to_degrees()
            })
        };
        turn(&mut viewer, 1);
        turn(&mut viewer, 1);
        assert!((-180.0..-150.0).contains(&frame(&viewer, 0).unwrap()));
        let midway = frame(&viewer, 27).unwrap() + 180.;
        assert!((75.0..100.0).contains(&midway));
        turn(&mut viewer, -1);
        let reversed = frame(&viewer, 35).unwrap() + 90.;
        assert!((reversed - midway).abs() < 3.);
        assert_eq!(frame(&viewer, 300), None);
        assert_eq!(frame(&viewer, 308), None);
    }

    #[test]
    fn a_part_of_a_turned_page_goes_round_its_middle() {
        let page = Rectangle::new(Point::new(10.0, 10.0), Size::new(100.0, 60.0));
        let corner = Rectangle::new(page.position(), Size::new(10.0, 10.0));
        let quarter = turned(corner, page, std::f32::consts::FRAC_PI_2);
        // The top left corner of a page turned clockwise is its top right.
        assert!((quarter.center().x - (60.0 + 25.0)).abs() < 0.01);
        assert!((quarter.center().y - (40.0 - 45.0)).abs() < 0.01);
        assert_eq!(turned(corner, page, 0.0), corner);
    }
}
