//! Only a photo's private one-page document has immutable page contents.
//! Keep those pixels between strokes. MuPDF still paints all current marks
//! onto the same RGB backdrop, including blends, in the original order.
//! The page holds the photo's own colour numbers, so the Magnifier, Copy and
//! Export read those; only a draw for the screen matches them to the display.
use super::*;
use std::collections::VecDeque;
use std::sync::{Mutex, Weak};

/// Turns packed RGB rows of `width` × `height` from the photo's own colours
/// into the display's, for a wide-colour photo.
pub type ScreenColours = Arc<dyn Fn(&[u8], u32, u32) -> Option<Vec<u8>> + Send + Sync>;

#[derive(Clone, Default)]
pub struct PhotoEngine(pub Option<ScreenColours>);

impl Engine for PhotoEngine {
    fn open(&self, path: &Path) -> Result<Box<dyn Document>> {
        self.open_with_stamp(path).map(|(document, _)| document)
    }

    fn open_with_stamp(&self, path: &Path) -> Result<(Box<dyn Document>, Option<FileStamp>)> {
        let (mut doc, stamp) = MupdfDocument::read(path)?;
        let page = doc.load_pdf_page(0)?;
        let contents = page.to_display_list(false)?;
        doc.photo = Some(Arc::new(Background {
            contents,
            screen: self.0.clone(),
            tiles: Mutex::default(),
        }));
        Ok((Box::new(doc), Some(stamp)))
    }

    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
        MupdfEngine.open_bytes(bytes)
    }
}

type Tile = ((u32, PixelRect, bool), Box<[u8]>);

pub(super) struct Background {
    contents: DisplayList,
    screen: Option<ScreenColours>,
    tiles: Mutex<VecDeque<Tile>>,
}

impl Background {
    pub(super) fn draw(
        self: &Arc<Self>,
        pixmap: &mut Pixmap,
        scale: f32,
        area: PixelRect,
        ctm: &Matrix,
        clip: mupdf::Rect,
        screen: bool,
    ) -> Result<()> {
        let convert = self.screen.as_ref().filter(|_| screen && pixmap.n() == 3);
        let key = (scale.to_bits(), area, convert.is_some());
        if let Some((_, pixels)) = self.tiles.lock().unwrap().iter().find(|(k, _)| *k == key) {
            pixmap.samples_mut().copy_from_slice(pixels);
            return Ok(());
        }

        pixmap.clear_with(0xff)?;
        {
            let device = Device::from_pixmap(pixmap)?;
            self.contents.run(&device, ctm, clip)?;
        }
        if let Some(convert) = convert
            && let Some(shown) = convert(pixmap.samples(), area.width, area.height)
            && shown.len() == pixmap.samples().len()
        {
            pixmap.samples_mut().copy_from_slice(&shown);
        }
        // One owner per tile in insertion order. Evict only the oldest tile
        // across windows. Two Retina panes need 20 each. Allow 48 (36 MiB)
        // and drop pixels with their document.
        if pixmap.samples().len() <= 512 * 512 * 3 {
            static OWNERS: Mutex<VecDeque<Weak<Background>>> = Mutex::new(VecDeque::new());
            let mut owners = OWNERS.lock().unwrap();
            owners.retain(|owner| owner.strong_count() != 0);
            if owners.len() == 48
                && let Some(oldest) = owners.pop_front().and_then(|owner| owner.upgrade())
            {
                oldest.tiles.lock().unwrap().pop_front();
            }
            self.tiles
                .lock()
                .unwrap()
                .push_back((key, pixmap.samples().into()));
            owners.push_back(Arc::downgrade(self));
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod tests {
    use super::*;

    // Both exercises count or evict tiles from the same process-wide budget.
    static PHOTO_TILES: Mutex<()> = Mutex::new(());

    #[test]
    fn alternating_photos_reuse_their_own_screen_tiles() {
        let _tiles = PHOTO_TILES.lock().unwrap();
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = Arc::new(AtomicUsize::new(0));
        let open = |red| {
            let file = tempfile::NamedTempFile::new().unwrap();
            let pixels = [red, 0, 0, 255].repeat(20);
            let size = crate::geometry::Size::new(5., 4.);
            std::fs::write(
                file.path(),
                crate::markup_document(5, 4, &pixels, size).unwrap(),
            )
            .unwrap();
            let calls = Arc::clone(&calls);
            let doc = PhotoEngine(Some(Arc::new(move |_, _, _| {
                calls.fetch_add(1, Ordering::Relaxed);
                None
            })))
            .open(file.path())
            .unwrap();
            doc.display(0).unwrap()
        };
        let (left, right) = (open(60), open(180));
        for _ in 0..3 {
            for (page, red) in [(&left, 60), (&right, 180)] {
                for x in 0..5 {
                    for y in 0..4 {
                        let area = PixelRect {
                            x,
                            y,
                            width: 1,
                            height: 1,
                        };
                        assert_eq!(page.render_for_display(1., area).unwrap().pixels[0], red);
                    }
                }
            }
        }
        assert_eq!(calls.load(Ordering::Relaxed), 40);
    }

    /// Screen tiles get the display's colours; every other draw (Magnifier,
    /// Copy, Export) keeps the photo's own numbers, in either order.
    #[test]
    fn only_screen_draws_of_a_photo_use_display_colours() {
        let _tiles = PHOTO_TILES.lock().unwrap();
        let own = [204u8, 102, 51, 255].repeat(40 * 30);
        let size = crate::geometry::Size::new(40., 30.);
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(
            file.path(),
            crate::markup_document(40, 30, &own, size).unwrap(),
        )
        .unwrap();
        let shown: ScreenColours =
            Arc::new(|rgb: &[u8], _, _| Some(rgb.iter().map(|v| v / 2).collect()));
        let doc = PhotoEngine(Some(shown)).open(file.path()).unwrap();
        let page = doc.display(0).unwrap();
        let area = PixelRect {
            x: 0,
            y: 0,
            width: 40,
            height: 30,
        };
        let pixel = |bitmap: Bitmap| bitmap.pixels[(15 * 40 + 20) * 4..][..3].to_vec();
        for _ in 0..2 {
            assert_eq!(
                pixel(page.render_for_display(1., area).unwrap()),
                [102, 51, 25]
            );
            assert_eq!(pixel(page.render(1., area).unwrap()), [204, 102, 51]);
        }
    }
}
