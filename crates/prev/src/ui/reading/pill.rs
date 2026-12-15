//! The white pill of a beige switch, sliding to the new choice.
//!
//! The choice is made the moment it is pressed: the new segment is the
//! chosen one, its label takes the accent and a press anywhere goes to what
//! is there. For a moment the pill under the labels is drawn by the track
//! instead of by the chosen segment, on its way between the two.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::mouse::{self, Cursor};
use iced::widget::button;
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector, window};
use std::cell::Cell;

use crate::ui::motion::{self, Glide};

thread_local! {
    static SLIDING: Cell<bool> = const { Cell::new(false) };
}

/// The look of a segment, without its pill while the track draws it.
pub fn resting(mut style: button::Style, chosen: bool) -> button::Style {
    if chosen && SLIDING.get() {
        style.background = None;
        style.border = iced::Border::default();
        style.shadow = iced::Shadow::default();
    }
    style
}

pub struct Track<'a, M> {
    content: Element<'a, M>,
    segments: usize,
    chosen: Option<usize>,
    pill: fn(&Theme) -> button::Style,
    solid: bool,
}

/// A row of `segments`, the one at `chosen` on the pill.
pub fn track<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    segments: usize,
    chosen: Option<usize>,
) -> Track<'a, M> {
    Track {
        content: content.into(),
        segments,
        chosen,
        pill: |theme| super::segment_style(theme, button::Status::Active, true),
        solid: false,
    }
}

impl<M> Track<'_, M> {
    /// For a switch whose pill looks its own way.
    pub fn pill(mut self, pill: fn(&Theme) -> button::Style) -> Self {
        self.pill = pill;
        self
    }

    /// For segments that never draw the pill themselves: the track does, at
    /// rest too.
    pub fn solid(mut self) -> Self {
        self.solid = true;
        self
    }

    /// Where the pill rests: the chosen segment's bounds. Segments may lie
    /// in rows of their own, as they do once a row of them wraps.
    fn rest(&self, layout: Layout<'_>) -> Option<Rectangle> {
        let mut level = vec![layout];
        for _ in 0..6 {
            if level.len() == self.segments {
                return level.get(self.chosen?).map(Layout::bounds);
            }
            level = level.iter().flat_map(|layout| layout.children()).collect();
        }
        None
    }
}

struct State {
    chosen: Option<usize>,
    progress: Glide,
    /// Where the pill set off from, within the track.
    from: Option<Rectangle>,
    /// Where it was drawn last.
    last: Cell<Option<Rectangle>>,
}

impl State {
    fn shown(&self, rest: Rectangle) -> Rectangle {
        let Some(from) = self.from else {
            return rest;
        };
        let t = self.progress.value();
        let mix = |from: f32, to: f32| from + (to - from) * t;
        Rectangle {
            x: mix(from.x, rest.x),
            y: mix(from.y, rest.y),
            width: mix(from.width, rest.width),
            height: mix(from.height, rest.height),
        }
    }
}

impl<'a, M: 'a> Widget<M, Theme, iced::Renderer> for Track<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            chosen: self.chosen,
            progress: Glide::new(1.0),
            from: None,
            last: Cell::new(None),
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<State>();
        if state.chosen != self.chosen {
            state.chosen = self.chosen;
            state.from = state
                .last
                .get()
                .filter(|_| self.chosen.is_some() && !motion::reduced());
            state.progress = Glide::new(0.0);
            state.progress.go_to(1.0, Glide::SHADE);
        }
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        if state.from.is_some()
            && let Event::Window(window::Event::RedrawRequested(now)) = event
        {
            if state.progress.advance(*now) {
                shell.request_redraw();
            } else {
                state.from = None;
            }
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let origin = layout.position();
        let origin = Vector::new(origin.x, origin.y);
        let pill = self.rest(layout).map(|rest| state.shown(rest - origin));
        state.last.set(pill);
        let sliding = state.from.is_some();
        if (sliding || self.solid) && let Some(pill) = pill {
            let look = (self.pill)(theme);
            renderer.fill_quad(
                renderer::Quad {
                    bounds: pill + origin,
                    border: look.border,
                    shadow: look.shadow,
                    ..Default::default()
                },
                look.background.unwrap_or(iced::Color::TRANSPARENT.into()),
            );
        }
        let before = SLIDING.replace(sliding && pill.is_some());
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        SLIDING.set(before);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, M: 'a> From<Track<'a, M>> for Element<'a, M> {
    fn from(track: Track<'a, M>) -> Self {
        Element::new(track)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::renderer::Headless;
    use iced::widget::{row, space};
    use iced_runtime::{UserInterface, user_interface::Cache};
    use std::time::{Duration, Instant};

    /// Where the pill is drawn, frame by frame, after the choice moves from
    /// the first of two segments to the second.
    fn slide(reduced: bool) -> Vec<u32> {
        motion::set_reduced(reduced);
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let theme = Theme::Light;
        let pill = |_: &Theme| button::Style {
            background: Some(iced::Color::BLACK.into()),
            ..Default::default()
        };
        let mut cache = Some(Cache::default());
        let mut now = Instant::now();
        let mut frame = |chosen: usize| {
            now += Duration::from_nanos(8_333_333);
            let segment = |mine: usize| {
                button(space().width(40).height(20))
                    .padding(0)
                    .on_press(())
                    .style(move |_, _| {
                        let style = if mine == chosen {
                            pill(&Theme::Light)
                        } else {
                            button::Style::default()
                        };
                        resting(style, mine == chosen)
                    })
            };
            let content: Element<'_, ()> =
                track(row![segment(0), segment(1)].spacing(20), 2, Some(chosen))
                    .pill(pill)
                    .into();
            let mut ui = UserInterface::build(
                content,
                Size::new(100.0, 20.0),
                cache.take().unwrap(),
                &mut renderer,
            );
            let _ = ui.update(
                &[Event::Window(window::Event::RedrawRequested(now))],
                Cursor::Unavailable,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut vec![],
            );
            let style = renderer::Style {
                text_color: iced::Color::BLACK,
            };
            ui.draw(&mut renderer, &theme, &style, Cursor::Unavailable);
            cache = Some(ui.into_cache());
            let picture = renderer.screenshot(Size::new(100, 20), 1.0, iced::Color::WHITE);
            let row = &picture[4 * 100 * 10..4 * 100 * 11];
            let dark: Vec<_> = (0..100).filter(|x| row[4 * x] < 128).collect();
            assert!(
                (39..=41).contains(&dark.len()) && dark[dark.len() - 1] - dark[0] < 41,
                "one whole pill: {dark:?}"
            );
            dark[0] as u32
        };
        frame(0);
        (0..30).map(|_| frame(1)).collect()
    }

    #[test]
    fn the_pill_slides_to_the_new_choice_and_rests_on_it() {
        let seen = slide(false);
        motion::set_reduced(true);
        assert!(seen[0] < 30, "it sets off from the old choice: {seen:?}");
        assert!(seen.windows(2).all(|pair| pair[0] <= pair[1]), "{seen:?}");
        assert!(seen[2] > 10, "it answers at once: {seen:?}");
        assert!(seen[18..].iter().all(|x| *x == 60), "{seen:?}");
    }

    #[test]
    fn the_pill_is_there_at_once_with_animations_off() {
        assert!(slide(true).iter().all(|x| *x == 60));
    }
}
