//! One editor and one input layer span the reading bar and the markup strip.
//! The document stays in its original widget tree underneath the sheet.
use super::customize::{self, Customize, FullLayout, Geometry, TargetBar};
use super::*;
use crate::pdf::window::markup_ui::arranging::SheetLayout;
use iced::advanced::{
    Clipboard, Layout as WidgetLayout, Renderer as _, Shell, Widget, layout, renderer, widget::Tree,
};
use iced::{Event, Point, Rectangle, Shadow, Size, Vector, mouse};
use prev_store::settings::{Favorite, MarkupBar, MarkupItem, Settings};

#[derive(Clone, Debug)]
pub struct ToolbarSettings {
    window: Layout,
    full: FullLayout,
    markup: MarkupBar,
    favorites: Vec<Favorite>,
}

impl ToolbarSettings {
    pub fn store(&self, settings: &mut Settings) {
        settings.reading_bar = self.window.to_settings();
        settings.reading_bar_full_screen = self.full.to_settings();
        settings.markup_bar = (self.markup != MarkupBar::default()).then(|| self.markup.clone());
        settings.toolbar_favorites.clone_from(&self.favorites);
    }
}

impl PdfWindow {
    pub fn set_toolbar_settings(&mut self, settings: &Settings) {
        self.reading_bar = Layout::from_settings(settings.reading_bar.as_ref());
        self.full_screen_bar = FullLayout::from_settings(settings.reading_bar_full_screen.as_ref());
        self.markup_layout = settings.markup_bar.clone().unwrap_or_default();
        self.refresh_favorites(&settings.toolbar_favorites);
        self.prune_missing_favorites();
    }

    pub(in crate::pdf::window) fn prune_missing_favorites(&mut self) {
        let present = |item: &MarkupItem| match item {
            MarkupItem::Favorite(id) => self.toolbar_favorites.iter().any(|f| f.id == *id),
            _ => true,
        };
        self.markup_layout.items.retain(present);
        for zone in [
            &mut self.reading_bar.left,
            &mut self.reading_bar.right,
            &mut self.full_screen_bar.left,
            &mut self.full_screen_bar.middle,
            &mut self.full_screen_bar.right,
        ] {
            zone.retain(|item| present(&item.on_strip()));
        }
    }

    pub(in crate::pdf::window) fn toolbar_changed(&self) -> Task<Message> {
        Task::done(Message::ToolbarChanged(Box::new(ToolbarSettings {
            window: self.reading_bar.clone(),
            full: self.full_screen_bar.clone(),
            markup: self.markup_layout.clone(),
            favorites: self.toolbar_favorites.clone(),
        })))
    }

    pub(in crate::pdf::window) fn catalog_items(&self, target: TargetBar) -> Vec<Item> {
        self.toolbar_favorites
            .iter()
            .map(|f| Item::Markup(MarkupItem::Favorite(f.id)))
            .chain(MarkupItem::TOOLS.into_iter().map(Item::Markup))
            .chain(Item::ALL.into_iter().filter(|i| {
                target == TargetBar::Window || !matches!(i, Item::OnePage | Item::TwoPages)
            }))
            .chain(MarkupItem::SETTINGS.into_iter().map(Item::Markup))
            .collect()
    }

    pub(in crate::pdf::window) fn main_has(&self, target: TargetBar, item: Item) -> bool {
        match target {
            TargetBar::Window => self.reading_bar.location(item).is_some(),
            TargetBar::FullScreen => self.full_screen_bar.location(item).is_some(),
        }
    }

    pub(in crate::pdf::window) fn main_standard(&self, target: TargetBar) -> bool {
        match target {
            TargetBar::Window => self.reading_bar.is_standard(),
            TargetBar::FullScreen => self.full_screen_bar.is_standard(),
        }
    }

    pub(in crate::pdf::window) fn tool_name(&self, item: Item) -> String {
        if let Item::Markup(MarkupItem::Favorite(id)) = item {
            return self
                .favorite(id)
                .map(|f| f.name.clone())
                .unwrap_or_default();
        }
        item.label()
    }

    /// Widening can change the displayed toolbar while Customize stays open.
    /// Discard a drag from the previous row, but keep any favorite being typed.
    pub fn resize_customizer(&mut self, width: f32) {
        let Some(state) = self.customizing.as_ref() else {
            return;
        };
        let Some(viewer) = self.viewer() else {
            return;
        };
        let target = if self.arrangement_full_fit(viewer, width).is_some() {
            TargetBar::FullScreen
        } else {
            TargetBar::Window
        };
        if state.target != target {
            self.customizing = Some(Customizing::for_target(target));
        }
    }

    fn toolbar_geometry(&self, viewer: &PdfViewer, size: Size) -> Option<Geometry> {
        let state = self.customizing.as_ref()?;
        let width = size.width;
        let h = self.reading_bar_height();
        let mut geometry = match state.target {
            TargetBar::Window => customize::geometry(
                width,
                &self.arrangement_fit(viewer, width)?,
                &self.reading_bar,
                self.bar_scale(),
                h,
            ),
            TargetBar::FullScreen => customize::full_geometry(
                width,
                &self.arrangement_full_fit(viewer, width)?,
                &self.full_screen_bar,
                self.bar_scale(),
                h,
            ),
        };
        let available = Size::new(width, size.height - h);
        if self.markup_customizing.is_some() {
            geometry.tray = markup_ui::arranging::editor_rect(available) + Vector::new(0., h);
            return Some(geometry);
        }
        let sheet = SheetLayout::compute(
            available,
            state.scroll_y,
            state.target,
            &self.toolbar_favorites,
        );
        sheet.attach(&mut geometry, &self.markup_layout);
        Some(geometry)
    }

    pub(in crate::pdf::window) fn customize(&mut self, event: Customize) -> Task<Message> {
        if matches!(event, Customize::Open) {
            if !self.can_customize_toolbar() || self.is_customizing() {
                return Task::none();
            }
            self.close_overflow();
            self.menu = None;
            self.name_popover = None;
            self.laser.options_open = false;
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
                self.commit_typing(),
                search,
                unfocus_widget(self.page_input_id.clone()),
                unfocus_widget(self.name_popover_id.clone()),
            ]);
        }
        if matches!(event, Customize::Done) {
            self.cancel_customizing();
            return Task::none();
        }
        if self.markup_customizing.is_some() {
            return Task::none();
        }
        let input = match &event {
            Customize::Press(_, size) | Customize::Move(_, size) | Customize::Release(_, size) => {
                let Some(geometry) = self.viewer().and_then(|v| self.toolbar_geometry(v, *size))
                else {
                    self.cancel_customizing();
                    return Task::none();
                };
                Some(geometry)
            }
            _ => None,
        };
        let Some(target) = self.customizing.as_ref().map(|s| s.target) else {
            return Task::none();
        };
        let viewport = if let Customize::Tab { size, .. } = &event {
            Some(Size::new(
                size.width,
                size.height - self.reading_bar_height(),
            ))
        } else {
            None
        };
        let tray = if matches!(
            event,
            Customize::Tab { .. } | Customize::Key(_) | Customize::BackTab
        ) {
            self.catalog_items(target)
        } else {
            Vec::new()
        };
        let state = self.customizing.as_mut().unwrap();
        let changed = match event {
            Customize::Press(point, _) => {
                let g = input.as_ref().unwrap();
                match state.target {
                    TargetBar::Window => state.press(point, g, &self.reading_bar),
                    TargetBar::FullScreen => state.press_full(point, g, &self.full_screen_bar),
                };
                false
            }
            Customize::Move(point, size) => {
                state.moved(point, input.as_ref().unwrap(), size);
                false
            }
            Customize::Release(point, size) => state.released(
                point,
                input.as_ref().unwrap(),
                size,
                &mut self.reading_bar,
                &mut self.full_screen_bar,
                &mut self.markup_layout,
            ),
            Customize::Leave => {
                state.left_window();
                false
            }
            Customize::Scroll(y) => {
                state.scroll_y = y.max(0.);
                false
            }
            Customize::Key(_) | Customize::BackTab | Customize::Tab { .. } => {
                let reverse = matches!(
                    event,
                    Customize::BackTab | Customize::Tab { backward: true, .. }
                );
                let key = if let Customize::Key(key) = event {
                    key
                } else {
                    Key::Named(Named::Tab)
                };
                state.keyboard(
                    &key,
                    reverse,
                    &mut self.reading_bar,
                    &mut self.full_screen_bar,
                    &mut self.markup_layout,
                    &tray,
                )
            }
            Customize::Reset | Customize::ResetStrip => {
                let mut changed = self.markup_layout != MarkupBar::default();
                self.markup_layout = MarkupBar::default();
                state.drag = None;
                state.selected = None;
                state.tray_selected = None;
                if matches!(event, Customize::Reset) {
                    match target {
                        TargetBar::Window => {
                            changed |= !self.reading_bar.is_standard();
                            self.reading_bar = Layout::standard();
                        }
                        TargetBar::FullScreen => {
                            changed |= !self.full_screen_bar.is_standard();
                            self.full_screen_bar = FullLayout::standard();
                        }
                    }
                }
                changed
            }
            Customize::Open | Customize::Done => unreachable!(),
        };
        if let Some(size) = viewport
            && let Some(item) = state.tray_selected
            && let Some(y) =
                SheetLayout::compute(size, state.scroll_y, target, &self.toolbar_favorites)
                    .reveal(item.on_strip())
        {
            state.scroll_y = y;
            return iced::widget::operation::scroll_to(
                "toolbar-catalog",
                iced::widget::scrollable::AbsoluteOffset { x: 0., y },
            );
        }
        if changed {
            self.toolbar_changed()
        } else {
            Task::none()
        }
    }

    pub(in crate::pdf::window) fn arrange_layer<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Element<'a, Message> {
        let Some(state) = &self.customizing else {
            return space().into();
        };
        let sheet = iced::widget::column![
            space().height(self.reading_bar_height()),
            iced::widget::opaque(self.arranging_markup(viewer))
        ]
        .width(Fill)
        .height(Fill);
        let input = iced::widget::responsive(move |size| {
            let geometry = self.toolbar_geometry(viewer, size);
            let ghost = state.active_drag().map(|drag| {
                let name = drag
                    .item
                    .map(|item| self.tool_name(item))
                    .unwrap_or_else(|| crate::fl!("toolbar-reset-strip"));
                let width = (measure(&name, 12., ui::font::TEXT).ceil() + 22.).clamp(72., 220.);
                let label = label(fit_text(&name, 12., width - 18.))
                    .size(12.)
                    .wrapping(text::Wrapping::None);
                let ink = container(label)
                    .center_x(width)
                    .center_y(36.)
                    .style(|theme| container::Style::default().color(bar::ink(theme)));
                (width, ink.into())
            });
            Element::new(Arranging {
                geometry,
                state,
                ghost,
                editing: self.markup_customizing.is_some(),
            })
        });
        iced::widget::stack![sheet, input]
            .width(Fill)
            .height(Fill)
            .into()
    }
}

fn ghost_opacity(drag: customize::Drag) -> f32 {
    if drag.source == customize::Source::Tray && drag.target == customize::Target::Nowhere {
        0.6
    } else {
        0.95
    }
}

struct Arranging<'a> {
    geometry: Option<customize::Geometry>,
    editing: bool,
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
        // The app normally uses Tab to move between document text fields.
        // Keep both directions inside the sheet, including the editor.
        if let Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: Key::Named(key),
            modifiers,
            ..
        }) = event
            && !modifiers.command()
            && !modifiers.control()
        {
            let message = match key {
                Named::Tab if !modifiers.alt() => {
                    if self.editing {
                        Message::Favorite(FavoriteEvent::Focus(modifiers.shift()))
                    } else {
                        Message::Customize(Customize::Tab {
                            backward: modifiers.shift(),
                            size: layout.bounds().size(),
                        })
                    }
                }
                Named::Escape if self.editing => Message::Favorite(FavoriteEvent::Escape),
                Named::Enter if modifiers.alt() && !self.editing => {
                    let event = match self.state.tray_selected.or(self.state.selected) {
                        Some(Item::Markup(MarkupItem::Favorite(id))) => FavoriteEvent::Edit(id),
                        _ => FavoriteEvent::New,
                    };
                    Message::Favorite(event)
                }
                _ => return,
            };
            shell.publish(message);
            shell.capture_event();
            return;
        }
        let bounds = layout.bounds();
        let window = bounds.size();
        let within_column = |p: Point| Point::new(p.x - bounds.x, p.y - bounds.y);
        let at = cursor
            .position()
            .filter(|&p| viewport.contains(p))
            .map(within_column);
        let held = &mut tree.state.downcast_mut::<HeldPress>().0;
        let event = match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(at) = at.filter(|p| Rectangle::with_size(window).contains(*p)) else {
                    return;
                };
                if self.editing {
                    if geometry.bar.contains(at) {
                        shell.capture_event();
                    }
                    return;
                }
                *held = geometry
                    .tools
                    .iter()
                    .chain(&geometry.strip_tools)
                    .chain(&geometry.tiles)
                    .any(|(_, rect)| rect.contains(at))
                    || geometry.defaults.is_some_and(|rect| rect.contains(at));
                if !*held && at.y >= geometry.tray.y {
                    if !geometry.tray.contains(at) {
                        shell.publish(Message::Customize(Customize::Done));
                        shell.capture_event();
                    }
                    return;
                }
                Customize::Press(at, window)
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if *held => {
                // The reading column can be narrower than the window.
                let at = within_column(*position);
                if viewport.contains(*position) {
                    Customize::Move(at, window)
                } else {
                    Customize::Leave
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *held => {
                *held = false;
                Customize::Release(at, window)
            }
            Event::Mouse(mouse::Event::CursorLeft) if *held => Customize::Leave,
            Event::Window(iced::window::Event::Unfocused) if *held => {
                *held = false;
                shell.publish(Message::Customize(Customize::Release(None, window)));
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
        let Some(geometry) = &self.geometry else {
            return;
        };
        let bounds = layout.bounds();
        let Some(drag) = self.state.active_drag() else {
            if !self.editing
                && let Some(item) = self.state.tray_selected
                && let Some((_, rect)) = geometry.tiles.iter().find(|(i, _)| *i == item)
            {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: *rect + Vector::new(bounds.x, bounds.y),
                        border: iced::border::rounded(12.)
                            .width(2.)
                            .color(bar::accent(theme)),
                        ..Default::default()
                    },
                    Color::TRANSPARENT,
                );
            }
            return;
        };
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
        if let customize::Target::Strip { x, dock, .. } = drag.target {
            let y = bounds.y + geometry.bar.height;
            if let Some((left, right)) = dock {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: Rectangle::new(
                            Point::new(bounds.x + left - 2., y + 4.),
                            Size::new(right - left + 4., 32.),
                        ),
                        border: iced::border::rounded(8.)
                            .width(1.5)
                            .color(bar::accent(theme)),
                        ..Default::default()
                    },
                    bar::accent(theme).scale_alpha(0.12),
                );
            }
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle::new(
                        Point::new(bounds.x + x - 1., y + 5.),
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

#[cfg(test)]
mod unified;
