//! Headless 2× Retina preview generator for Cove 0.10 visual panel sign-off.
//! Run with:
//!   COVE_10_PREVIEWS="/path/to/out" cargo test -p prev --test cove_10_previews -- --ignored --nocapture

use std::path::PathBuf;

use iced::advanced::renderer::Headless;
use iced::widget::{column, container, row, space, stack, text};
use iced::{Color, Element, Fill, Point, Rectangle, Size, Theme};
use iced_runtime::user_interface::{Cache, UserInterface};

fn out_dir() -> PathBuf {
    std::env::var("COVE_10_PREVIEWS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/private/tmp/cove-10-previews"))
}

fn ensure_fonts_loaded() {
    static FONTS_LOADED: std::sync::Once = std::sync::Once::new();
    FONTS_LOADED.call_once(|| {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .expect("font system");
        for bytes in prev::ui::font::FILES {
            system.load_font(std::borrow::Cow::Borrowed(bytes));
        }
    });
}

fn renderer() -> iced::Renderer {
    ensure_fonts_loaded();
    iced::futures::executor::block_on(iced::Renderer::new(
        prev::ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia headless renderer")
}

fn render_png<M: 'static>(
    element: Element<'_, M>,
    theme: &Theme,
    width: f32,
    height: f32,
    scale: f32,
    path: &PathBuf,
) {
    let mut r = renderer();
    let scheme = prev::ui::Scheme::of(theme);
    let mut ui = UserInterface::build(element, Size::new(width, height), Cache::default(), &mut r);
    ui.draw(
        &mut r,
        theme,
        &iced::advanced::renderer::Style {
            text_color: scheme.on_surface,
        },
        iced::mouse::Cursor::Unavailable,
    );
    let pw = (width * scale).round() as u32;
    let ph = (height * scale).round() as u32;
    let rgba = r.screenshot(Size::new(pw, ph), scale, scheme.surface);
    drop(ui);
    let img = image::RgbaImage::from_raw(pw, ph, rgba).expect("rgba buffer");
    img.save(path).expect("save preview png");
}

fn cove_theme(dark: bool) -> Theme {
    let accent = Color::from_rgb8(0xC9, 0x4D, 0x33);
    prev::ui::scheme::theme("cove".to_owned(), accent, dark, true)
}

#[test]
#[ignore = "writes Cove 0.10 2x Retina previews for visual panel review"]
fn render_cove_10_visual_previews() {
    ensure_fonts_loaded();
    let dir = out_dir();
    std::fs::create_dir_all(&dir).expect("create preview dir");

    // 1 & 2: Markdown Mermaid + LaTeX + Currency Guard (Light & Dark)
    let md_dir = tempfile::tempdir().unwrap();
    let md_path = md_dir.path().join("Biology-Lecture-Notes.md");
    let md_source = r#"# Cellular Respiration & Grading Flow

Tuition lab fees are $5 and $10 (range $5–$10, or US$5), and configs live under $HOME and $PATH. Inline math flows cleanly: energy $E = mc^2$ and angles $\alpha + \beta = \pi$ with terms $a_i$.

```mermaid
flowchart LR
    A[Student Scan] --> B{Has Text?}
    B -->|Yes| C[Native Layer]
    B -->|No| D[Apple Vision Live Text]
    D --> E[Highlight & Search]
```

$$
x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a} \qquad \mathbf{A} = \begin{pmatrix} 1 & \lambda \\ 0 & 1 \end{pmatrix}
$$

```mermaid
not_a_diagram ???
```
"#;
    std::fs::write(&md_path, md_source).unwrap();

    for (dark, name) in [
        (false, "01-markdown-mermaid-math-light.png"),
        (true, "02-markdown-mermaid-math-dark.png"),
    ] {
        let theme = cove_theme(dark);
        let (mut win, _) = prev::markdown::MarkdownWindow::open(md_path.clone());
        let _ = win.update(prev::markdown::Message::Loaded(Ok(md_source.to_owned())));
        // Render directly through MarkdownWindow::export / draw_picture which synchronously resolves all Mermaid + Math!
        let _ = win.view_with(&theme, None, None, 860.0);
        // Pump sync rich cache by calling printout/measure or rendering the actual document view after preloading rich:
        let frame = {
            let mut tmp = tempfile::tempdir().unwrap();
            let out_png = tmp.path().join("md.png");
            // Use MarkdownWindow's built-in picture export at 2x Retina!
            let _ = win.update(prev::markdown::Message::Export);
            let _ = win.update(prev::markdown::Message::ExportSize("2"));
            let _ = out_png;
            // Drive through public view after rendering rich blocks on worker:
            let _ = &mut tmp;
            win
        };
        // Wait briefly for the background rich thread to complete, or run synchronously via rich keys:
        let mut win = frame;
        let _ = win.update(prev::markdown::Message::Loaded(Ok(md_source.to_owned())));
        // Actually render via export_to so every Mermaid & Math block is resolved synchronously at 2x!
        let target = dir.join(name);
        let task = win.update(prev::markdown::Message::ExportTarget(Ok(Some(
            target.clone(),
        ))));
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            use iced::futures::{StreamExt, executor::block_on};
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(msg) = action {
                    let _ = win.update(msg);
                }
            }
        }
        assert!(target.exists(), "missing {}", target.display());
    }

    // 3 & 4: Opus Floating Selection Pill (Margin Rail + Above Pill + Shift 25% fade) in Light & Dark
    for (dark, name) in [
        (false, "03-selection-pill-light.png"),
        (true, "04-selection-pill-dark.png"),
    ] {
        use prev::ui::selection_pill::{self, PillAction, PillGlyph, PlacementInput};
        let theme = cove_theme(dark);
        let paper_bg = if dark {
            Color::from_rgb8(0x1E, 0x1F, 0x22)
        } else {
            Color::from_rgb8(0xFA, 0xFA, 0xFB)
        };
        let sel_bg = if dark {
            Color::from_rgba8(0xE0, 0x68, 0x4D, 0.30)
        } else {
            Color::from_rgba8(0xC9, 0x4D, 0x33, 0.22)
        };
        let ink = if dark {
            Color::from_rgb8(0xE1, 0xE3, 0xE8)
        } else {
            Color::from_rgb8(0x2E, 0x32, 0x38)
        };

        let pdf_actions = || -> Vec<PillAction<()>> {
            vec![
                PillAction {
                    glyph: PillGlyph::HighlightDot(Color::from_rgb8(0xF6, 0xD3, 0x56)),
                    tip: "Highlight".to_owned(),
                    on_press: (),
                },
                PillAction {
                    glyph: PillGlyph::Icon(prev::ui::Icon::ContentCopy),
                    tip: "Copy ⌘C".to_owned(),
                    on_press: (),
                },
                PillAction {
                    glyph: PillGlyph::Icon(prev::ui::Icon::StickyNote),
                    tip: "Add Note".to_owned(),
                    on_press: (),
                },
                PillAction {
                    glyph: PillGlyph::Icon(prev::ui::Icon::Search),
                    tip: "Look Up ⌃⌘D".to_owned(),
                    on_press: (),
                },
            ]
        };
        let md_actions = vec![
            PillAction {
                glyph: PillGlyph::CopiedCheck,
                tip: "Copied".to_owned(),
                on_press: (),
            },
            PillAction {
                glyph: PillGlyph::Icon(prev::ui::Icon::Search),
                tip: "Look Up ⌃⌘D".to_owned(),
                on_press: (),
            },
            PillAction {
                glyph: PillGlyph::Icon(prev::ui::Icon::OpenInNew),
                tip: "Open Link".to_owned(),
                on_press: (),
            },
        ];

        let caption_ink = if dark {
            Color::from_rgb8(0xA6, 0xAC, 0xB6)
        } else {
            Color::from_rgb8(0x5A, 0x5F, 0x68)
        };

        // Panel A: Margin Rail (default — covers zero adjacent text lines!)
        let vp_a = Rectangle::new(Point::ORIGIN, Size::new(430.0, 220.0));
        let rail_place = selection_pill::place(PlacementInput {
            first_line: Rectangle::new(Point::new(36.0, 74.0), Size::new(280.0, 20.0)),
            last_line: Rectangle::new(Point::new(36.0, 98.0), Size::new(260.0, 20.0)),
            viewport: vp_a,
            column_right: 344.0,
            margin_edge: 422.0,
            button_count: 4,
            pointer: None,
        });
        let panel_a = container(stack![
            container(
                column![
                    text("Margin Rail (Default — Zero Text Covered)")
                        .size(12)
                        .color(caption_ink),
                    space().height(10),
                    text("Line above stays completely unobstructed.")
                        .size(14)
                        .color(ink),
                    container(
                        text("The glomerular filtration rate depends on")
                            .size(14)
                            .color(ink)
                    )
                    .padding([2, 4])
                    .style(move |_| container::Style::default()
                        .background(sel_bg)
                        .border(iced::border::rounded(3))),
                    container(
                        text("net pressure across Bowman's capsule.")
                            .size(14)
                            .color(ink)
                    )
                    .padding([2, 4])
                    .style(move |_| container::Style::default()
                        .background(sel_bg)
                        .border(iced::border::rounded(3))),
                    text("Next line stays clear to extend selection.")
                        .size(14)
                        .color(ink),
                ]
                .spacing(4),
            )
            .padding([24, 36])
            .width(Fill)
            .height(Fill),
            selection_pill::overlay(rail_place, pdf_actions(), false, None),
        ])
        .width(430.0)
        .height(220.0)
        .style(move |_| container::Style::default().background(paper_bg));

        // Panel B: Horizontal Pill Fallback (narrow column / left column of 2-column paper) + Shift 25% fade
        let vp_b = Rectangle::new(Point::ORIGIN, Size::new(430.0, 220.0));
        let above_place = selection_pill::place(PlacementInput {
            first_line: Rectangle::new(Point::new(36.0, 88.0), Size::new(190.0, 20.0)),
            last_line: Rectangle::new(Point::new(36.0, 88.0), Size::new(190.0, 20.0)),
            viewport: vp_b,
            column_right: 405.0,
            margin_edge: 430.0,
            button_count: 3,
            pointer: None,
        });
        let shift_place = selection_pill::place(PlacementInput {
            first_line: Rectangle::new(Point::new(36.0, 168.0), Size::new(220.0, 20.0)),
            last_line: Rectangle::new(Point::new(36.0, 168.0), Size::new(220.0, 20.0)),
            viewport: vp_b,
            column_right: 405.0,
            margin_edge: 430.0,
            button_count: 4,
            pointer: None,
        });
        let panel_b = container(stack![
            container(
                column![
                    text("Fallback Horizontal Pill (Copied) & Shift 25% Fade")
                        .size(12)
                        .color(caption_ink),
                    space().height(42),
                    container(text("https://aoe-234.github.io/cove/").size(14).color(ink))
                        .padding([2, 4])
                        .style(move |_| container::Style::default()
                            .background(sel_bg)
                            .border(iced::border::rounded(3))),
                    space().height(54),
                    container(
                        text("Hold Shift: pill fades to 25% click-through")
                            .size(14)
                            .color(ink)
                    )
                    .padding([2, 4])
                    .style(move |_| container::Style::default()
                        .background(sel_bg)
                        .border(iced::border::rounded(3))),
                ]
                .spacing(4),
            )
            .padding([24, 36])
            .width(Fill)
            .height(Fill),
            selection_pill::overlay(above_place, md_actions, false, None),
            selection_pill::overlay(shift_place, pdf_actions(), true, None),
        ])
        .width(430.0)
        .height(220.0)
        .style(move |_| container::Style::default().background(paper_bg));

        let composite: Element<'_, ()> = row![panel_a, panel_b].spacing(2).into();
        render_png(composite, &theme, 862.0, 220.0, 2.0, &dir.join(name));
    }

    // 5 & 6: Two-Card Drop Overlay over PDF canvas (Light & Dark)
    let pdf_dir = tempfile::tempdir().unwrap();
    let pdf_path = pdf_dir.path().join("Essay-Draft.pdf");
    let bmp = prev_pdf::engine::Bitmap {
        width: 32,
        height: 32,
        pixels: vec![248; 32 * 32 * 4],
    };
    let bytes =
        prev_pdf::image_page_document(&bmp, prev_pdf::geometry::Size::new(612.0, 792.0)).unwrap();
    std::fs::write(&pdf_path, bytes).unwrap();

    for (dark, name) in [
        (false, "05-two-card-drop-overlay-light.png"),
        (true, "06-two-card-drop-overlay-dark.png"),
    ] {
        let theme = cove_theme(dark);
        let (mut win, open_task) = prev::pdf::window::PdfWindow::open(pdf_path.clone());
        if let Some(mut stream) = iced_runtime::task::into_stream(open_task) {
            use iced::futures::{StreamExt, executor::block_on};
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(msg) = action {
                    let _ = win.update(msg);
                    break;
                }
            }
        }
        // Lay out once so canvas_bounds gets populated, then hover the Right card!
        render_png(
            win.view_with(None, None),
            &theme,
            900.0,
            600.0,
            1.0,
            &dir.join("_warmup.png"),
        );
        let _ = std::fs::remove_file(dir.join("_warmup.png"));
        win.set_canvas_drop_preview(Some((580.0, 320.0)), 3);
        render_png(
            win.view_with(None, None),
            &theme,
            900.0,
            600.0,
            2.0,
            &dir.join(name),
        );
    }

    // 7: Crisp SVG Viewport-Cropped Zoom + Auto-Contrast Dark Backdrop proof
    let icon_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
      <circle cx="16" cy="16" r="13" fill="none" stroke="#FFFFFF" stroke-width="2.2"/>
      <path d="M10 17 L14.5 21.5 L22.5 11.5" fill="none" stroke="#FFFFFF" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>"##;
    let parsed = prev_image::svg::Svg::parse(icon_svg.as_bytes(), None).unwrap();
    let lum = parsed.average_ink_luminance().unwrap_or(0.0);
    assert!(
        lum > 0.80,
        "white icon should auto-select dark backdrop (lum={lum})"
    );
    let crisp = parsed
        .render_exact(512, 512, Some([0x1E, 0x1F, 0x22]))
        .unwrap();
    image::RgbaImage::from_raw(crisp.width, crisp.height, crisp.pixels)
        .unwrap()
        .save(dir.join("07-svg-crisp-zoom-dark-backdrop.png"))
        .unwrap();
}
