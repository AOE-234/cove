use super::*;

impl Kind {
    pub fn margin(self) -> f32 {
        match self {
            Self::Page | Self::Sidebar => 4.5,
            Self::Menu => 3.,
        }
    }
    pub(super) fn hover_zone(self) -> f32 {
        match self {
            Self::Menu => 9.,
            Self::Page | Self::Sidebar => ZONE,
        }
    }
    pub(super) fn grab_zone(self) -> f32 {
        self.hover_zone().min(GRAB)
    }
    pub fn width(self, t: f32) -> f32 {
        self.rest() + (self.wide() - self.rest()) * t.clamp(0., 1.)
    }
    pub fn rest(self) -> f32 {
        match self {
            Self::Page | Self::Sidebar => 3.5,
            Self::Menu => 3.,
        }
    }
    pub(super) fn wide(self) -> f32 {
        match self {
            // The resting bar stays 3.5 pt; hovered, it grows to 9 pt.
            Self::Page | Self::Sidebar => 9.,
            Self::Menu => 6.,
        }
    }
    fn inset(self) -> (f32, f32) {
        match self {
            Self::Page => (6., 12.),
            Self::Menu | Self::Sidebar => (6., 6.),
        }
    }
    pub fn native(self) -> scrollable::Scrollbar {
        scrollable::Scrollbar::default()
            .width(self.rest())
            .scroller_width(self.rest())
            .margin(self.margin())
    }
}

impl Rail {
    pub(super) fn from_layout(layout: Layout<'_>, offset: f32, kind: Kind) -> Option<Self> {
        let bounds = layout.bounds();
        let content = layout.children().next()?.bounds();
        if content.height <= bounds.height || bounds.height <= 0. {
            return None;
        }
        // iced reserves the last eight points for the horizontal rail when visible.
        let height = bounds.height
            - if kind == Kind::Page && content.width > bounds.width {
                8.
            } else {
                0.
            };
        if height <= 0. {
            return None;
        }
        let (top_inset, bottom_inset) = kind.inset();
        let (vis_top, vis_height) = if height > top_inset + bottom_inset + 1. {
            (top_inset, height - top_inset - bottom_inset)
        } else {
            (0., height)
        };
        let natural_native = height * bounds.height / content.height;
        let native = natural_native.max(2.).min(height);
        let natural_visual = vis_height * bounds.height / content.height;
        let thumb = natural_visual.max(32.).min(vis_height);
        let fraction = (offset / (content.height - bounds.height)).clamp(0., 1.);
        let native_track = Rectangle {
            x: bounds.x + bounds.width - ZONE,
            y: bounds.y,
            width: ZONE,
            height,
        };
        let visual = Rectangle {
            x: native_track.x,
            y: bounds.y + vis_top,
            width: ZONE,
            height: vis_height,
        };
        let edge = |width| Rectangle {
            x: bounds.x + bounds.width - width,
            y: bounds.y,
            width,
            height,
        };
        let native_x = bounds.x + bounds.width - kind.margin() - kind.rest() / 2.;
        Some(Self {
            kind,
            native_track,
            visual,
            hover: edge(kind.hover_zone()),
            grab: edge(kind.grab_zone()),
            native_x,
            native,
            thumb,
            position: visual.y + (vis_height - thumb) * fraction,
        })
    }
    /// Pure visual geometry for `(track, thumb, corner_radius)` at expansion `t` in `[0, 1]`.
    pub(super) fn geometry(&self, t: f32) -> (Rectangle, Rectangle, f32) {
        let w = self.kind.width(t);
        let track = Rectangle {
            x: self.visual.x + ZONE - self.kind.margin() - w,
            width: w,
            ..self.visual
        };
        let thumb = Rectangle {
            y: self.position,
            height: self.thumb,
            ..track
        };
        (track, thumb, w / 2.)
    }
    /// Give iced the equivalent point on its native thumb. Pressing anywhere
    /// on the extended thumb grabs it in place, including in very long PDFs.
    pub(super) fn native_cursor(&self, y: f32, grab: f32) -> Cursor {
        let travel = self.visual.height - self.thumb;
        let fraction = if travel > 0. {
            (y - self.visual.y - grab * self.thumb) / travel
        } else {
            0.
        };
        Cursor::Available(Point::new(
            self.native_x,
            self.native_track.y
                + self.native / 2.
                + fraction.clamp(0., 1.) * (self.native_track.height - self.native),
        ))
    }
}
