//! The system generator owns the request during generation. Only copied
//! pixels leave its callback, including if the worker has already timed out.
#![allow(
    unsafe_code,
    reason = "Calls macOS QuickLookThumbnailing Objective-C FFI for Start thumbnails"
)]

use super::*;
use block2::RcBlock;
use objc2::encode::{Encoding, RefEncode};
use objc2::msg_send;
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::{NSSize, NSURL};
use std::ffi::c_void;
use std::sync::mpsc;

#[repr(C)]
struct CGImage {
    _opaque: [u8; 0],
}

// SAFETY: CGImageRef is an opaque pointer to a CGImage.
unsafe impl RefEncode for CGImage {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGImage", &[]));
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPDFDocumentCreateWithURL(url: *const c_void) -> *const c_void;
    fn CGPDFDocumentGetNumberOfPages(pdf: *const c_void) -> usize;
    fn CGPDFDocumentRelease(pdf: *const c_void);
}

fn pages(url: &NSURL) -> Option<u32> {
    // SAFETY: NSURL bridges to CFURL. Balance Create with Release.
    unsafe {
        let pdf = CGPDFDocumentCreateWithURL(std::ptr::from_ref(url).cast());
        if pdf.is_null() {
            return None;
        }
        let n = CGPDFDocumentGetNumberOfPages(pdf);
        CGPDFDocumentRelease(pdf);
        u32::try_from(n).ok().filter(|&n| n > 0)
    }
}

pub fn request(path: &Path, stop: &AtomicBool) -> Option<Picture> {
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    autoreleasepool(|_| {
        let url = NSURL::from_file_path(path)?;
        let generator = AnyClass::get(c"QLThumbnailGenerator")?;
        let request = AnyClass::get(c"QLThumbnailGenerationRequest")?;
        let size = NSSize::new(MOST_WIDE.into(), MOST_HIGH.into());
        let (tx, rx) = mpsc::sync_channel(1);
        let reply = RcBlock::new(move |rep: *mut AnyObject, _: *mut AnyObject| {
            // SAFETY: Quick Look lends the image for the duration of this callback.
            let frame = unsafe {
                rep.as_ref().and_then(|rep| {
                    let image: *const CGImage = msg_send![rep, CGImage];
                    prev_image::apple::copy_thumbnail(image.cast(), (MOST_WIDE, MOST_HIGH))
                })
            };
            let _ = tx.try_send(frame);
        });
        // SAFETY: QuickLookThumbnailing's designated initializer takes an NSURL,
        // CGSize, CGFloat and NSUInteger. Request only full thumbnails, never icons.
        unsafe {
            let generator: Retained<AnyObject> = msg_send![generator, sharedGenerator];
            let alloc: Allocated<AnyObject> = msg_send![request, alloc];
            let request: Retained<AnyObject> = msg_send![alloc, initWithFileAtURL: &*url,
                size: size, scale: 1.0_f64, representationTypes: 1_usize << 2];
            let _: () = msg_send![&*generator, generateBestRepresentationForRequest: &*request,
                completionHandler: &*reply];
            let deadline = Instant::now() + Duration::from_secs(2);
            while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                match rx.recv_timeout(Duration::from_millis(40)) {
                    Ok(frame) => {
                        let frame = frame?;
                        let pages = if path
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
                        {
                            pages(&url)?
                        } else {
                            0
                        };
                        return Some(Picture {
                            handle: Handle::from_rgba(frame.width, frame.height, frame.pixels),
                            pages,
                        });
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return None,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
            let _: () = msg_send![&*generator, cancelRequest: &*request];
        }
        None
    })
}
