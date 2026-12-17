//! The question the ↻ on Start asks before restarting to
//! update. Return means Restart; Later is the Cancel button, which
//! Escape presses while the sheet is up; there is no "Don't ask again".
//! With `PREV_WISH_SHOTS_OUT` set it also draws the question, light and
//! dark, at 2×, with Cove's icon, over the plain window colour in place
//! of the sheet's frosted glass, which an offscreen drawing leaves out. AppKit needs the process main thread, so this runs
//! without the test harness, and shows no window.

fn main() {
    #[cfg(feature = "public-updates")]
    macos::run();
}

#[cfg(feature = "public-updates")]
#[expect(
    unsafe_code,
    reason = "Draw the native alert offscreen with AppKit's own appearance names"
)]
mod macos {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{
        NSAlertSecondButtonReturn, NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua,
        NSAppearanceNameDarkAqua, NSApplication, NSBitmapFormat, NSBitmapImageFileType, NSImage,
    };
    use objc2_foundation::{NSDictionary, NSString};
    use prev::app::updates::restart_question;
    use prev::trash_macos::alert;

    pub fn run() {
        let mtm = MainThreadMarker::new().expect("test runs on the process main thread");
        NSApplication::sharedApplication(mtm).finishLaunching();
        let (question, later) = alert(mtm, &restart_question("0.14.25"));
        assert_eq!(
            question.messageText().to_string(),
            "Restart to update to Cove 0.14.25?"
        );
        assert_eq!(
            question.informativeText().to_string(),
            "Cove saves your work, restarts and reopens your files."
        );
        let buttons = question.buttons();
        let titles: Vec<String> = buttons.iter().map(|b| b.title().to_string()).collect();
        assert_eq!(titles, ["Restart", "Later"]);
        let restart = buttons.objectAtIndex(0);
        assert_eq!(restart.keyEquivalent().to_string(), "\r", "Return restarts");
        assert!(!restart.hasDestructiveAction());
        assert_eq!(
            later.title().to_string(),
            "Later",
            "Later is the Cancel button"
        );
        assert_eq!(later.tag(), NSAlertSecondButtonReturn, "Later answers no");
        assert!(!question.showsSuppressionButton(), "one plain question");

        if let Some(out) = std::env::var_os("PREV_WISH_SHOTS_OUT") {
            let icon = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../data/icons/hicolor/256x256/apps/run.prev.png"
            );
            let icon = NSImage::initWithContentsOfFile(NSImage::alloc(), &NSString::from_str(icon));
            // SAFETY: Cove's own icon, set on the alert on the main thread.
            unsafe { question.setIcon(icon.as_deref()) };
            question.layout();
            // macOS's window background colour, light and dark.
            for (shade, name, paper) in [
                // SAFETY: AppKit's own appearance names, read on the main thread.
                ("light", unsafe { NSAppearanceNameAqua }, 236.0),
                ("dark", unsafe { NSAppearanceNameDarkAqua }, 50.0),
            ] {
                let window = question.window();
                window.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
                let view = window.contentView().expect("the alert's content");
                // SAFETY: the alert's live content view, on the main thread.
                let frame = unsafe { view.superview() }.unwrap_or(view);
                frame.layoutSubtreeIfNeeded();
                let bounds = frame.bounds();
                let rep = frame
                    .bitmapImageRepForCachingDisplayInRect(bounds)
                    .expect("a bitmap");
                frame.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
                assert!(
                    rep.samplesPerPixel() == 4
                        && rep.bitsPerSample() == 8
                        && !rep.bitmapFormat().contains(NSBitmapFormat::AlphaFirst)
                        && !rep
                            .bitmapFormat()
                            .contains(NSBitmapFormat::AlphaNonpremultiplied),
                    "premultiplied RGBA"
                );
                let (row, high) = (rep.bytesPerRow() as usize, rep.pixelsHigh() as usize);
                // SAFETY: the rep's own pixel buffer, `row` × `high` bytes.
                let pixels =
                    unsafe { std::slice::from_raw_parts_mut(rep.bitmapData(), row * high) };
                let wide = rep.pixelsWide() as usize;
                for y in 0..high {
                    for px in pixels[y * row..][..wide * 4].as_chunks_mut::<4>().0 {
                        let clear = 1.0 - f32::from(px[3]) / 255.0;
                        for c in &mut px[..3] {
                            *c = (f32::from(*c) + paper * clear).round().min(255.0) as u8;
                        }
                        px[3] = 255;
                    }
                }
                println!(
                    "{shade}: {}×{} px for {}×{} pt",
                    rep.pixelsWide(),
                    rep.pixelsHigh(),
                    bounds.size.width,
                    bounds.size.height
                );
                // SAFETY: PNG takes no properties; an empty dictionary is valid.
                let png = unsafe {
                    rep.representationUsingType_properties(
                        NSBitmapImageFileType::PNG,
                        &NSDictionary::new(),
                    )
                }
                .expect("PNG data");
                let path = std::path::Path::new(&out).join(format!("restart-question-{shade}.png"));
                assert!(
                    png.writeToFile_atomically(&NSString::from_str(path.to_str().unwrap()), true)
                );
            }
        }
        println!("update_restart_question: ok");
    }
}
