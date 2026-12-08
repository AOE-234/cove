//! The tray and the input layer above the reading column.
use super::customize::{
    self, BOTTOM, Customize, FullLayout, HEADER, SIDE, TILE_GAP, TILE_HEIGHT, TILE_WIDTH, TargetBar,
};
use super::*;
use iced::advanced::{
    Clipboard, Layout as WidgetLayout, Renderer as _, Shell, Widget, layout, renderer, widget::Tree,
};
use iced::{Event, Point, Rectangle, Shadow, Size, Vector, mouse};

impl PdfWindow {
    pub(in crate::pdf::window) fn customize(&mut self, event: Customize) -> Task<Message> {
        if matches!(event, Customize::Open) {
            if self.viewer().is_none() {
                return Task::none();
            }
            self.close_overflow();
            self.name_popover = None;
            self.markup_customizing = None;
            let search = self.search_dropdown(false);
            self.page_input = None;
            self.page_input_from = None;
            let target = if self.expanded_bar_shown.get() {
                TargetBar::FullScreen
            } else {
                TargetBar::Window
            };
            self.customizing = Some(customize::Customizing::for_target(target));
            return Task::batch([
                search,
                unfocus_widget(self.page_input_id.clone()),
                unfocus_widget(self.name_popover_id.clone()),
            ]);
        }
        if matches!(event, Customize::Done) {
            self.customizing = None;
            return Task::none();
        }
        let Some(target) = self.customizing.as_ref().map(|state| state.target) else {
            return Task::none();
        };
        let input = match &event {
            Customize::Press(_, width)
            | Customize::Move(_, width, _)
            | Customize::Release(_, width, _) => {
                let Some(viewer) = self.viewer() else {
                    return Task::none();
                };
                let geometry = match target {
                    TargetBar::Window => self.arrangement_fit(viewer, *width).map(|fit| {
                        customize::geometry(
                            *width,
                            &fit,
                            &self.reading_bar,
                            self.bar_scale(),
                            self.reading_bar_height(),
                        )
                    }),
                    TargetBar::FullScreen => {
                        self.arrangement_full_fit(viewer, *width).map(|fit| {
                            customize::full_geometry(
                                *width,
                                &fit,
                                &self.full_screen_bar,
                                self.bar_scale(),
                                self.reading_bar_height(),
                            )
                        })
                    }
                };
                let Some(geometry) = geometry else {
                    self.customizing = None;
                    return Task::none();
                };
                Some(geometry)
            }
            _ => None,
        };
        let Some(state) = &mut self.customizing else {
            return Task::none();
        };
        match target {
            TargetBar::Window => {
                let changed = match event {
                    Customize::Press(point, _) => {
                        state.press(point, input.as_ref().unwrap(), &self.reading_bar);
                        None
                    }
                    Customize::Move(point, _, size) => {
                        state.moved(point, input.as_ref().unwrap(), size);
                        None
                    }
                    Customize::Release(point, _, size) => {
                        state.released(point, input.as_ref().unwrap(), size, &self.reading_bar)
                    }
                    Customize::Leave => {
                        state.left_window();
                        None
                    }
                    Customize::Key(key) => {
                        if state.drag.is_some() {
                            None
                        } else {
                            state.key(&key, &self.reading_bar)
                        }
                    }
                    Customize::Reset => {
                        state.drag = None;
                        state.selected = None;
                        (!self.reading_bar.is_standard()).then(Layout::standard)
                    }
                    Customize::Open | Customize::Done => unreachable!(),
                };
                if let Some(layout) = changed {
                    self.reading_bar = layout.clone();
                    Task::done(Message::ReadingBarChanged(layout))
                } else {
                    Task::none()
                }
            }
            TargetBar::FullScreen => {
                let changed = match event {
                    Customize::Press(point, _) => {
                        state.press_full(point, input.as_ref().unwrap(), &self.full_screen_bar);
                        None
                    }
                    Customize::Move(point, _, size) => {
                        state.moved(point, input.as_ref().unwrap(), size);
                        None
                    }
                    Customize::Release(point, _, size) => state.released_full(
                        point,
                        input.as_ref().unwrap(),
                        size,
                        &self.full_screen_bar,
                    ),
                    Customize::Leave => {
                        state.left_window();
                        None
                    }
                    Customize::Key(key) => {
                        if state.drag.is_some() {
                            None
                        } else {
                            state.key_full(&key, &self.full_screen_bar)
                        }
                    }
                    Customize::Reset => {
                        state.drag = None;
                        state.selected = None;
                        (!self.full_screen_bar.is_standard()).then(FullLayout::standard)
                    }
                    Customize::Open | Customize::Done => unreachable!(),
                };
                if let Some(layout) = changed {
                    self.full_screen_bar = layout.clone();
                    Task::done(Message::FullScreenBarChanged(layout))
                } else {
                    Task::none()
                }
            }
        }
    }

    pub(in crate::pdf::window) fn arrange_layer<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Element<'a, Message> {
        let Some(state) = &self.customizing else {
            return space().into();
        };
        iced::widget::responsive(move |size| {
            let geometry = match state.target {
                TargetBar::Window => self.arrangement_fit(viewer, size.width).map(|fit| {
                    customize::geometry(
                        size.width,
                        &fit,
                        &self.reading_bar,
                        self.bar_scale(),
                        self.reading_bar_height(),
                    )
                }),
                TargetBar::FullScreen => self.arrangement_full_fit(viewer, size.width).map(|fit| {
                    customize::full_geometry(
                        size.width,
                        &fit,
                        &self.full_screen_bar,
                        self.bar_scale(),
                        self.reading_bar_height(),
                    )
                }),
            };
            let ghost = state.active_drag().map(|drag| {
                let glyph = self.ordinary_glyph(viewer, drag.item);
                let width = glyph.width_at(BarScale::Windowed) + 14.;
                let opacity = ghost_opacity(drag);
                let ink = container(glyph.image_at_opacity(BarScale::Windowed, opacity))
                    .center_x(width)
                    .center_y(36.)
                    .style(|theme| container::Style::default().color(bar::ink(theme)));
                (width, ink.into())
            });
            Element::new(Arranging {
                geometry,
                state,
                ghost,
            })
        })
        .into()
    }

    pub(in crate::pdf::window) fn customize_tray<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Element<'a, Message> {
        let Some(state) = &self.customizing else {
            return space().into();
        };
        iced::widget::responsive(move |size| {
            let (overflow, items) = match state.target {
                TargetBar::Window => {
                    let Some(fit) = self.arrangement_fit(viewer, size.width) else {
                        return space().into();
                    };
                    (!fit.hidden.is_empty(), self.reading_bar.tray())
                }
                TargetBar::FullScreen => {
                    let Some(fit) = self.arrangement_full_fit(viewer, size.width) else {
                        return space().into();
                    };
                    (!fit.hidden.is_empty(), self.full_screen_bar.tray())
                }
            };
            let drag = state.active_drag();
            let target = drag.is_some_and(|drag| drag.target == customize::Target::Tray);
            let photo = BarScale::Windowed;
            let mut tiles = iced::widget::Column::new().spacing(TILE_GAP);
            if items.is_empty() {
                tiles = tiles.push(
                    container(tray_text(
                        crate::fl!("toolbar-customize-empty"),
                        12.,
                        bar::paper_hint,
                    ))
                    .center_x(Fill)
                    .center_y(TILE_HEIGHT),
                );
            }
            for group in items.chunks(customize::columns(size.width)) {
                let mut row = iced::widget::Row::new().spacing(TILE_GAP);
                for &item in group {
                    let source = drag.is_some_and(|drag| drag.item == item);
                    let opacity = if source { 0.3 } else { 1. };
                    let ink = container(
                        self.ordinary_glyph(viewer, item)
                            .image_at_opacity(photo, opacity),
                    )
                    .center_x(Fill)
                    .center_y(38.);
                    let name = container(tray_text(item.label(), 11., move |theme| {
                        bar::ink(theme).scale_alpha(opacity)
                    }))
                    .center_x(Fill)
                    .center_y(20.);
                    let face = container(iced::widget::column![ink, name])
                        .width(TILE_WIDTH)
                        .height(TILE_HEIGHT)
                        .style(|theme| container::Style::default().color(bar::ink(theme)));
                    let tile = tray_tile(face.into(), drag.is_some());
                    row = row.push(tile);
                }
                tiles = tiles.push(row);
            }
            let tiles = container(tiles)
                .width(Fill)
                .padding(iced::Padding::default().horizontal(SIDE).bottom(BOTTOM));
            let area: Element<'_, Message> = if target {
                let ring =
                    container(space().width(Fill).height(Fill)).style(|theme: &iced::Theme| {
                        let accent = bar::accent(theme);
                        container::Style::default()
                            .background(accent.scale_alpha(if theme.extended_palette().is_dark {
                                0.10
                            } else {
                                0.06
                            }))
                            .border(
                                iced::border::rounded(12.)
                                    .width(1.5)
                                    .color(accent.scale_alpha(0.55)),
                            )
                    });
                iced::widget::stack![tiles]
                    .push_under(container(ring).padding([4, 8]).width(Fill).height(Fill))
                    .into()
            } else {
                tiles.into()
            };
            let hairline = || {
                container(space())
                    .width(Fill)
                    .height(1.)
                    .style(|theme| container::Style::default().background(bar::hairline(theme)))
            };
            container(iced::widget::column![
                hairline(),
                self.tray_header(state.target, size.width, target, overflow),
                area,
                hairline(),
            ])
            .width(Fill)
            .clip(true)
            .style(|theme| container::Style::default().background(bar::menu_fill(theme)))
            .into()
        })
        .height(Length::Shrink)
        .into()
    }

    fn tray_header(
        &self,
        bar_target: TargetBar,
        width: f32,
        target: bool,
        overflow: bool,
    ) -> Element<'_, Message> {
        let full_screen = bar_target == TargetBar::FullScreen;
        let title = if full_screen {
            crate::fl!("toolbar-customize-title-full-screen")
        } else {
            crate::fl!("toolbar-customize-title")
        };
        let main = if target {
            crate::fl!("toolbar-customize-drop-hint")
        } else if full_screen {
            crate::fl!("toolbar-customize-full-screen-hint")
        } else {
            crate::fl!("toolbar-customize-hint")
        };
        let extra = crate::fl!("toolbar-customize-overflow-hint");
        let reset = crate::fl!("toolbar-reset");
        let done = crate::fl!("toolbar-done");
        let reset_enabled = if full_screen {
            !self.full_screen_bar.is_standard()
        } else {
            !self.reading_bar.is_standard()
        };
        let done_width = measure(&done, 12.5, semibold()).ceil() + 32.;
        let reset_width = measure(&reset, 12.5, ui::font::TEXT).ceil() + 20.;
        let spare = width
            - (2. * SIDE + 8. + done_width + reset_width + measure(&title, 13., semibold()).ceil());
        let main_room = 12. + measure(&main, 12., ui::font::TEXT).ceil();
        let extra_room = if overflow {
            12. + measure(&extra, 12., ui::font::TEXT).ceil()
        } else {
            0.
        };
        let mut header =
            iced::widget::row![tray_text(title, 13., bar::title).font(semibold())].align_y(Center);
        if spare >= main_room + extra_room {
            header = header
                .push(space().width(12.))
                .push(tray_text(main, 12., bar::paper_hint));
        }
        if overflow && spare >= extra_room {
            header = header
                .push(space().width(12.))
                .push(tray_text(extra, 12., bar::paper_hint));
        }
        let reset = button(
            tray_text(reset, 12.5, move |theme| {
                if reset_enabled {
                    bar::ink(theme)
                } else {
                    bar::disabled_ink(theme)
                }
            })
            .height(Fill)
            .align_y(Center),
        )
        .width(reset_width)
        .height(28.)
        .padding([0, 10])
        .on_press_maybe(reset_enabled.then_some(Message::Customize(Customize::Reset)))
        .style(|theme, status| {
            let background = match status {
                button::Status::Hovered => Some(bar::hover_fill(theme).into()),
                button::Status::Pressed => Some(bar::pressed_fill(theme).into()),
                _ => None,
            };
            button::Style {
                background,
                border: iced::border::rounded(7.),
                ..Default::default()
            }
        });
        let done = button(
            label(done)
                .size(12.5)
                .font(semibold())
                .shaping(text::Shaping::Advanced)
                .wrapping(text::Wrapping::None)
                .height(Fill)
                .align_y(Center),
        )
        .width(done_width)
        .height(28.)
        .padding([0, 16])
        .on_press(Message::Customize(Customize::Done))
        .style(|theme, status| button::Style {
            background: Some(bar::cta_fill(theme, status).into()),
            text_color: bar::cta_ink(theme),
            border: iced::border::rounded(14.),
            ..Default::default()
        });
        let reset_tip = match (full_screen, reset_enabled) {
            (true, true) => crate::fl!("toolbar-reset-full-screen-tip"),
            (true, false) => crate::fl!("toolbar-reset-full-screen-standard-tip"),
            (false, true) => crate::fl!("toolbar-reset-tip"),
            (false, false) => crate::fl!("toolbar-reset-standard-tip"),
        };
        // Keep the buttons reachable when there is no room for the heading.
        let buttons = iced::widget::row![bar::hover(reset, reset_tip), done]
            .spacing(8.)
            .align_y(Center);
        if spare < 0. {
            header = iced::widget::Row::new().align_y(Center);
        }
        container(header.push(space::horizontal()).push(buttons))
            .padding([
                0.,
                SIDE.min(((width - done_width - reset_width - 8.) / 2.).max(0.)),
            ])
            .width(Fill)
            .height(HEADER)
            .align_y(Center)
            .into()
    }
}

fn tray_text<'a>(
    value: String,
    size: f32,
    color: impl Fn(&iced::Theme) -> Color + 'a,
) -> text::Text<'a> {
    label(value)
        .size(size)
        .shaping(text::Shaping::Advanced)
        .wrapping(text::Wrapping::None)
        .style(move |theme| text::Style {
            color: Some(color(theme)),
        })
}

fn ghost_opacity(drag: customize::Drag) -> f32 {
    if drag.source == customize::Source::Tray && drag.target == customize::Target::Nowhere {
        0.60
    } else {
        0.95
    }
}

pub(in crate::pdf::window) fn tray_tile(
    face: Element<'_, Message>,
    dragging: bool,
) -> Element<'_, Message> {
    if dragging {
        face
    } else {
        bar::hover(
            iced::widget::mouse_area(
                iced::widget::stack![face].push_under(Element::new(TrayHover)),
            )
            .interaction(mouse::Interaction::Grab),
            crate::fl!("toolbar-customize-tile-tip"),
        )
    }
}

struct TrayHover;

impl Widget<Message, iced::Theme, iced::Renderer> for TrayHover {
    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }
    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }
    fn draw(
        &self,
        _: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        _: &renderer::Style,
        layout: WidgetLayout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
    ) {
        if cursor.is_over(layout.bounds()) {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: layout.bounds(),
                    border: iced::border::rounded(10.),
                    ..Default::default()
                },
                bar::field(theme),
            );
        }
    }
}

struct Arranging<'a> {
    geometry: Option<customize::Geometry>,
    state: &'a customize::Customizing,
    ghost: Option<(f32, Element<'a, Message>)>,
}

// Iced can deliver several pointer events before it rebuilds the view.
struct HeldPress(bool);

impl Widget<Message, iced::Theme, iced::Renderer> for Arranging<'_> {
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<HeldPress>()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(HeldPress(false))
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }

    fn children(&self) -> Vec<Tree> {
        self.ghost.iter().map(|(_, ink)| Tree::new(ink)).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.state.downcast_mut::<HeldPress>().0 = self.state.drag.is_some();
        if let Some((_, ink)) = &self.ghost {
            tree.diff_children(std::slice::from_ref(ink));
        } else {
            tree.children.clear();
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let drag = self.state.active_drag();
        let children = self.ghost.iter_mut().zip(drag).map(|((width, ink), drag)| {
            // Keep the pointer at least 4 pt inside the narrower floating tile
            // even when a wide tray tile was grabbed near its outer edge.
            let max_x = (*width / 2. - 4.).max(0.);
            let grab = Vector::new(
                drag.grab.x.clamp(-max_x, max_x),
                drag.grab.y.clamp(-14., 14.),
            );
            ink.as_widget_mut()
                .layout(
                    &mut tree.children[0],
                    renderer,
                    &layout::Limits::new(Size::ZERO, Size::new(*width, 36.)),
                )
                .move_to(drag.at - grab - Vector::new(*width / 2., 18.))
        });
        layout::Node::with_children(limits.max(), children.collect())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: WidgetLayout<'_>,
        cursor: mouse::Cursor,
        _: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let Some(geometry) = &self.geometry else {
            shell.publish(Message::Customize(Customize::Done));
            return;
        };
        let bounds = layout.bounds();
        let window = Size::new(
            viewport.x + viewport.width - bounds.x,
            viewport.y + viewport.height - bounds.y,
        );
        let within_column = |p: Point| Point::new(p.x - bounds.x, p.y - bounds.y);
        let at = cursor
            .position()
            .filter(|&p| viewport.contains(p))
            .map(within_column);
        let held = &mut tree.state.downcast_mut::<HeldPress>().0;
        let event = match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(at) = at.filter(|&at| {
                    geometry.bar.contains(at)
                        || (geometry.tray.contains(at)
                            && geometry.tiles.iter().any(|(_, rect)| rect.contains(at)))
                }) else {
                    return;
                };
                *held = geometry
                    .tools
                    .iter()
                    .chain(&geometry.tiles)
                    .any(|(_, rect)| rect.contains(at));
                Customize::Press(at, bounds.width)
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if *held => {
                // The reading column can be narrower than the window.
                let at = within_column(*position);
                if viewport.contains(*position) {
                    Customize::Move(at, bounds.width, window)
                } else {
                    Customize::Leave
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *held => {
                *held = false;
                Customize::Release(at, bounds.width, window)
            }
            Event::Mouse(mouse::Event::CursorLeft) if *held => Customize::Leave,
            Event::Window(iced::window::Event::Unfocused) if *held => {
                *held = false;
                shell.publish(Message::Customize(Customize::Release(
                    None,
                    bounds.width,
                    window,
                )));
                return;
            }
            _ => return,
        };
        shell.capture_event();
        shell.publish(Message::Customize(event));
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: WidgetLayout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &iced::Renderer,
    ) -> mouse::Interaction {
        if self.state.active_drag().is_some() {
            return mouse::Interaction::Grabbing;
        }
        if let Some(g) = &self.geometry
            && let Some(at) = cursor.position_in(layout.bounds())
            && g.bar.contains(at)
            && !g.tools.iter().any(|(_, rect)| rect.contains(at))
        {
            return mouse::Interaction::Idle;
        }
        // Tool and tile faces report Grab so iced still gives them the
        // pointer for their hover paint and timed tooltip.
        mouse::Interaction::None
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: WidgetLayout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let (Some(geometry), Some(drag)) = (&self.geometry, self.state.active_drag()) else {
            return;
        };
        let bounds = layout.bounds();
        if let customize::Target::Gap(gap) = drag.target {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle::new(
                        Point::new(
                            bounds.x + gap.x - 1.,
                            bounds.y + geometry.bar.height / 2. - 15.,
                        ),
                        Size::new(2., 30.),
                    ),
                    border: iced::border::rounded(1.),
                    ..Default::default()
                },
                bar::accent(theme),
            );
        }
        if let Some((_, ink)) = &self.ghost {
            let ghost = layout.children().next().unwrap();
            let opacity = ghost_opacity(drag);
            renderer.fill_quad(
                renderer::Quad {
                    bounds: ghost.bounds(),
                    border: iced::border::rounded(10.)
                        .width(1.)
                        .color(bar::hairline(theme).scale_alpha(opacity)),
                    shadow: Shadow {
                        color: Color::BLACK.scale_alpha(0.14 * opacity),
                        offset: Vector::new(0., 4.),
                        blur_radius: 12.,
                    },
                    ..Default::default()
                },
                bar::menu_fill(theme).scale_alpha(opacity),
            );
            ink.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                ghost,
                cursor,
                viewport,
            );
        }
    }
}
