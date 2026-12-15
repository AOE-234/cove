//! The Laser menu's beige switch at the width of its row, for the choices in
//! Settings and Export (wish 272): a track with every choice in it and the
//! white pill under the chosen one, sliding to the next.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::mouse::{self, Cursor};
use iced::widget::{button, container, text};
use iced::{Center, Color, Element, Event, Fill, Length, Point, Rectangle, Size, Theme, Vector};

use crate::ui::button::{Kind, SEGMENT_CORNER};
use crate::ui::{self, Icon, Type};

/// How tall a switch is, for each row of choices in it.
pub const HEIGHT: f32 = 32.0;
/// The track's edge and the room around the pill.
const INSET: f32 = 2.0;

/// One of a switch's choices.
pub struct Choice<M> {
    label: String,
    icon: Option<Icon>,
    help: Option<String>,
    chosen: bool,
    message: Option<M>,
}

pub fn choice<M>(label: impl Into<String>, chosen: bool, message: M) -> Choice<M> {
    Choice {
        label: label.into(),
        icon: None,
        help: None,
        chosen,
        message: Some(message),
    }
}

impl<M> Choice<M> {
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Says more while the pointer rests on it.
    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// Shown, but not to be chosen now.
    pub fn unavailable(mut self, unavailable: bool) -> Self {
        if unavailable {
            self.message = None;
        }
        self
    }
}

/// A switch of one row.
pub fn switch<'a, M: Clone + 'a>(choices: impl IntoIterator<Item = Choice<M>>) -> Element<'a, M> {
    build(vec![choices.into_iter().collect()], false)
}

/// One choice spread over several rows of one track.
pub fn rows<'a, M: Clone + 'a>(rows: Vec<Vec<Choice<M>>>) -> Element<'a, M> {
    build(rows, false)
}

/// A switch whose choice does not show for now. It is dimmed, but still
/// changes it.
pub fn quiet<'a, M: Clone + 'a>(choices: impl IntoIterator<Item = Choice<M>>) -> Element<'a, M> {
    build(vec![choices.into_iter().collect()], true)
}

fn build<'a, M: Clone + 'a>(rows: Vec<Vec<Choice<M>>>, quiet: bool) -> Element<'a, M> {
    let counts: Vec<usize> = rows.iter().map(Vec::len).collect();
    let choices: Vec<Choice<M>> = rows.into_iter().flatten().collect();
    let count = choices.len();
    let chosen = choices.iter().position(|choice| choice.chosen);
    let track = super::pill::track(
        Shares {
            segments: choices
                .into_iter()
                .map(|choice| segment(choice, quiet))
                .collect(),
            counts,
        },
        count,
        chosen,
    )
    .solid();
    container(if quiet { track.pill(quiet_pill) } else { track })
        .width(Fill)
        .padding(INSET)
        .style(|theme| {
            container::Style::default()
                .background(super::tab_well(theme))
                .border(
                    iced::border::rounded(SEGMENT_CORNER + INSET)
                        .width(1)
                        .color(super::hairline(theme)),
                )
        })
        .into()
}

fn segment<'a, M: Clone + 'a>(choice: Choice<M>, quiet: bool) -> Element<'a, M> {
    let label = ui::styled(choice.label, Type::LabelLarge).wrapping(text::Wrapping::None);
    let label = if quiet {
        label.style(|theme: &Theme| text::Style {
            color: Some(quiet_ink(theme)),
        })
    } else {
        label
    };
    let content: Element<'a, M> = match choice.icon {
        Some(icon) => ui::dir::row([ui::icon(icon, 20).into(), label.into()])
            .spacing(8)
            .align_y(Center)
            .into(),
        None => label.into(),
    };
    let segment = ui::button::custom(Kind::Segment, content)
        .height(HEIGHT - 2.0 * INSET)
        .selected(choice.chosen)
        .on_press_maybe(choice.message);
    match choice.help {
        Some(help) => super::popover::explanation(segment, help, super::FilePlacement::Menu),
        None => segment.into(),
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    super::find_marks::mix(a, b, t)
}

/// The dimmed switch's pill: its own colours, nearly sunk into the track.
fn quiet_pill(theme: &Theme) -> button::Style {
    let track = super::tab_well(theme);
    let mut style = super::segment_style(theme, button::Status::Active, true);
    style.background = Some(quiet_fill(theme).into());
    style.border.color = mix(style.border.color, track, 0.5);
    style
}

fn quiet_fill(theme: &Theme) -> Color {
    let scheme = ui::Scheme::of(theme);
    let pill = if scheme.dark {
        scheme.tool_sel
    } else {
        scheme.menu
    };
    mix(pill, scheme.tab_well, 0.4)
}

/// Both of the dimmed switch's labels: sunk toward the track, as far as they
/// still read at 4.5:1 on it and on the pill.
fn quiet_ink(theme: &Theme) -> Color {
    let scheme = ui::Scheme::of(theme);
    let (track, pill) = (scheme.tab_well, quiet_fill(theme));
    (0..=7)
        .rev()
        .map(|step| mix(scheme.on_surface_variant, track, step as f32 * 0.05))
        .find(|ink| {
            [track, pill]
                .into_iter()
                .all(|under| ui::scheme::contrast_ratio(*ink, under) >= 4.6)
        })
        .unwrap_or(scheme.on_surface_variant)
}

/// The choices of each row share its width: equally, or, where one is too
/// long for that, by how long they are.
struct Shares<'a, M> {
    segments: Vec<Element<'a, M>>,
    counts: Vec<usize>,
}

fn shares(natural: &[f32], width: f32) -> Vec<f32> {
    let count = natural.len() as f32;
    let equal = width / count;
    if natural.iter().all(|natural| *natural <= equal) {
        return vec![equal; natural.len()];
    }
    let total: f32 = natural.iter().sum();
    if total <= width {
        let spare = (width - total) / count;
        natural.iter().map(|natural| natural + spare).collect()
    } else {
        natural
            .iter()
            .map(|natural| natural * width / total)
            .collect()
    }
}

impl<'a, M: 'a> Widget<M, Theme, iced::Renderer> for Shares<'a, M> {
    fn children(&self) -> Vec<Tree> {
        self.segments.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.segments);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width;
        let segment = HEIGHT - 2.0 * INSET;
        let free = layout::Limits::new(Size::ZERO, Size::new(f32::INFINITY, segment));
        let natural: Vec<f32> = self
            .segments
            .iter_mut()
            .zip(&mut tree.children)
            .map(|(child, tree)| {
                child
                    .as_widget_mut()
                    .layout(tree, renderer, &free)
                    .size()
                    .width
            })
            .collect();
        let mut nodes = Vec::with_capacity(self.segments.len());
        let mut children = self.segments.iter_mut().zip(&mut tree.children);
        let mut first = 0;
        for (row, &count) in self.counts.iter().enumerate() {
            let widths = shares(&natural[first..first + count], width);
            first += count;
            let mut x = 0.0;
            for share in widths {
                let Some((child, tree)) = children.next() else {
                    break;
                };
                let size = Size::new(share, segment);
                let node =
                    child
                        .as_widget_mut()
                        .layout(tree, renderer, &layout::Limits::new(size, size));
                let left = if ui::dir::mirrored() {
                    width - x - share
                } else {
                    x
                };
                nodes.push(node.move_to(Point::new(left, row as f32 * HEIGHT)));
                x += share;
            }
        }
        let height = self.counts.len() as f32 * HEIGHT - 2.0 * INSET;
        layout::Node::with_children(Size::new(width, height), nodes)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            for ((child, tree), layout) in self
                .segments
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
            {
                child
                    .as_widget_mut()
                    .operate(tree, layout, renderer, operation);
            }
        });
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
        for ((child, tree), layout) in self
            .segments
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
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
        for ((child, tree), layout) in self
            .segments
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
        {
            child
                .as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.segments
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((child, tree), layout)| {
                child
                    .as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        overlay::from_children(
            &mut self.segments,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, M: 'a> From<Shares<'a, M>> for Element<'a, M> {
    fn from(shares: Shares<'a, M>) -> Self {
        Element::new(shares)
    }
}

#[test]
fn choices_share_the_row_equally_until_one_needs_more() {
    assert_eq!(shares(&[40., 60., 50.], 300.), [100.; 3]);
    let longer = shares(&[40., 120., 50.], 300.);
    assert_eq!(longer, [70., 150., 80.]);
    let tight = shares(&[100., 300.], 200.);
    assert_eq!(tight, [50., 150.]);
}
