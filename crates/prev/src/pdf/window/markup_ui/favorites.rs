//! A favorite is a saved recipe for a new mark. The editor copies tool
//! settings, never a student's annotation, clipboard or open draft.
mod keyboard;
use super::*;
use crate::ui::color_picker::{format_hex, parse_hex};
use iced::Size;
use iced::widget::{Column, Row, button as action, scrollable};
use prev_store::settings::{
    Favorite, FavoriteFont, FavoriteStyle, HighlightStyle, MarkupItem, MarkupTools,
};

#[derive(Clone, Debug)]
pub enum FavoriteEvent {
    New,
    Edit(u32),
    Name(String),
    Tool(MarkupItem),
    Color(String),
    Size(String),
    Font(FavoriteFont),
    Highlight(HighlightStyle),
    Feedback(String),
    Save,
    Remove,
    Cancel,
    Escape,
    Focus(bool),
    Use(u32),
}

use FavoriteEvent as Event;
use FavoriteStyle as Style;

pub(in crate::pdf::window) struct Draft {
    favorite: Favorite,
    existing: bool,
    color: String,
    size: String,
    confirm_remove: bool,
}

fn initial_style(viewer: &PdfViewer, item: MarkupItem) -> ([u8; 3], Style) {
    let edit = &viewer.edit;
    match item {
        MarkupItem::Highlight => (
            edit.highlight_color(edit.highlight_style()).channels(),
            Style::Highlight {
                style: edit.tools.highlight_style,
            },
        ),
        MarkupItem::Text => (
            edit.text_style.text_color.channels(),
            Style::Text {
                font: edit.tools.text_font,
                size: edit.text_style.font_size,
                text: String::new(),
            },
        ),
        MarkupItem::Note => (
            edit.tools.note_color,
            Style::Note {
                text: String::new(),
            },
        ),
        _ => (
            edit.tools.pen_color,
            Style::Pen {
                width: edit.tools.pen_width,
            },
        ),
    }
}

fn kind(style: &Style) -> MarkupItem {
    match style {
        Style::Pen { .. } => MarkupItem::Pen,
        Style::Highlight { .. } => MarkupItem::Highlight,
        Style::Text { .. } => MarkupItem::Text,
        Style::Note { .. } => MarkupItem::Note,
    }
}

fn feedback(style: &Style) -> Option<&str> {
    match style {
        Style::Text { text, .. } | Style::Note { text } => Some(text),
        _ => None,
    }
}

fn current_kind(viewer: &PdfViewer) -> MarkupItem {
    match viewer.edit.tool {
        Tool::Highlight(_) => MarkupItem::Highlight,
        Tool::TextBox => MarkupItem::Text,
        Tool::Note => MarkupItem::Note,
        _ => MarkupItem::Pen,
    }
}

impl Draft {
    fn new(favorite: Favorite, existing: bool) -> Self {
        let color = format_hex(favorite.color);
        let size = match favorite.style {
            Style::Pen { width } => width.to_string(),
            Style::Text { size, .. } => size.to_string(),
            _ => String::new(),
        };
        Self {
            favorite,
            existing,
            color,
            size,
            confirm_remove: false,
        }
    }

    fn value(&self) -> Option<Favorite> {
        let mut value = self.favorite.clone();
        value.name = value.name.trim().to_owned();
        value.color = parse_hex(&self.color)?;
        match &mut value.style {
            Style::Pen { width } => *width = self.size.trim().parse().ok()?,
            Style::Text { size, .. } => *size = self.size.trim().parse().ok()?,
            _ => {}
        }
        value.valid().then_some(value)
    }

    fn change(&mut self, event: Event, viewer: &PdfViewer) {
        self.confirm_remove = false;
        match event {
            Event::Name(name) => self.favorite.name = name,
            Event::Tool(item) if item != kind(&self.favorite.style) => {
                let (color, mut style) = initial_style(viewer, item);
                if let Some(previous) = feedback(&self.favorite.style)
                    && let Style::Text { text, .. } | Style::Note { text } = &mut style
                {
                    previous.clone_into(text);
                }
                let favorite = Favorite {
                    id: self.favorite.id,
                    name: self.favorite.name.clone(),
                    color,
                    style,
                };
                *self = Self::new(favorite, self.existing);
            }
            Event::Color(value) => self.color = value,
            Event::Size(value) => self.size = value,
            Event::Font(next) => {
                if let Style::Text { font, .. } = &mut self.favorite.style {
                    *font = next;
                }
            }
            Event::Highlight(next) => {
                if let Style::Highlight { style } = &mut self.favorite.style {
                    if (*style == HighlightStyle::Highlight) != (next == HighlightStyle::Highlight)
                    {
                        let tools = viewer.edit.tools;
                        self.color = format_hex(if next == HighlightStyle::Highlight {
                            tools.highlight_color
                        } else {
                            tools.line_color
                        });
                    }
                    *style = next;
                }
            }
            Event::Feedback(value) => {
                if let Style::Text { text, .. } | Style::Note { text } = &mut self.favorite.style {
                    *text = value;
                }
            }
            _ => {}
        }
    }

    pub(super) fn view(&self, size: Size) -> Element<'_, Message> {
        let editing = self.existing;
        let title = if editing {
            crate::fl!("toolbar-edit-title")
        } else {
            crate::fl!("toolbar-new-favorite")
        };
        let title = text(title)
            .size(15.)
            .font(super::super::reading_bar::semibold())
            .style(|t| text::Style {
                color: Some(bar::title(t)),
            });
        let mut tools = Row::new().align_y(Center).spacing(4.);
        for tool in [
            MarkupItem::Pen,
            MarkupItem::Highlight,
            MarkupItem::Text,
            MarkupItem::Note,
        ] {
            tools = tools.push(choice(
                capsules::label(tool),
                Event::Tool(tool),
                kind(&self.favorite.style) == tool,
            ));
        }
        let mut fields = Column::new()
            .width(Fill)
            .spacing(9.)
            .push(options::heading(crate::fl!("toolbar-favorite-name"), 12.))
            .push(field(&self.favorite.name, Event::Name).id("favorite-name"))
            .push(tools.wrap());
        let colors: &palette::Swatches = match &self.favorite.style {
            Style::Pen { .. } => &palette::INK,
            Style::Highlight { style } => {
                let mut styles = Row::new().spacing(3.);
                for (candidate, label) in [
                    (
                        HighlightStyle::Highlight,
                        crate::fl!("markup-style-highlight"),
                    ),
                    (
                        HighlightStyle::Underline,
                        crate::fl!("markup-style-underline"),
                    ),
                    (
                        HighlightStyle::Strikethrough,
                        crate::fl!("markup-style-strikethrough"),
                    ),
                    (
                        HighlightStyle::Squiggly,
                        crate::fl!("markup-style-squiggly"),
                    ),
                ] {
                    styles = styles.push(choice(
                        label,
                        Event::Highlight(candidate),
                        *style == candidate,
                    ));
                }
                fields = fields.push(styles.wrap());
                if *style == HighlightStyle::Highlight {
                    &palette::HIGHLIGHTS
                } else {
                    &palette::LINES
                }
            }
            Style::Text { font, .. } => {
                let mut fonts = Row::new()
                    .spacing(4.)
                    .align_y(Center)
                    .push(options::heading(crate::fl!("markup-menu-font"), 12.));
                for (name, face) in [
                    ("Helvetica", FavoriteFont::Helvetica),
                    ("Times", FavoriteFont::Times),
                    ("Courier", FavoriteFont::Courier),
                ] {
                    fonts = fonts.push(choice(name.into(), Event::Font(face), *font == face));
                }
                fields = fields.push(fonts.wrap());
                &palette::TEXT
            }
            Style::Note { .. } => &palette::NOTES,
        };
        let mut color_row = Row::new()
            .spacing(5.)
            .align_y(Center)
            .push(options::heading(crate::fl!("markup-menu-color"), 12.));
        for &(color, name) in colors {
            let event = Event::Color(format_hex(color.channels()));
            let dot = palette::dot(
                color,
                parse_hex(&self.color) == Some(color.channels()),
                16.,
                24.,
                1.5,
                Message::Favorite(event.clone()),
                name.into(),
            );
            color_row = color_row.push(keyboard::button(dot, event));
        }
        fields = fields.push(
            color_row
                .push(field(&self.color, Event::Color).width(88.))
                .wrap(),
        );
        if matches!(self.favorite.style, Style::Pen { .. } | Style::Text { .. }) {
            let label = if matches!(self.favorite.style, Style::Pen { .. }) {
                crate::fl!("toolbar-pen-range")
            } else {
                crate::fl!("toolbar-text-range")
            };
            fields = fields.push(
                Row::new()
                    .spacing(8.)
                    .align_y(Center)
                    .push(options::heading(label, 12.))
                    .push(field(&self.size, Event::Size).width(72.)),
            );
        }
        if let Some(value) = feedback(&self.favorite.style) {
            fields = fields
                .push(options::heading(crate::fl!("toolbar-feedback"), 12.))
                .push(field(value, Event::Feedback))
                .push(
                    text(crate::fl!("toolbar-feedback-hint"))
                        .size(12.)
                        .style(|t| text::Style {
                            color: Some(bar::paper_hint(t)),
                        }),
                );
        }
        if parse_hex(&self.color).is_none() {
            fields = fields.push(text(crate::fl!("toolbar-invalid-color")).size(12.));
        }
        let valid = self.value().is_some();
        let mut footer = Row::new().spacing(6.).align_y(Center);
        if editing {
            let label = if self.confirm_remove {
                crate::fl!("toolbar-confirm-remove")
            } else {
                crate::fl!("toolbar-remove-favorite")
            };
            footer = footer.push(choice(label, Event::Remove, false));
        }
        let apply = action(
            container(
                text(if editing {
                    crate::fl!("toolbar-update-favorite")
                } else {
                    crate::fl!("common-save")
                })
                .size(12.),
            )
            .height(28.)
            .align_y(Center),
        )
        .padding([0., 14.])
        .on_press_maybe(valid.then_some(Message::Favorite(Event::Save)))
        .style(move |t, status| action::Style {
            background: Some(
                if valid {
                    bar::cta_fill(t, status)
                } else {
                    bar::field(t)
                }
                .into(),
            ),
            text_color: if valid {
                bar::cta_ink(t)
            } else {
                bar::disabled_ink(t)
            },
            border: iced::border::rounded(8.),
            ..Default::default()
        });
        let apply = if valid {
            keyboard::button(apply, Event::Save)
        } else {
            apply.into()
        };
        footer = footer
            .push(space::horizontal())
            .push(choice(crate::fl!("common-cancel"), Event::Cancel, false))
            .push(apply);
        let body = container(fields).width(Fill).padding([12., 18.]);
        let scroller = scrollable(container(body).width(Fill).align_x(Center))
            .id("favorite-fields")
            .height((size.height - 98.).max(40.));
        let editor = Column::new()
            .push(
                container(title)
                    .height(46.)
                    .align_y(Center)
                    .padding([0., 18.]),
            )
            .push(super::super::tips::rule())
            .push(scroller)
            .push(super::super::tips::rule())
            .push(
                container(footer)
                    .id("favorite-footer")
                    .padding([0., 18.])
                    .height(50.)
                    .align_y(Center),
            );
        container(editor).id("favorite-editor").into()
    }
}

fn field(value: &str, event: fn(String) -> Event) -> text_input::TextInput<'_, Message> {
    text_input("", value)
        .size(13.)
        .padding([7., 9.])
        .font(ui::font::TEXT)
        .on_input(move |s| Message::Favorite(event(s)))
        .on_submit(Message::Favorite(Event::Save))
        .style(|t, status| {
            let mut st = bar::search_input_style(t, status);
            st.background = bar::field(t).into();
            st.border = iced::border::rounded(7.).width(1.).color(
                if matches!(status, text_input::Status::Focused { .. }) {
                    bar::accent(t)
                } else {
                    bar::hairline(t)
                },
            );
            st
        })
}

pub(super) fn small_button<'a>(label: String, event: Event) -> Element<'a, Message> {
    face(label, event, false)
}

fn choice<'a>(label: String, event: Event, selected: bool) -> Element<'a, Message> {
    keyboard::button(face(label, event.clone(), selected), event)
}

fn face<'a>(label: String, event: Event, selected: bool) -> Element<'a, Message> {
    action(
        container(text(label).size(12.).wrapping(text::Wrapping::None))
            .height(28.)
            .align_y(Center),
    )
    .padding([0., 8.])
    .on_press(Message::Favorite(event))
    .style(move |theme, status| bar::choice_style(theme, status, selected))
    .into()
}

fn unused_id(library: &[Favorite]) -> Option<u32> {
    let used = library
        .iter()
        .map(|f| f.id)
        .collect::<std::collections::HashSet<_>>();
    (1..=u32::MAX).find(|id| !used.contains(id))
}

impl PdfWindow {
    /// A drag or a selected tray item is transient. An editor may contain
    /// unfinished wording, so keep it open while the user checks another PDF.
    pub fn toolbar_focus_lost(&mut self) {
        if let Some(draft) = &mut self.markup_customizing {
            draft.confirm_remove = false;
        } else {
            self.cancel_customizing();
        }
    }

    // Another window can finish a favorite while this editor is still open.
    // Keep the draft, but don't overwrite or delete a different saved version.
    pub(in crate::pdf::window) fn refresh_favorites(&mut self, next: &[Favorite]) {
        if self.toolbar_favorites == next {
            return;
        }
        let changed = |id| {
            self.toolbar_favorites.iter().find(|f| f.id == id) != next.iter().find(|f| f.id == id)
        };
        if let Some(draft) = &mut self.markup_customizing
            && draft.existing
            && changed(draft.favorite.id)
        {
            draft.existing = false;
            draft.confirm_remove = false;
        }
        if let Some(id) = self.feedback_favorite
            && changed(id)
        {
            self.disarm_feedback(id);
        }
        self.toolbar_favorites = next.to_vec();
    }

    // Updating or deleting a template must not insert its old words into
    // subsequent comments. Leave a draft already on the page untouched.
    fn disarm_feedback(&mut self, id: u32) {
        if self.feedback_favorite == Some(id) {
            self.feedback_favorite = None;
            if let State::Ready(viewer) = &mut self.state {
                viewer.edit.favorite_text = None;
            }
        }
    }

    pub(in crate::pdf::window) fn favorite(&self, id: u32) -> Option<&Favorite> {
        self.toolbar_favorites.iter().find(|f| f.id == id)
    }

    /// Merge just this recipe into the app's current defaults. The selected
    /// tool and feedback text belong to the document that was clicked.
    pub fn use_favorite(&mut self, id: u32, tools: &mut MarkupTools) -> Task<Message> {
        if self.is_customizing() || self.rename_in_progress() || self.image_mode {
            return Task::none();
        }
        let Some(favorite) = self.favorite(id).cloned() else {
            return Task::none();
        };
        let State::Ready(viewer) = &mut self.state else {
            return Task::none();
        };
        let tool = viewer.edit.prepare_favorite(&favorite, tools);
        let task = self.markup_update(edit(EditMessage::SetTool(tool)));
        if let State::Ready(viewer) = &mut self.state {
            viewer.edit.favorite_text = feedback(&favorite.style)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned);
            self.feedback_favorite = viewer.edit.favorite_text.as_ref().map(|_| id);
        }
        task
    }

    pub(in crate::pdf::window) fn favorite_event(&mut self, event: Event) -> Task<Message> {
        if let Event::Use(id) = event {
            let mut tools = self.viewer().map(|v| v.edit.tools).unwrap_or_default();
            return self.use_favorite(id, &mut tools);
        }
        let Some(state) = self.customizing.as_mut() else {
            return Task::none();
        };
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if state.drag.is_some() {
            return Task::none();
        }
        match event {
            Event::New | Event::Edit(_) => {
                let draft = if let Event::Edit(id) = event {
                    let Some(f) = self.toolbar_favorites.iter().find(|f| f.id == id) else {
                        return Task::none();
                    };
                    Draft::new(f.clone(), true)
                } else {
                    let Some(id) = unused_id(&self.toolbar_favorites) else {
                        return Task::none();
                    };
                    let (color, style) = initial_style(viewer, current_kind(viewer));
                    Draft::new(
                        Favorite {
                            id,
                            name: String::new(),
                            color,
                            style,
                        },
                        false,
                    )
                };
                state.scroll_y = 0.;
                self.markup_customizing = Some(draft);
                return operation::focus(Id::from("favorite-name"));
            }
            Event::Escape | Event::Cancel => {
                self.escape_handled = matches!(event, Event::Escape);
                self.markup_customizing = None;
            }
            Event::Focus(backward) if self.markup_customizing.is_some() => {
                return keyboard::tab(backward);
            }
            Event::Save => {
                let Some(draft) = &self.markup_customizing else {
                    return Task::none();
                };
                let Some(mut value) = draft.value() else {
                    return Task::none();
                };
                if draft.existing
                    && let Some(old) = self.toolbar_favorites.iter_mut().find(|f| f.id == value.id)
                {
                    let id = value.id;
                    *old = value;
                    self.disarm_feedback(id);
                } else {
                    let Some(id) = unused_id(&self.toolbar_favorites) else {
                        return Task::none();
                    };
                    value.id = id;
                    self.toolbar_favorites.insert(0, value);
                }
                self.markup_customizing = None;
                return self.toolbar_changed();
            }
            Event::Remove => {
                if let Some(draft) = &mut self.markup_customizing
                    && draft.existing
                {
                    if !draft.confirm_remove {
                        draft.confirm_remove = true;
                        return Task::none();
                    }
                    let id = draft.favorite.id;
                    self.toolbar_favorites.retain(|f| f.id != id);
                    self.markup_customizing = None;
                    state.selected = None;
                    state.tray_selected = None;
                    self.disarm_feedback(id);
                    self.prune_missing_favorites();
                    return self.toolbar_changed();
                }
            }
            _ => {
                if let Some(draft) = &mut self.markup_customizing {
                    draft.change(event, viewer)
                }
            }
        }
        Task::none()
    }

    pub(super) fn favorite_face(
        &self,
        id: u32,
        named: bool,
        width: f32,
    ) -> Element<'static, Message> {
        let Some(f) = self.favorite(id) else {
            return space().width(width).into();
        };
        let glyph = match f.style {
            Style::Highlight { style } => options::markup_style_face(
                crate::pdf::viewer::editing::markup_style(style),
                false,
                15.,
            ),
            _ => super::marking_row::Mark::from_item(kind(&f.style))
                .unwrap()
                .glyph()
                .image(),
        };
        let color = to_color(Rgb::from_channels(f.color));
        let dot = container(space()).width(9.).height(9.).style(move |t| {
            container::Style::default()
                .background(color)
                .border(iced::border::rounded(5.).width(1.).color(bar::hairline(t)))
        });
        let mut face = Row::new().spacing(3.).align_y(Center).push(glyph).push(dot);
        if named {
            let name = super::super::reading_bar::fit_text(&f.name, 11., (width - 42.).max(8.));
            face = face.push(text(name).size(11.).wrapping(text::Wrapping::None));
        }
        container(face)
            .center_x(width)
            .center_y(30.)
            .clip(true)
            .into()
    }

    pub(super) fn favorite_button<'a>(
        &'a self,
        viewer: &PdfViewer,
        id: u32,
        named: bool,
        width: f32,
        in_more: bool,
    ) -> Element<'a, Message> {
        let Some(f) = self.favorite(id) else {
            return space().into();
        };
        let edit = &viewer.edit;
        let selected = match &f.style {
            Style::Pen { width } => {
                edit.tool == Tool::Draw
                    && edit.tools.pen_color == f.color
                    && edit.tools.pen_width == *width
            }
            Style::Highlight { style } => {
                edit.tool == Tool::Highlight(crate::pdf::viewer::editing::markup_style(*style))
                    && edit.highlight_color(edit.highlight_style()).channels() == f.color
            }
            Style::Text { font, size, .. } => {
                edit.tool == Tool::TextBox
                    && edit.tools.text_font == *font
                    && edit.text_style.font_size == *size
                    && edit.text_style.text_color.channels() == f.color
            }
            Style::Note { .. } => edit.tool == Tool::Note && edit.tools.note_color == f.color,
        } && edit.favorite_text.as_deref()
            == feedback(&f.style).filter(|s| !s.trim().is_empty());
        let face = self.favorite_face(id, named, width);
        let button = action(face)
            .width(width)
            .height(30.)
            .padding(0)
            .on_press(Message::Favorite(Event::Use(id)))
            .style(move |t, s| {
                if in_more {
                    bar::menu_row_style(t, s, selected)
                } else {
                    bar::choice_style(t, s, selected)
                }
            });
        bar::hover(
            ui::bound::Bound::new((MarkupItem::Favorite(id), in_more), button),
            f.name.clone(),
        )
    }
}
