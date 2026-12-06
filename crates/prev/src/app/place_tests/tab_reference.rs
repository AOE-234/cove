//! Shared with the Step 1 source when comparing the single-tab pixels.
use super::*;

#[test]
#[ignore = "writes the one-document Retina comparison set"]
fn one_tab_reference() {
    let out = PathBuf::from(std::env::var_os("COVE_TAB_REFERENCE").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    ui::motion::set_reduced(true);
    ui::component::set_floating_bars(false);
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }
    let mut pdf = named_fixture(420.0, "Exam 4 – Lee.pdf");
    let mut photo = App::open_with(
        "Ridge.png",
        |path| {
            ::image::RgbaImage::from_pixel(320, 200, ::image::Rgba([102, 153, 138, 255]))
                .save(path)
                .unwrap();
        },
        held,
    );
    let mut markdown = App::open_with(
        "Field notes.md",
        |path| {
            std::fs::write(
                path,
                "# Field notes\n\nThree observations from the survey.\n",
            )
            .unwrap();
        },
        held,
    );
    for (name, app) in [
        ("pdf", &mut pdf),
        ("photo", &mut photo),
        ("markdown", &mut markdown),
    ] {
        app.deliver(vec![Message::ScaleFactor(app.id, 2.0)]);
        for fullscreen in [false, true] {
            for width in [420.0, 800.0, 1512.0] {
                app.frame(
                    if fullscreen { 0.0 } else { TITLE_BAR },
                    Size::new(width, 600.0),
                    fullscreen,
                );
                finish(app);
                for dark in [false, true] {
                    capture(
                        app,
                        dark,
                        &out,
                        &format!(
                            "{name}-{}",
                            if fullscreen { "fullscreen" } else { "window" }
                        ),
                    );
                }
            }
        }
    }
}

fn held(app: &mut App, opening: Task<Message>) {
    app.held = Some(Held::new());
    app.absorb(opening);
}
