use super::*;

impl ImageWindow {
    pub(in super::super) fn is_svg(&self) -> bool {
        matches!(self.items[self.current].source, Source::Svg)
    }

    pub(in super::super) fn transparent(&self) -> bool {
        self.is_svg() || self.shown().is_some_and(|shown| shown.image.transparent)
    }

    pub fn backdrop(&self) -> Backdrop {
        self.chrome.backdrop.unwrap_or_else(|| {
            if self.is_svg() {
                if self.shown().is_some_and(|s| s.image.svg_paints_background) {
                    // The drawing brings its own page, even a light one;
                    // around it is the window's own background.
                    Backdrop::Warm
                } else if self
                    .shown()
                    .and_then(|s| s.image.svg_ink_luminance)
                    .is_some_and(|lum| lum > 0.80)
                {
                    // Light marks on a clear canvas.
                    Backdrop::Dark
                } else {
                    Backdrop::Check
                }
            } else if self.transparent() {
                Backdrop::Check
            } else {
                Backdrop::Warm
            }
        })
    }

    pub(in super::super) fn cycle_backdrop(&mut self, reverse: bool) {
        let current = self.backdrop();
        let idx = Backdrop::ALL
            .iter()
            .position(|&b| b == current)
            .unwrap_or(0);
        let next = if reverse {
            (idx + Backdrop::ALL.len() - 1) % Backdrop::ALL.len()
        } else {
            (idx + 1) % Backdrop::ALL.len()
        };
        self.chrome.backdrop = Some(Backdrop::ALL[next]);
    }

    pub(super) fn backdrop_control(&self, labels: bool) -> Element<'_, Message> {
        let chosen = self.backdrop();
        let items: Vec<Element<'_, Message>> = Backdrop::ALL
            .into_iter()
            .map(|backdrop| {
                let size = if labels { 12. } else { 14. };
                let chosen_here = backdrop == chosen;
                let chip: Element<'_, Message> = if backdrop == Backdrop::Check {
                    canvas(Check {
                        tile: 3.5,
                        swatch: true,
                        ring: chosen_here,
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
                            // Chosen in dark mode, the swatch's own edge is the
                            // inner point of the 2-point accent ring.
                            let ring = if chosen_here && theme.extended_palette().is_dark {
                                bar::accent(theme)
                            } else {
                                ring
                            };
                            let style = container::Style::default()
                                .border(iced::border::rounded(8).width(1).color(ring));
                            if backdrop == Backdrop::Warm {
                                let warm = bar::tone(theme, 0xf2f1ee, 0xf2f1ee);
                                let dark = bar::tone(theme, 0x242529, 0x242529);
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
                // In dark mode the chosen swatch also gets a 2-point accent ring:
                // the selected segment alone is too close to its well to see.
                // The outer point is drawn here, around one point of padding
                // (all the 30-point well has room for without squashing the
                // swatch); the inner point is the swatch's own edge, drawn in
                // the accent too.
                let chip: Element<'_, Message> = container(chip)
                    .padding(1)
                    .style(move |theme| {
                        let ring = chosen_here && theme.extended_palette().is_dark;
                        container::Style::default().border(
                            iced::border::rounded(9)
                                .width(if ring { 2 } else { 0 })
                                .color(if ring {
                                    bar::accent(theme)
                                } else {
                                    Color::TRANSPARENT
                                }),
                        )
                    })
                    .into();
                if labels {
                    // In a menu: one 28-point row per background, its name at
                    // 13 points and a check on the chosen one.
                    let chosen = backdrop == chosen;
                    let check: Element<'_, Message> = if chosen {
                        ui::icon(Icon::Check, 14.0)
                            .style(|theme| text::Style {
                                color: Some(bar::active_ink(theme)),
                            })
                            .into()
                    } else {
                        space().width(14.0).into()
                    };
                    let help = match backdrop {
                        Backdrop::Warm => {
                            "Match the background to the window’s light or dark theme."
                        }
                        Backdrop::Light => "Preview the image against white.",
                        Backdrop::Dark => "Preview the image against a dark background.",
                        Backdrop::Check => "Use a checkerboard to see which parts are transparent.",
                    };
                    return controls::explain(
                        button(
                            row![
                                container(chip).center_x(16).center_y(16),
                                text(backdrop.label())
                                    .size(13)
                                    .wrapping(text::Wrapping::None)
                                    .width(Fill),
                                check,
                            ]
                            .spacing(8)
                            .height(Fill)
                            .align_y(Center),
                        )
                        .width(Fill)
                        .height(28)
                        .padding([0, 7])
                        .on_press(Message::Backdrop(backdrop))
                        .style(|t, status| bar::menu_row_style(t, status, false)),
                        help,
                    );
                }
                bar::hover(
                    doc::segment(chip, backdrop == chosen, Message::Backdrop(backdrop)),
                    shortcuts::hint(backdrop.tip(), Action::CycleBackdrop(false)),
                )
            })
            .collect();
        if labels {
            return iced::widget::Column::with_children(items)
                .width(Fill)
                .into();
        }
        let items = row(items).align_y(Center);
        ui::drag_region::no_drag(iced::widget::opaque(
            container(items)
                .width(Length::Fixed(128.))
                .height(30)
                .padding(2)
                .align_y(Center)
                .style(doc::field),
        ))
    }
}

pub(super) struct Check {
    pub(super) tile: f32,
    pub(super) swatch: bool,
    /// The chosen backdrop swatch: in dark mode, its edge is drawn in the
    /// accent as the inner point of its ring.
    pub(super) ring: bool,
}

impl canvas::Program<Message> for Check {
    type State = (canvas::Cache, Cell<Option<(Color, Color, Option<Color>)>>);

    fn draw(
        &self,
        (cache, colors): &Self::State,
        renderer: &iced::Renderer,
        theme: &Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let (base, alternate) = if self.swatch {
            (Color::WHITE, bar::tone(theme, 0xbcc0c7, 0xbcc0c7))
        } else {
            (
                bar::tone(theme, 0xffffff, 0x2e3035),
                bar::tone(theme, 0xd9dce1, 0x1f2024),
            )
        };
        let edge = (self.ring && theme.extended_palette().is_dark).then(|| bar::accent(theme));
        // The pattern moves neither with the image nor with scrolling.
        if colors.replace(Some((base, alternate, edge))) != Some((base, alternate, edge)) {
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
            if let Some(edge) = edge {
                frame.stroke(
                    &canvas::Path::rectangle(
                        iced::Point::new(0.5, 0.5),
                        iced::Size::new(bounds.width - 1., bounds.height - 1.),
                    ),
                    canvas::Stroke::default().with_width(1.).with_color(edge),
                );
            }
        })]
    }
}
