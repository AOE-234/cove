//! First page of a private, immutable file snapshot for Start.
pub enum Preview {
    Password,
    Empty,
    Picture {
        width: u32,
        height: u32,
        pixels: Vec<u8>,
        pages: u32,
    },
}

pub fn pdf_bytes(
    bytes: &[u8],
    fitted: impl FnOnce(f32, f32) -> Option<(u32, u32, f32)>,
) -> Option<Preview> {
    let doc = mupdf::pdf::PdfDocument::from_bytes(bytes).ok()?;
    if doc.needs_password().ok()? {
        return Some(Preview::Password);
    }
    let pages = u32::try_from(doc.page_count().ok()?).ok()?;
    if pages == 0 {
        return Some(Preview::Empty);
    }
    let page = doc.load_page(0).ok()?;
    let bounds = page.bounds().ok()?;
    let (width, height, scale) = fitted(bounds.width(), bounds.height())?;
    // The same fitted crop, white backing and annotations as the reader's
    // PageDisplay::render. Only the helper opens the immutable buffer.
    let mut matrix = mupdf::Matrix::new_translate(-bounds.x0, -bounds.y0);
    matrix.concat(mupdf::Matrix::new_scale(scale, scale));
    let rect = mupdf::IRect {
        x0: 0,
        y0: 0,
        x1: width as i32,
        y1: height as i32,
    };
    let mut pix =
        mupdf::Pixmap::new_with_rect(&mupdf::Colorspace::device_rgb(), rect, false).ok()?;
    pix.clear_with(0xff).ok()?;
    let list = page.to_display_list(true).ok()?;
    {
        let dev = mupdf::Device::from_pixmap(&pix).ok()?;
        list.run_for_display(
            &dev,
            &matrix,
            mupdf::Rect::new(0., 0., width as f32, height as f32),
        )
        .ok()?;
    }
    let pixels = pix
        .samples()
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|rgb| [rgb[0], rgb[1], rgb[2], 255])
        .collect();
    Some(Preview::Picture {
        width,
        height,
        pixels,
        pages,
    })
}
