use super::*;

/// The pointer a surface under the cursor shows: at least the arrow, never
/// hidden and never left to what lies beneath.
pub(super) fn claim(
    interaction: mouse::Interaction,
    cursor: Cursor,
    surfaces: &[Rectangle],
) -> mouse::Interaction {
    if surfaces.iter().any(|surface| cursor.is_over(*surface)) {
        interaction.max(mouse::Interaction::Idle)
    } else {
        interaction
    }
}

/// A popover's surface, and the menus and hover tips opened from it (Page
/// Tools or Open File from More, Open in New Tab from Open File), each owning
/// the pointer over the menu surfaces beneath it as well as its own.
///
/// iced asks only the innermost of nested overlays for the pointer, so a
/// submenu that left the menus beneath to answer let the page under them all
/// decide, and an Eraser or the Laser hid it. iced also asks the same question
/// to decide which menu the pointer is over: a submenu answering "arrow" over
/// a menu beneath would take that menu's clicks, hover and highlight away.
/// So the submenu hands the real pointer back (`handback`), and each menu
/// beneath passes it on down until it reaches the menu that would have
/// answered for it on its own, at any depth. That menu gets clicks, hover and
/// drawing exactly as before.
///
/// Only popover surfaces count as menus. A group of overlays (two submenus
/// side by side, or one in a column of rows) spans the whole window in iced's
/// layout, and a hover tip is not a menu: neither covers the page.
pub(super) struct Covered<'a, M> {
    inner: iced_overlay::Element<'a, M, Theme, iced::Renderer>,
    /// The popover surfaces of the menus this one was opened from.
    covered: Vec<Rectangle>,
    /// Whether this overlay's own surface owns the pointer: a popover's,
    /// not a hover tip's.
    own: bool,
    /// Where the pointer is when a menu opened from this one answered for it
    /// over this one or the menus beneath.
    handback: Rc<Cell<Option<Point>>>,
    /// The `handback` of the menu this one was opened from.
    report: Option<Rc<Cell<Option<Point>>>>,
}

impl<'a, M: 'a> Covered<'a, M> {
    /// A popover's surface, at the top of its menus.
    pub(super) fn surface(
        inner: iced_overlay::Element<'a, M, Theme, iced::Renderer>,
    ) -> iced_overlay::Element<'a, M, Theme, iced::Renderer> {
        iced_overlay::Element::new(Box::new(Self {
            inner,
            covered: Vec::new(),
            own: true,
            handback: Rc::default(),
            report: None,
        }))
    }

    /// The pointer this overlay would answer with on its own: what its
    /// content asks for, at least the arrow over its own popover surface.
    fn own_answer(
        &self,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let interaction = self
            .inner
            .as_overlay()
            .mouse_interaction(layout, cursor, renderer);
        if self.own {
            claim(interaction, cursor, &[layout.bounds()])
        } else {
            interaction
        }
    }

    /// The pointer for this menu's own update and drawing: the real one
    /// when a menu opened from it answered for the pointer over the menus
    /// beneath. If this menu would not answer for that spot itself, the menu
    /// it was opened from gets the real pointer too.
    fn handed_back(&self, cursor: Cursor, layout: Layout<'_>, renderer: &iced::Renderer) -> Cursor {
        match (cursor, self.handback.get()) {
            (Cursor::Unavailable, Some(position)) => {
                if let Some(report) = &self.report
                    && self.own_answer(layout, Cursor::Available(position), renderer)
                        == mouse::Interaction::None
                {
                    report.set(Some(position));
                }
                Cursor::Available(position)
            }
            _ => cursor,
        }
    }
}

impl<M> iced_overlay::Overlay<M, Theme, iced::Renderer> for Covered<'_, M> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        self.inner.as_overlay_mut().layout(renderer, bounds)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
    ) {
        let cursor = self.handed_back(cursor, layout, renderer);
        self.inner
            .as_overlay()
            .draw(renderer, theme, style, layout, cursor);
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.inner
            .as_overlay_mut()
            .operate(layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        let cursor = self.handed_back(cursor, layout, renderer);
        self.inner
            .as_overlay_mut()
            .update(event, layout, cursor, renderer, clipboard, shell);
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let interaction = self.own_answer(layout, cursor, renderer);
        if interaction == mouse::Interaction::None
            && let Some(position) = cursor.position()
            && self
                .covered
                .iter()
                .any(|surface| surface.contains(position))
        {
            if let Some(report) = &self.report {
                report.set(Some(position));
            }
            return mouse::Interaction::Idle;
        }
        interaction
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &iced::Renderer,
    ) -> Option<iced_overlay::Element<'c, M, Theme, iced::Renderer>> {
        // iced asks for the nested menu before every pass over this one.
        self.handback.set(None);
        let mut covered = self.covered.clone();
        if self.own {
            covered.push(layout.bounds());
        }
        let report = Some(self.handback.clone());
        let mut beneath = BENEATH.with_borrow(Clone::clone);
        beneath.surfaces.extend(covered.iter().copied());
        beneath.handback = report.clone();
        let outer = BENEATH.replace(beneath);
        let inner = self.inner.as_overlay_mut().overlay(layout, renderer);
        BENEATH.set(outer);
        let inner = inner?;
        Some(iced_overlay::Element::new(Box::new(Covered {
            inner,
            covered,
            own: false,
            handback: Rc::default(),
            report,
        })))
    }

    fn index(&self) -> f32 {
        self.inner.as_overlay().index()
    }
}
