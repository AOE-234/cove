//! Scales a picture down with Apple's Accelerate, for smaller exports.

#![expect(unsafe_code, reason = "macOS Accelerate scales many pixels at a time")]

use std::ffi::c_void;

use crate::engine::{Error, Result};

#[repr(C)]
struct Buffer {
    data: *mut c_void,
    height: usize,
    width: usize,
    row: usize,
}

type Scale = unsafe extern "C" fn(*const Buffer, *const Buffer, *mut c_void, u32) -> isize;

#[link(name = "Accelerate", kind = "framework")]
unsafe extern "C" {
    fn vImageScale_Planar8(from: *const Buffer, to: *const Buffer, _: *mut c_void, _: u32)
    -> isize;
    fn vImageScale_ARGB8888(
        from: *const Buffer,
        to: *const Buffer,
        _: *mut c_void,
        _: u32,
    ) -> isize;
}

/// `pixels` of `from` (width and height) at the smaller size `to`, with one
/// byte to a pixel for gray and three for color, which is scaled with a
/// fourth to spare.
pub(super) fn shrink(
    pixels: &[u8],
    from: [u32; 2],
    to: [u32; 2],
    components: u8,
) -> Result<Vec<u8>> {
    let gray = components == 1;
    let (scale, depth): (Scale, usize) = if gray {
        (vImageScale_Planar8, 1)
    } else {
        (vImageScale_ARGB8888, 4)
    };
    let [from, to] = [from, to].map(|side| side.map(|side| side as usize));
    if from.contains(&0)
        || to.contains(&0)
        || pixels.len() != from[0] * from[1] * usize::from(components)
    {
        return Err(Error::Engine("image size mismatch".into()));
    }
    let mut spaced = Vec::new();
    if !gray {
        spaced.resize(from[0] * from[1] * 4, 255);
        for (four, three) in spaced
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(pixels.as_chunks::<3>().0)
        {
            four[..3].copy_from_slice(three);
        }
    }
    let source = if gray { pixels } else { &spaced };
    let mut scaled = vec![0; to[0] * to[1] * depth];
    let buffer = |data: *mut u8, [width, height]: [usize; 2]| Buffer {
        data: data.cast(),
        height,
        width,
        row: width * depth,
    };
    // SAFETY: each buffer has the rows and columns its lengths allow.
    let status = unsafe {
        scale(
            &buffer(source.as_ptr().cast_mut(), from),
            &buffer(scaled.as_mut_ptr(), to),
            std::ptr::null_mut(),
            0,
        )
    };
    drop(spaced);
    if status != 0 {
        return Err(Error::Engine(format!(
            "a picture could not be scaled ({status})"
        )));
    }
    if gray {
        return Ok(scaled);
    }
    let mut packed = vec![0; to[0] * to[1] * 3];
    for (three, four) in packed
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(scaled.as_chunks::<4>().0)
    {
        three.copy_from_slice(&four[..3]);
    }
    Ok(packed)
}
