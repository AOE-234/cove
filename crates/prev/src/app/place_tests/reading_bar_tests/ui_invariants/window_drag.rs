//! Executable UI invariants for native macOS top-bar window dragging (wish #141).
//!
//! Verifies across PDF (with and without Markup row), Markdown, Photo, SVG, and
//! Start windows — across narrow, standard, and wide widths — that:
//! 1. The native AppKit drag plan (`ui::drag_region::Plan`) collected during
//!    real UI draws stays in strict parity with iced's laid-out top-bar controls
//!    and empty drag space (every interactive control is excluded from window
//!    dragging; every genuinely empty top-bar strip drags the window).
//! 2. Short filenames in Photo/SVG/Markdown/PDF never turn empty bar space to
//!    their right into a dead non-draggable zone.
//! 3. Below-bar space (including the PDF Markup row) and the outermost top
//!    resize edge never trigger window drag.
//! 4. Full screen, Settings, Customize Toolbar, Rename popovers, and More menus
//!    suppress native window dragging cleanly and restore it when closed, while
//!    non-modal search status chips (`AttachedBelow`) do not suppress dragging.

use super::*;
use prev::ui::drag_region;

fn draw_drag_plan(app: &mut App) -> drag_region::Plan {
    let theme = app.prev.theme.clone();
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    let _ = view.update(
        &[Event::Window(
            window::Event::RedrawRequested(Instant::now()),
        )],
        app.pointer,
        &mut app.renderer,
        &mut clipboard::Null,
        &mut vec![],
    );
    view.draw(
        &mut app.renderer,
        &theme,
        &iced::advanced::renderer::Style {
            text_color: Color::BLACK,
        },
        app.pointer,
    );
    app.cache = Some(view.into_cache());
    drag_region::last_plan().expect("root view must publish a top-bar drag plan on draw")
}

fn is_bar_press(message: &Message) -> bool {
    match message {
        Message::Pdf(_, P::ReadingBarPressed)
        | Message::Markdown(_, M::BarPressed)
        | Message::Image(_, I::BarPressed) => true,
        #[cfg(target_os = "macos")]
        Message::StartBarPressed(_) => true,
        _ => false,
    }
}

fn bar_press_at(app: &mut App, x: f32, y: f32) -> bool {
    app.pointer = mouse::Cursor::Available(iced::Point::new(x, y));
    let messages = app.pass(&[
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    messages.iter().any(is_bar_press)
}

/// Checks strict parity between iced's laid-out top-bar hit regions and the
/// native AppKit drag plan across top (`y=7`), middle (`y=27`), and bottom
/// (`y=48`) strips of the 54 pt top bar, plus below-bar exclusion and the top
/// resize edge.
fn assert_top_bar_drag_parity(label: &str, app: &mut App, width: f32) {
    let plan = draw_drag_plan(app);
    assert!(
        plan.draggable,
        "{label}: top bar must be natively draggable in ordinary windowed mode"
    );
    assert!(
        (plan.bar_height - 54.0).abs() < 0.5,
        "{label}: expected 54 pt integrated bar height, got {}",
        plan.bar_height
    );

    // Below-bar points (markup row, tab strip, document top) must never drag.
    for y in [54.0, 60.0, 72.0] {
        for x in [120.0, width * 0.5, width - 120.0] {
            assert!(
                !plan.point_drags_window(x, y),
                "{label}: below-bar point ({x}, {y}) must not drag the window"
            );
        }
    }

    // Probe the resize edges and corners for a competing bar press. AppKit
    // itself chooses the resize cursor and moves the window in a live trial.
    let bottom = app.size.height - 1.;
    for x in [1., width * 0.5, width - 1.] {
        for y in [1., bottom] {
            assert!(!bar_press_at(app, x, y), "{label}: bar press at edge ({x}, {y})");
        }
    }
    for x in [1., width - 1.] {
        for y in [bottom * 0.5, bottom] {
            assert!(
                !plan.point_drags_window(x, y) && !bar_press_at(app, x, y),
                "{label}: drag at resize edge ({x}, {y})"
            );
        }
    }

    let x_start = 92i32;
    let x_end = (width as i32 - 14).max(x_start + 8);
    let mut draggable_hits_by_band = [0usize; 3];
    let mut control_hits = 0usize;

    for (band_idx, y) in [7.0f32, 27.0, 48.0].into_iter().enumerate() {
        let mut x = x_start;
        while x <= x_end {
            let xf = x as f32;
            let iced_empty = bar_press_at(app, xf, y);
            let native_drags = plan.point_drags_window(xf, y);

            if !iced_empty {
                control_hits += 1;
                assert!(
                    !native_drags,
                    "{label}: control at ({xf}, {y}) absorbed iced press but was NOT excluded from native drag regions! rects={:?}",
                    plan.no_drag_rects
                );
            } else {
                // Allow the 1 pt outward integer quantization seam at control edges;
                // any point that is empty in iced both 2 pt left and 2 pt right MUST
                // be natively draggable (catches oversized containers like width(room)).
                let strictly_empty =
                    bar_press_at(app, (xf - 2.0).max(86.0), y)
                        && bar_press_at(app, (xf + 2.0).min(width - 8.0), y);
                if strictly_empty {
                    assert!(
                        native_drags,
                        "{label}: empty bar point ({xf}, {y}) emitted iced bar-press but was blocked by native no_drag_rects! rects={:?}",
                        plan.no_drag_rects
                    );
                }
                if native_drags {
                    draggable_hits_by_band[band_idx] += 1;
                }
            }
            x += 8;
        }
    }

    assert!(
        control_hits > 0,
        "{label}: sanity check expected interactive controls in the top bar"
    );
    assert!(
        draggable_hits_by_band[0] >= 5 && draggable_hits_by_band[2] >= 5,
        "{label}: top (y=7) and bottom (y=48) bar strips must offer wide draggable targets, got {draggable_hits_by_band:?}"
    );
    assert!(
        draggable_hits_by_band[1] >= 1,
        "{label}: middle band (y=27) must have at least one draggable empty gap between controls, got {draggable_hits_by_band:?}"
    );
}

#[test]
fn ui_invariant_top_bar_native_drag_regions_match_empty_space_in_every_format_and_width() {
    // 1. PDF across narrow, standard, and wide widths, plus with Markup row open.
    for width in [700.0, 1000.0, 1400.0] {
        let mut pdf = App::open_pdf("Coastal survey.pdf", five_pages);
        pdf.frame(TITLE_BAR, Size::new(width, 700.0), false);
        assert_top_bar_drag_parity(&format!("PDF w={width}"), &mut pdf, width);

        if width == 1000.0 {
            pdf.deliver(vec![Message::Pdf(pdf.doc(), P::ToggleMarkupBar)]);
            pdf.settle(vec![]);
            assert_top_bar_drag_parity("PDF w=1000 markup-open", &mut pdf, width);
        }
    }

    // 2. Markdown across narrow, standard, and wide widths.
    for width in [700.0, 1000.0, 1400.0] {
        let mut md = markdown_app(width);
        assert_top_bar_drag_parity(&format!("Markdown w={width}"), &mut md, width);
    }

    // 3. Photo across standard and wide widths, verifying wide empty space around a short filename.
    for width in [760.0, 1040.0] {
        let mut photo = photo_app(width);
        assert_top_bar_drag_parity(&format!("Photo w={width}"), &mut photo, width);
        if width == 1040.0 {
            let plan = draw_drag_plan(&mut photo);
            let empty_middle_pts = (92..1026)
                .filter(|&x| plan.point_drags_window(x as f32, 27.0))
                .count();
            assert!(
                empty_middle_pts >= 250,
                "Photo with short filename 'lab-bench.png' at w=1040 must leave wide draggable middle space (got {empty_middle_pts} pt); rects={:?}",
                plan.no_drag_rects
            );
        }
    }

    // 4. SVG across standard and wide widths, verifying wide empty space around a short filename.
    for width in [760.0, 1040.0] {
        let mut svg = svg_app(width);
        assert_top_bar_drag_parity(&format!("SVG w={width}"), &mut svg, width);
        if width == 1040.0 {
            let plan = draw_drag_plan(&mut svg);
            let empty_middle_pts = (92..1026)
                .filter(|&x| plan.point_drags_window(x as f32, 27.0))
                .count();
            assert!(
                empty_middle_pts >= 200,
                "SVG with short filename 'cove-mark.svg' at w=1040 must leave wide draggable middle space (got {empty_middle_pts} pt); rects={:?}",
                plan.no_drag_rects
            );
        }
    }

    // 5. Start screen across standard and wide widths (with and without recents).
    for (width, recents) in [(760.0, true), (1100.0, true), (900.0, false)] {
        let mut start = start_app(width, recents);
        assert_top_bar_drag_parity(
            &format!("Start w={width} recents={recents}"),
            &mut start,
            width,
        );
    }
}

#[test]
fn ui_invariant_top_bar_native_drag_suppressed_in_modals_popovers_customizer_and_fullscreen() {
    // PDF states: full screen, Settings, Rename popover, More menu, Customize Toolbar, and non-modal search chip.
    let mut pdf = App::open_pdf("Coastal survey.pdf", five_pages);
    pdf.frame(TITLE_BAR, Size::new(1000.0, 700.0), false);
    assert!(draw_drag_plan(&mut pdf).draggable);

    // Full screen suppresses dragging; returning to windowed restores it.
    pdf.frame(0.0, Size::new(1312.0, 848.0), true);
    let fs_plan = draw_drag_plan(&mut pdf);
    assert!(
        !fs_plan.draggable && !fs_plan.point_drags_window(400.0, 27.0),
        "Full-screen PDF must never allow window dragging"
    );
    pdf.frame(TITLE_BAR, Size::new(1000.0, 700.0), false);
    assert!(
        draw_drag_plan(&mut pdf).draggable,
        "Leaving full screen must restore top-bar dragging"
    );

    // Settings modal suppresses dragging; closing restores it.
    pdf.deliver(vec![Message::Perform(pdf.id, Action::Settings)]);
    pdf.settle(vec![]);
    assert!(
        !draw_drag_plan(&mut pdf).draggable,
        "Settings open must suppress top-bar dragging"
    );
    pdf.deliver(vec![Message::CloseSettings(pdf.id)]);
    pdf.settle(vec![]);
    assert!(
        draw_drag_plan(&mut pdf).draggable,
        "Closing Settings must restore top-bar dragging"
    );

    // Rename popover suppresses dragging; closing restores it.
    #[cfg(target_os = "macos")]
    {
        pdf.deliver(vec![Message::Pdf(pdf.doc(), P::ToggleNamePopover)]);
        pdf.settle(vec![]);
        assert!(
            !draw_drag_plan(&mut pdf).draggable,
            "Rename popover open must suppress top-bar dragging"
        );
        pdf.deliver(vec![Message::Pdf(pdf.doc(), P::CloseNamePopover)]);
        pdf.settle(vec![]);
        assert!(
            draw_drag_plan(&mut pdf).draggable,
            "Closing Rename popover must restore top-bar dragging"
        );
    }

    // More menu suppresses dragging; closing restores it.
    pdf.deliver(vec![Message::Pdf(
        pdf.doc(),
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    pdf.settle(vec![]);
    assert!(
        !draw_drag_plan(&mut pdf).draggable,
        "PDF More menu open must suppress top-bar dragging"
    );
    pdf.deliver(vec![Message::Pdf(pdf.doc(), P::Overflow(None))]);
    pdf.settle(vec![]);
    assert!(
        draw_drag_plan(&mut pdf).draggable,
        "Closing PDF More menu must restore top-bar dragging"
    );

    // Customize Toolbar suppresses dragging; Done restores it.
    #[cfg(target_os = "macos")]
    {
        pdf.deliver(vec![Message::Pdf(
            pdf.doc(),
            P::Customize(pdf_window::Customize::Open),
        )]);
        pdf.settle(vec![]);
        assert!(
            !draw_drag_plan(&mut pdf).draggable,
            "Customize Toolbar open must suppress top-bar dragging"
        );
        pdf.deliver(vec![Message::Pdf(
            pdf.doc(),
            P::Customize(pdf_window::Customize::Done),
        )]);
        pdf.settle(vec![]);
        assert!(
            draw_drag_plan(&mut pdf).draggable,
            "Closing Customize Toolbar must restore top-bar dragging"
        );
    }

    // Active PDF search with AttachedBelow status chip must NOT suppress dragging.
    pdf.frame(TITLE_BAR, Size::new(900.0, 700.0), false);
    pdf.deliver(vec![Message::Pdf(
        pdf.doc(),
        P::Viewer(prev::pdf::viewer::PdfMessage::SearchChanged("Page".into())),
    )]);
    pdf.settle(vec![]);
    assert!(
        draw_drag_plan(&mut pdf).draggable,
        "Non-modal search match chip (AttachedBelow) must NOT suppress top-bar dragging"
    );

    // Markdown More menu & Name popover suppress dragging; closing restores it.
    let mut md = markdown_app(1000.0);
    assert!(draw_drag_plan(&mut md).draggable);
    md.deliver(vec![Message::Markdown(md.doc(), M::More(true))]);
    md.settle(vec![]);
    assert!(
        !draw_drag_plan(&mut md).draggable,
        "Markdown More menu open must suppress top-bar dragging"
    );
    md.deliver(vec![Message::Markdown(md.doc(), M::More(false))]);
    md.settle(vec![]);
    assert!(
        draw_drag_plan(&mut md).draggable,
        "Closing Markdown More menu must restore top-bar dragging"
    );

    // Photo More menu suppresses dragging; closing restores it.
    let mut photo = photo_app(1000.0);
    assert!(draw_drag_plan(&mut photo).draggable);
    photo.deliver(vec![Message::Image(photo.doc(), I::ToggleOverflow)]);
    photo.settle(vec![]);
    assert!(
        !draw_drag_plan(&mut photo).draggable,
        "Photo More menu open must suppress top-bar dragging"
    );
    photo.deliver(vec![Message::Image(photo.doc(), I::CloseOverflow)]);
    photo.settle(vec![]);
    assert!(
        draw_drag_plan(&mut photo).draggable,
        "Closing Photo More menu must restore top-bar dragging"
    );
}

/// Wish #188: with a search typed, the Search field grows and tools step
/// into `…`, and the top bar still drags the window from every empty strip
/// (including the gaps beside the field) and from nowhere else.
#[test]
fn ui_invariant_wish_188_top_bar_still_drags_with_a_search_typed() {
    use prev::pdf::viewer::PdfMessage;
    for width in [640.0, 1100.0, 1512.0] {
        let mut pdf = App::open_pdf("Coastal survey.pdf", five_pages);
        pdf.frame(TITLE_BAR, Size::new(width, 700.0), false);
        pdf.shortcut(Action::Find);
        pdf.tell_pdf(PdfMessage::SearchChanged("glycogenesis".into()));
        pdf.settle(vec![]);
        pdf.frame(TITLE_BAR, Size::new(width, 700.0), false);
        let label = format!("PDF w={width} searching");
        assert_top_bar_drag_parity(&label, &mut pdf, width);
        assert_gaps_beside_search_drag(&label, &mut pdf);
    }
    for width in [760.0, 1000.0, 1400.0] {
        let mut md = markdown_app(width);
        md.shortcut(Action::Find);
        let doc = md.doc();
        md.deliver(vec![Message::Markdown(
            doc,
            M::SearchChanged("glycogenesis".into()),
        )]);
        finish(&mut md);
        md.frame(TITLE_BAR, Size::new(width, 700.0), false);
        let label = format!("Markdown w={width} searching");
        assert_top_bar_drag_parity(&label, &mut md, width);
        assert_gaps_beside_search_drag(&label, &mut md);
    }
}

/// A point just before the Search field's outline and one just after it
/// drag the window.
fn assert_gaps_beside_search_drag(label: &str, app: &mut App) {
    let field = text_inputs(app)
        .into_iter()
        .rfind(|b| b.y < 60.)
        .unwrap_or_else(|| panic!("{label}: no Search field in the bar"));
    let plan = draw_drag_plan(app);
    // The field's own no-drag area (its outline), then the nearest point
    // on each side of it within the gap before the next item.
    let (cx, cy) = (field.x + field.width / 2., field.y + field.height / 2.);
    let [x, _, w, _] = plan
        .no_drag_rects
        .iter()
        .find(|&&[x, y, w, h]| cx >= x && cx <= x + w && cy >= y && cy <= y + h)
        .copied()
        .unwrap_or_else(|| panic!("{label}: Search is not kept from dragging"));
    let before = (1..40).any(|d| plan.point_drags_window(x - d as f32, 27.0));
    let after = (1..40).any(|d| plan.point_drags_window(x + w + d as f32, 27.0));
    assert!(
        before && after,
        "{label}: the gaps beside Search must drag the window (before {before}, after {after}); field {field:?}, rects={:?}",
        plan.no_drag_rects
    );
}
