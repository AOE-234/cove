#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
#![allow(unsafe_code, reason = "Calls MuPDF's own streams")]

mod common;
#[path = "common/harness.rs"]
mod harness;
#[path = "../../test_rng.rs"]
mod random;

use common::{assemble_pdf, stream_object};
use harness::{most_memory_so_far, open_doc};
use mupdf_sys::{
    fz_drop_context, fz_drop_stream, fz_open_dctd, fz_open_memory, fz_read, mupdf_new_base_context,
};
use prev_pdf::engine::page_pixels;
use prev_pdf::geometry::PixelRect;
use random::Rng;
use std::ptr;
use std::sync::{Barrier, Mutex, PoisonError};

unsafe extern "C" {
    static mut fz_jpegs_on_one_thread: i32;
}

/// Draws while no other test here does, as the choice holds for the whole program.
fn read_on<T>(threads: usize, work: impl FnOnce() -> T) -> T {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _held = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: nobody else writes it or has a JPEG open while the lock is held.
    unsafe { fz_jpegs_on_one_thread = i32::from(threads == 1) };
    work()
}

const SIZE: (usize, usize) = (1100, 1000);

const DC_CODES_BY_LENGTH: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const AC_CODES_BY_LENGTH: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125];
const READ_IN_TWO_WAYS: &[u8] = &[0xff, 0xff, 0];
const FEW_MAKE_A_DIFFERENCE: usize = 400;
const BLOCK_END: u8 = 0;
const SIXTEEN_ZEROS: u8 = 0xf0;

struct Kind {
    name: &'static str,
    sampling: &'static [(usize, usize)],
    adobe_transform: Option<u8>,
    pdf_transform: i32,
    units_between_marks: usize,
}

const fn kind(
    name: &'static str,
    sampling: &'static [(usize, usize)],
    adobe_transform: Option<u8>,
    pdf_transform: i32,
    units_between_marks: usize,
) -> Kind {
    Kind {
        name,
        sampling,
        adobe_transform,
        pdf_transform,
        units_between_marks,
    }
}

const ONE: (usize, usize) = (1, 1);
const KINDS: [Kind; 13] = [
    kind("gray", &[ONE], None, -1, 0),
    kind(
        "gray, two rows of blocks at a time",
        &[(2, 2)],
        None,
        -1,
        138,
    ),
    kind("4:4:4", &[ONE, ONE, ONE], None, -1, 138),
    kind("RGB", &[ONE, ONE, ONE], None, 0, 0),
    kind("RGB by Adobe's mark", &[ONE, ONE, ONE], Some(0), 1, 5),
    kind("4:2:2", &[(2, 1), ONE, ONE], None, 1, 0),
    kind("4:4:0", &[(1, 2), ONE, ONE], None, 1, 2),
    kind("4:2:0", &[(2, 2), ONE, ONE], Some(1), 1, 69),
    kind("4:1:1", &[(4, 1), ONE, ONE], None, 1, 0),
    kind("4:1:0", &[(4, 2), ONE, ONE], None, 1, 1),
    kind("CMYK", &[ONE, ONE, ONE, ONE], None, -1, 0),
    kind(
        "CMYK by Adobe's mark",
        &[ONE, ONE, ONE, ONE],
        Some(0),
        -1,
        138,
    ),
    kind("YCCK", &[(2, 2), ONE, ONE, (2, 2)], Some(2), -1, 40),
];

#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    held: u32,
    count: usize,
}

impl Bits {
    fn put(&mut self, value: usize, length: usize) {
        self.held = self.held << length | value as u32;
        self.count += length;
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.held >> self.count) as u8;
            self.out.push(byte);
            if byte == 0xff {
                self.out.push(0);
            }
        }
    }

    fn end(&mut self) {
        let missing = (8 - self.count % 8) % 8;
        self.put((1 << missing) - 1, missing);
    }
}

fn codes(counts: &[u8; 16], symbols: &[u8]) -> Vec<(usize, usize)> {
    let mut codes = vec![(0, 0); 256];
    let (mut code, mut symbols) = (0, symbols.iter());
    for (length, &count) in (1..).zip(counts) {
        code <<= 1;
        for &symbol in symbols.by_ref().take(count.into()) {
            codes[usize::from(symbol)] = (code, length);
            code += 1;
        }
    }
    codes
}

fn segment(out: &mut Vec<u8>, mark: u8, parts: &[&[u8]]) {
    let data = parts.concat();
    out.extend([0xff, mark]);
    out.extend((data.len() as u16 + 2).to_be_bytes());
    out.extend(data);
}

fn jpeg(kind: &Kind, rng: &mut Rng) -> (Vec<u8>, usize) {
    let (w, h) = SIZE;
    let dc: Vec<u8> = (0..12).collect();
    let mut ac: Vec<u8> = (1..=10)
        .flat_map(|size| (0..16).map(move |zeros| zeros << 4 | size))
        .collect();
    ac.sort_by_key(|symbol| (symbol >> 4) + 2 * (symbol & 15));
    ac.insert(1, BLOCK_END);
    ac.insert(40, SIXTEEN_ZEROS);

    let mut out = vec![0xff, 0xd8];
    if let Some(transform) = kind.adobe_transform {
        segment(&mut out, 0xee, &[b"Adobe\0\x64\0\0\0\0", &[transform]]);
    }
    let steps: Vec<u8> = (0..64).map(|_| 1 + rng.usize(20) as u8).collect();
    segment(&mut out, 0xdb, &[&[0], &steps]);
    let [w_high, w_low] = (w as u16).to_be_bytes();
    let [h_high, h_low] = (h as u16).to_be_bytes();
    let count = kind.sampling.len() as u8;
    let mut frame = vec![8, h_high, h_low, w_high, w_low, count];
    let mut scan = vec![count];
    for (id, &(across, down)) in (1..).zip(kind.sampling) {
        frame.extend([id, (across << 4 | down) as u8, 0]);
        scan.extend([id, 0]);
    }
    segment(&mut out, 0xc0, &[&frame]);
    segment(&mut out, 0xc4, &[&[0], &DC_CODES_BY_LENGTH, &dc]);
    segment(&mut out, 0xc4, &[&[0x10], &AC_CODES_BY_LENGTH, &ac]);
    segment(
        &mut out,
        0xdd,
        &[&(kind.units_between_marks as u16).to_be_bytes()],
    );
    segment(&mut out, 0xda, &[&scan, &[0, 63, 0]]);
    let begin = out.len();

    let (across, down) = match kind.sampling {
        [_] => ONE,
        [first, ..] => *first,
        [] => unreachable!(),
    };
    let blocks: usize = match kind.sampling {
        [_] => 1,
        all => all.iter().map(|(across, down)| across * down).sum(),
    };
    let units = w.div_ceil(8 * across) * h.div_ceil(8 * down);
    assert!(units * blocks >= 1 << 14, "{} is not large", kind.name);
    let (dc, ac) = (
        codes(&DC_CODES_BY_LENGTH, &dc),
        codes(&AC_CODES_BY_LENGTH, &ac),
    );
    let mut bits = Bits {
        out,
        ..Bits::default()
    };
    for unit in 0..units {
        if kind.units_between_marks > 0 && unit > 0 && unit % kind.units_between_marks == 0 {
            bits.end();
            let mark = 0xd0 + (unit / kind.units_between_marks - 1) % 8;
            bits.out.extend([0xff, mark as u8]);
        }
        for _ in 0..blocks {
            let size = rng.usize(8);
            bits.put(dc[size].0, dc[size].1);
            bits.put(rng.usize(1 << size), size);
            let has_end_code = rng.usize(8) > 0;
            let mut at = 1;
            while at < 64 {
                let symbol = match rng.usize(12) {
                    0 | 1 if has_end_code => BLOCK_END,
                    2 if at + 16 < 64 => SIXTEEN_ZEROS,
                    3 => ac_symbol(rng.usize(16), 1 + rng.usize(10), at),
                    few => ac_symbol(few / 5, 1 + rng.usize(3), at),
                };
                bits.put(ac[usize::from(symbol)].0, ac[usize::from(symbol)].1);
                let size = usize::from(symbol & 15);
                bits.put(rng.usize(1 << size), size);
                if symbol == BLOCK_END {
                    break;
                }
                at += usize::from(symbol >> 4) + 1;
            }
        }
    }
    bits.end();
    bits.out.extend([0xff, 0xd9]);
    (bits.out, begin)
}

fn ac_symbol(zeros: usize, size: usize, at: usize) -> u8 {
    (zeros.min(63 - at) << 4 | size) as u8
}

fn read(jpeg: &[u8], pdf_transform: i32, halvings: i32, most: usize) -> Vec<u8> {
    let mut out = Vec::new();
    // SAFETY: `jpeg` outlives both streams, and `fz_read` keeps the errors of a stream in the stream.
    unsafe {
        let ctx = mupdf_new_base_context();
        assert!(!ctx.is_null());
        let packed = fz_open_memory(ctx, jpeg.as_ptr(), jpeg.len());
        let inverted = halvings % 2;
        let stream = fz_open_dctd(
            ctx,
            packed,
            jpeg.len(),
            pdf_transform,
            inverted,
            halvings,
            ptr::null_mut(),
        );
        let mut part = [0; 5000];
        while out.len() < most {
            let count = fz_read(ctx, stream, part.as_mut_ptr(), part.len());
            if count == 0 {
                break;
            }
            out.extend(&part[..count]);
        }
        assert_eq!((*stream).error, 0);
        fz_drop_stream(ctx, stream);
        fz_drop_stream(ctx, packed);
        fz_drop_context(ctx);
    }
    out
}

#[test]
fn a_large_jpeg_looks_the_same_read_on_two_threads() {
    let mut rng = Rng::new(28);
    let mut sum = 0_u64;
    for kind in &KINDS {
        let (whole, begin) = jpeg(kind, &mut rng);
        let mut files: Vec<_> = (0..4)
            .map(|halvings| (whole.clone(), halvings, usize::MAX))
            .collect();
        files.extend([1, 400_000].map(|most| (whole.clone(), 0, most)));
        let cut = begin + rng.usize(whole.len() - begin);
        files.push((whole[..cut].to_vec(), 1, usize::MAX));
        for damage in 0..6 {
            let mut damaged = whole.clone();
            let near_end = whole.len() - 3000;
            for _ in 0..[3, 3, 3, FEW_MAKE_A_DIFFERENCE, 100, 3][damage] {
                let (from, new): (_, &[u8]) = match damage {
                    0 | 1 => (begin, &[rng.usize(256) as u8]),
                    2 => (begin, &[0xff, 0xd0 + rng.usize(8) as u8]),
                    3 => (begin, READ_IN_TWO_WAYS),
                    4 => (near_end, READ_IN_TWO_WAYS),
                    _ => (near_end, &[0xff, 0xd9]),
                };
                let at = from + rng.usize(whole.len() - from - new.len());
                damaged[at..at + new.len()].copy_from_slice(new);
            }
            files.push((damaged, rng.usize(4) as i32, usize::MAX));
        }
        for (i, (file, halvings, most)) in files.iter().enumerate() {
            let [one, two] = [1, 2].map(|threads| {
                read_on(threads, || read(file, kind.pdf_transform, *halvings, *most))
            });
            assert!(!one.is_empty() && one == two, "{}, file {i}", kind.name);
            for part in one.as_chunks().0 {
                sum =
                    (sum.rotate_left(5) ^ u64::from_ne_bytes(*part)).wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    assert_eq!(
        sum, 6_877_500_275_922_822_615,
        "not what one thread drew before there were two (17f7f6ab4)"
    );
}

/// As many as the window has on the user's Mac.
const DRAWING_THREADS: usize = 14;

/// Four large JPEGs on a page, whose tiles are all wanted at once.
#[test]
fn many_tiles_of_large_jpegs_drawn_at_once_look_the_same() {
    let mut rng = Rng::new(29);
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1100 1000] /Contents 4 0 R /Resources << \
/XObject << /A 5 0 R /B 6 0 R /C 7 0 R /D 8 0 R >> >> >>"
            .to_vec(),
        stream_object(
            "",
            b"q 550 0 0 500 0 0 cm /A Do Q q 550 0 0 500 550 0 cm /B Do Q \
q 550 0 0 500 0 500 cm /C Do Q q 550 0 0 500 550 500 cm /D Do Q",
        ),
    ];
    for name in ["4:4:4", "4:2:2", "4:2:0", "4:4:0"] {
        let kind = KINDS.iter().find(|kind| kind.name == name).unwrap();
        objects.push(stream_object(
            "/Type /XObject /Subtype /Image /Width 1100 /Height 1000 \
/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
            &jpeg(kind, &mut rng).0,
        ));
    }
    let bytes = assemble_pdf(&objects);
    let draw = || {
        // Opened anew, so that nothing is decoded yet.
        let (_folder, document) = open_doc(&bytes);
        let display = document.display(0).unwrap();
        let (width, height) = page_pixels(display.size(), 2.0);
        let tiles: Vec<_> = (0..height)
            .step_by(256)
            .flat_map(|y| (0..width).step_by(256).map(move |x| (x, y)))
            .map(|(x, y)| PixelRect {
                x: x as i32,
                y: y as i32,
                width: 256.min(width - x),
                height: 256.min(height - y),
            })
            .collect();
        let start = Barrier::new(DRAWING_THREADS);
        std::thread::scope(|scope| {
            let threads: Vec<_> = (0..DRAWING_THREADS)
                .map(|first| {
                    let (display, start, tiles) = (&display, &start, &tiles);
                    scope.spawn(move || {
                        start.wait();
                        let mine = tiles.iter().skip(first).step_by(DRAWING_THREADS);
                        mine.map(|tile| display.render_for_display(2.0, *tile).unwrap().pixels)
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect::<Vec<_>>()
        })
    };
    let one = read_on(1, draw);
    let before = most_memory_so_far();
    for _ in 0..8 {
        assert!(read_on(2, draw) == one);
    }
    let more = (most_memory_so_far() - before) >> 20;
    assert!(more < 40, "{more} MB more for four pictures");
}
