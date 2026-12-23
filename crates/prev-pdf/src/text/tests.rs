use super::*;

fn layout(lines: &[&str]) -> TextLayout {
    TextLayout {
        lines: lines
            .iter()
            .enumerate()
            .map(|(row, content)| line_at(content, 0.0, row as f32 * 20.0, 10.0, 12.0))
            .collect(),
    }
}

fn line_at(content: &str, x0: f32, y0: f32, char_w: f32, h: f32) -> TextLine {
    let chars = content
        .chars()
        .enumerate()
        .map(|(i, character)| {
            let cx0 = x0 + i as f32 * char_w;
            TextChar {
                character,
                quad: Rect::new(cx0, y0, cx0 + char_w, y0 + h).into(),
            }
        })
        .collect();
    let x1 = x0 + content.chars().count() as f32 * char_w;
    TextLine {
        bounds: Rect::new(x0, y0, x1, y0 + h),
        chars,
    }
}

fn vertical_line(content: &str, x: f32, y_start: f32, step: f32, width: f32) -> TextLine {
    let chars: Vec<TextChar> = content
        .chars()
        .enumerate()
        .map(|(i, character)| {
            let y = y_start - i as f32 * step;
            TextChar {
                character,
                quad: Quad {
                    ul: Point::new(x, y),
                    ur: Point::new(x, y - step),
                    ll: Point::new(x + width, y),
                    lr: Point::new(x + width, y - step),
                },
            }
        })
        .collect();
    TextLine {
        bounds: Rect::new(
            x,
            y_start - content.chars().count() as f32 * step,
            x + width,
            y_start,
        ),
        chars,
    }
}

fn slanted_line(content: &str, x0: f32, y0: f32, step: f32) -> TextLine {
    let chars: Vec<TextChar> = content
        .chars()
        .enumerate()
        .map(|(i, character)| {
            let (x, y) = (x0 + i as f32 * step, y0 - i as f32 * step);
            TextChar {
                character,
                quad: Quad {
                    ul: Point::new(x - 6.0, y - 6.0),
                    ur: Point::new(x - 6.0 + step, y - 6.0 - step),
                    ll: Point::new(x, y),
                    lr: Point::new(x + step, y - step),
                },
            }
        })
        .collect();
    let bounds = chars
        .iter()
        .map(|c| c.quad.bounds())
        .reduce(|a, b| a.union(&b))
        .unwrap();
    TextLine { bounds, chars }
}

fn normalized_lines(text: &mut TextLayout) -> Vec<String> {
    text.normalize_reading_order();
    text.lines
        .iter()
        .map(|line| line.chars.iter().map(|ch| ch.character).collect())
        .collect()
}

#[track_caller]
fn check_drag(text: &TextLayout, from: (f32, f32), to: (f32, f32), expected: &str) {
    let selected = text
        .select(Point::new(from.0, from.1), Point::new(to.0, to.1))
        .unwrap_or_else(|| panic!("no selection from {from:?} to {to:?}"));
    assert_eq!(text.text(&selected), expected, "drag {from:?} to {to:?}");
}

fn turn_selection_page(page: &mut std::sync::Arc<TextLayout>) {
    let page = std::sync::Arc::make_mut(page);
    page.turn(Size::new(600., 600.), 1);
    page.normalize_reading_order();
}

#[test]
fn basic_selection_word_line_empty_and_rotation() {
    // 1. In-line bidirectional, cross-line, snapping, word/line, select-all, and empty layouts.
    let single = layout(&["hello world"]);
    let fwd = single
        .select(Point::new(1., 5.), Point::new(52., 5.))
        .unwrap();
    let bwd = single
        .select(Point::new(52., 5.), Point::new(1., 5.))
        .unwrap();
    assert_eq!(
        (single.text(&fwd), single.highlight(&fwd), fwd),
        ("hello".into(), vec![Rect::new(0., 0., 50., 12.)], bwd)
    );

    let multi = layout(&["first line", "second line", "third"]);
    let sel = multi
        .select(Point::new(62., 5.), Point::new(22., 45.))
        .unwrap();
    assert_eq!(
        (multi.text(&sel), multi.highlight(&sel).len()),
        ("line\nsecond line\nth".into(), 3)
    );

    let pair = layout(&["abc", "def"]);
    assert_eq!(
        pair.caret_at(Point::new(500., 25.)),
        Some(Caret { line: 1, offset: 3 })
    );
    assert_eq!(
        pair.caret_at(Point::new(-5., -50.)),
        Some(Caret { line: 0, offset: 0 })
    );
    assert!(pair.is_over_text(Point::new(5., 5.)) && !pair.is_over_text(Point::new(5., 15.)));

    let words = layout(&["one two, three"]);
    assert_eq!(
        words.text(words.select_word(Point::new(55., 5.)).unwrap()),
        "two"
    );
    assert!(words.select_word(Point::new(75., 5.)).is_none());
    assert_eq!(
        words.text(words.select_line(Point::new(5., 5.)).unwrap()),
        "one two, three"
    );

    let gapped = layout(&["a", "", "b"]);
    assert_eq!(gapped.text(gapped.select_all().unwrap()), "a\n\nb");
    let empty = TextLayout::default();
    assert!(
        empty.is_empty()
            && empty
                .select(Point::new(0., 0.), Point::new(1., 1.))
                .is_none()
            && empty.select_all().is_none()
    );

    // 2. Turning a page rotates quads and bounds cleanly and returns to original.
    let mut turned = layout(&["glycogen"]);
    let before = turned.clone();
    turned.turn(Size::new(600., 800.), 1);
    assert_eq!(turned.lines[0].chars[0].quad.ul, Point::new(800., 0.));
    assert_eq!(turned.lines[0].bounds, Rect::new(788., 0., 800., 80.));
    assert_eq!(turned.quarter_turns_to_level(), 3);
    turned.turn(Size::new(800., 600.), 3);
    assert_eq!((turned, before.quarter_turns_to_level()), (before, 0));

    // 3. Word hit, word_rect_at, and select_word work at 0/90/180/270 deg.
    let rotate = |p: Point, deg: i32| match deg {
        90 => Point::new(200. - (p.y - 200.), 200. + (p.x - 200.)),
        180 => Point::new(200. - (p.x - 200.), 200. - (p.y - 200.)),
        270 => Point::new(200. + (p.y - 200.), 200. - (p.x - 200.)),
        _ => p,
    };
    for deg in [0, 90, 180, 270] {
        let chars: Vec<TextChar> = "Source page 1"
            .chars()
            .enumerate()
            .map(|(i, character)| {
                let x0 = 100. + i as f32 * 10.;
                TextChar {
                    character,
                    quad: Quad {
                        ul: rotate(Point::new(x0, 190.), deg),
                        ur: rotate(Point::new(x0 + 10., 190.), deg),
                        ll: rotate(Point::new(x0, 204.), deg),
                        lr: rotate(Point::new(x0 + 10., 204.), deg),
                    },
                }
            })
            .collect();
        let bounds = chars
            .iter()
            .map(|c| c.quad.bounds())
            .reduce(|a, b| a.union(&b))
            .unwrap();
        let u_center = chars[2].quad.bounds().center();
        let text = TextLayout {
            lines: vec![TextLine { bounds, chars }],
        };
        assert_eq!(text.word_at(u_center).unwrap().0, "Source", "deg {deg}");
        let (word, rect, vertical) = text.word_rect_at(u_center).unwrap();
        let font_h = if vertical {
            rect.x1 - rect.x0
        } else {
            rect.y1 - rect.y0
        };
        assert!(
            word == "Source"
                && vertical == (deg == 90 || deg == 270)
                && (font_h - 14.).abs() < 0.01
        );
        assert_eq!(text.text(text.select_word(u_center).unwrap()), "Source");
    }
}

#[test]
fn oriented_extents_reading_order_and_inline_merges() {
    // 1. Oriented extents project onto the comparing line's own axes even for small slants.
    let flat = line_at("level", 50., 90., 8., 11.);
    let mut tilted = line_at("label", 200., 140., 9., 12.);
    for ch in &mut tilted.chars {
        for p in [
            &mut ch.quad.ul,
            &mut ch.quad.ur,
            &mut ch.quad.ll,
            &mut ch.quad.lr,
        ] {
            p.y += 0.05 * p.x;
        }
    }
    for axes_line in [&flat, &tilted] {
        let axes = OrientedLine::from_line(axes_line).unwrap();
        for line in [&flat, &tilted] {
            let expected = line
                .chars
                .iter()
                .flat_map(|c| [c.quad.ul, c.quad.ur, c.quad.ll, c.quad.lr])
                .map(|p| axes.project(p))
                .fold(
                    (
                        f32::INFINITY,
                        f32::NEG_INFINITY,
                        f32::INFINITY,
                        f32::NEG_INFINITY,
                    ),
                    |e, (u, d)| (e.0.min(u), e.1.max(u), e.2.min(d), e.3.max(d)),
                );
            let measured = OrientedLine::from_line(line).unwrap();
            assert_eq!(axes.project_line_extents(line, &measured), expected);
        }
    }

    // 2. Late overlay superscript folds into its visual line without sweeping across the page.
    let mut overlay = TextLayout {
        lines: vec![
            line_at(
                "1. Lowering plasma volume and pressure.",
                100.,
                200.,
                6.,
                12.,
            ),
            line_at(
                "2. The juxtaglomerular apparatus releases renin.",
                100.,
                230.,
                6.,
                12.,
            ),
            line_at(
                "Diagram: liver -> angiotensinogen -> renin",
                100.,
                500.,
                6.,
                12.,
            ),
            line_at("+", 336., 198., 5., 8.),
        ],
    };
    let raw = overlay
        .select(Point::new(102., 206.), Point::new(340., 202.))
        .unwrap();
    assert!(!overlay.text(&raw).contains("Diagram") && overlay.lines.len() == 4);
    overlay.normalize_reading_order();
    assert_eq!(overlay.lines.len(), 3);
    check_drag(
        &overlay,
        (102., 206.),
        (380., 206.),
        "1. Lowering plasma volume and pressure.+",
    );

    // 3. Out-of-order two-column blocks sort top-to-bottom without interleaving columns.
    let mut cols = TextLayout {
        lines: vec![
            line_at("Footer across both columns", 40., 740., 16., 12.),
            line_at("Left column line 2", 40., 140., 7., 12.),
            line_at("Left column line 1", 40., 120., 7., 12.),
            line_at("Right column line 1", 320., 120., 7., 12.),
            line_at("Right column line 2", 320., 140., 7., 12.),
            line_at("Full-width title across both columns", 40., 40., 12., 14.),
        ],
    };
    assert_eq!(
        normalized_lines(&mut cols),
        [
            "Full-width title across both columns",
            "Left column line 1",
            "Left column line 2",
            "Right column line 1",
            "Right column line 2",
            "Footer across both columns",
        ]
    );

    // 4. RTL inline merge preserves right-to-left character order.
    let mut rtl = TextLayout {
        lines: vec![
            TextLine {
                bounds: Rect::new(210., 100., 230., 112.),
                chars: vec![
                    TextChar {
                        character: 'א',
                        quad: Rect::new(220., 100., 230., 112.).into(),
                    },
                    TextChar {
                        character: 'ב',
                        quad: Rect::new(210., 100., 220., 112.).into(),
                    },
                ],
            },
            TextLine {
                bounds: Rect::new(200., 100., 208., 112.),
                chars: vec![TextChar {
                    character: 'ג',
                    quad: Rect::new(200., 100., 208., 112.).into(),
                }],
            },
        ],
    };
    assert_eq!(normalized_lines(&mut rtl), ["אבג"]);

    // 5. Table cells & rotated labels stay distinct while deferred bold spans keep spaces.
    let mut table = TextLayout {
        lines: vec![
            line_at("15", 100., 200., 6., 12.),
            line_at("30", 125.6, 200., 6., 12.),
        ],
    };
    table.normalize_reading_order();
    assert_eq!(table.lines.len(), 2);
    assert_eq!(
        table.text(table.select_word(Point::new(105., 206.)).unwrap()),
        "15"
    );
    assert_eq!(
        table.text(table.select_line(Point::new(105., 206.)).unwrap()),
        "15"
    );

    let mut spans = TextLayout {
        lines: vec![
            line_at("Grade", 100., 200., 6., 12.),
            line_at("work", 168., 200., 6., 12.),
            line_at("Next paragraph", 100., 240., 6., 12.),
            line_at("renal", 134., 200., 6., 12.),
        ],
    };
    spans.normalize_reading_order();
    assert_eq!(
        spans.text(spans.select_word(Point::new(145., 206.)).unwrap()),
        "renal"
    );
    assert_eq!(
        spans.text(spans.select_line(Point::new(145., 206.)).unwrap()),
        "Grade renal work"
    );

    let mut rotated = TextLayout {
        lines: vec![
            vertical_line("AXIS", 80., 216., 8., 12.),
            line_at("Score", 96., 198., 6., 12.),
        ],
    };
    rotated.normalize_reading_order();
    assert_eq!(rotated.lines.len(), 2);
    assert_eq!(
        rotated.text(rotated.select_word(Point::new(105., 204.)).unwrap()),
        "Score"
    );
    assert_eq!(
        rotated.text(rotated.select_line(Point::new(105., 204.)).unwrap()),
        "Score"
    );

    // 6. Fake-bold double strikes read once while real double letters & wide-box fonts stay intact.
    let mut bold = line_at("bold", 60., 100., 6., 12.);
    let shifted = line_at("bold", 60.3, 100., 6., 12.);
    bold.chars = bold
        .chars
        .iter()
        .zip(&shifted.chars)
        .flat_map(|(&a, &b)| [a, b])
        .collect();
    assert_eq!(
        normalized_lines(&mut TextLayout { lines: vec![bold] }),
        ["bold"]
    );
    let mut doubled = TextLayout {
        lines: vec![line_at("dull", 0., 0., 6., 12.)],
    };
    doubled.normalize_reading_order();
    assert_eq!(doubled.lines[0].chars.len(), 4);
    let mut wide = line_at("cell", 0., 0., 1.9, 12.);
    for ch in &mut wide.chars {
        let b = ch.quad.bounds();
        ch.quad = Rect::new(b.x0, b.y0, b.x0 + 6.1, b.y1).into();
    }
    let mut wide = TextLayout { lines: vec![wide] };
    wide.normalize_reading_order();
    assert_eq!(wide.search("cell").len(), 1);
}

#[test]
fn distinct_labels_drop_caps_and_tight_lines() {
    // 1. Overlapping baseline labels, tall math-font labels, and 45° slanted labels stay separate.
    let mut principle = line_at("Archimedes' Principle", 287.7, 664.3, 5.5, 42.6);
    principle.bounds.y0 = 659.0;
    principle.bounds.y1 = 710.2;
    for (lines, first, second) in [
        (
            vec![
                line_at("(carboxylic acid)", 100., 300., 6., 12.),
                line_at("RCHO (aldehyde)", 190., 300., 6., 12.),
            ],
            "acid",
            "RCHO",
        ),
        (
            vec![principle, line_at("water", 345., 620.7, 2.8, 42.7)],
            "water",
            "Principle",
        ),
        (
            vec![
                slanted_line("RCO2H (carboxylic acid)", 79., 381., 4.),
                slanted_line("RCHO (aldehyde)", 156., 381., 4.),
            ],
            "acid",
            "RCHO",
        ),
    ] {
        let mut text = TextLayout { lines };
        text.normalize_reading_order();
        assert_eq!(
            (
                text.lines.len(),
                text.search(first).len(),
                text.search(second).len()
            ),
            (2, 1, 1)
        );
    }

    // 2. Lines beside a two-line drop cap stay whole, while footnote marks still join their line.
    let mut drop_cap = TextLayout {
        lines: vec![
            line_at("And he found a cave there and brought", 51., 233., 4.6, 10.),
            line_at("18", 17., 233., 13., 27.),
            line_at("her into it, and said to Mary, come", 51., 245., 4.8, 10.),
        ],
    };
    let read = normalized_lines(&mut drop_cap);
    assert!(read.contains(&"And he found a cave there and brought".into()));
    assert!(read.contains(&"her into it, and said to Mary, come".into()));
    assert_eq!(drop_cap.search("Mary").len(), 1);

    let mut footnote = TextLayout {
        lines: vec![
            line_at("glycogen", 100., 200., 6., 12.),
            line_at("12", 148.5, 196., 3., 7.),
        ],
    };
    footnote.normalize_reading_order();
    assert_eq!(footnote.lines.len(), 1);

    // 3. Tightly leaded slide lines never shuffle together.
    let mut tight = TextLayout {
        lines: vec![
            line_at(
                "Low calcium concentration in ER activates STIM1",
                705.9,
                299.6,
                4.7,
                11.3,
            ),
            line_at(
                "protein which promotes opening of ORAI calcium",
                705.9,
                306.8,
                4.9,
                11.3,
            ),
            line_at("channel in plasma membrane", 705.9, 314.7, 5.2, 11.4),
        ],
    };
    assert_eq!(
        normalized_lines(&mut tight),
        [
            "Low calcium concentration in ER activates STIM1",
            "protein which promotes opening of ORAI calcium",
            "channel in plasma membrane",
        ]
    );
    assert!(tight.search("mM").is_empty() && tight.search("STIM1 protein").len() == 1);
}

#[test]
fn search_hyphens_context_and_deduplication() {
    // 1. Soft hyphen, case-insensitive, cross-line, end-of-line hyphen, whitespace, and counts.
    assert_eq!(
        layout(&["postulated that en\u{AD}", "ergy-yielding substances"])
            .search("energy")
            .len(),
        1
    );

    let text = layout(&["Delta morphology", "site notes for", "delta region"]);
    let hits = text.search("DELTA");
    assert_eq!(hits.len(), 2);
    assert_eq!(
        (hits[0].bounds(), hits[1].bounds()),
        (Rect::new(0., 0., 50., 12.), Rect::new(0., 40., 50., 52.))
    );
    let cross = text.search("morphology site");
    assert_eq!(cross.len(), 1);
    assert_eq!(
        (
            cross[0].quads.len(),
            cross[0].quads[0].bounds(),
            cross[0].quads[1].bounds()
        ),
        (
            2,
            Rect::new(60., 0., 160., 12.),
            Rect::new(0., 20., 40., 32.)
        )
    );
    assert!(text.search("   ").is_empty() && text.non_whitespace_char_count() == 38);

    let broken = layout(&["stores glyco-", "gen in liver"]);
    let hits = broken.search("glycogen");
    assert_eq!(hits.len(), 1);
    assert_eq!(
        (hits[0].quads[0].bounds(), hits[0].quads[1].bounds()),
        (Rect::new(70., 0., 120., 12.), Rect::new(0., 20., 30., 32.))
    );
    assert_eq!(broken.search("glyco-gen").len(), 1);

    // 2. Repeated cross-line phrases collapse only when every line overlaps.
    let mut rep = layout(&["one", "two", "one", "two", "one", "two", "one", "two"]);
    rep.lines[4] = rep.lines[0].clone();
    rep.lines[5] = rep.lines[1].clone();
    rep.lines[6] = rep.lines[0].clone();
    let ys: Vec<_> = rep
        .search("one two")
        .iter()
        .map(|h| h.quads[1].bounds().y0)
        .collect();
    assert_eq!(ys, [20., 60., 140.]);

    // 3. Search context preserves word boundaries, diacritics, and ligatures.
    let ctx = layout(&[
        "Café on the shore near the quiet cove and its old harbor",
        "in the middle of a very long afternoon Café by the sea Café",
    ]);
    let hits = ctx.search("cafe");
    assert_eq!(hits.len(), 3);
    assert!(
        hits[0].snippet.prefix.is_empty()
            && hits[0].snippet.matched == "Café"
            && hits[0].snippet.suffix.ends_with("harbor…")
    );
    assert!(
        hits[1].snippet.prefix.ends_with("afternoon ")
            && hits[1].snippet.suffix == " by the sea Café"
    );
    assert!(hits[2].snippet.suffix.is_empty() && hits.iter().all(|h| !h.from_ocr));
    let wrapped = layout(&["in ﬂower glyco-", "gen levels rose"]);
    let hit = &wrapped.search("glycogen")[0].snippet;
    assert_eq!(
        (&*hit.prefix, &*hit.matched, &*hit.suffix),
        ("in ﬂower ", "glycogen", " levels rose")
    );
    assert_eq!(wrapped.search("flower")[0].snippet.matched, "ﬂower");
    assert_eq!(wrapped.search("levels rose")[0].snippet.suffix, "");
}

#[test]
fn diagram_and_prose_drag_selection() {
    // 1. Vertical drift near rotated axis & distant label stays on anchor label.
    let mut axis_doc = TextLayout {
        lines: vec![
            vertical_line("Concentration", 30., 300., 12., 12.),
            line_at("Glucose", 100., 200., 6., 12.),
            line_at("Pyruvate", 380., 195., 6., 12.),
        ],
    };
    axis_doc.normalize_reading_order();
    for (end, expected) in [((141., 198.), "Glucose"), ((124., 214.), "Gluc")] {
        check_drag(&axis_doc, (101., 206.), end, expected);
    }

    // 2. Gap overshoot waits for neighbor entry and never jumps to staggered off-row labels.
    let gap = TextLayout {
        lines: vec![
            line_at("Glucose", 100., 100., 6., 12.),
            line_at("Hexokinase", 100., 150., 6., 12.),
            line_at("Fructose-6-P", 100., 210., 6., 12.),
            line_at("ATP", 180., 100., 6., 12.),
        ],
    };
    for (x, expected) in [
        (168., "Glucose"),
        (191., "Glucose AT"),
        (220., "Glucose ATP"),
    ] {
        check_drag(&gap, (101., 106.), (x, 106.), expected);
    }
    let staggered = TextLayout {
        lines: vec![
            line_at("Glucose", 100., 100., 6., 12.),
            line_at("Hexokinase", 155., 115., 6., 12.),
        ],
    };
    check_drag(&staggered, (101., 106.), (165., 106.), "Glucose");

    // 3. Interleaved callout boxes never flicker in line gaps and stay contiguous.
    let mut boxes = TextLayout {
        lines: vec![
            line_at("Low blood", 60., 100., 6., 12.),
            line_at("Angiotensin II", 300., 108., 6., 12.),
            line_at("pressure triggers", 60., 116., 6., 12.),
            line_at("constricts vessels", 300., 124., 6., 12.),
            line_at("renin release", 60., 132., 6., 12.),
        ],
    };
    boxes.normalize_reading_order();
    let in_gap = boxes
        .select(Point::new(61., 106.), Point::new(100., 114.))
        .unwrap();
    assert!(!boxes.text(&in_gap).contains("Angiotensin"));
    check_drag(
        &boxes,
        (61., 106.),
        (140., 138.),
        "Low blood\npressure triggers\nrenin release",
    );

    // 4. Vertical pathway branch & 45° slanted label with oriented highlight quad.
    let pathway = TextLayout {
        lines: vec![
            line_at("Glucose", 80., 100., 6., 12.),
            line_at("Glycogen", 340., 105., 6., 12.),
            line_at("Glucose-6-P", 80., 160., 6., 12.),
            line_at("Glucose-1-P", 340., 165., 6., 12.),
            line_at("Fructose-6-P", 80., 220., 6., 12.),
        ],
    };
    check_drag(
        &pathway,
        (82., 106.),
        (150., 226.),
        "Glucose\nGlucose-6-P\nFructose-6-P",
    );

    let diagram = TextLayout {
        lines: vec![
            slanted_line("Oxidation", 100., 200., 5.),
            line_at("NAD+", 96., 152., 6., 10.),
        ],
    };
    assert!(!diagram.is_over_text(Point::new(135., 195.)));
    check_drag(&diagram, (97., 157.), (121., 157.), "NAD+");
    let diag_sel = diagram
        .select(Point::new(99., 196.), Point::new(141., 154.))
        .unwrap();
    assert_eq!(diagram.text(&diag_sel), "Oxidation");
    let quads = diagram.highlight_quads(&diag_sel);
    assert_eq!(quads.len(), 1);
    assert!((quads[0].ll.x - quads[0].ul.x).hypot(quads[0].ll.y - quads[0].ul.y) < 15.0);

    // 5. Short last line in prose & two-column continuous reading order (even and uneven).
    let prose = TextLayout {
        lines: vec![
            line_at("This is a full line of body prose", 60., 100., 6., 12.),
            line_at("short.", 60., 118., 6., 12.),
        ],
    };
    for x in [220., 340.] {
        check_drag(
            &prose,
            (62., 106.),
            (x, 124.),
            "This is a full line of body prose\nshort.",
        );
    }
    let mut two_col = TextLayout {
        lines: vec![
            line_at("Left line one", 50., 100., 6., 12.),
            line_at("Left line two", 50., 118., 6., 12.),
            line_at("Left line three", 50., 136., 6., 12.),
            line_at("Right line one", 320., 100., 6., 12.),
            line_at("Right line two", 320., 118., 6., 12.),
        ],
    };
    two_col.normalize_reading_order();
    check_drag(
        &two_col,
        (52., 124.),
        (408., 106.),
        "Left line two\nLeft line three\nRight line one",
    );
    let fwd = two_col
        .select(Point::new(52., 106.), Point::new(408., 106.))
        .unwrap();
    let rev = two_col
        .select(Point::new(408., 106.), Point::new(52., 106.))
        .unwrap();
    assert_eq!(
        (two_col.text(&fwd), fwd),
        (
            "Left line one\nLeft line two\nLeft line three\nRight line one".into(),
            rev
        )
    );

    let mut uneven = TextLayout {
        lines: vec![
            line_at("Left line one", 50., 100., 6., 12.),
            line_at("Left line two", 50., 118., 6., 12.),
            line_at("Right only", 320., 100., 6., 12.),
        ],
    };
    uneven.normalize_reading_order();
    check_drag(
        &uneven,
        (52., 106.),
        (385., 106.),
        "Left line one\nLeft line two\nRight only",
    );
}

#[test]
fn property_p8_cached_drag_ranges_match_exhaustive_geometry() {
    use std::sync::Arc;
    let mut rng = crate::random::Rng::new(0xc06e_0008);
    let mut cache = SelectionCache::default();
    for _ in 0..5 {
        let mut lines = Vec::new();
        for row in 0..20 {
            for x in [20., 310.] {
                lines.push(line_at(
                    "mixed fonts and widths",
                    x + rng.usize(25) as f32,
                    15. + row as f32 * 28. + rng.usize(5) as f32,
                    4. + rng.usize(7) as f32,
                    8. + rng.usize(13) as f32,
                ));
            }
        }
        let mut page = Arc::new(TextLayout { lines });
        for turn in 0..4 {
            let brute = page.selection_index(false);
            for drag in 0..50 {
                let mut pt =
                    || Point::new(rng.usize(1200) as f32 / 2., rng.usize(1200) as f32 / 2.);
                let (from, to) = (pt(), pt());
                let expected = page.select_indexed(&brute, from, to);
                assert_eq!(
                    cache.select(&page, from, to),
                    expected,
                    "turn {turn} drag {drag}"
                );
                if let Some(s) = expected {
                    assert_eq!(cache.highlight_quads(&page, &s), page.highlight_quads(&s));
                }
            }
            turn_selection_page(&mut page);
        }
    }
}

#[test]
fn indexed_selection_and_cache_invalidation() {
    use std::sync::Arc;
    let mut cache = SelectionCache::default();
    for columns in [2, 4] {
        let mut page = Arc::new(TextLayout {
            lines: (0..12)
                .flat_map(|row| {
                    (0..columns).map(move |col| {
                        line_at(
                            "cell text",
                            20. + 120. * col as f32,
                            15. + 17. * row as f32,
                            6.,
                            12.,
                        )
                    })
                })
                .collect(),
        });
        for _ in 0..4 {
            let reference = page.selection_index(false);
            for a in page.lines.iter().step_by(3) {
                for b in page.lines.iter().step_by(5) {
                    let (from, to) = (a.bounds.center(), b.bounds.center());
                    let expected = page.select_indexed(&reference, from, to);
                    assert_eq!(cache.select(&page, from, to), expected);
                    if let Some(s) = expected {
                        assert_eq!(cache.highlight_quads(&page, &s), page.highlight_quads(&s));
                    }
                }
            }
            turn_selection_page(&mut page);
        }
    }

    // Highlighter cache invalidates when page text coordinates shift even without a hit test.
    let mut page = Arc::new(layout(&["the first", "", "the third", "the last"]));
    let mut last = Vec::new();
    for (pass, shift) in [0., 250., 0.].into_iter().enumerate() {
        if pass > 0 {
            Arc::make_mut(&mut page).lines[0] = line_at("the first", shift, 0., 10., 10.);
        }
        let all = page.select_all().unwrap();
        let full = cache.highlight_quads(&page, &all);
        assert!(full == page.highlight_quads(&all) && full.len() == 3 && full != last);
        last = full;
        let start = Point::new(shift + 11., 5.);
        for end in [
            Point::new(shift + 67., 5.),
            Point::new(73., 45.),
            Point::new(20., 25.),
            Point::new(5., 5.),
            start,
            Point::new(73., 45.),
        ] {
            let expected = page.select(start, end);
            assert_eq!(cache.select(&page, start, end), expected);
            if let Some(range) = expected {
                let quads = page.highlight_quads(&range);
                assert_eq!(cache.highlight_quads(&page, &range), quads);
                assert_eq!(cache.highlight_quads(&page, &range), quads);
            }
        }
    }
    assert_eq!(
        cache.select(
            &Arc::new(TextLayout::default()),
            Point::default(),
            Point::default()
        ),
        None
    );
}
