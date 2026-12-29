use super::Command::*;
use super::Entry::*;
use super::*;

const VIEW: ViewState = ViewState {
    zoom_out: true,
    zoom_in: true,
    actual_size: true,
    fit_page: true,
    back: false,
    forward: false,
};

fn clicked(text: SelectedText, link: bool, area: bool) -> Clicked {
    Clicked {
        text,
        link,
        copy_link: link,
        area,
        view: VIEW,
    }
}

fn actions() -> PageMenuActions {
    PageMenuActions {
        page: "1".into(),
        ask: Some("Ask Helper…".into()),
        image: None,
        paste: true,
        bookmarked: false,
        image_mode: false,
        ocr_active: false,
        has_native_text: false,
        share: true,
        print: true,
    }
}

fn menu(text: SelectedText, link: bool, area: bool, a: &PageMenuActions) -> Vec<MenuEntry> {
    context_items(
        a.menu_entries(clicked(text, link, area)),
        if text == SelectedText::Ready {
            "kidneys"
        } else {
            ""
        },
        a,
    )
}

fn order(menu: &[MenuEntry]) -> Vec<MenuPick> {
    menu.iter().flat_map(MenuEntry::picks).collect()
}

fn rows(menu: &[MenuEntry]) -> usize {
    menu.iter()
        .filter(|e| !matches!(e, MenuEntry::Divider))
        .count()
}

fn submenu<'a>(menu: &'a [MenuEntry], name: &str) -> (&'a str, &'a [MenuEntry]) {
    menu.iter()
        .find_map(|e| match e {
            MenuEntry::Submenu {
                label, hint, items, ..
            } if label == name => Some((hint.as_str(), items.as_slice())),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {name} submenu: {menu:#?}"))
}

fn all_labels(menu: &[MenuEntry]) -> Vec<String> {
    menu.iter()
        .flat_map(|e| match e {
            MenuEntry::Item { label, .. } | MenuEntry::Check { label, .. } => vec![label.clone()],
            MenuEntry::Submenu {
                label, hint, items, ..
            } => [vec![label.clone(), hint.clone()], all_labels(items)].concat(),
            MenuEntry::Tiles(tiles) => tiles.iter().map(|c| c.label.clone()).collect(),
            MenuEntry::Colors { .. } | MenuEntry::Divider => Vec::new(),
        })
        .collect()
}

#[test]
fn context_menu_order_submenus_thumbnails_and_sharpen_matrix() {
    use ImageAction::*;
    use SelectedText::*;

    // 1. Each click target opens with what was clicked and tucks Page Tools + View at the foot.
    let base = actions();
    let foot = [Divider, PageTools, View(VIEW)];
    for (what, text, link, area, expected) in [
        (
            "page",
            Empty,
            false,
            false,
            vec![
                Item(Ask, true),
                Divider,
                Item(AddNote, true),
                Item(AddText, true),
                Item(Paste, true),
            ],
        ),
        (
            "selection",
            Ready,
            false,
            false,
            vec![
                Item(LookUp, true),
                Item(SearchWeb, true),
                Item(Ask, true),
                Divider,
                Item(Copy, true),
                Item(Paste, true),
                Divider,
                Markup,
                Divider,
                Item(AddNote, true),
                Item(AddText, true),
            ],
        ),
        (
            "area",
            Empty,
            false,
            true,
            vec![
                Item(Ask, true),
                Item(CropSelection, true),
                Divider,
                Item(CopyArea, true),
                Item(Paste, true),
                Divider,
                Item(AddNote, true),
                Item(AddText, true),
            ],
        ),
        (
            "unread",
            UnloadedPages,
            false,
            false,
            vec![
                Item(Ask, true),
                Divider,
                Item(Copy, true),
                Item(Paste, true),
                Divider,
                Item(AddNote, true),
                Item(AddText, true),
            ],
        ),
        (
            "link",
            Empty,
            true,
            false,
            vec![
                Item(Ask, true),
                Divider,
                Item(OpenLink, true),
                Item(CopyLink, true),
                Divider,
                Item(AddNote, true),
                Item(AddText, true),
                Item(Paste, true),
            ],
        ),
    ] {
        assert_eq!(
            base.menu_entries(clicked(text, link, area)),
            [expected, foot.to_vec()].concat(),
            "{what}"
        );
    }
    assert_eq!(
        PageMenuActions {
            image_mode: true,
            ..actions()
        }
        .menu_entries(clicked(Empty, false, false)),
        [Item(Ask, true), Divider, View(VIEW)]
    );

    // 2. Selection menu keeps all 22 commands within 10 rows and two submenus at the foot.
    let view = ViewState {
        back: true,
        forward: true,
        ..VIEW
    };
    let sel_menu = context_items(
        base.menu_entries(Clicked {
            view,
            ..clicked(Ready, false, false)
        }),
        "phrons, and both kidneys combined filter",
        &base,
    );
    let picks = order(&sel_menu);
    let at = |c: Command| {
        picks
            .iter()
            .position(|p| *p == MenuPick::Page(c))
            .unwrap_or_else(|| panic!("{c:?} missing"))
    };
    let every = [
        Copy,
        LookUp,
        SearchWeb,
        Highlight,
        Underline,
        Strikethrough,
        Ask,
        AddNote,
        AddText,
        Paste,
        Bookmark,
        RotateLeft,
        RotateRight,
        RecognizeText,
        ZoomIn,
        ZoomOut,
        ActualSize,
        ZoomFit,
        Back,
        Forward,
        Share,
        Print,
    ];
    assert_eq!(every.len(), 22);
    for c in every {
        at(c);
    }
    assert_eq!([at(LookUp), at(SearchWeb), at(Ask)], [0, 1, 2]);
    assert!(at(Copy) + 1 == at(Paste) && at(Ask) < at(Copy) && at(Paste) < at(Highlight));
    assert!(
        at(Strikethrough) < at(AddNote)
            && at(AddNote) < at(AddText)
            && at(AddText) < at(Bookmark)
            && at(RecognizeText) < at(ZoomIn)
            && at(Forward) < at(Share)
    );
    assert!(
        rows(&sel_menu) <= 10
            && sel_menu
                .split(|e| matches!(e, MenuEntry::Divider))
                .all(|g| !g.is_empty() && g.len() <= 3)
    );
    let (page, tools) = submenu(&sel_menu, "Page Tools");
    assert_eq!(page, "Page 1");
    assert_eq!(
        order(tools),
        [Bookmark, RotateLeft, RotateRight, RecognizeText].map(MenuPick::Page)
    );
    let (_, view_sub) = submenu(&sel_menu, "View, Share and Print");
    assert_eq!(
        order(view_sub),
        [
            ZoomIn, ZoomOut, ActualSize, ZoomFit, Back, Forward, Share, Print
        ]
        .map(MenuPick::Page)
    );
    let strip = sel_menu
        .iter()
        .position(|e| matches!(e, MenuEntry::Tiles(_)))
        .unwrap();
    assert!(
        matches!(sel_menu[strip - 1], MenuEntry::Divider)
            && matches!(sel_menu[strip + 1], MenuEntry::Divider)
    );
    assert!(matches!(
        &sel_menu[sel_menu.len() - 2..],
        [MenuEntry::Submenu { .. }, MenuEntry::Submenu { .. }]
    ));
    assert!(width(&sel_menu) >= need(tools) + 2. * INSET - 0.01);

    // 3. Thumbnail menu keeps Copy beside Paste, Insert Pages submenu, and Delete last.
    let thumb = thumbnail_entries(false, 1, true, Some(1));
    assert_eq!(
        order(&thumb),
        [
            MenuPick::CopyPages,
            MenuPick::PastePages,
            MenuPick::Page(Bookmark),
            MenuPick::Page(RotateLeft),
            MenuPick::Page(RotateRight),
            MenuPick::InsertBlank,
            MenuPick::InsertFile,
            MenuPick::ExportPages,
            MenuPick::DeletePages
        ]
    );
    assert_eq!(
        order(submenu(&thumb, "Insert Pages").1),
        [MenuPick::InsertBlank, MenuPick::InsertFile]
    );
    assert!(
        rows(&thumb) == 8
            && matches!(
                thumb.last(),
                Some(MenuEntry::Item {
                    id: MenuPick::DeletePages,
                    ..
                })
            )
    );
    let no_paste = thumbnail_entries(true, 3, false, None);
    assert!(
        order(&no_paste)[..2] == [MenuPick::CopyPages, MenuPick::Page(RemoveBookmark)]
            && !order(&no_paste).contains(&MenuPick::DeletePages)
    );
    assert!(
        no_paste
            .iter()
            .any(|e| matches!(e, MenuEntry::Item { label, .. } if label == "Remove Bookmark"))
    );

    // 4. Sharpen image-menu combinations.
    let img_items = |picture, sharpened, multiple| {
        ImageMenu {
            picture,
            sharpened,
            multiple,
        }
        .items()
    };
    let item = |a| Entry::Item(Command::Image(a), true);
    // A diagram drawn with lines has nothing to sharpen.
    assert_eq!(img_items(false, false, true), [item(CopyImage)]);
    assert_eq!(
        img_items(true, false, true),
        [item(CopyImage), item(Sharpen)]
    );
    // The row stays: it opens the panel with the choice that was made.
    assert_eq!(
        img_items(true, true, false),
        [item(CopyImage), item(Sharpen), item(Restore), item(Save)]
    );
    assert_eq!(
        img_items(true, true, true),
        [
            item(CopyImage),
            item(Sharpen),
            item(Restore),
            item(Clear),
            item(Save)
        ]
    );
}

#[test]
fn ellipses_ask_labels_live_availability_shortcuts_and_width_limits() {
    use prev_pdf::annotation::Kind;

    // 1. No right-click row contains ellipsis; Look Up truncates cleanly; without_ellipsis strips dots.
    let figure = PageMenuActions {
        image: Some(ImageMenu {
            picture: true,
            sharpened: true,
            multiple: true,
        }),
        ocr_active: true,
        has_native_text: true,
        ..actions()
    };
    let mut menus = vec![
        thumbnail_entries(false, 1, true, Some(2)),
        without_ellipses(annotation_entries(&Kind::FreeText)),
        without_ellipses(annotation_entries(&Kind::Redact)),
        without_ellipses(toolbar_entries().into()),
        without_ellipses(ImageMenu::split_entries(
            figure.image,
            figure.ask.clone(),
            "kidneys",
        )),
    ];
    for text in [
        SelectedText::Empty,
        SelectedText::Ready,
        SelectedText::UnloadedPages,
    ] {
        for link in [false, true] {
            menus.push(menu(text, link, false, &figure));
        }
    }
    menus.push(menu(SelectedText::Empty, false, true, &figure));
    let mut seen = 0;
    for m in &menus {
        for label in all_labels(m) {
            assert!(!label.contains('…') && !label.contains("..."), "{label:?}");
            seen += 1;
        }
    }
    assert!(
        seen > 60
            && all_labels(&menus[4]).contains(&"Ask Helper".into())
            && all_labels(&menus[4]).contains(&"Save Enhanced Copy".into())
            && all_labels(&menus[0]).contains(&"Insert from File".into())
    );
    assert_eq!(look_up_label("  kidneys\n"), "Look Up “kidneys”");
    assert_eq!(
        look_up_label("The nephrons, and both kidneys combined, filter"),
        "Look Up"
    );
    assert_eq!(look_up_label(&"界".repeat(42)), "Look Up");
    assert_eq!(
        (
            doc::without_ellipsis("Print…").as_str(),
            doc::without_ellipsis("Export PNG @2x...").as_str(),
            doc::without_ellipsis("Copy").as_str()
        ),
        ("Print", "Export PNG @2x", "Copy")
    );

    // 2. Ask & image labels reach page/selection menus without leading or double dividers.
    let buddy = PageMenuActions {
        ask: Some("Ask Study Buddy…".into()),
        image: Some(ImageMenu {
            picture: true,
            sharpened: true,
            multiple: false,
        }),
        paste: false,
        ..actions()
    };
    for text in [SelectedText::Empty, SelectedText::Ready] {
        let items = context_items(
            buddy.menu_entries(clicked(text, false, false)),
            "tide",
            &buddy,
        );
        let labels: Vec<_> = items
            .iter()
            .filter_map(|i| match i {
                MenuEntry::Item {
                    id: MenuPick::Page(Ask | Image(_)),
                    label,
                    enabled: true,
                } => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            labels,
            [
                "Ask Study Buddy",
                "Copy Image",
                "Sharpen Image",
                "Restore Original Image",
                "Save Enhanced Copy"
            ]
        );
        assert!(
            !matches!(items.first(), Some(MenuEntry::Divider))
                && !items
                    .windows(2)
                    .any(|w| matches!(w, [MenuEntry::Divider, MenuEntry::Divider]))
        );
    }

    // 3. Live availability for submenus, shortcuts, icons, and width clamping.
    let disabled = PageMenuActions {
        ask: None,
        paste: false,
        bookmarked: true,
        share: false,
        print: false,
        ..actions()
    };
    let view = ViewState {
        zoom_out: false,
        zoom_in: true,
        back: true,
        forward: false,
        ..VIEW
    };
    assert_eq!(
        disabled.menu_entries(Clicked {
            view,
            ..clicked(SelectedText::Empty, false, false)
        }),
        [
            Item(AddNote, true),
            Item(AddText, true),
            Item(Paste, false),
            Divider,
            PageTools,
            View(view)
        ]
    );
    assert_eq!(
        disabled.page_tools(),
        [
            Item(RemoveBookmark, true),
            Item(RotateLeft, true),
            Item(RotateRight, true),
            Item(RecognizeText, true)
        ]
    );
    let ocr = PageMenuActions {
        ocr_active: true,
        has_native_text: true,
        ..disabled
    };
    assert_eq!(
        ocr.page_tools()[3..],
        [Item(UseNativeText, true), Item(RerecognizeText, true)]
    );
    assert_eq!(
        ocr.view_share_print(view),
        [
            Item(ZoomIn, true),
            Item(ZoomOut, false),
            Item(ActualSize, true),
            Item(ZoomFit, true),
            Divider,
            Item(Back, true),
            Item(Forward, false),
            Divider,
            Item(Share, false),
            Item(Print, false)
        ]
    );
    for (cmd, act) in [
        (Copy, Action::Copy),
        (Paste, Action::Paste),
        (Bookmark, Action::ToggleBookmark),
        (RotateLeft, Action::RotateLeft),
        (ZoomIn, Action::ZoomIn),
        (Back, Action::Back),
        (Print, Action::Print),
    ] {
        assert_eq!(cmd.shortcut(), shortcuts::label(act), "{cmd:?}");
    }
    assert_eq!(
        (LookUp.shortcut().as_deref(), Highlight.shortcut()),
        (Some("⌃⌘D"), None)
    );
    assert_eq!(
        MenuPick::CustomizeToolbar.shortcut(),
        shortcuts::label(Action::CustomizeToolbar).unwrap_or_default()
    );
    assert_eq!(
        (Ask.icon(), LookUp.icon(), SearchWeb.icon()),
        (Icon::SmartToy, Icon::AutoStories, Icon::Language)
    );
    assert!((MIN_WIDTH..=MAX_WIDTH).contains(&width(&toolbar_entries())));
    assert_eq!(
        (
            width(&[MenuEntry::item(MenuPick::GoToNote, "x".repeat(400))]),
            width(&[])
        ),
        (MAX_WIDTH, MIN_WIDTH)
    );
}

#[test]
fn viewer_page_editor_and_single_word_entries() {
    use crate::pdf::viewer::editing::{FieldEdit, TextEdit};
    use prev_pdf::{
        annotation::{Annotation, Field, FieldKind, Kind},
        geometry::{Point, Rect},
        text::{TextChar, TextLayout, TextLine},
    };

    // 1. Unloaded selected pages offer Copy but withhold Look Up and Markup.
    let (_d1, pdf) = super::super::window::tests::open_test_pdf();
    let mut viewer = super::super::window::tests::test_viewer(pdf);
    viewer.select_all();
    viewer.texts.clear();
    let (text, clk) = page_entries(&viewer, false, false);
    assert!(text.is_empty() && clk.text == SelectedText::UnloadedPages);
    let entries = actions().menu_entries(clk);
    assert!(
        entries.contains(&Item(Copy, true))
            && !entries.contains(&Item(LookUp, true))
            && !entries.contains(&Markup)
    );

    // 2. Active field or note editor suppresses the underlying page selection.
    let (_d2, pdf) = super::super::window::tests::open_test_pdf();
    let mut viewer = super::super::window::tests::test_viewer(pdf);
    viewer.select_all();
    assert_ne!(
        page_entries(&viewer, false, false).1.text,
        SelectedText::Empty
    );
    let field = FieldEdit {
        page: 0,
        value: "B+".into(),
        field: Field {
            id: 1,
            owner: 0,
            name: "Grade".into(),
            kind: FieldKind::Text {
                multiline: false,
                password: false,
            },
            rect: Rect::new(40., 40., 150., 80.),
            value: "B+".into(),
            on_value: None,
            read_only: false,
            font: Default::default(),
            padding: 2.,
            max_len: None,
            font_size: 12.0,
        },
    };
    let mut ann = Annotation::new("note", Kind::Note, Rect::new(10., 10., 25., 25.));
    ann.contents = "Grade".into();
    let note = TextEdit {
        page: 0,
        annotation: ann,
        content: iced::widget::text_editor::Content::with_text("Grade"),
        runs: vec![],
        fresh: false,
        title: String::new(),
    };
    // A ticked box keeps the keyboard, but nothing is being typed in it.
    let mut ticked = field.clone();
    ticked.field.kind = FieldKind::Checkbox;
    viewer.edit.field = Some(ticked);
    assert_ne!(
        page_entries(&viewer, false, false).1.text,
        SelectedText::Empty
    );
    viewer.edit.field = Some(field);
    let mut note = Some(note);
    for is_note in [false, true] {
        if is_note {
            viewer.edit.field = None;
            viewer.edit.text = note.take();
        }
        for link in [false, true] {
            let (t, c) = page_entries(&viewer, link, false);
            assert!(
                t.is_empty()
                    && c.text == SelectedText::Empty
                    && !c.area
                    && c.link == link
                    && c.view == ViewState::of(&viewer)
            );
        }
    }

    // 3. Single-word right-click selects the word and puts Look Up “word” first.
    let (_d3, pdf) = super::super::window::tests::open_test_pdf();
    let mut viewer = super::super::window::tests::test_viewer(pdf);
    let chars: Vec<TextChar> = "Aldosterone regulates"
        .chars()
        .enumerate()
        .map(|(i, c)| TextChar {
            character: c,
            quad: Rect::new(20.0 + i as f32 * 8.0, 20.0, 28.0 + i as f32 * 8.0, 34.0).into(),
        })
        .collect();
    let line = TextLine {
        bounds: Rect::new(20.0, 20.0, 20.0 + chars.len() as f32 * 8.0, 34.0),
        chars,
    };
    viewer
        .texts
        .insert(0, std::sync::Arc::new(TextLayout { lines: vec![line] }));
    let (dx, dy) = viewer
        .layout
        .to_document(0, Point::new(50.0, 27.0))
        .unwrap();
    assert_eq!(
        viewer.select_word_at(dx, dy).as_deref(),
        Some("Aldosterone")
    );
    let (word, clk) = word_entries(&viewer, false, false);
    assert!(
        word == "Aldosterone"
            && clk.text == SelectedText::Ready
            && clk.view == ViewState::of(&viewer)
    );
    let a = actions();
    let built = context_items(a.menu_entries(clk), &word, &a);
    assert!(
        matches!(&built[0], MenuEntry::Item { id: MenuPick::Page(LookUp), label, .. } if label == "Look Up “Aldosterone”")
    );
    let (_, link) = word_entries(&viewer, true, true);
    assert!(link.link && link.copy_link);
}

#[test]
fn every_row_takes_its_words_from_the_translations() {
    use ImageAction::*;
    let words = include_str!("../../../../../i18n/en/prev.ftl");
    let rows = [RecognizeText, RerecognizeText, UseNativeText]
        .into_iter()
        .chain([CopyImage, Sharpen, Restore, Clear, Save].map(Image));
    for row in rows {
        let label = format!(" = {}", row.label(""));
        assert!(words.lines().any(|line| line.ends_with(&label)), "{label}");
    }
}
