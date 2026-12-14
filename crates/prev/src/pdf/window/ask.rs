use super::*;
use crate::ask::{Destination, Draft};
use prev_pdf::{
    geometry::{PixelRect, Point, Rect},
    sharpen::ImageId,
    text::TextLayout,
    worker::Ticket,
};

#[derive(Clone)]
enum Selection {
    Text {
        range: crate::pdf::viewer::TextSelection,
        layouts: Arc<[Option<Arc<TextLayout>>]>,
    },
    Area(Rect),
    Figure(ImageId),
}

#[derive(Clone)]
pub struct Capture {
    ticket: Ticket,
    epoch: u64,
    edit: u64,
    primary_edit: u64,
    page: usize,
    split: bool,
    changes: Vec<prev_pdf::sharpen::Enhancement>,
    selected: Selection,
    pub destination: Destination,
}

impl std::fmt::Debug for Capture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Capture")
            .field("page", &self.page)
            .field("split", &self.split)
            .finish_non_exhaustive()
    }
}

impl Capture {
    /// Resolve the visible highlight before freezing a context-menu action.
    /// A press inside a dragged phrase must never narrow it to one word.
    pub(super) fn resolve_word(viewer: &mut PdfViewer, x: f32, y: f32) -> bool {
        if viewer.edit.text.is_some()
            || viewer.edit.field.is_some()
            || viewer.edit.area.is_some()
            || viewer.selection_contains(x, y)
        {
            return false;
        }
        // If this page's text couldn't be decoded, an old selection can't
        // be proven to contain the click. Never forward it as a fallback.
        viewer.selection = None;
        viewer.select_word_at(x, y).is_some()
    }

    pub(super) fn new(
        viewer: &PdfViewer,
        page: usize,
        point: Point,
        split: bool,
        destination: Destination,
    ) -> Option<Self> {
        if !viewer.handle.figure_access().0
            || viewer.edit.text.is_some()
            || viewer.edit.field.is_some()
            || viewer.page_change_pending()
        {
            return None;
        }
        let (page, selected) = if let Some(range) = viewer.selection {
            let (a, b) = (range.anchor.0, range.focus.0);
            let layouts: Arc<[_]> = (a.min(b)..=a.max(b))
                .map(|p| viewer.texts.get(&p).cloned())
                .collect();
            if layouts.iter().all(Option::is_some)
                && viewer.selected_text().is_none_or(|s| s.trim().is_empty())
            {
                return None;
            }
            (page, Selection::Text { range, layouts })
        } else if let Some((selected_page, rect)) = viewer.edit.area {
            if rect.width() <= 0. || rect.height() <= 0. {
                return None;
            }
            (selected_page, Selection::Area(rect))
        } else {
            let id = viewer.image_display(page)?.image_at(point)?;
            (page, Selection::Figure(id))
        };
        Some(Self {
            ticket: viewer.alive.clone(),
            epoch: viewer.page_map(),
            edit: viewer.edits_sent(),
            primary_edit: viewer.edits_sent(),
            page,
            split,
            changes: viewer.image_edits(page).to_vec(),
            selected,
            destination,
        })
    }

    fn viewer<'a>(&self, pdf: &'a PdfWindow) -> Option<&'a PdfViewer> {
        let viewer = if self.split {
            pdf.split_viewer.as_deref()
        } else {
            pdf.viewer()
        }?;
        (self.ticket.is(&viewer.alive)
            && self.epoch == viewer.page_map()
            && self.edit == viewer.edits_sent()
            && viewer.image_edits(self.page) == self.changes
            && !viewer.page_change_pending()
            && self.primary_edit == pdf.viewer()?.edits_sent()
            && !pdf.viewer()?.page_change_pending()
            && pdf.tab_active)
            .then_some(viewer)
    }

    pub(super) fn bind_primary(mut self, pdf: &PdfWindow) -> Self {
        self.primary_edit = pdf.viewer().map_or(0, PdfViewer::edits_sent);
        self
    }

    pub fn current(&self, pdf: &PdfWindow) -> bool {
        self.viewer(pdf).is_some()
    }

    /// A word menu waits for a frame so its highlight is visible. Before
    /// showing it, check that the highlight still belongs to this click.
    /// After Ask is chosen the accepted snapshot stands on its own.
    pub(super) fn matches_menu(&self, pdf: &PdfWindow) -> bool {
        let Some(viewer) = self.viewer(pdf) else {
            return false;
        };
        match self.selected {
            Selection::Text { range, .. } => viewer.selection == Some(range),
            Selection::Area(rect) => viewer.edit.area == Some((self.page, rect)),
            Selection::Figure(_) => viewer.selection.is_none() && viewer.edit.area.is_none(),
        }
    }

    pub(super) fn figure(&self) -> Option<ImageId> {
        match self.selected {
            Selection::Figure(id) => Some(id),
            _ => None,
        }
    }

    pub(super) fn prepare(self, pdf: &PdfWindow) -> Task<Message> {
        let Some(viewer) = self.viewer(pdf) else {
            return Task::none();
        };
        if let Selection::Text {
            range: selected,
            layouts,
        } = self.selected.clone()
        {
            let (a, b) = (selected.anchor.0, selected.focus.0);
            let handle = viewer.handle.clone();
            return Task::perform(
                async move {
                    let mut pieces = Vec::new();
                    for (page, cached) in (a.min(b)..=a.max(b)).zip(layouts.iter().cloned()) {
                        let text = if let Some(text) = cached {
                            text
                        } else {
                            let display =
                                flatten(handle.display(page).await).map_err(|e| e.describe())?;
                            spawn(move || {
                                let native = display.text().map_err(|e| e.describe())?;
                                let text = if native.looks_scanned() || native.has_unreadable() {
                                    crate::pdf::ocr::recognize_page(&*display)
                                        .ok()
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or(native)
                                } else {
                                    native
                                };
                                Ok::<_, String>(Arc::new(text))
                            })
                            .await
                            .map_err(|_| "Couldn’t read the selection.".to_string())??
                        };
                        if let Some(range) = PdfViewer::selection_on_layout(
                            selected,
                            page,
                            &text,
                            &mut Default::default(),
                        ) {
                            pieces.push(text.text(range));
                        }
                    }
                    if pieces.iter().all(|s| s.trim().is_empty()) {
                        return Err("Couldn’t read the selection.".into());
                    }
                    Ok(Draft::text(pieces.join("\n")))
                },
                move |result| Message::AskReady(Box::new(self), result),
            );
        }
        let page = self.page;
        let selected = self.selected.clone();
        let edits = self.changes.clone();
        let cached = viewer.image_display(page);
        let handle = viewer.handle.clone();
        Task::perform(
            async move {
                let display = match cached {
                    Some(display) => display,
                    None => flatten(handle.display(page).await).map_err(|e| e.describe())?,
                };
                spawn(move || {
                    let (bitmap, label) = match selected {
                        Selection::Text { .. } => unreachable!(),
                        Selection::Figure(id) => {
                            let strength = edits.iter().find(|e| e.image == id).map(|e| e.strength);
                            (
                                display
                                    .figure_pixels(id, strength)
                                    .map_err(|e| e.describe())?,
                                "Figure",
                            )
                        }
                        Selection::Area(rect) => {
                            let display = if edits.is_empty() {
                                display
                            } else {
                                display.sharpened(&edits).map_err(|e| e.describe())?
                            };
                            let size = display.size();
                            let left = rect.x0.max(0.);
                            let top = rect.y0.max(0.);
                            let width = rect.x1.min(size.width) - left;
                            let height = rect.y1.min(size.height) - top;
                            if !(width > 0. && height > 0.) {
                                return Err("Select an area inside the page.".into());
                            }
                            // Scale the crop, never a page-sized intermediate.
                            let scale = (4096. / width.max(height)).min(3.);
                            let pixels = PixelRect {
                                x: (left * scale).round() as i32,
                                y: (top * scale).round() as i32,
                                width: (width * scale).round().max(1.) as u32,
                                height: (height * scale).round().max(1.) as u32,
                            };
                            (
                                display.render(scale, pixels).map_err(|e| e.describe())?,
                                "Selected area",
                            )
                        }
                    };
                    Ok(Draft {
                        text: format!("[{label} · page {}]", page + 1),
                        image: Some(crate::paste::FigureData::encode(bitmap)?),
                    })
                })
                .await
                .map_err(|_| "Couldn’t prepare the selection.".to_string())?
            },
            move |result| Message::AskReady(Box::new(self), result),
        )
    }
}

#[test]
fn ask_keeps_the_exact_multiline_selection_and_rejects_a_different_reader() {
    use crate::pdf::viewer::{Granularity, TextSelection};
    use prev_pdf::{
        geometry::{Point, Rect},
        text::{TextChar, TextLine},
    };
    let (_dir, mut pdf) = super::tests::open_test_pdf();
    let (_other_dir, other) = super::tests::open_test_pdf();
    let viewer = pdf.viewer_mut().unwrap();
    let line = |y: f32, text: &str| TextLine {
        bounds: Rect::new(10., y, 50., y + 10.),
        chars: text
            .chars()
            .enumerate()
            .map(|(i, character)| {
                let x = 10. + 10. * i as f32;
                TextChar {
                    character,
                    quad: Rect::new(x, y, x + 10., y + 10.).into(),
                }
            })
            .collect(),
    };
    viewer.texts.insert(
        0,
        Arc::new(TextLayout {
            lines: vec![line(20., "αβγδ"), line(40., "心臓🧪Δ")],
        }),
    );
    assert!(Capture::new(viewer, 0, Point::new(120., 228.), false, Destination::Panel).is_none());
    viewer.selection = Some(TextSelection {
        anchor: (0, Point::new(10., 25.)),
        focus: (0, Point::new(50., 45.)),
        granularity: Granularity::Character,
    });
    let selection =
        Capture::new(viewer, 0, Point::new(22., 25.), false, Destination::Panel).unwrap();
    viewer.selection = None;
    viewer.texts.clear();
    assert!(!selection.current(&other));
    let Message::AskReady(_, Ok(draft)) = super::tests::test_output(selection.prepare(&pdf)) else {
        panic!()
    };
    assert_eq!(draft.text, "αβγδ\n心臓🧪Δ");
    assert!(draft.image.is_none());
    assert!(!draft.text.contains("page"));
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_output;
    use super::*;
    use crate::pdf::{
        test_fixtures::{assemble_pdf, stream_object},
        viewer::{Granularity, SharedDisplay, TextSelection},
    };
    use iced::futures::executor::block_on;

    fn mixed(split: bool) -> (tempfile::TempDir, PdfWindow) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("selected.pdf");
        let mut pixels = vec![0u8; 16 * 8 * 3];
        for color in pixels.as_chunks_mut::<3>().0 {
            color[0] = 220;
            color[2] = 20;
        }
        std::fs::write(&path, assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Resources << /XObject << /I 4 0 R >> /Font << /F 6 0 R >> >> /Contents 5 0 R >>".to_vec(),
            stream_object("/Type /XObject /Subtype /Image /Width 16 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8", &pixels),
            stream_object("",b"q 64 0 0 32 28 144 cm /I Do Q BT /F 12 Tf 14 252 Td (North Atlantic ocean) Tj ET"),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        ])).unwrap();
        let (mut pdf, opening) = PdfWindow::open(path);
        let _ = pdf.update(test_output(opening));
        if split {
            let _ = pdf.open_split_view(Default::default());
        }
        let v = pane(&mut pdf, split);
        let display = flatten(block_on(v.handle.display(0))).unwrap();
        let text = display.text().unwrap();
        let _ = v.update(PdfMessage::DisplayReady(0, Some(SharedDisplay(display))));
        v.texts.insert(0, Arc::new(text));
        (dir, pdf)
    }

    fn pane(pdf: &mut PdfWindow, split: bool) -> &mut PdfViewer {
        if split {
            pdf.split_viewer.as_deref_mut().unwrap()
        } else {
            pdf.viewer_mut().unwrap()
        }
    }

    fn at(pdf: &mut PdfWindow, split: bool, point: Point) -> Option<Capture> {
        let v = pane(pdf, split);
        let (x, y) = v.layout.to_document(0, point).unwrap();
        Capture::resolve_word(v, x, y);
        Capture::new(v, 0, point, split, Destination::Panel).map(|c| c.bind_primary(pdf))
    }

    fn delivered(pdf: &PdfWindow, capture: Capture) -> Draft {
        let Message::AskReady(sent, result) = test_output(capture.prepare(pdf)) else {
            panic!()
        };
        assert!(sent.current(pdf));
        result.unwrap()
    }

    #[test]
    fn ask_word_and_phrase_follow_the_actual_pdf_highlight_in_both_panes() {
        for split in [false, true] {
            let (_dir, mut pdf) = mixed(split);
            let v = pane(&mut pdf, split);
            let chars = &v.texts[&0].lines[0].chars;
            let start = chars[0].quad.bounds();
            let end = chars[13].quad.bounds();
            let inside = chars[7].quad.bounds().center();
            let outside = chars[16].quad.bounds().center();
            v.selection = Some(TextSelection {
                anchor: (0, Point::new(start.x0, start.center().y)),
                focus: (0, Point::new(end.x1, end.center().y)),
                granularity: Granularity::Character,
            });
            let phrase = at(&mut pdf, split, inside).unwrap();
            assert_eq!(delivered(&pdf, phrase).text, "North Atlantic");
            let word = at(&mut pdf, split, outside).unwrap();
            assert_eq!(
                pane(&mut pdf, split).selected_text().as_deref(),
                Some("ocean")
            );
            assert!(word.matches_menu(&pdf));
            assert_eq!(delivered(&pdf, word.clone()).text, "ocean");
            // A prior word does not follow a later click into the margin.
            assert!(at(&mut pdf, split, Point::new(185., 82.)).is_none());
            assert!(pane(&mut pdf, split).selection.is_none());
            assert!(!word.matches_menu(&pdf));
        }
    }

    #[test]
    fn a_ready_picture_with_pending_text_cannot_send_the_previous_word() {
        for split in [false, true] {
            let (_dir, mut pdf) = mixed(split);
            let v = pane(&mut pdf, split);
            let chars = &v.texts[&0].lines[0].chars;
            let first = chars[1].quad.bounds().center();
            let last = chars[16].quad.bounds().center();
            let (x, y) = v.layout.to_document(0, last).unwrap();
            let (x0, y0) = v.layout.to_document(0, first).unwrap();
            assert!(Capture::resolve_word(v, x0, y0));
            assert_eq!(v.selected_text().as_deref(), Some("North"));
            v.view = Area {
                x: x - 6.,
                y: y - 6.,
                width: 12.,
                height: 12.,
            };
            // After a fresh draw or an annotation the display can be
            // available while the text index is still being rebuilt.
            v.texts.remove(&0);
            assert!(v.image_display(0).is_some());
            let pending = if split {
                pdf.split_image_context(0, x, y, Destination::Panel)
            } else {
                pdf.context_menu(0, x, y, Destination::Panel)
            };
            let Message::ContextPageReady(ready) = test_output(pending) else {
                panic!()
            };
            let _ = pdf.resume_context(0, *ready, Destination::Panel);
            let v = pane(&mut pdf, split);
            assert_eq!(v.selected_text().as_deref(), Some("ocean"));
            let capture = Capture::new(v, 0, last, split, Destination::Panel).unwrap();
            assert_eq!(delivered(&pdf, capture).text, "ocean");
        }
    }

    #[test]
    fn ask_area_and_figure_are_cropped_without_the_surrounding_pdf_or_its_text() {
        for split in [false, true] {
            let (_dir, mut pdf) = mixed(split);
            let point = Point::new(52., 136.);
            let figure = at(&mut pdf, split, point).unwrap();
            let viewer = pane(&mut pdf, split);
            viewer.edit.area = Some((0, Rect::new(36., 130., 56., 140.)));
            let crop = at(&mut pdf, split, point).unwrap();
            let _ = pane(&mut pdf, split).update(PdfMessage::DisplayReady(0, None));
            for (capture, area) in [(figure, false), (crop, true)] {
                let draft = delivered(&pdf, capture);
                assert!(!draft.text.contains("Atlantic"));
                let png = draft.image.unwrap().into_png();
                let image = ::image::load_from_memory(&png).unwrap().to_rgb8();
                if area {
                    assert_eq!(image.dimensions(), (60, 30));
                } else {
                    assert_eq!(image.width(), 2 * image.height());
                }
                assert!(image.pixels().all(|p| p[0] > 200 && p[1] < 5 && p[2] < 27));
            }
        }
    }
}
