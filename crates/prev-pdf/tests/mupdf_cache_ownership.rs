//! MuPDF's shared cache finds a cached item only for the
//! document that owns its key. Two open PDFs can hold equal-looking
//! dictionaries; before Cove's patch to `pdf_cmp_key` (`vendor/PATCHES.md`), a lookup from one document could return the
//! other document's cached font. This check gives the same answer on every run: an upgrade of MuPDF
//! that loses the patch fails it at once, where the timing-based store
//! tests might pass by chance.

#![allow(
    unsafe_code,
    reason = "Calls raw mupdf-sys C APIs to verify cross-document store ownership in tests"
)]

use mupdf_sys::{
    PDF_ANNOT_SQUARE, fz_buffer_storage, fz_close_output, fz_context, fz_debug_store,
    fz_drop_buffer, fz_drop_context, fz_drop_output, fz_identity, fz_new_buffer,
    fz_new_output_with_buffer, fz_rect, mupdf_new_base_context, pdf_add_object, pdf_add_page,
    pdf_annot_obj, pdf_create_annot, pdf_create_document, pdf_dict_gets, pdf_dict_puts,
    pdf_drop_annot, pdf_drop_document, pdf_drop_font, pdf_drop_obj, pdf_drop_page, pdf_find_item,
    pdf_font_desc, pdf_insert_page, pdf_load_page, pdf_new_dict, pdf_new_font_desc,
    pdf_remove_item, pdf_set_annot_appearance, pdf_store_item,
};
use std::ptr::null_mut;

#[test]
fn a_cached_item_is_found_only_by_its_own_document() {
    // SAFETY: one context on this thread; every object made here is
    // dropped here, after its last use, in the reverse order of making.
    let (same, other, font) = unsafe {
        let ctx = mupdf_new_base_context();
        assert!(!ctx.is_null(), "a MuPDF context");
        let first = pdf_create_document(ctx);
        let second = pdf_create_document(ctx);
        // Three equal empty dictionaries: two from the first document, one
        // from the second.
        let original = pdf_new_dict(ctx, first, 1);
        let same_owner = pdf_new_dict(ctx, first, 1);
        let other_owner = pdf_new_dict(ctx, second, 1);
        let font = pdf_new_font_desc(ctx);
        pdf_store_item(
            ctx,
            original,
            font.cast(),
            std::mem::size_of::<pdf_font_desc>(),
        );
        let dropper = (*font).storable.drop;
        let same = pdf_find_item(ctx, dropper, same_owner).cast::<pdf_font_desc>();
        let other = pdf_find_item(ctx, dropper, other_owner).cast::<pdf_font_desc>();
        let found = (same as usize, other as usize, font as usize);
        pdf_drop_font(ctx, other);
        pdf_drop_font(ctx, same);
        pdf_drop_font(ctx, font);
        pdf_drop_obj(ctx, other_owner);
        pdf_drop_obj(ctx, same_owner);
        pdf_drop_obj(ctx, original);
        pdf_drop_document(ctx, second);
        pdf_drop_document(ctx, first);
        fz_drop_context(ctx);
        found
    };
    assert_eq!(
        same, font,
        "an equal key from the same document finds its cached font"
    );
    assert_eq!(
        other, 0,
        "an equal key from another document found the first document's cached \
         font: MuPDF has lost the cross-document patch"
    );
}

/// Two checkboxes whose pictures for On and Off are one shared dictionary, as
/// on pages inserted twice. A new picture for one is not the other's.
#[test]
fn a_new_picture_for_one_checkbox_leaves_its_twin_alone() {
    // SAFETY: as above. Every call gets live objects of this one document, of
    // the kinds it asks for, so none of them can fail and leave this frame.
    let (own, twin) = unsafe {
        let ctx = mupdf_new_base_context();
        assert!(!ctx.is_null(), "a MuPDF context");
        let doc = pdf_create_document(ctx);
        let paper = fz_rect {
            x0: 0.,
            y0: 0.,
            x1: 100.,
            y1: 100.,
        };
        let empty = fz_new_buffer(ctx, 16);
        let leaf = pdf_add_page(ctx, doc, paper, 0, null_mut(), empty);
        pdf_insert_page(ctx, doc, -1, leaf);
        let page = pdf_load_page(ctx, doc, 0);
        let boxes = [0, 1].map(|_| pdf_create_annot(ctx, page, PDF_ANNOT_SQUARE));
        let states = pdf_new_dict(ctx, doc, 1);
        let states = pdf_add_object(ctx, doc, states);
        let shared = pdf_new_dict(ctx, doc, 1);
        pdf_dict_puts(ctx, shared, c"N".as_ptr(), states);
        let shared = pdf_add_object(ctx, doc, shared);
        for annot in boxes {
            pdf_dict_puts(ctx, pdf_annot_obj(ctx, annot), c"AP".as_ptr(), shared);
        }
        let (normal, on) = (c"N".as_ptr(), c"On".as_ptr());
        pdf_set_annot_appearance(
            ctx,
            boxes[0],
            normal,
            on,
            fz_identity,
            paper,
            null_mut(),
            empty,
        );
        let has_on = |annot| {
            let mut at = pdf_annot_obj(ctx, annot);
            for key in [c"AP", c"N", c"On"] {
                at = pdf_dict_gets(ctx, at, key.as_ptr());
            }
            !at.is_null()
        };
        let found = (has_on(boxes[0]), has_on(boxes[1]));
        for annot in boxes {
            pdf_drop_annot(ctx, annot);
        }
        pdf_drop_page(ctx, page);
        for object in [shared, states, leaf] {
            pdf_drop_obj(ctx, object);
        }
        fz_drop_buffer(ctx, empty);
        pdf_drop_document(ctx, doc);
        fz_drop_context(ctx);
        found
    };
    assert!(own, "the checkbox has its new picture");
    assert!(!twin, "the other checkbox was given it too");
}

/// The size the cache believes it has, and that of all it holds.
///
/// SAFETY: a live context that no other thread uses.
unsafe fn cache_sizes(ctx: *mut fz_context) -> [usize; 2] {
    let told = unsafe {
        let buffer = fz_new_buffer(ctx, 1024);
        let out = fz_new_output_with_buffer(ctx, buffer);
        fz_debug_store(ctx, out);
        fz_close_output(ctx, out);
        fz_drop_output(ctx, out);
        let mut start = null_mut();
        let length = fz_buffer_storage(ctx, buffer, &raw mut start);
        let told = String::from_utf8_lossy(std::slice::from_raw_parts(start, length)).into_owned();
        fz_drop_buffer(ctx, buffer);
        told
    };
    let mut sizes = told.lines().last().unwrap().split(", ").skip(1);
    ["size=", "actual size="].map(|name| {
        let size = sizes.next().unwrap().strip_prefix(name);
        size.unwrap().parse().unwrap()
    })
}

#[test]
fn an_item_taken_out_of_the_cache_no_longer_counts() {
    // SAFETY: as above.
    let sizes = unsafe {
        let ctx = mupdf_new_base_context();
        assert!(!ctx.is_null(), "a MuPDF context");
        let document = pdf_create_document(ctx);
        // One is found through the table of numbered objects, one is not.
        let direct = pdf_new_dict(ctx, document, 1);
        let keys = [pdf_add_object(ctx, document, direct), direct];
        let fonts = keys.map(|key| {
            let font = pdf_new_font_desc(ctx);
            pdf_store_item(ctx, key, font.cast(), 1000);
            font
        });
        let mut sizes = vec![cache_sizes(ctx)];
        for (key, font) in keys.into_iter().zip(fonts) {
            pdf_remove_item(ctx, (*font).storable.drop, key);
            sizes.push(cache_sizes(ctx));
            pdf_drop_font(ctx, font);
            pdf_drop_obj(ctx, key);
        }
        pdf_drop_document(ctx, document);
        fz_drop_context(ctx);
        sizes
    };
    assert_eq!(sizes, [[2000, 2000], [1000, 1000], [0, 0]]);
}
