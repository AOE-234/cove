//! Only a photo's private one-page document has immutable page contents.
//! Keep those pixels between strokes. MuPDF still paints all current marks
//! onto the same RGB backdrop, including blends, in the original order.
use super::*;
use std::sync::{Mutex, Weak};

pub struct PhotoEngine;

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
            tiles: Mutex::default(),
        }));
        Ok((Box::new(doc), Some(stamp)))
    }

    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
        MupdfEngine.open_bytes(bytes)
    }
}

type Tile = ((u32, PixelRect), Box<[u8]>);

pub(super) struct Background {
    contents: DisplayList,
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
    ) -> Result<()> {
        let key = (scale.to_bits(), area);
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
