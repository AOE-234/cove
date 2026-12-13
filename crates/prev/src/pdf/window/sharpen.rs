//! Temporary reading aid. No document mutation, dirty notification or
//! normal Save path runs when the reader changes image strength.
use super::*;
use crate::pdf::context_macos::{ImageAction, ImageMenu};
use prev_pdf::{
    geometry::Point,
    sharpen::{Enhancement, Enhancements, ImageId, Strength},
    worker::Ticket,
};

impl PdfWindow {
    pub(super) fn image_menu(
        viewer: &PdfViewer,
        page: usize,
        point: Point,
    ) -> Option<(ImageId, ImageMenu)> {
        let id = viewer.image_display(page)?.image_at(point)?;
        let strength = viewer
            .image_edits(page)
            .iter()
            .find(|e| e.image == id)
            .map(|e| e.strength);
        let multiple = viewer.enhancements.values().flatten().nth(1).is_some();
        Some((id, ImageMenu { strength, multiple }))
    }

    pub fn split_image_context(&mut self, surface: usize, x: f32, y: f32) -> Task<Message> {
        let Some(viewer) = self.split_viewer.as_ref() else {
            return Task::none();
        };
        if self.image_mode
            || self.rename_in_progress()
            || !viewer.view.contains(x, y)
            || self.viewer().is_none_or(|v| v.page_change_pending())
        {
            return Task::none();
        }
        let Some((page, point)) = viewer.layout.hit(x, y) else {
            return Task::none();
        };
        let Some((id, menu)) = Self::image_menu(viewer, page, point) else {
            return Task::none();
        };
        match menu.choose(surface) {
            Some(action) => self.image_action(page, id, action, true),
            None => Task::none(),
        }
    }

    pub(super) fn image_action(
        &mut self,
        page: usize,
        id: ImageId,
        action: ImageAction,
        split: bool,
    ) -> Task<Message> {
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        if viewer.page_change_pending() || self.image_mode || self.rename_in_progress() {
            return Task::none();
        }
        if viewer.sharpening {
            self.notice = Some("Still sharpening the image. Try again in a moment.".into());
            return Task::none();
        }
        let epoch = viewer.page_map();
        let ticket = viewer.alive.clone();
        let mut changes = viewer.enhancements.clone();
        match action {
            ImageAction::Save => {
                let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
                return Task::perform(
                    crate::dialog::save_file(
                        "Save Enhanced Copy".into(),
                        format!("{stem} Enhanced.pdf"),
                    ),
                    move |target| Message::EnhancedTarget(ticket, epoch, target),
                );
            }
            ImageAction::Clear => changes.clear(),
            ImageAction::Restore => {
                if let Some(edits) = changes.get_mut(&page) {
                    edits.retain(|e| e.image != id);
                    if edits.is_empty() {
                        changes.remove(&page);
                    }
                }
            }
            ImageAction::Sharpen | ImageAction::More => {
                let from = if split {
                    self.split_viewer.as_deref()
                } else {
                    Some(viewer)
                };
                let Some(source) = from.and_then(|v| v.image_display(page)) else {
                    return Task::none();
                };
                let edits = changes.entry(page).or_default();
                edits.retain(|e| e.image != id);
                edits.push(Enhancement {
                    image: id,
                    strength: if action == ImageAction::More {
                        Strength::Strong
                    } else {
                        Strength::Normal
                    },
                });
                let requested = edits.clone();
                self.viewer_mut().unwrap().sharpening = true;
                return Task::perform(
                    spawn(move || {
                        source
                            .sharpened(&requested)
                            .map(|_| ())
                            .map_err(|error| error.describe())
                    }),
                    move |result| {
                        Message::Sharpened(
                            ticket,
                            epoch,
                            changes,
                            result.unwrap_or_else(|_| {
                                Err("The image could not be processed.".into())
                            }),
                        )
                    },
                );
            }
        }
        self.finish_sharpen(ticket, epoch, changes, Ok(()))
    }

    pub(super) fn finish_sharpen(
        &mut self,
        ticket: Ticket,
        epoch: u64,
        changes: Enhancements,
        result: Result<(), String>,
    ) -> Task<Message> {
        let Some(viewer) = self.viewer_mut() else {
            return Task::none();
        };
        if !ticket.is(&viewer.alive) {
            return Task::none();
        }
        let sharpened = viewer.sharpening;
        viewer.sharpening = false;
        if epoch != viewer.page_map() || viewer.page_change_pending() {
            return Task::none();
        }
        if let Err(error) = result {
            self.notice = Some(format!("Couldn’t sharpen this image. {error}"));
            return Task::none();
        }
        let clear_all =
            changes.is_empty() && viewer.enhancements.values().flatten().nth(1).is_some();
        let primary = viewer
            .set_enhancements(changes.clone())
            .map(Message::Viewer);
        let secondary = self
            .split_viewer
            .as_mut()
            .map_or_else(Task::none, |viewer| {
                viewer.set_enhancements(changes).map(Message::SplitViewer)
            });
        self.notice = Some(
            if sharpened {
                "Sharpened for this view only. Right-click the image to save an enhanced copy."
            } else if clear_all {
                "All original images restored."
            } else {
                "Original image restored."
            }
            .into(),
        );
        Task::batch([primary, secondary])
    }

    pub(super) fn enhanced_target(
        &mut self,
        ticket: Ticket,
        epoch: u64,
        target: Result<Option<PathBuf>, String>,
    ) -> Task<Message> {
        let target = match target {
            Ok(Some(path)) => path,
            Ok(None) => return Task::none(),
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        if !ticket.is(&viewer.alive)
            || epoch != viewer.page_map()
            || viewer.page_change_pending()
            || self.rename_in_progress()
            || viewer.sharpening
            || viewer.enhancements.is_empty()
            || self.pending_note_colors > 0
        {
            self.notice =
                Some("The document changed. Please choose Save Enhanced Copy again.".into());
            return Task::none();
        }
        if target == self.path
            || crate::saving::same_file(&target, &self.path)
            || target.try_exists().unwrap_or(true)
        {
            self.notice = Some(
                "Choose a new filename. An enhanced copy can’t replace an existing file.".into(),
            );
            return Task::none();
        }
        let edits = viewer.enhancements.clone();
        let handle = viewer.handle.clone();
        let name = target
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // Commit active typing into the FIFO ahead of the snapshot. Never
        // call save_everything here: that would also write the original.
        let commit = self.commit_typing();
        let guard = self.start_export();
        let receiver = handle.enhanced_copy(
            edits,
            Box::new(move |bytes, validate| {
                atomic::write_validated_new(&target, bytes, |staged| {
                    validate(staged).map_err(|e| std::io::Error::other(e.describe()))
                })
                .map(|_| ())
                .map_err(|e| e.to_string())
            }),
        );
        self.notice = Some("Saving enhanced copy…".into());
        let done = Task::perform(
            async move {
                let result = flatten(receiver.await);
                drop(guard);
                result
            },
            move |result| {
                Message::Export(ExportMessage::Done(
                    result
                        .map(|()| format!("Saved {name}"))
                        .map_err(|e| e.describe()),
                ))
            },
        );
        Task::batch([commit, done])
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{all_outputs, test_output};
    use super::*;
    use crate::{
        pdf::{
            PaperMode, paper,
            test_fixtures::{assemble_pdf, stream_object},
            viewer::SharedDisplay,
        },
        saving::SaveState,
    };
    use iced::futures::executor::block_on;
    use prev_pdf::geometry::PixelRect;
    use sha2::{Digest, Sha256};

    fn fixture() -> Vec<u8> {
        let data: Vec<u8> = (0..64 * 32)
            .map(|i| [248, 244, 207, 133, 86, 133, 207, 244][i % 8])
            .collect();
        assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 80] /Resources << /XObject << /I 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
            stream_object("/Type /XObject /Subtype /Image /Width 64 /Height 32 /ColorSpace /DeviceGray /BitsPerComponent 8",&data),
            stream_object("",b"q 64 0 0 32 8 24 cm /I Do Q q 64 0 0 32 88 24 cm /I Do Q"),
        ])
    }
    fn screen(v: &PdfViewer, mode: PaperMode) -> Vec<u8> {
        let display = paper::screen_images(v.image_display(0).unwrap(), mode, v.image_edits(0));
        preview_then_screen(&*display)
    }

    fn preview_then_screen(display: &dyn prev_pdf::engine::PageDisplay) -> Vec<u8> {
        // Match the window's 320px preview in the reopened document.
        // A cold 1× draw can instead use a pre-reduced image, which
        // rounds its gray levels differently. Compare both full grids.
        let render = |scale| {
            display
                .render(
                    scale,
                    PixelRect {
                        x: 0,
                        y: 0,
                        width: (160. * scale) as u32,
                        height: (80. * scale) as u32,
                    },
                )
                .unwrap()
                .pixels
        };
        let preview = render(2.);
        let mut screen = render(1.);
        screen.extend(preview);
        screen
    }

    /// Exercise the window's actual view and validated-new-file paths on
    /// soft-mask-only lettering. An optional local sample is always copied
    /// into the test sandbox before opening.
    #[test]
    fn sharpen_masked_figure_on_each_paper_and_reopen_both_copies() {
        super::super::save_tests::isolate_stores();
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Sample.pdf");
        let (bytes, point) = if let Some(input) = std::env::var_os("COVE_FIGURE_PDF") {
            let coords = std::env::var("COVE_FIGURE_POINT").unwrap();
            let (x, y) = coords.split_once(',').unwrap();
            (
                std::fs::read(input).unwrap(),
                Point::new(x.parse().unwrap(), y.parse().unwrap()),
            )
        } else {
            // A click on opaque white padding selects the picture even
            // when all of the lettering is well to the right.
            let mask: Vec<_> = (0..144 * 32)
                .map(|i| {
                    if i % 144 < 96 {
                        255
                    } else {
                        [0, 0, 75, 178, 65, 0, 0, 0][i % 8]
                    }
                })
                .collect();
            let gray: Vec<_> = (0..144 * 32)
                .map(|i| if i % 144 < 96 { 255 } else { 0 })
                .collect();
            let data = assemble_pdf(&[
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 80] /Resources << /XObject << /I 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
                stream_object("/Type /XObject /Subtype /Image /Width 144 /Height 32 /ColorSpace /DeviceGray /BitsPerComponent 8 /SMask 6 0 R",&gray),
                stream_object("",b"q 144 0 0 32 8 24 cm /I Do Q"),
                stream_object("/Type /XObject /Subtype /Image /Width 144 /Height 32 /ColorSpace /DeviceGray /BitsPerComponent 8",&mask),
            ]);
            (data, Point::new(27.5, 35.))
        };
        std::fs::write(&source, &bytes).unwrap();
        let (mut window, task) = PdfWindow::open(source.clone());
        let _ = window.update(test_output(task));
        let v = window.viewer_mut().unwrap();
        let display = flatten(block_on(v.handle.display(0))).unwrap();
        let size = display.size();
        let _ = v.update(PdfMessage::DisplayReady(0, Some(SharedDisplay(display))));
        let (ticket, epoch) = (v.alive.clone(), v.page_map());
        // Check the entire page, independent of the hit point. Bound unusually
        // large inputs and retain only digests across the twelve renders.
        let scale =
            (prev_pdf::engine::zoom_to_scale(2.) * 2.).min(4608. / size.width.max(size.height));
        let (width, height) = prev_pdf::engine::page_pixels(size, scale);
        let area = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let modes = [PaperMode::Original, PaperMode::Night, PaperMode::Hearth];
        let read = |v: &PdfViewer| {
            modes.map(|mode| {
                let page =
                    paper::screen_images(v.image_display(0).unwrap(), mode, v.image_edits(0))
                        .render(scale, area)
                        .unwrap();
                assert_eq!(&page.pixels[..4], &mode.page());
                Sha256::digest(&page.pixels)
            })
        };
        let original = read(v);
        let (id, _) = PdfWindow::image_menu(v, 0, point).unwrap();
        if std::env::var_os("COVE_FIGURE_PDF").is_none() {
            let (gap, menu) = PdfWindow::image_menu(v, 0, Point::new(111.5, 35.)).unwrap();
            assert_eq!(gap, id);
            assert_eq!(
                menu.strength, None,
                "offer Sharpen Image in a transparent gap"
            );
            assert!(PdfWindow::image_menu(v, 0, Point::new(155., 35.)).is_none());
        }
        let mut prev = original;
        for (name, action) in [
            ("Crisp", ImageAction::Sharpen),
            ("Strong", ImageAction::More),
        ] {
            let task = window.image_action(0, id, action, false);
            let _ = window.update(test_output(task));
            let live = read(window.viewer().unwrap());
            for i in 0..3 {
                assert_ne!(live[i], prev[i], "{name} on {:?}", modes[i]);
            }
            let target = dir.path().join(format!("{name}.pdf"));
            let done = all_outputs(window.enhanced_target(
                ticket.clone(),
                epoch,
                Ok(Some(target.clone())),
            ));
            assert!(
                done.iter()
                    .any(|m| matches!(m, Message::Export(ExportMessage::Done(Ok(_))))),
                "{done:?}"
            );
            let saved = MupdfEngine.open(&target).unwrap().display(0).unwrap();
            assert_eq!(
                Sha256::digest(&saved.render(scale, area).unwrap().pixels),
                live[0]
            );
            assert_eq!(std::fs::read(&source).unwrap(), bytes);
            assert_eq!(window.save_state(), SaveState::Saved);
            prev = live;
        }
        let _ = window.image_action(0, id, ImageAction::Restore, false);
        assert_eq!(read(window.viewer().unwrap()), original);
    }

    #[test]
    fn sharpen_view_restore_and_save_copy_leave_close_and_quit_clean() {
        super::super::save_tests::isolate_stores();
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Chemistry.pdf");
        let bytes = fixture();
        std::fs::write(&source, &bytes).unwrap();
        let (mut window, task) = PdfWindow::open(source.clone());
        let _ = window.update(test_output(task));
        let v = window.viewer_mut().unwrap();
        let display = flatten(block_on(v.handle.display(0))).unwrap();
        let _ = v.update(PdfMessage::DisplayReady(0, Some(SharedDisplay(display))));
        let before = screen(v, PaperMode::Original);
        let (a, menu) = PdfWindow::image_menu(v, 0, Point::new(28., 35.)).unwrap();
        let (b, _) = PdfWindow::image_menu(v, 0, Point::new(108., 35.)).unwrap();
        assert!(PdfWindow::image_menu(v, 0, Point::new(81., 35.)).is_none());
        assert!(menu.strength.is_none());
        let ticket = v.alive.clone();
        let epoch = v.page_map();
        let edits = v.edits_sent();
        let apply = |w: &mut PdfWindow, id, action| {
            let task = w.image_action(0, id, action, false);
            let done = test_output(task);
            let _ = w.update(done);
            assert_eq!(w.save_state(), SaveState::Saved);
            assert_eq!(w.viewer().unwrap().edits_sent(), edits);
        };
        apply(&mut window, a, ImageAction::Sharpen);
        let v = window.viewer().unwrap();
        assert!(window.notice().unwrap().contains("view only"));
        let after = screen(v, PaperMode::Original);
        assert_ne!(before, after);
        for mode in [PaperMode::Night, PaperMode::Hearth] {
            let themed = screen(v, mode);
            let p = |x: usize| (35 * 160 + x) * 4;
            assert_eq!(&themed[p(10)..p(70)], &after[p(10)..p(70)]);
        }
        assert_eq!(std::fs::read(&source).unwrap(), bytes);
        for path in [&source, &dir.path().join("Alias.pdf")] {
            if path != &source {
                std::fs::hard_link(&source, path).unwrap();
            }
            let task = window.enhanced_target(ticket.clone(), epoch, Ok(Some(path.clone())));
            assert!(all_outputs(task).is_empty());
            assert!(window.notice().unwrap().contains("new filename"));
        }
        let target = dir.path().join("Enhanced.pdf");
        let task = window.enhanced_target(ticket.clone(), epoch, Ok(Some(target.clone())));
        let done = all_outputs(task);
        assert!(
            done.iter()
                .any(|m| matches!(m, Message::Export(ExportMessage::Done(Ok(_))))),
            "{done:?}"
        );
        assert!(!window.has_exports_running());
        let copy = MupdfEngine.open(&target).unwrap();
        let display = copy.display(0).unwrap();
        let actual = preview_then_screen(&*display);
        assert!(actual == after, "reopened preview or full image differs");
        assert_eq!(window.save_state(), SaveState::Saved);
        let _ = window.toggle_split_view();
        let split = window.split_viewer.as_mut().unwrap();
        let display = flatten(block_on(split.handle.display(0))).unwrap();
        let _ = split.update(PdfMessage::DisplayReady(0, Some(SharedDisplay(display))));
        assert_eq!(screen(split, PaperMode::Original), after);
        apply(&mut window, a, ImageAction::More);
        assert_eq!(
            screen(window.split_viewer.as_ref().unwrap(), PaperMode::Original),
            screen(window.viewer().unwrap(), PaperMode::Original)
        );
        assert_eq!(
            window.viewer().unwrap().image_edits(0)[0].strength,
            Strength::Strong
        );
        let _ = window.image_action(0, a, ImageAction::Restore, false);
        assert_eq!(
            screen(window.viewer().unwrap(), PaperMode::Original),
            before
        );
        apply(&mut window, a, ImageAction::Sharpen);
        apply(&mut window, b, ImageAction::Sharpen);
        assert!(
            PdfWindow::image_menu(window.viewer().unwrap(), 0, Point::new(28., 35.))
                .unwrap()
                .1
                .multiple
        );
        let _ = window.image_action(0, a, ImageAction::Clear, false);
        assert_eq!(
            screen(window.viewer().unwrap(), PaperMode::Original),
            before
        );
        apply(&mut window, b, ImageAction::Sharpen);
        let closing = all_outputs(window.save_everything());
        assert!(
            closing
                .iter()
                .any(|m| matches!(m, Message::SavedNothing(..)))
        );
        assert!(closing.iter().all(|m| !matches!(m, Message::Saved(..))));
        for m in closing {
            let _ = window.update(m);
        }
        assert_eq!(window.save_state(), SaveState::Saved);
        drop(window);
        assert_eq!(std::fs::read(source).unwrap(), bytes);
    }
}
