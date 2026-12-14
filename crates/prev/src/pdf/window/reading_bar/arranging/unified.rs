//! Deliver pointer and keyboard events to the same iced widgets used by the
//! window. All PDF and settings data in these tests belongs to the fixture.
use super::*;
use crate::pdf::markup::Tool;
use crate::pdf::window::tests::{all_outputs, open_test_pdf, test_output};
use FavoriteEvent as F;
use MarkupItem as M;
use iced::advanced::{clipboard, renderer::Headless};
use iced::keyboard;
use iced_runtime::user_interface::{Cache, UserInterface};
use prev_store::settings::{FavoriteFont, FavoriteStyle, HighlightStyle};

struct Fixture {
    _dir: tempfile::TempDir,
    pdf: PdfWindow,
    renderer: iced::Renderer,
    cache: Cache,
    size: Size,
}

impl Fixture {
    fn open(width: f32, full: bool) -> Self {
        let (dir, mut pdf) = open_test_pdf();
        pdf.set_fullscreen(full);
        let _ = pdf.toolbar_at(pdf.viewer().unwrap(), width);
        let _ = pdf.update(Message::Customize(Customize::Open));
        assert_eq!(
            pdf.customizing.as_ref().unwrap().target,
            if pdf.wide_full_screen_bar() {
                TargetBar::FullScreen
            } else {
                TargetBar::Window
            }
        );
        Self {
            _dir: dir,
            pdf,
            renderer: iced::futures::executor::block_on(iced::Renderer::new(
                ui::font::TEXT,
                iced::Pixels(16.),
                Some("tiny-skia"),
            ))
            .unwrap(),
            cache: Cache::default(),
            size: Size::new(width, 860.),
        }
    }

    fn geometry(&self) -> Geometry {
        self.pdf
            .toolbar_geometry(self.pdf.viewer().unwrap(), self.size)
            .unwrap()
    }

    fn send(&mut self, events: &[Event], cursor: mouse::Cursor) -> Vec<Message> {
        let mut view = UserInterface::build(
            self.pdf.view(),
            self.size,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let mut messages = vec![];
        let _ = view.update(
            events,
            cursor,
            &mut self.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        self.cache = view.into_cache();
        for message in &messages {
            let _ = self.pdf.update(message.clone());
        }
        messages
    }

    fn pointer(&mut self, at: Point, event: mouse::Event) -> Vec<Message> {
        self.send(&[Event::Mouse(event)], mouse::Cursor::Available(at))
    }

    fn drag(&mut self, from: Point, to: Point) {
        self.pointer(from, mouse::Event::ButtonPressed(mouse::Button::Left));
        assert!(
            self.pdf.customizing.as_ref().unwrap().drag.is_some(),
            "no drag at {from:?}"
        );
        self.pointer(to, mouse::Event::CursorMoved { position: to });
        self.pointer(to, mouse::Event::ButtonReleased(mouse::Button::Left));
        assert!(self.pdf.customizing.as_ref().unwrap().drag.is_none());
    }

    fn click(&mut self, at: Point) -> Vec<Message> {
        self.send(
            &[
                Event::Mouse(mouse::Event::CursorMoved { position: at }),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ],
            mouse::Cursor::Available(at),
        )
    }

    fn key(&mut self, named: Named, modifiers: Modifiers) -> Vec<Message> {
        let key = Key::Named(named);
        self.send(
            &[Event::Keyboard(keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key,
                physical_key: keyboard::key::Physical::Unidentified(
                    keyboard::key::NativeCode::Unidentified,
                ),
                location: keyboard::Location::Standard,
                modifiers,
                text: None,
                repeat: false,
            })],
            mouse::Cursor::Unavailable,
        )
    }

    fn favorite(&mut self, events: impl IntoIterator<Item = F>) {
        for event in events {
            let _ = self.pdf.update(Message::Favorite(event));
        }
    }

    fn done(&mut self) {
        let _ = self.pdf.update(Message::Customize(Customize::Done));
        assert!(!self.pdf.is_customizing());
    }

    fn settings(&self) -> Settings {
        let Message::ToolbarChanged(bars) = test_output(self.pdf.toolbar_changed()) else {
            panic!()
        };
        let mut settings = Settings::default();
        bars.store(&mut settings);
        settings
    }
}

fn center(row: &[(Item, Rectangle)], item: Item) -> Point {
    row.iter()
        .find(|(i, _)| *i == item)
        .unwrap_or_else(|| panic!("missing {item:?} from {row:?}"))
        .1
        .center()
}

#[test]
fn drag_both_ways_reorder_duplicate_and_remove_without_running_commands() {
    for (width, wide) in [(1140., false), (1400., true)] {
        let mut h = Fixture::open(width, false);
        assert_eq!(h.pdf.wide_full_screen_bar(), wide);
        let pen = Item::Markup(M::Pen);
        let g = h.geometry();
        let original_tool = h.pdf.viewer().unwrap().edit.tool;
        h.drag(
            center(&g.strip_tools, pen),
            center(&g.tools, Item::FitWidth),
        );
        assert!(h.pdf.main_has(
            if wide {
                TargetBar::FullScreen
            } else {
                TargetBar::Window
            },
            pen
        ));
        assert!(!h.pdf.markup_layout.items.contains(&M::Pen));
        let g = h.geometry();
        h.drag(
            center(&g.tools, Item::Share),
            center(&g.strip_tools, Item::Markup(M::Text)),
        );
        assert!(!h.pdf.main_has(
            if wide {
                TargetBar::FullScreen
            } else {
                TargetBar::Window
            },
            Item::Share
        ));
        assert!(h.pdf.markup_layout.items.contains(&Item::Share.on_strip()));
        let g = h.geometry();
        h.drag(
            center(&g.strip_tools, Item::Share),
            Point::new(20., g.strip_tools[0].1.center_y()),
        );
        assert_eq!(h.pdf.markup_layout.items[0], Item::Share.on_strip());
        let g = h.geometry();
        h.drag(
            center(&g.tiles, pen),
            Point::new(20., g.strip_tools[0].1.center_y()),
        );
        assert_eq!(h.pdf.markup_layout.items[0], M::Pen);
        assert!(h.pdf.main_has(
            if wide {
                TargetBar::FullScreen
            } else {
                TargetBar::Window
            },
            pen
        ));
        let g = h.geometry();
        h.drag(center(&g.strip_tools, pen), g.tray.center());
        assert!(!h.pdf.markup_layout.items.contains(&M::Pen));
        assert!(h.pdf.main_has(
            if wide {
                TargetBar::FullScreen
            } else {
                TargetBar::Window
            },
            pen
        ));
        assert_eq!(h.pdf.viewer().unwrap().edit.tool, original_tool);
        assert!(!h.pdf.markup_bar);
        let pen_at = center(&h.geometry().tools, pen);
        h.done();
        let messages = h.click(pen_at);
        assert_eq!(
            h.pdf.viewer().unwrap().edit.tool,
            Tool::Draw,
            "{messages:?}"
        );
        assert!(!h.pdf.markup_bar);
        h.click(pen_at);
        assert!(h.pdf.main_markup_anchor);
    }
}

#[test]
fn wide_drop_and_reset_leave_the_compact_layout_intact_in_either_mode() {
    for full in [false, true] {
        let mut h = Fixture::open(1660., full);
        assert!(h.pdf.wide_full_screen_bar());
        h.pdf.reading_bar.left.push(Item::Bookmark);
        let window = h.pdf.reading_bar.clone();
        let g = h.geometry();
        let pen = Item::Markup(M::Pen);
        h.drag(
            center(&g.strip_tools, pen),
            g.tools.last().unwrap().1.center(),
        );
        assert!(h.pdf.full_screen_bar.location(pen).is_some());
        assert!(!h.pdf.markup_layout.items.contains(&M::Pen));
        assert_eq!(window, h.pdf.reading_bar);
        let _ = h.pdf.update(Message::Customize(Customize::Reset));
        assert!(h.pdf.full_screen_bar.is_standard());
        assert_eq!(h.pdf.markup_layout, MarkupBar::default());
        assert_eq!(window, h.pdf.reading_bar);
    }
}

#[test]
fn narrow_keyboard_and_escape_keep_the_document_out_of_customization() {
    let mut h = Fixture::open(480., false);
    let g = h.geometry();
    let strip = g.strip_tools[0].1.center();
    let main = h.pdf.reading_bar.clone();
    h.pointer(strip, mouse::Event::ButtonPressed(mouse::Button::Left));
    let to = Point::new(415., 20.);
    h.pointer(to, mouse::Event::CursorMoved { position: to });
    let _ = h.pdf.shortcut(Action::Escape);
    assert!(h.pdf.is_customizing());
    h.pointer(to, mouse::Event::ButtonReleased(mouse::Button::Left));
    assert_eq!(h.pdf.reading_bar, main);
    assert_eq!(h.pdf.markup_layout, MarkupBar::default());
    let messages = h.key(Named::Tab, Modifiers::empty());
    assert_eq!(
        h.pdf.customizing.as_ref().unwrap().selected,
        Some(Item::Sidebar),
        "{messages:?}"
    );
    let _ = h
        .pdf
        .customize_key(&Key::Named(Named::ArrowDown), Modifiers::empty())
        .unwrap();
    assert!(
        h.pdf
            .markup_layout
            .items
            .contains(&Item::Sidebar.on_strip())
    );
    let _ = h
        .pdf
        .customize_key(&Key::Named(Named::ArrowUp), Modifiers::empty())
        .unwrap();
    assert!(h.pdf.reading_bar.location(Item::Sidebar).is_some());
    assert!(
        !h.pdf
            .markup_layout
            .items
            .contains(&Item::Sidebar.on_strip())
    );
    let _ = h
        .pdf
        .customize_key(&Key::Named(Named::Delete), Modifiers::empty())
        .unwrap();
    assert!(h.pdf.reading_bar.location(Item::Sidebar).is_none());
    for _ in 0..24 {
        h.key(Named::Tab, Modifiers::SHIFT);
        if h.pdf.customizing.as_ref().unwrap().tray_selected.is_some() {
            break;
        }
    }
    let state = h.pdf.customizing.as_ref().unwrap();
    assert_eq!(state.tray_selected, Some(Item::Markup(M::RedactFill)));
    assert!(state.scroll_y > 0., "Tab should reveal the bottom card");
    assert!(
        h.geometry()
            .tiles
            .iter()
            .any(|(i, _)| *i == Item::Markup(M::RedactFill))
    );
    h.key(Named::Enter, Modifiers::ALT);
    assert!(h.pdf.is_typing());
    let panel = h.geometry().tray;
    h.click(Point::new(panel.center_x(), panel.y + 98.));
    let key = Key::Character("n".into());
    let typed = h.send(
        &[Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyN),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: Some("n".into()),
            repeat: false,
        })],
        mouse::Cursor::Unavailable,
    );
    assert!(
        typed
            .iter()
            .any(|m| matches!(m, Message::Favorite(F::Name(s)) if s=="n")),
        "{typed:?}"
    );
    assert_ne!(h.pdf.viewer().unwrap().edit.tool, Tool::Note);
    h.favorite([F::Name("In progress".into())]);
    let messages = h.key(Named::Tab, Modifiers::SHIFT);
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, Message::Favorite(F::Focus(true))))
    );
    assert!(
        h.pdf
            .customize_key(&Key::Named(Named::Backspace), Modifiers::empty())
            .is_none()
    );
    h.key(Named::Escape, Modifiers::empty());
    assert!(h.pdf.take_escape_handled());
    assert!(h.pdf.is_customizing() && !h.pdf.is_typing());
    assert!(h.pdf.toolbar_favorites.is_empty());
    let _ = h.pdf.shortcut(Action::Escape);
    assert!(!h.pdf.is_customizing());
}

#[test]
fn named_marks_round_trip_update_in_both_rows_and_remove_by_identity() {
    let mut h = Fixture::open(1440., false);
    h.favorite([
        F::New,
        F::Name("Red pen".into()),
        F::Tool(M::Pen),
        F::Color("#ef1122".into()),
        F::Size("0".into()),
        F::Save,
    ]);
    assert!(h.pdf.toolbar_favorites.is_empty());
    h.favorite([F::Size("3.5".into()), F::Save]);
    let id = h.pdf.toolbar_favorites[0].id;
    let favorite = Item::Markup(M::Favorite(id));
    let g = h.geometry();
    h.drag(center(&g.tiles, favorite), center(&g.tools, Item::FitPage));
    let g = h.geometry();
    h.drag(
        center(&g.tiles, favorite),
        center(&g.strip_tools, Item::Markup(M::Note)),
    );
    assert!(
        h.pdf.full_screen_bar.location(favorite).is_some()
            && h.pdf.markup_layout.items.contains(&M::Favorite(id))
    );
    h.favorite([
        F::New,
        F::Name("Yellow".into()),
        F::Tool(M::Highlight),
        F::Highlight(HighlightStyle::Highlight),
        F::Color("#ffff00".into()),
        F::Save,
    ]);
    let yellow = h.pdf.toolbar_favorites[0].id;
    h.favorite([
        F::New,
        F::Name("Blue underline".into()),
        F::Tool(M::Highlight),
        F::Highlight(HighlightStyle::Underline),
        F::Color("#007aff".into()),
        F::Save,
    ]);
    let blue = h.pdf.toolbar_favorites[0].id;
    assert_eq!(h.pdf.toolbar_favorites.len(), 3);
    assert_ne!(yellow, blue);
    let store = h._dir.path().join("toolbar.toml");
    h.settings().save_to(&store).unwrap();
    let settings = Settings::load_from(&store).unwrap();
    let mut next = Fixture::open(1440., false);
    next.pdf.set_toolbar_settings(&settings);
    assert_eq!(next.pdf.toolbar_favorites, h.pdf.toolbar_favorites);
    assert_eq!(next.pdf.markup_layout, h.pdf.markup_layout);
    assert_eq!(next.pdf.reading_bar, h.pdf.reading_bar);
    assert_eq!(next.pdf.full_screen_bar, h.pdf.full_screen_bar);
    let main = center(&next.geometry().tools, favorite);
    next.done();
    let messages = next.click(main);
    let edit = &next.pdf.viewer().unwrap().edit;
    assert_eq!(edit.tool, Tool::Draw, "{messages:?}");
    assert_eq!(edit.tools.pen_color, [239, 17, 34]);
    assert_eq!(edit.tools.pen_width, 3.5);
    next.favorite([F::Use(yellow)]);
    let edit = &next.pdf.viewer().unwrap().edit;
    assert_eq!(
        edit.tool,
        Tool::Highlight(prev_pdf::annotation::TextMarkup::Highlight)
    );
    assert_eq!(edit.tools.highlight_color, [255, 255, 0]);
    next.favorite([F::Use(blue)]);
    let edit = &next.pdf.viewer().unwrap().edit;
    assert_eq!(
        edit.tool,
        Tool::Highlight(prev_pdf::annotation::TextMarkup::Underline)
    );
    assert_eq!(edit.tools.line_color, [0, 122, 255]);
    assert_eq!(edit.tools.highlight_color, [255, 255, 0]);
    let _ = next.pdf.update(Message::Customize(Customize::Open));
    let g = next.geometry();
    let card = g.tiles.iter().find(|(i, _)| *i == favorite).unwrap().1;
    next.click(Point::new(card.x + card.width + 23., card.center_y()));
    assert!(next.pdf.is_typing());
    next.favorite([F::Name("Bolder".into()), F::Size("5".into()), F::Save]);
    assert_eq!(
        next.pdf.favorite(id).unwrap().style,
        FavoriteStyle::Pen { width: 5. }
    );
    assert_eq!(next.pdf.favorite(id).unwrap().name, "Bolder");
    assert_eq!(next.pdf.reading_bar, h.pdf.reading_bar);
    assert_eq!(next.pdf.full_screen_bar, h.pdf.full_screen_bar);
    assert_eq!(next.pdf.markup_layout, h.pdf.markup_layout);
    next.pdf.reading_bar.right.push(favorite);
    next.favorite([F::Edit(id), F::Remove]);
    assert!(next.pdf.favorite(id).is_some());
    next.favorite([F::Remove]);
    assert!(next.pdf.favorite(id).is_none());
    assert_eq!(next.pdf.toolbar_favorites.len(), 2);
    assert!(next.pdf.reading_bar.location(favorite).is_none());
    assert!(next.pdf.full_screen_bar.location(favorite).is_none());
    assert!(!next.pdf.markup_layout.items.contains(&M::Favorite(id)));
}

#[test]
fn feedback_is_editable_only_after_an_explicit_page_click() {
    use prev_pdf::annotation::{Font, Kind};
    for (mark, kind) in [(M::Note, Kind::Note), (M::Text, Kind::FreeText)] {
        let mut h = Fixture::open(1260., false);
        h.favorite([
            F::New,
            F::Name("Reasoning".into()),
            F::Tool(mark),
            F::Color("#000000".into()),
            F::Font(FavoriteFont::Times),
            F::Size("14".into()),
            F::Feedback("Explain your reasoning.".into()),
            F::Save,
        ]);
        let id = h.pdf.toolbar_favorites[0].id;
        h.done();
        h.favorite([F::Use(id)]);
        let v = h.pdf.viewer().unwrap();
        assert!(v.edit.text.is_none());
        let (x, y) = v
            .layout
            .to_document(0, prev_pdf::geometry::Point::new(32., 85.))
            .unwrap();
        let _ = h.pdf.update(Message::Viewer(PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        }));
        let _ = h.pdf.update(Message::Viewer(PdfMessage::Release { x, y }));
        let v = h.pdf.viewer().unwrap();
        let draft = v.edit.text.as_ref().expect("placed editor");
        assert_eq!(draft.annotation.kind, kind);
        assert!(draft.fresh);
        assert_eq!(draft.content.text().trim_end(), "Explain your reasoning.");
        assert!(v.annotation(0, &draft.annotation.id).is_none());
        if mark == M::Text {
            assert!(draft.unwritten_box);
            assert_eq!(draft.annotation.style.font, Font::Times);
            assert_eq!(draft.annotation.style.font_size, 14.);
            assert_eq!(draft.annotation.style.text_color.channels(), [0, 0, 0]);
        }
        use iced::advanced::text::editor::{Action as TextAction, Edit};
        use iced::futures::executor::block_on;
        let typed = EditMessage::TextAction(TextAction::Edit(Edit::Paste(std::sync::Arc::new(
            " Check units.".into(),
        ))));
        let _ = h.pdf.update(Message::Edit(typed));
        let contents = "Explain your reasoning. Check units.";
        assert_eq!(
            h.pdf
                .viewer()
                .unwrap()
                .edit
                .text
                .as_ref()
                .unwrap()
                .content
                .text()
                .trim_end(),
            contents
        );
        let accepted = h
            .pdf
            .update(Message::Edit(EditMessage::SetTool(Tool::Select)));
        for message in all_outputs(accepted) {
            let _ = h.pdf.update(message);
        }
        assert!(h.pdf.viewer().unwrap().edit.favorite_text.is_none());
        let saved = all_outputs(h.pdf.save_everything());
        assert!(
            saved
                .iter()
                .any(|message| matches!(message, Message::Saved(_, _, Ok(())))),
            "{saved:?}"
        );
        let (copy, ready) = DocumentHandle::open(engine(), h.pdf.path.clone());
        assert!(matches!(
            flatten(block_on(ready)).unwrap(),
            Opened::Ready(_)
        ));
        let reopened = flatten(block_on(copy.markup(0))).unwrap();
        assert_eq!(reopened.annotations.len(), 1);
        assert_eq!(reopened.annotations[0].kind, kind);
        assert_eq!(reopened.annotations[0].contents, contents);
    }
}

#[test]
fn markup_defaults_can_be_dragged_back_without_losing_the_main_row() {
    let mut h = Fixture::open(660., false);
    h.pdf.markup_layout.items = vec![M::Note];
    h.pdf.reading_bar.left.push(Item::Bookmark);
    let before = h.pdf.reading_bar.clone();
    let _ = h.pdf.update(Message::Customize(Customize::Scroll(5000.)));
    let g = h.geometry();
    let from = g.defaults.expect("visible bottom of tray").center();
    h.drag(from, center(&g.tools, Item::Sidebar));
    assert_eq!(h.pdf.markup_layout.items, vec![M::Note]);
    h.drag(from, g.strip_tools[0].1.center());
    assert_eq!(h.pdf.markup_layout, MarkupBar::default());
    assert_eq!(h.pdf.reading_bar, before);
}

#[test]
fn commands_placed_on_markup_use_the_visible_buttons_and_existing_actions() {
    let mut h = Fixture::open(1440., false);
    h.favorite([
        F::New,
        F::Name("Red".into()),
        F::Color("#ee2222".into()),
        F::Size("5".into()),
        F::Save,
    ]);
    let favorite = M::Favorite(h.pdf.toolbar_favorites[0].id);
    h.pdf.markup_layout.items = vec![favorite, Item::Laser.on_strip(), Item::MarkUp.on_strip()];
    let g = h.geometry();
    let mark = center(&g.strip_tools, Item::Markup(favorite));
    let laser = center(&g.strip_tools, Item::Laser);
    let toggle = center(&g.strip_tools, Item::MarkUp);
    h.done();
    let _ = h.pdf.update(Message::ToggleMarkupBar);
    let messages = h.click(mark);
    assert_eq!(
        h.pdf.viewer().unwrap().edit.tool,
        Tool::Draw,
        "{messages:?}"
    );
    assert_eq!(h.pdf.viewer().unwrap().edit.tools.pen_width, 5.);
    let messages = h.click(laser);
    assert!(
        h.pdf.laser.active && !h.pdf.laser.options_open,
        "{messages:?}"
    );
    h.click(laser);
    assert!(h.pdf.strip_laser_options && h.pdf.laser.options_open);
    let _ = h.pdf.update(Message::Laser(
        crate::pdf::window::laser::Event::CloseOptions,
    ));
    let _ = h
        .pdf
        .update(Message::Laser(crate::pdf::window::laser::Event::Toggle));
    h.click(toggle);
    assert!(!h.pdf.markup_bar);
}

#[test]
fn duplicate_shape_controls_open_one_menu_at_the_clicked_row() {
    let mut h = Fixture::open(1440., false);
    let shape = Item::Markup(M::Shape);
    let g = h.geometry();
    h.drag(center(&g.tiles, shape), center(&g.tools, Item::FitWidth));
    let g = h.geometry();
    let main = center(&g.tools, shape);
    let strip = center(&g.strip_tools, shape);
    h.done();
    let _ = h.pdf.update(Message::ToggleMarkupBar);
    let messages = h.click(main);
    assert_eq!(h.pdf.menu, Some(Menu::Shapes), "{messages:?}");
    assert!(h.pdf.main_markup_anchor);
    let _ = h.pdf.update(Message::Menu(None));
    let messages = h.click(strip);
    assert_eq!(h.pdf.menu, Some(Menu::Shapes), "{messages:?}");
    assert!(!h.pdf.main_markup_anchor);
}

#[test]
fn concurrent_drafts_keep_distinct_ids_and_removing_a_template_disarms_it() {
    let mut a = Fixture::open(1000., false);
    let mut b = Fixture::open(1000., false);
    a.favorite([
        F::New,
        F::Name("First".into()),
        F::Tool(M::Note),
        F::Feedback("Try again".into()),
    ]);
    b.favorite([F::New, F::Name("Second".into())]);
    a.favorite([F::Save]);
    let id = a.pdf.toolbar_favorites[0].id;
    b.pdf.set_toolbar_settings(&a.settings());
    b.favorite([F::Save]);
    assert_eq!(b.pdf.toolbar_favorites.len(), 2);
    assert_ne!(b.pdf.toolbar_favorites[0].id, id);
    a.pdf.set_toolbar_settings(&b.settings());
    a.done();
    a.favorite([F::Use(id)]);
    assert_eq!(
        a.pdf.viewer().unwrap().edit.favorite_text.as_deref(),
        Some("Try again")
    );
    b.favorite([F::Edit(id), F::Remove, F::Remove]);
    a.pdf.set_toolbar_settings(&b.settings());
    assert!(a.pdf.viewer().unwrap().edit.favorite_text.is_none());
    assert_eq!(a.pdf.toolbar_favorites.len(), 1);
}

// Keep full-frame diagnostics optional. The normal test exercises the actual
// buttons at both window sizes, even without an output directory.
fn record_frame(h: &mut Fixture, state: &str, dark: bool) {
    let Some(dir) = std::env::var_os("COVE_TOOLBAR_FRAMES") else {
        return;
    };
    let mut view = UserInterface::build(
        h.pdf.view(),
        h.size,
        std::mem::take(&mut h.cache),
        &mut h.renderer,
    );
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
    let _ = view.update(
        &[Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        ))],
        mouse::Cursor::Unavailable,
        &mut h.renderer,
        &mut clipboard::Null,
        &mut vec![],
    );
    view.draw(
        &mut h.renderer,
        &theme,
        &iced::advanced::renderer::Style {
            text_color: theme.palette().text,
        },
        mouse::Cursor::Unavailable,
    );
    let px = Size::new((h.size.width * 2.) as u32, (h.size.height * 2.) as u32);
    let rgba = h.renderer.screenshot(px, 2., theme.palette().background);
    ::image::RgbaImage::from_raw(px.width, px.height, rgba)
        .unwrap()
        .save(std::path::PathBuf::from(dir).join(format!("{state}-{}.png", h.size.width)))
        .unwrap();
    h.cache = view.into_cache();
}

#[test]
fn visible_editor_buttons_save_reopen_and_cancel_on_narrow_and_wide_sheets() {
    if std::env::var_os("COVE_TOOLBAR_FRAMES").is_some() {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for font in ui::font::files().chain(ui::reading::fonts()) {
            system.load_font(font);
        }
    }
    for (width, height, full, dark) in [
        (420., 640., false, true),
        (1250., 850., false, false),
        (1500., 860., true, false),
    ] {
        let mut h = Fixture::open(width, full);
        h.size.height = height;
        let g = h.geometry();
        let footer_y = g.tray.y + g.tray.height - 25.;
        let click = h.click(Point::new(g.tray.x + 186., footer_y));
        assert!(h.pdf.is_typing(), "new at {width}: {click:?}");
        h.favorite([
            F::Name("Needs support".into()),
            F::Tool(M::Text),
            F::Color("#000000".into()),
            F::Font(FavoriteFont::Times),
            F::Size("14".into()),
            F::Feedback("Cite a source for this claim.".into()),
        ]);
        record_frame(&mut h, "editor", dark);
        let panel = h.geometry().tray;
        let footer_y = panel.y + panel.height - 25.;
        let click = h.click(Point::new(panel.x + panel.width - 50., footer_y));
        assert!(
            !h.pdf.is_typing() && h.pdf.toolbar_favorites.len() == 1,
            "save at {width}: {click:?}"
        );
        let id = h.pdf.toolbar_favorites[0].id;
        h.favorite([
            F::New,
            F::Name("Red pen".into()),
            F::Tool(M::Pen),
            F::Size("2.5".into()),
            F::Color("#d22339".into()),
            F::Save,
        ]);
        h.favorite([
            F::New,
            F::Name("Key idea".into()),
            F::Tool(M::Highlight),
            F::Highlight(HighlightStyle::Highlight),
            F::Color("#ffdd00".into()),
            F::Save,
        ]);
        record_frame(&mut h, "sheet", dark);
        let g = h.geometry();
        let card = g
            .tiles
            .iter()
            .find(|(i, _)| *i == Item::Markup(M::Favorite(id)))
            .unwrap()
            .1;
        let click = h.click(Point::new(card.x + card.width + 23., card.center_y()));
        assert!(h.pdf.is_typing(), "edit at {width}: {click:?}");
        h.favorite([F::Name("Discard this".into())]);
        let click = h.click(Point::new(panel.x + panel.width - 121., footer_y));
        assert!(!h.pdf.is_typing(), "cancel at {width}: {click:?}");
        assert_eq!(h.pdf.favorite(id).unwrap().name, "Needs support");
    }
}
