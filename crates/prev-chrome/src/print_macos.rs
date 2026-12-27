//! Printing on macOS: AppKit's print panel and print operation, with a
//! view that draws each page as MuPDF renders it, so the panel's preview
//! and the printout match what prev shows on screen. Each page is scaled
//! to fit the printable area of the paper chosen in the panel.
//!
//! Paper gets more dots per inch than the panel's small preview of it.
//! AppKit draws that preview through a context of its own, which tells it
//! from paper in no other way: it too says it is not a screen. Were the
//! context renamed, previews would only be drawn as finely as paper.

#![allow(
    unsafe_code,
    reason = "Calls macOS AppKit NSPrintOperation / NSPrintPanel Objective-C FFI for native printing"
)]

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAffineTransformNSAppKitAdditions as _, NSCompositingOperation, NSGraphicsContext,
    NSPrintOperation, NSPrintPanelOptions, NSView,
};
use objc2_foundation::{NSAffineTransform, NSInteger, NSPoint, NSRange, NSRect, NSSize, NSString};
use prev_pdf::engine::{Document, Engine};
use prev_pdf::geometry::PixelRect;
use prev_pdf::mupdf_engine::MupdfEngine;

use crate::i18n::Describe;

const PAPER_DPI: f64 = 300.0;
const PREVIEW_DPI: f64 = 144.0;

pub struct Pages {
    document: Box<dyn Document>,
    count: usize,
    /// The printable area of the paper, in points, set once the print
    /// operation asks for the page range.
    area: RefCell<NSSize>,
    blank_sheets: RefCell<BTreeSet<usize>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "PrevPrintView"]
    #[ivars = Pages]
    struct PrintView;

    impl PrintView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        /// One page of the view per page of the document, each the size
        /// of the paper's printable area, stacked down the view.
        #[unsafe(method(knowsPageRange:))]
        fn knows_page_range(&self, range: *mut NSRange) -> bool {
            let pages = self.ivars();
            let area = printable_area(self.mtm()).unwrap_or(NSSize::new(540.0, 720.0));
            *pages.area.borrow_mut() = area;
            self.setFrameSize(NSSize::new(area.width, area.height * pages.count as f64));
            // SAFETY: AppKit passes a range to fill in.
            unsafe {
                *range = NSRange::new(1, pages.count);
            }
            true
        }

        #[unsafe(method(rectForPage:))]
        fn rect_for_page(&self, page: NSInteger) -> NSRect {
            self.slot(page)
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let Some(operation) = NSPrintOperation::currentOperation(self.mtm()) else {
                return;
            };
            let page = operation.currentPage();
            let index = (page.max(1) - 1) as usize;
            let preview = previewing();
            let dpi = if preview { PREVIEW_DPI } else { PAPER_DPI };
            if self.draw_page(index, self.slot(page), dpi).is_none() && !preview {
                self.ivars().blank_sheets.borrow_mut().insert(index);
            }
        }
    }
);

impl PrintView {
    /// Where page `page`, counted from 1, sits in the view.
    fn slot(&self, page: NSInteger) -> NSRect {
        let area = *self.ivars().area.borrow();
        let index = (page.max(1) - 1) as f64;
        NSRect::new(NSPoint::new(0.0, area.height * index), area)
    }

    fn new(mtm: MainThreadMarker, pages: Pages) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(pages);
        // SAFETY: NSView's designated initializer.
        unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] }
    }

    fn told_of_blank_sheets(&self) -> Result<(), String> {
        let blank = self.ivars().blank_sheets.borrow();
        if blank.is_empty() {
            return Ok(());
        }
        let mut pages: Vec<_> = blank.iter().take(5).map(|i| (i + 1).to_string()).collect();
        if blank.len() > pages.len() {
            pages.push("…".into());
        }
        let count = blank.len();
        Err(crate::fl!(
            "print-pages-blank",
            count = count,
            pages = pages.join(", ")
        ))
    }

    /// Renders page `index` and draws it centred in `slot`, as large as
    /// fits, on white. One wider than tall goes on upright paper on its side,
    /// its top to the left.
    fn draw_page(&self, index: usize, slot: NSRect, dpi: f64) -> Option<()> {
        let display = self.ivars().document.display(index).ok()?;
        let size = display.size();
        let (width, height) = (f64::from(size.width), f64::from(size.height));
        let (turned, fit, scale) = page_fit(width, height, slot.size, dpi)?;
        let bitmap = display
            .render(
                scale,
                PixelRect {
                    x: 0,
                    y: 0,
                    width: (size.width * scale).ceil() as u32,
                    height: (size.height * scale).ceil() as u32,
                },
            )
            .ok()?;
        let image =
            crate::bitmap_macos::filled((bitmap.width, bitmap.height), &bitmap.pixels, true)?;
        let middle = NSAffineTransform::transform();
        middle.translateXBy_yBy(
            slot.origin.x + slot.size.width / 2.0,
            slot.origin.y + slot.size.height / 2.0,
        );
        if turned {
            middle.rotateByDegrees(-90.0);
        }
        NSGraphicsContext::saveGraphicsState_class();
        middle.concat();
        let printed = NSSize::new(width * fit, height * fit);
        let corner = NSPoint::new(-printed.width / 2.0, -printed.height / 2.0);
        // SAFETY: no hints are passed; the rectangles are plain values.
        let drawn = unsafe {
            image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                NSRect::new(corner, printed),
                NSRect::ZERO,
                NSCompositingOperation::Copy,
                1.0,
                true,
                None,
            )
        };
        NSGraphicsContext::restoreGraphicsState_class();
        drawn.then_some(())
    }
}

fn page_fit(width: f64, height: f64, slot: NSSize, dpi: f64) -> Option<(bool, f64, f32)> {
    if [width, height, slot.width, slot.height, dpi]
        .iter()
        .any(|&side| !side.is_finite() || side <= 0.)
    {
        return None;
    }
    let turned = width > height && slot.width < slot.height;
    let (across, down) = if turned {
        (height, width)
    } else {
        (width, height)
    };
    let fit = (slot.width / across).min(slot.height / down);
    let scale = (fit * dpi / 72.0) as f32;
    (scale.is_finite() && scale > 0.).then_some((turned, fit, scale))
}

#[test]
fn printing_rejects_invalid_page_and_slot_dimensions() {
    let letter = NSSize::new(612., 792.);
    assert_eq!(page_fit(792., 612., letter, 144.), Some((true, 1., 2.)));
    for bad in [0., -10., f64::NAN, f64::INFINITY] {
        assert!(page_fit(bad, 792., letter, PAPER_DPI).is_none());
        assert!(page_fit(612., bad, letter, PAPER_DPI).is_none());
        assert!(page_fit(612., 792., NSSize::new(bad, 792.), PAPER_DPI).is_none());
        assert!(page_fit(612., 792., NSSize::new(612., bad), PAPER_DPI).is_none());
        assert!(page_fit(612., 792., letter, bad).is_none());
    }
}

fn previewing() -> bool {
    NSGraphicsContext::currentContext()
        .is_some_and(|context| context.class().name() == c"NSPrintPreviewGraphicsContext")
}

/// The printable part of the current operation's paper, in points.
fn printable_area(mtm: MainThreadMarker) -> Option<NSSize> {
    let operation = NSPrintOperation::currentOperation(mtm)?;
    let bounds = operation.printInfo().imageablePageBounds();
    (bounds.size.width > 0.0 && bounds.size.height > 0.0).then_some(bounds.size)
}

/// Shows the print panel for the PDF at `path`, named `title` in the
/// print queue, and prints what the user chooses. Runs on the main
/// thread, where AppKit's printing must; blocks until the panel closes.
pub fn print_on_main(mtm: MainThreadMarker, path: &Path, title: &str) -> Result<(), String> {
    let Some((operation, view)) = operation(mtm, path, title)? else {
        return Ok(());
    };
    operation.setShowsPrintPanel(true);
    operation.setShowsProgressPanel(true);
    let panel = operation.printPanel();
    panel.setOptions(
        NSPrintPanelOptions::ShowsCopies
            | NSPrintPanelOptions::ShowsPageRange
            | NSPrintPanelOptions::ShowsPaperSize
            | NSPrintPanelOptions::ShowsOrientation
            | NSPrintPanelOptions::ShowsPreview,
    );
    // Cancelling is not a failure.
    operation.runOperation();
    view.told_of_blank_sheets()
}

/// Prints every page of the PDF at `path` into the PDF `out`, as onto the
/// printer's paper, with no panel.
#[cfg(feature = "test-support")]
pub fn print_to_file(mtm: MainThreadMarker, path: &Path, out: &Path) -> Result<(), String> {
    use objc2_app_kit::{NSPrintJobSavingURL, NSPrintSaveJob};
    let Some((operation, view)) = operation(mtm, path, "")? else {
        return Ok(());
    };
    operation.setShowsPrintPanel(false);
    operation.setShowsProgressPanel(false);
    let url = objc2_foundation::NSURL::fileURLWithPath(&NSString::from_str(&out.to_string_lossy()));
    let info = operation.printInfo();
    // SAFETY: AppKit's own key and job, with the value it asks for.
    unsafe {
        info.setJobDisposition(NSPrintSaveJob);
        let _: () = msg_send![&info.dictionary(), setObject: &*url, forKey: NSPrintJobSavingURL];
    }
    operation.runOperation();
    view.told_of_blank_sheets()
}

type Job = (Retained<NSPrintOperation>, Retained<PrintView>);

/// A print operation for every page of the PDF at `path`, named `title`
/// in the print queue; none for a PDF without pages.
fn operation(mtm: MainThreadMarker, path: &Path, title: &str) -> Result<Option<Job>, String> {
    let document = MupdfEngine
        .open(path)
        .map_err(|error| crate::fl!("print-failed", error = error.describe()))?;
    let count = document
        .page_count()
        .map_err(|error| crate::fl!("print-failed", error = error.describe()))?;
    if count == 0 {
        return Ok(None);
    }
    let view = PrintView::new(
        mtm,
        Pages {
            document,
            count,
            area: RefCell::new(NSSize::ZERO),
            blank_sheets: RefCell::default(),
        },
    );
    let operation = NSPrintOperation::printOperationWithView(&view);
    operation.setJobTitle(Some(&NSString::from_str(title)));
    Ok(Some((operation, view)))
}

/// Runs `work` on the main thread, soon, from any thread.
pub fn on_main(work: impl FnOnce(MainThreadMarker) + Send + 'static) {
    use std::ffi::c_void;
    unsafe extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(
            queue: *const c_void,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }
    type Work = Box<dyn FnOnce(MainThreadMarker) + Send>;
    extern "C" fn run(context: *mut c_void) {
        // SAFETY: `context` is the box made below, handed over once.
        let work = unsafe { Box::from_raw(context.cast::<Work>()) };
        if let Some(mtm) = MainThreadMarker::new() {
            work(mtm);
        }
    }
    let work: Box<Work> = Box::new(Box::new(work));
    // SAFETY: the main queue lives as long as the process; `run` takes
    // ownership of the box.
    unsafe {
        dispatch_async_f(
            (&raw const _dispatch_main_q).cast(),
            Box::into_raw(work).cast(),
            run,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::ClassType;
    use objc2::runtime::AnyClass;

    #[test]
    fn only_the_print_panels_preview_is_drawn_less_finely() {
        assert!(!previewing());
        let sheet = crate::bitmap_macos::clear(8, 8, 1.0).unwrap();
        let paper = NSGraphicsContext::graphicsContextWithBitmapImageRep(&sheet).unwrap();
        NSGraphicsContext::setCurrentContext(Some(&paper));
        assert!(!previewing());
        let _ = NSPrintOperation::class();
        let class = AnyClass::get(c"NSPrintPreviewGraphicsContext").expect("AppKit's preview");
        // SAFETY: AppKit's own wrapper around the context a preview is drawn in.
        let preview: Retained<NSGraphicsContext> = unsafe {
            let new: objc2::rc::Allocated<objc2::runtime::AnyObject> = msg_send![class, alloc];
            let made: Retained<objc2::runtime::AnyObject> =
                msg_send![new, initWithPreviousContext: &*paper];
            Retained::cast_unchecked(made)
        };
        NSGraphicsContext::setCurrentContext(Some(&preview));
        assert!(previewing());
        NSGraphicsContext::setCurrentContext(None);
    }
}
