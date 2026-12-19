//! Native macOS on-screen eyedropper backed by AppKit's `NSColorSampler`.
//!
//! Invoked directly on the main thread when the user clicks the eyedropper
//! button in Cove's universal color picker, returning the picked sRGB color or
//! `None` when the user cancels with Escape.

#![allow(
    unsafe_code,
    reason = "Calls macOS NSColorSampler Objective-C FFI for the eyedropper tool"
)]

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use iced::futures::channel::oneshot;
use objc2::MainThreadMarker;
use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject};

/// Starts an `NSColorSampler` session on the macOS main thread and returns a
/// oneshot receiver that resolves to `Some([r, g, b])` in sRGB or `None` on cancel.
pub fn start_sample() -> oneshot::Receiver<Option<[u8; 3]>> {
    let (tx, rx) = oneshot::channel();
    if MainThreadMarker::new().is_none() {
        let _ = tx.send(None);
        return rx;
    }
    let Some(sampler_cls) = AnyClass::get(c"NSColorSampler") else {
        let _ = tx.send(None);
        return rx;
    };
    let sender = Arc::new(Mutex::new(Some(tx)));
    let handler = RcBlock::new(move |color_ptr: *mut c_void| {
        let picked = extract_srgb(color_ptr.cast::<AnyObject>());
        if let Ok(mut guard) = sender.lock()
            && let Some(tx) = guard.take()
        {
            let _ = tx.send(picked);
        }
    });
    // SAFETY: We are on the main thread; NSColorSampler retains itself until
    // the selection handler finishes per AppKit's NSColorSampler.h contract.
    unsafe {
        let alloc: *mut AnyObject = msg_send![sampler_cls, alloc];
        if alloc.is_null() {
            return rx;
        }
        let sampler: *mut AnyObject = msg_send![alloc, init];
        if sampler.is_null() {
            return rx;
        }
        let _: () = msg_send![sampler, showSamplerWithSelectionHandler: &*handler];
        let _: () = msg_send![sampler, release];
    }
    rx
}

fn extract_srgb(color: *mut AnyObject) -> Option<[u8; 3]> {
    if color.is_null() {
        return None;
    }
    let cs_cls = AnyClass::get(c"NSColorSpace")?;
    // SAFETY: `color` is a valid non-null `NSColor *` handed to the AppKit
    // selection handler on the main thread; converting to `sRGBColorSpace`
    // yields an RGB color whose `redComponent`/`greenComponent`/`blueComponent`
    // are safe to query.
    unsafe {
        let srgb_space: *mut AnyObject = msg_send![cs_cls, sRGBColorSpace];
        if srgb_space.is_null() {
            return None;
        }
        let converted: *mut AnyObject = msg_send![color, colorUsingColorSpace: srgb_space];
        if converted.is_null() {
            return None;
        }
        let r: f64 = msg_send![converted, redComponent];
        let g: f64 = msg_send![converted, greenComponent];
        let b: f64 = msg_send![converted, blueComponent];
        let to_u8 = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        Some([to_u8(r), to_u8(g), to_u8(b)])
    }
}
