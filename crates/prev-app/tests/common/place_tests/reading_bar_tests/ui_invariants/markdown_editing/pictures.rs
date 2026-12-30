use super::*;
use prev::markdown::RevertMessage;

const TASKS: &str = "# Lab 4: Titration\n\nBring **goggles** and a *clean* flask.\n\n\
- [x] Read the safety sheet\n- [ ] Rinse the burette\n  - [ ] Twice with water\n\
- [ ] Record the first reading\n\n> Endpoint is the first *lasting* pink.\n\n\
1. Fill to zero\n2. Open slowly\n\n---\n\nSee [the rubric](rubric.md).\n";

pub(in super::super) fn split(ctx: &AuditCtx) {
    for (dark, name) in [
        (false, "markdown-edit-split-light"),
        (true, "markdown-edit-split-dark"),
    ] {
        let mut app = notes_app(1080.);
        app.frame(TITLE_BAR, Size::new(1080., 700.), false);
        app.send_markdown(M::ToggleEdit);
        app.send_markdown(M::SetEditPane(EditPane::Split));
        finish(&mut app);
        ctx.one(&mut app, cove_theme(dark), name);
    }
}

pub(in super::super) fn audit(out: &Path) {
    let ctx = AuditCtx::new(out, 120);
    for (width, height, full) in SIZES {
        for (pane, name) in [
            (EditPane::Source, "source"),
            (EditPane::Split, "split"),
            (EditPane::Preview, "preview"),
        ] {
            if width < 900. && pane == EditPane::Split {
                continue;
            }
            for dark in [false, true] {
                let mut app = open(TASKS, (width, height, full));
                app.send_markdown(M::ToggleEdit);
                app.send_markdown(M::SetEditPane(pane));
                finish(&mut app);
                let theme = if dark { "dark" } else { "light" };
                let screen = if full { "fullscreen-" } else { "" };
                let stem = format!("editing-{name}-{screen}{width}-{theme}");
                app.pointer = mouse::Cursor::Unavailable;
                ctx.one(&mut app, cove_theme(dark), &stem);
                if pane == EditPane::Source {
                    app.send_markdown(M::FormatMenu(true));
                    finish(&mut app);
                    ctx.one(&mut app, cove_theme(dark), &format!("{stem}-more"));
                }
            }
        }
    }
    for (words, name) in [
        ("Bring", "paragraph"),
        ("Lab 4", "heading"),
        ("Rinse", "list"),
    ] {
        let mut app = open(TASKS, SIZES[1]);
        edit(&mut app, EditPane::Preview);
        passages::click_end(&mut app, words);
        app.pointer = mouse::Cursor::Unavailable;
        ctx.both(&mut app, &format!("editing-passage-{name}"));
    }
    let mut app = open(TASKS, SIZES[1]);
    let id = app.doc();
    let path = app.prev.markdown_mut(id).unwrap().path().to_path_buf();
    kept_versions(&path, &[9 * 86_400, 86_400, 7200, 240]);
    app.pointer = mouse::Cursor::Unavailable;
    app.shortcut(Action::RevertTo);
    let shown = |app: &mut App| {
        let note = app.prev.markdown_mut(id).unwrap();
        note.versions_shown().map(<[_]>::to_vec)
    };
    for _ in 0..200 {
        finish(&mut app);
        if shown(&mut app).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let versions = shown(&mut app).expect("the kept versions");
    ctx.both(&mut app, "editing-revert-list");
    app.send_markdown(M::Revert(RevertMessage::Ask(versions[1].clone())));
    ctx.both(&mut app, "editing-revert-question");
    app.send_markdown(M::Revert(RevertMessage::Cancel));
    app.send_markdown(M::Revert(RevertMessage::Cancel));
    app.send_markdown(M::ToggleEdit);
    app.send_markdown(M::SetEditPane(EditPane::Split));
    finish(&mut app);
    ctx.one(&mut app, soft_stone(), "editing-split-1040-soft-stone");
}
