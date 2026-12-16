//! Tips sheets share their controls and surface. Short image tips keep the
//! compact dialog, and long lists leave room for the window's title bar.
use super::{
    self as bar, document,
    reading_scroll::{self, Kind},
};
use crate::ui::{self, Icon};
use iced::widget::{button, column, container, mouse_area, opaque, row, scrollable, space, stack, text};
use iced::{Center, Color, Element, Fill, Length, Padding, Theme};
use std::cell::Cell;

pub enum Tips<'a, M> {
    Compact(String),
    Text(String),
    Sections { bar_height: f32, body_height: &'a Cell<f32>, list: fn() -> Element<'static, M> },
}

fn surface(t: &Theme) -> container::Style {
    let surface = bar::menu_surface(t);
    container::Style {
        border: iced::border::rounded(14).width(1).color(surface.border.color),
        shadow: iced::Shadow {
            color: Color::BLACK.scale_alpha(if t.extended_palette().is_dark { 0.48 } else { 0.20 }),
            offset: iced::Vector::new(0., 12.),
            blur_radius: 32.,
        },
        ..surface
    }
}

fn heading<'a, M: 'a>(title: String, spacing: f32) -> Element<'a, M> {
    let badge =
        container(ui::icon(Icon::Lightbulb, 18).style(|t| text::Style { color: Some(bar::accent(t)) }))
            .center_x(30)
            .center_y(30)
            .style(|t| {
                container::Style::default()
                    .background(document::selected(t))
                    .border(iced::border::rounded(15))
            });
    row![
        badge,
        column![
            text(title).size(17).font(bar::name_font()).style(|t| text::Style { color: Some(bar::title(t)) }),
            text(crate::fl!("tips-subtitle"))
                .size(12)
                .style(|t| text::Style { color: Some(bar::paper_hint(t)) }),
        ]
        .spacing(spacing)
    ]
    .spacing(12)
    .align_y(Center)
    .into()
}

fn done<'a, M: Clone + 'a>(label: String, close: M) -> Element<'a, M> {
    button(container(text(label).size(13).font(bar::name_font())).center_y(28.))
        .height(28)
        .padding([0, 18])
        .style(|t, status| button::Style {
            background: Some(bar::cta_fill(t, status).into()),
            text_color: bar::cta_ink(t),
            border: iced::border::rounded(8),
            ..Default::default()
        })
        .on_press(close)
        .into()
}

pub(super) fn scroll<'a, M: Clone + 'a>(body: impl Into<Element<'a, M>>, kind: Kind) -> Element<'a, M> {
    let mut scroll = scrollable(body)
        .direction(scrollable::Direction::Vertical(kind.native()))
        .height(Length::Shrink)
        .style(|theme, status| {
            let mut style = ui::style::scrollbar(theme, status);
            reading_scroll::transparent(&mut style);
            style
        });
    if kind == Kind::Page {
        scroll = scroll.id("cove-tips-list");
    }
    reading_scroll::decorate(scroll, kind)
}

pub fn tips<'a, M: Clone + 'static>(
    base: Element<'a, M>,
    content: Tips<'a, M>,
    close: M,
) -> Element<'a, M> {
    let scrim = mouse_area(container(space()).width(Fill).height(Fill).style(|t: &Theme| {
        let alpha = if t.extended_palette().is_dark { 0.48 } else { 0.28 };
        container::Style::default().background(Color::BLACK.scale_alpha(alpha))
    }))
    .on_press(close.clone());
    let card: Element<'a, M> = match content {
        Tips::Compact(body) => {
            return ui::component::dialog(
                base,
                Some(Icon::Lightbulb),
                crate::fl!("reading-cove-tips"),
                body,
                vec![document::menu_row(Icon::Close, crate::fl!("reading-done"), "", Some(close))],
            );
        }
        Tips::Text(body) => {
            let body = container(
                text(body).size(13).line_height(1.55).style(|t| text::Style { color: Some(bar::ink(t)) }),
            )
            .width(Fill)
            .padding([12, 14])
            .style(|t| {
                container::Style::default()
                    .background(ui::Scheme::of(t).chrome)
                    .border(iced::border::rounded(10))
            });
            let card = container(
                column![
                    heading(crate::fl!("reading-cove-tips"), 1.),
                    scroll(body, Kind::Menu),
                    container(done(crate::fl!("reading-done"), close)).align_right(Fill),
                ]
                .spacing(14),
            )
            .width(560)
            .max_height(640)
            .padding([18, 22])
            .style(surface);
            container(opaque(card)).center(Fill).into()
        }
        Tips::Sections { bar_height, body_height, list } => iced::widget::responsive(move |size| {
            const HEADER: f32 = 66.;
            const FOOTER: f32 = 52.;
            let top = if size.height >= 480. { bar_height + 8. } else { 24. };
            let height = ((size.height - top - 24.).clamp(260., 590.) - HEADER - FOOTER - 2.).max(140.);
            body_height.set(height);
            let card = container(column![
                container(heading(crate::fl!("reading-tips"), 0.))
                    .padding(Padding { top: 20., right: 22., bottom: 14., left: 22. })
                    .height(HEADER)
                    .align_y(Center),
                bar::rule(),
                container(scroll(container(list()).padding([16, 24]), Kind::Page)).max_height(height),
                bar::rule(),
                container(done(crate::fl!("tips-done"), close.clone()))
                    .padding([12, 16])
                    .align_right(Fill)
                    .height(FOOTER),
            ])
            .width((size.width - 48.).clamp(300., 560.))
            .style(surface);
            container(opaque(card)).padding(Padding { top, ..Padding::new(24.) }).center(Fill).into()
        })
        .into(),
    };
    stack![base, opaque(stack![scrim, card])].into()
}
