//! The reader must deliver the label actually under a drag, including
//! intermediate frames. A final string alone can miss a flashing neighbor.
use super::*;
use mouse::{
    Button::Left,
    Event::{ButtonPressed, ButtonReleased},
};

fn flow_map() -> Vec<u8> {
    use pdf_fixtures::{assemble_pdf, stream_object};
    // Three independent labels are drawn on one row. One more is slanted.
    // No invisible text. The link opens page two at the measurement.
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 612 792] /Resources << /Font << /F 5 0 R /T 6 0 R >> >> >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 7 0 R /Annots [9 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 8 0 R /Annots [10 0 R] >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_vec(),
        stream_object("", br#"
            .11 .21 .29 rg BT /T 22 Tf 48 734 Td (The river basin) Tj ET
            .28 .43 .48 rg BT /T 10 Tf 48 708 Td (FIELD GUIDE    /    01      WATER THROUGH THE VALLEY) Tj ET
            .87 .94 .96 rg 48 606 138 42 re f 233 606 145 42 re f 423 606 139 42 re f
            .12 .4 .48 RG 1.5 w 186 627 m 233 627 l 378 627 m 423 627 l S
            304 606 m 304 542 l 473 542 l S
            .08 .15 .22 rg BT /F 16 Tf 63 622 Td (Snow melt) Tj ET
            BT /F 16 Tf 248 622 Td (River flow) Tj ET
            BT /F 16 Tf 438 622 Td (Estuary) Tj ET
            BT /F 16 Tf .8660254 .5 -.5 .8660254 68 478 Tm (Rain gauge) Tj ET
            BT /F 16 Tf 325 513 Td (Groundwater) Tj ET
            BT /F 16 Tf 186 689 Td (Prevailing wind) Tj ET
            .09 .38 .53 rg BT /T 14 Tf 48 410 Td (Read the measurements   >) Tj ET
            48 405 185 .75 re f
            .34 .41 .48 rg BT /T 10 Tf 48 56 Td (FIELD NOTES    /    01) Tj ET
        "#),
        stream_object("", br#"
            .11 .21 .29 rg BT /T 22 Tf 48 734 Td (River flow) Tj ET
            .28 .43 .48 rg BT /T 10 Tf 48 708 Td (FIELD GUIDE    /    02      WATER THROUGH THE VALLEY) Tj ET
            BT /T 15 Tf 48 640 Td (Seasonal readings) Tj ET
            0 0 .502 rg 60 424 50 110 re f  0 0 .545 rg 135 424 50 155 re f
            .16 .49 .54 rg 210 424 50 72 re f
            .08 .15 .22 rg BT /F 12 Tf 70 400 Td (May) Tj 74 0 Td (June) Tj 74 0 Td (July) Tj ET
            .09 .38 .53 rg BT /T 14 Tf 48 320 Td (<   Return to the basin) Tj ET
            48 315 144 .75 re f
            .34 .41 .48 rg BT /T 10 Tf 48 56 Td (FIELD NOTES    /    02) Tj ET
        "#),
        b"<< /Type /Annot /Subtype /Link /Rect [46 400 249 426] /Border [0 0 0] /Dest [4 0 R /XYZ 0 792 null] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Link /Rect [46 307 210 339] /Border [0 0 0] /Dest [3 0 R /XYZ 0 792 null] >>".to_vec(),
    ])
}

#[test]
fn ui_invariant_diagram_drag_tracks_each_letter_without_flashing_another_label() {
    let bytes = flow_map();
    let mut app = pdf_fixture_with(1080., "Basin.pdf", |path| {
        std::fs::write(path, &bytes).unwrap()
    });
    let started = Instant::now();
    while !app.pdf().viewer().unwrap().texts.contains_key(&0) {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "first page text"
        );
        finish(&mut app);
    }
    let evidence = std::env::var_os("COVE_DIAGRAM_EVIDENCE");
    if let Some(dir) = &evidence {
        std::fs::write(Path::new(dir).join("Basin.pdf"), &bytes).unwrap();
    }
    for (label, angle, start_x, start_y) in [
        ("River flow", 0.0_f32, 248., 165.),
        ("Rain gauge", -30., 65.5, 309.67),
    ] {
        let (sin, cos) = angle.to_radians().sin_cos();
        let at = |app: &mut App, n: f32, drift: f32| {
            let along = 9.6 * n;
            reading_point(
                app,
                start_x + along * cos - drift * sin,
                start_y + along * sin + drift * cos,
            )
        };
        let head = at(&mut app, 0.14, 0.);
        move_pointer(&mut app, head);
        app.mouse(ButtonPressed(Left));
        for step in 1..=label.len() + 2 {
            let drift = if step % 2 == 0 { -2. } else { 2. };
            let pos = at(&mut app, step as f32 - 0.12, drift);
            move_pointer(&mut app, pos);
            let text = app
                .pdf()
                .viewer()
                .unwrap()
                .selected_text()
                .unwrap_or_default();
            let wanted = &label[..step.min(label.len())];
            assert_eq!(text.trim_end(), wanted.trim_end(), "{label} at {step}");
            if let Some(dir) = &evidence
                && matches!(step, 3 | 7 | 12)
            {
                let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
                let (w, h, rgba) = render_app_rgba(&mut app, theme);
                ::image::RgbaImage::from_raw(w, h, rgba)
                    .unwrap()
                    .save(Path::new(dir).join(format!("{label}-{step:02}.png")))
                    .unwrap();
            }
        }
        app.mouse(ButtonReleased(Left));
        assert_eq!(
            app.pdf().viewer().unwrap().selected_text().as_deref(),
            Some(label)
        );
    }
}

#[test]
fn ui_invariant_dragging_inside_a_markdown_diagram_selects_the_visible_label() {
    let source = "# Field notes\n\nWater through the valley\n\n```mermaid\nflowchart LR\n  A[Snow melt] --> B[River flow] --> C[Estuary]\n```\n\nThe mouth of the river meets the sea.";
    let mut app = App::open_with("Watershed.md", |p| std::fs::write(p, source).unwrap(), held);
    app.frame(TITLE_BAR, Size::new(1040., 720.), false);
    #[derive(Default)]
    struct Picture(Option<Rectangle>);
    impl Operation for Picture {
        fn container(&mut self, id: Option<&iced::widget::Id>, bounds: Rectangle) {
            if id == Some(&iced::widget::Id::new("markdown-picture")) {
                self.0 = Some(bounds);
            }
        }
        fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
            visit(self);
        }
    }
    let start = Instant::now();
    let picture = loop {
        finish(&mut app);
        let mut op = Picture::default();
        let mut view = UserInterface::build(
            app.prev.view(app.id),
            app.size,
            app.cache.take().unwrap_or_default(),
            &mut app.renderer,
        );
        view.operate(&app.renderer, &mut op);
        app.cache = Some(view.into_cache());
        if let Some(bounds) = op.0 {
            break bounds;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "diagram never appeared"
        );
    };
    // Center node, 60 points of type at natural size. Start and end inside
    // the "R" and "w", then overshoot into the whitespace before Estuary.
    let middle = picture.center();
    let scale = picture.height / 74.25;
    let at = |x: f32| iced::Point::new(middle.x + x * scale, middle.y - 5. * scale);
    let save = |app: &mut App, phase: &str| {
        if let Some(dir) = std::env::var_os("COVE_DIAGRAM_EVIDENCE") {
            std::fs::write(Path::new(&dir).join("Watershed.md"), source).unwrap();
            let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
            let (w, h, rgba) = render_app_rgba(app, theme);
            ::image::RgbaImage::from_raw(w, h, rgba)
                .unwrap()
                .save(Path::new(&dir).join(format!("flowchart-{phase}.png")))
                .unwrap();
        }
    };
    save(&mut app, "before");
    move_pointer(&mut app, at(-24.));
    app.mouse(ButtonPressed(Left));
    let doc = app.doc();
    for (dx, expected) in [
        (-7., "Riv"),
        (5., "River"),
        (32., "River flow"),
        (86., "River flow"),
    ] {
        move_pointer(&mut app, at(dx));
        let selected = app
            .prev
            .markdown_mut(doc)
            .unwrap()
            .selected_text()
            .unwrap_or_default();
        assert_eq!(selected.trim_end(), expected, "diagram {picture:?} at {dx}");
    }
    app.mouse(ButtonReleased(Left));
    save(&mut app, "selected");
    assert_eq!(
        app.prev.markdown_mut(doc).unwrap().selected_text(),
        Some("River flow")
    );
    // In a diagram the selection is painted over the image. Reusing the
    // opaque paragraph background here would hide all the selected ink.
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let (w, _, rgba) = render_app_rgba(&mut app, theme);
    let region = |a: f32| (a * 2.) as usize;
    let mut ink = 0;
    let mut tinted = 0;
    for y in region(at(0.).y - 6.)..region(at(0.).y + 6.) {
        for x in region(at(-24.).x)..region(at(32.).x) {
            let i = 4 * (y * w as usize + x);
            ink += usize::from(rgba[i + 1] < 135);
            tinted += usize::from(rgba[i] > rgba[i + 2].saturating_add(22));
        }
    }
    assert!(ink > 80 && tinted > 200, "ink={ink} tinted={tinted}");
    // Escape clears the selection itself after any floating copy action.
    app.prev.markdown_mut(doc).unwrap().dismiss_selection_pill();
    app.shortcut(Action::Escape);
    app.settle(vec![]);
    assert_eq!(app.prev.markdown_mut(doc).unwrap().selected_text(), None);
    // Start from the right. Several moves can arrive before Cove has
    // rebuilt its view, including a return to the starting letter.
    move_pointer(&mut app, at(32.));
    app.mouse(ButtonPressed(Left));
    for (x, expected) in [(8., Some("flow")), (-24., Some("River flow")), (32., None)] {
        move_pointer(&mut app, at(x));
        assert_eq!(app.prev.markdown_mut(doc).unwrap().selected_text(), expected);
    }
    app.mouse(ButtonReleased(Left));
}
