//! Cove Tips in every format opens on four everyday tips, and
//! More Tips shows the rest in groups.

use super::*;

/// Pictures of the first view and every tip, light and dark, in each
/// format. Run by hand with `PREV_WISH_SHOTS_OUT` set.
#[test]
#[ignore = "writes pictures when PREV_WISH_SHOTS_OUT is set"]
fn tips_pictures() {
    let out = PathBuf::from(std::env::var_os("PREV_WISH_SHOTS_OUT").expect("PREV_WISH_SHOTS_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    ui::motion::set_reduced(true);
    load_ui_fonts();
    for dark in [false, true] {
        let shade = if dark { "dark" } else { "light" };
        let theme = cove_theme(dark);
        let shoot = |app: &mut App, name: &str| {
            app.prev.theme = theme.clone();
            app.settle(vec![]);
            render_with_theme(app, theme.clone(), &out, &format!("318-{name}-{shade}.png"));
        };
        let mut pdf = fixture(1040.);
        pdf.frame(TITLE_BAR, Size::new(1040., 760.), false);
        pdf.send_pdf(P::Tips(true));
        shoot(&mut pdf, "pdf-tips");
        pdf.send_pdf(P::MoreTips(true));
        shoot(&mut pdf, "pdf-tips-more");
        wheel_at(&mut pdf, iced::Point::new(520., 500.), -4000.);
        shoot(&mut pdf, "pdf-tips-more-end");

        let mut md = markdown_app(1040.);
        md.send_markdown(M::Tips(true));
        shoot(&mut md, "markdown-tips");
        md.send_markdown(M::MoreTips(true));
        shoot(&mut md, "markdown-tips-more");

        for (mut app, name) in [(photo_app(1040.), "photo"), (svg_app(1040.), "svg")] {
            app.send_image(I::Tips(true));
            shoot(&mut app, &format!("{name}-tips"));
            app.send_image(I::MoreTips(true));
            shoot(&mut app, &format!("{name}-tips-more"));
        }
    }
}

fn shown(app: &mut App) -> Vec<String> {
    laid_out_labels(app)
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

fn titles(tips: &[ui::reading::modal::Tip]) -> Vec<String> {
    tips.iter().map(|tip| tip.title().to_owned()).collect()
}

/// Opens on the everyday tips alone, each on one line; More Tips adds every
/// group, and Fewer Tips, closing or reopening goes back to the first view.
fn check_disclosure(app: &mut App, sheet: ui::reading::modal::TipSheet, open: impl Fn(&mut App)) {
    let format = app.prev.title(app.id);
    open(app);
    let labels = shown(app);
    for title in titles(&sheet.everyday) {
        assert!(
            labels.contains(&title),
            "{format}: first view lacks {title}"
        );
    }
    for (group, tips) in &sheet.groups {
        assert!(
            !labels.contains(group),
            "{format}: first view shows {group}"
        );
        for title in titles(tips) {
            assert!(
                !labels.contains(&title),
                "{format}: first view shows {title}"
            );
        }
    }
    for tip in &sheet.everyday {
        let line = label_bounds(app, tip.line()).unwrap();
        assert!(
            line.height < 22.,
            "{format}: {} wraps: {line:?}",
            tip.line()
        );
    }
    toolbar_click_label(app, &prev::fl!("tips-more"));
    let labels = shown(app);
    assert!(labels.contains(&prev::fl!("tips-fewer")) && !labels.contains(&prev::fl!("tips-more")));
    for (group, tips) in &sheet.groups {
        assert!(labels.contains(group), "{format}: More Tips lacks {group}");
        for tip in tips {
            assert!(
                labels.contains(&tip.title().to_owned()),
                "{format}: More Tips lacks {}",
                tip.title()
            );
            let line = label_bounds(app, tip.line()).unwrap();
            assert!(
                line.height < 22.,
                "{format}: {} wraps: {line:?}",
                tip.line()
            );
        }
    }
    toolbar_click_label(app, &prev::fl!("tips-fewer"));
    assert!(
        !shown(app).contains(&sheet.groups[0].0),
        "{format}: Fewer Tips kept the groups"
    );
    toolbar_click_label(app, &prev::fl!("tips-more"));
    toolbar_click_label(app, "Done");
    open(app);
    assert!(
        !shown(app).contains(&sheet.groups[0].0),
        "{format}: reopening kept More Tips"
    );
    app.shortcut(Action::Escape);
}

#[test]
fn tips_open_on_everyday_tips_and_more_tips_shows_the_groups() {
    let mut pdf = fixture(1040.);
    pdf.frame(TITLE_BAR, Size::new(1040., 820.), false);
    check_disclosure(&mut pdf, pdf_window::tips_sheet(), |app| {
        app.send_pdf(P::Tips(true))
    });
    let mut md = markdown_app(1040.);
    check_disclosure(&mut md, markdown::tips_sheet(), |app| {
        app.send_markdown(M::Tips(true))
    });
    for (svg, mut app) in [(false, photo_app(1040.)), (true, svg_app(1040.))] {
        check_disclosure(&mut app, image_window::tips_sheet(svg), |app| {
            app.send_image(I::Tips(true))
        });
    }
}

/// The ⋯ item each "⋯ → Name" step names, such as Paper or Image Tools.
fn more_steps(sheet: &ui::reading::modal::TipSheet) -> Vec<String> {
    let tips = sheet
        .everyday
        .iter()
        .chain(sheet.groups.iter().flat_map(|(_, tips)| tips));
    tips.filter_map(|tip| {
        tip.line()
            .split_once("⋯ → ")
            .map(|(_, rest)| rest.to_owned())
    })
    .map(|rest| {
        let end = [" →", ",", " stops", " then"]
            .iter()
            .filter_map(|stop| rest.find(stop))
            .min();
        rest[..end.unwrap_or(rest.len())]
            .trim_end_matches('.')
            .to_owned()
    })
    .collect()
}

/// Every "⋯ → Name" step in every format names an item that format's ⋯ menu
/// shows today.
#[test]
fn tips_name_only_more_menu_items_that_exist() {
    let check = |app: &mut App, sheet: ui::reading::modal::TipSheet, format: &str| {
        let steps = more_steps(&sheet);
        assert!(!steps.is_empty(), "{format}");
        let labels = shown(app);
        for step in steps {
            assert!(
                labels.contains(&step),
                "{format}: ⋯ has no {step:?}: {labels:?}"
            );
        }
    };
    let mut pdf = fixture(1040.);
    pdf.frame(TITLE_BAR, Size::new(1040., 900.), false);
    pdf.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
    check(&mut pdf, pdf_window::tips_sheet(), "PDF");
    let mut md = markdown_app(1040.);
    md.frame(TITLE_BAR, Size::new(1040., 900.), false);
    md.send_markdown(M::More(true));
    check(&mut md, markdown::tips_sheet(), "Markdown");
    for (svg, mut app) in [(false, photo_app(1040.)), (true, svg_app(1040.))] {
        app.frame(TITLE_BAR, Size::new(1040., 900.), false);
        app.send_image(I::ToggleOverflow);
        check(
            &mut app,
            image_window::tips_sheet(svg),
            if svg { "SVG" } else { "Photo" },
        );
    }
}
