use super::*;

/// How the button looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    /// Plain until pointed at, as a table's heading; the default.
    #[default]
    Quiet,
    /// Outlined, for a form that boxes its fields.
    Outlined,
}

/// A line in the menu.
pub enum Entry<Message> {
    Item {
        icon: Option<Icon>,
        label: String,
        message: Message,
        /// Shown as the one picked.
        checked: bool,
        /// Choosing it leaves the menu open, as for a style to try.
        stays: bool,
        /// A small icon after its label, marking what kind of item it is.
        badge: Option<Icon>,
    },
    /// A line between groups of items.
    Divider,
    /// A small heading over a group of items.
    Heading(String),
    /// A line of quiet text, such as a note that the menu is empty.
    Note(String),
    /// Round color swatches in rows of `columns`; a swatch without a color
    /// stands for none.
    Swatches {
        swatches: Vec<Swatch<Message>>,
        columns: usize,
        stays: bool,
    },
    /// A row of connected buttons, one of them picked, such as sizes or
    /// alignments.
    Segments {
        segments: Vec<Segment<Message>>,
        stays: bool,
    },
    /// A picture with its label under it, such as a saved signature, and
    /// optionally a small action beside it that leaves the menu open.
    Picture {
        image: iced::widget::image::Handle,
        label: String,
        message: Message,
        action: Option<Action<Message>>,
    },
}

/// A swatch in [`Entry::Swatches`].
pub struct Swatch<Message> {
    pub color: Option<Color>,
    pub selected: bool,
    pub message: Message,
}

/// A button in [`Entry::Segments`]: its icon, or its label when it has
/// none.
pub struct Segment<Message> {
    pub icon: Option<Icon>,
    pub label: String,
    pub selected: bool,
    pub message: Message,
}

/// The small icon button beside an [`Entry::Picture`], with its tooltip.
pub struct Action<Message> {
    pub icon: Icon,
    pub label: String,
    pub message: Message,
}

impl<Message> Entry<Message> {
    /// An item that sends `message` when chosen.
    pub fn item(label: impl Into<String>, message: Message) -> Self {
        Entry::Item {
            icon: None,
            label: label.into(),
            message,
            checked: false,
            stays: false,
            badge: None,
        }
    }

    pub fn divider() -> Self {
        Entry::Divider
    }

    pub fn heading(label: impl Into<String>) -> Self {
        Entry::Heading(label.into())
    }

    pub fn note(text: impl Into<String>) -> Self {
        Entry::Note(text.into())
    }

    /// Swatches in rows of `columns`.
    pub fn swatches(swatches: Vec<Swatch<Message>>, columns: usize) -> Self {
        Entry::Swatches {
            swatches,
            columns: columns.max(1),
            stays: false,
        }
    }

    pub fn segments(segments: Vec<Segment<Message>>) -> Self {
        Entry::Segments {
            segments,
            stays: false,
        }
    }

    /// A picture that sends `message` when chosen.
    pub fn picture(
        image: iced::widget::image::Handle,
        label: impl Into<String>,
        message: Message,
    ) -> Self {
        Entry::Picture {
            image,
            label: label.into(),
            message,
            action: None,
        }
    }

    /// The picture with a small action beside it.
    pub fn action(mut self, glyph: Icon, label: impl Into<String>, message: Message) -> Self {
        if let Entry::Picture { action, .. } = &mut self {
            *action = Some(Action {
                icon: glyph,
                label: label.into(),
                message,
            });
        }
        self
    }

    /// Choosing this entry leaves the menu open, to try a few.
    pub fn keep_open(mut self) -> Self {
        if let Entry::Item { stays, .. }
        | Entry::Swatches { stays, .. }
        | Entry::Segments { stays, .. } = &mut self
        {
            *stays = true;
        }
        self
    }

    /// The item with an icon before its label.
    pub fn icon(mut self, glyph: Icon) -> Self {
        if let Entry::Item { icon, .. } = &mut self {
            *icon = Some(glyph);
        }
        self
    }

    /// The item shown as the one picked, or not.
    /// The item with a small icon after its label, in the accent color,
    /// marking what kind of item it is, as a flare for an effect drawn on
    /// the graphics card.
    pub fn badge(mut self, glyph: Icon) -> Self {
        if let Entry::Item { badge, .. } = &mut self {
            *badge = Some(glyph);
        }
        self
    }

    pub fn checked(mut self, picked: bool) -> Self {
        if let Entry::Item { checked, .. } = &mut self {
            *checked = picked;
        }
        self
    }
}
