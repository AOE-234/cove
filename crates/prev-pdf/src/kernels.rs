//! The table of drawing kernels that MuPDF calls while it records a page for
//! one size (`mupdf/include/mupdf/fitz/cove.h`). Each checks what it is given,
//! and returns 0 for whatever it cannot draw, which MuPDF then draws itself.
//!
//! A panic must not reach the C code that called, so every kernel runs in
//! `guard`. The colours of a premultiplied pixel are rounded so that they are
//! the nearest ones once it is painted on white paper; rounding colour and
//! paper each on their own is off by one in every fourth.

#![allow(unsafe_code, reason = "MuPDF calls these kernels through C")]

mod colors;
mod contents;
mod scenes;
mod shapes;
mod tables;

use colors::{Written, gradient, image, pile, shade, write_painted};
use contents::{content, glyph};
use cove_pdf_kernels::adaptive_xobject::{Group, Pattern};
use cove_pdf_kernels::blend::{Blend, Rgba};
use cove_pdf_kernels::content::{Content, Font, Host, State, Text};
use cove_pdf_kernels::geom::{Matrix, Rect};
use cove_pdf_kernels::image::inflate::{self, Found};
use cove_pdf_kernels::image::{Image, Place, Predictor, reduce};
use cove_pdf_kernels::par;
use cove_pdf_kernels::ps4::Calculator;
use cove_pdf_kernels::recorder::{Begun, Recorder};
use cove_pdf_kernels::shading::{Function, Geometry, Painted, Shading, standing_out};
use cove_pdf_kernels::tree;
use cove_pdf_kernels::vector::coverage::{self, Seen, Window};
use cove_pdf_kernels::vector::dash::Dash;
use cove_pdf_kernels::vector::mesh::{Kind, Mesh, WholeBytes};
use cove_pdf_kernels::vector::path::{
    Cap, Join, Line, Rule, Segment, Stroke, flatten, stroke as outline,
};
use cove_pdf_kernels::vector::pile::{self, Sheet};
use mupdf_sys::*;
use scenes::{answer, drop_scene, new_scene, scene_draw, scene_shading, scene_step, scene_work};
use shapes::{CAPS, JOINS, TOLERANCE, fill, measure, mesh, segments, stroke};
use std::ffi::{c_char, c_void};
use std::mem::offset_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
pub use tables::read_large_files;
use tables::{Entry, PART};

pub static KERNELS: fz_cove_kernels = fz_cove_kernels {
    shade: Some(shade),
    image: Some(image),
    fill: Some(fill),
    stroke: Some(stroke),
    pile: Some(pile),
    mesh: Some(mesh),
    new_scene: Some(new_scene),
    drop_scene: Some(drop_scene),
    scene_step: Some(scene_step),
    scene_shading: Some(scene_shading),
    scene_work: Some(scene_work),
    scene_draw: Some(scene_draw),
    content: Some(content),
    glyph: Some(glyph),
};

fn guard(draw: impl FnOnce() -> Option<()>) -> i32 {
    i32::from(
        catch_unwind(AssertUnwindSafe(draw))
            .ok()
            .flatten()
            .is_some(),
    )
}

fn matrix(m: &[f64; 6]) -> Matrix {
    Matrix::new(m[0], m[1], m[2], m[3], m[4], m[5])
}

fn pairs(values: &[f64]) -> Vec<(f64, f64)> {
    values.as_chunks().0.iter().map(|&[a, b]| (a, b)).collect()
}

fn byte(v: f32) -> u8 {
    (v * 255.0 + 0.5 + 1.0 / 4096.0) as u8
}

fn pixel([r, g, b, alpha]: [f32; 4]) -> [u8; 4] {
    let covered = byte(alpha);
    let color = |v: f32| {
        let on_white = i32::from(byte(v + (1.0 - alpha)));
        (on_white - 255 + i32::from(covered)).clamp(0, i32::from(covered)) as u8
    };
    [color(r), color(g), color(b), covered]
}

const _: () = assert!(
    size_of::<Seen>() == size_of::<cove_metal_share_t>()
        && offset_of!(Seen, area) == offset_of!(cove_metal_share_t, area)
);

const _: () = assert!(
    size_of::<Entry>() == size_of::<pdf_xref_entry>()
        && offset_of!(Entry, generation) == offset_of!(pdf_xref_entry, gen_)
        && offset_of!(Entry, number) == offset_of!(pdf_xref_entry, num)
        && offset_of!(Entry, offset) == offset_of!(pdf_xref_entry, ofs)
);

#[cfg(target_arch = "aarch64")]
#[test]
fn premultiplied_ink_rounds_and_saturates_at_full_intensity() {
    unsafe extern "C" {
        fn fz_cove_unpremultiply(sample: u32, alpha: u32) -> u16;
    }
    for alpha in 1..=255 {
        for sample in 0..=255 {
            let expected = (65535.0 * f64::from(sample) / f64::from(alpha)).round() as u16;
            // SAFETY: the color converter takes two bytes widened to unsigned ints.
            assert_eq!(
                unsafe { fz_cove_unpremultiply(sample, alpha) },
                expected,
                "{sample}/{alpha}"
            );
        }
    }
}

#[cfg(test)]
mod tests;
