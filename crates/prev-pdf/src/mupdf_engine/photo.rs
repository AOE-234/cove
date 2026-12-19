//! Only a photo's private one-page document has immutable page contents.
//! Keep those pixels between strokes. MuPDF still paints all current marks
//! onto the same RGB backdrop, including blends, in the original order.
//! The page holds the photo's own colour numbers, so the Magnifier, Copy and
//! Export read those; only a draw for the screen matches them to the display.
use super::*;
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
        let contents = page.to_display_list(false).map_err(engine_error)?;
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
    tiles: Mutex<Vec<Tile>>,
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

        pixmap.clear_with(0xff).map_err(engine_error)?;
        {
            let device = Device::from_pixmap(pixmap).map_err(engine_error)?;
            self.contents
                .run(&device, ctm, clip)
                .map_err(engine_error)?;
        }
        if let Some(convert) = convert
            && let Some(shown) = convert(pixmap.samples(), area.width, area.height)
            && shown.len() == pixmap.samples().len()
        {
            pixmap.samples_mut().copy_from_slice(&shown);
        }
        // One photo across all windows, at most 32 ordinary 512×512 RGB
        // tiles (24 MiB). No photo pixels outlive their document.
        if pixmap.samples().len() <= 512 * 512 * 3 {
            static ACTIVE: Mutex<Weak<Background>> = Mutex::new(Weak::new());
            let mut active = ACTIVE.lock().unwrap();
            if active.as_ptr() != Arc::as_ptr(self) {
                if let Some(previous) = active.upgrade() {
                    previous.tiles.lock().unwrap().clear();
                }
                *active = Arc::downgrade(self);
            }
            let mut tiles = self.tiles.lock().unwrap();
            if tiles.len() == 32 {
                tiles.remove(0);
            }
            tiles.push((key, pixmap.samples().into()));
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod tests {
    use super::*;

    /// Screen tiles get the display's colours; every other draw (Magnifier,
    /// Copy, Export) keeps the photo's own numbers, in either order.
    #[test]
    fn only_screen_draws_of_a_photo_use_display_colours() {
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
