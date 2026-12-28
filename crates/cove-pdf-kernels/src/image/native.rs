//! Continue at a block boundary once every byte in the sliding window is known.
//! The system inflater can then read an ordinary raw deflate stream.
//!
//! `Stream` is the public `z_stream` of zlib.h in the macOS SDK, whose size zlib checks. Its flush value 5,
//! `Z_BLOCK`, stops after a complete block: then the low six bits of the data type count unused bits, and bit six
//! marks the final block.

use super::{Broken, MAX_PIECE, Output, STEP, Stop, WINDOW};
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};

#[repr(C)]
#[derive(Default)]
struct Stream {
    input: *const u8,
    available: c_uint,
    read: c_ulong,
    output: *mut u8,
    room: c_uint,
    written: c_ulong,
    message: *const c_char,
    state: *mut c_void,
    alloc: *mut c_void,
    free: *mut c_void,
    opaque: *mut c_void,
    data_type: c_int,
    adler: c_ulong,
    reserved: c_ulong,
}

#[link(name = "z")]
unsafe extern "C" {
    fn zlibVersion() -> *const c_char;
    fn inflateInit2_(s: *mut Stream, bits: c_int, version: *const c_char, size: c_int) -> c_int;
    fn inflatePrime(s: *mut Stream, bits: c_int, value: c_int) -> c_int;
    fn inflateSetDictionary(s: *mut Stream, bytes: *const u8, len: c_uint) -> c_int;
    fn inflate(s: *mut Stream, flush: c_int) -> c_int;
    fn inflateEnd(s: *mut Stream) -> c_int;
}

pub(super) fn blocks(
    data: &[u8],
    at: usize,
    limit: usize,
    out: &mut Output<u8>,
    spent: &AtomicUsize,
    most: usize,
) -> Result<(Stop, usize), Broken> {
    let first = at.div_ceil(8);
    let input = data.get(first..).ok_or(Broken)?;
    let mut s = Stream {
        input: input.as_ptr(),
        available: input.len().min(c_uint::MAX as usize) as c_uint,
        ..Stream::default()
    };
    // SAFETY: raw mode, the stream stays at this address until inflateEnd. The SDK checks its size. Prime supplies any bits preceding the first full byte. The input lives for the whole call, the dictionary is copied by zlib, and each output slice stays in place until its available space runs out.
    unsafe {
        if inflateInit2_(&raw mut s, -15, zlibVersion(), size_of::<Stream>() as c_int) != 0 {
            return Err(Broken);
        }
        let result = (|| {
            if !at.is_multiple_of(8)
                && inflatePrime(
                    &raw mut s,
                    (8 - at % 8) as i32,
                    (data[at / 8] >> (at % 8)) as i32,
                ) != 0
            {
                return Err(Broken);
            }
            if inflateSetDictionary(&raw mut s, out.window().as_ptr(), WINDOW as u32) != 0 {
                return Err(Broken);
            }
            loop {
                if out.len > MAX_PIECE || spent.fetch_add(STEP, Ordering::Relaxed) > most {
                    return Err(Broken);
                }
                let end = out.len + STEP;
                let start = out.len;
                s.output = out.up_to(end)[start..end].as_mut_ptr();
                s.room = STEP as u32;
                while s.room != 0 {
                    if inflate(&raw mut s, 5) != 0 {
                        return Err(Broken);
                    }
                    if s.data_type & 128 != 0 {
                        let pos = 8 * (first + s.read as usize) - (s.data_type & 63) as usize;
                        let last = s.data_type & 64 != 0;
                        if last || pos >= limit {
                            out.len = end - s.room as usize;
                            return Ok((if last { Stop::End } else { Stop::Limit }, pos));
                        }
                    }
                }
                out.len = end;
            }
        })();
        inflateEnd(&raw mut s);
        result
    }
}
