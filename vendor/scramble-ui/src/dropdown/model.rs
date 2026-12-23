use super::*;

/// A line in the menu.
pub enum Entry<Message> {
    Item {
        icon: Option<Icon>,
        label: String,
        message: Message,
        /// Shown as the one picked.
        checked: bool,
    },
    /// A line between groups of items.
    Divider,
    /// A small heading over a group of items.
    Heading(String),
    /// A line of quiet text, such as a note that the menu is empty.
    Note(String),
    /// A picture with its label under it, such as a saved signature, and
    /// optionally a small action beside it that leaves the menu open.
    Picture {
        image: iced::widget::image::Handle,
        label: String,
        message: Message,
        action: Option<Action<Message>>,
    },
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

    /// The item with an icon before its label.
    pub fn icon(mut self, glyph: Icon) -> Self {
        if let Entry::Item { icon, .. } = &mut self {
            *icon = Some(glyph);
        }
        self
    }

    /// The item shown as the one picked, or not.
    pub fn checked(mut self, picked: bool) -> Self {
        if let Entry::Item { checked, .. } = &mut self {
            *checked = picked;
        }
        self
    }
}
