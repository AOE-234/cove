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
    mupdf_drop_base_context, mupdf_new_base_context, pdf_create_document, pdf_drop_document,
    pdf_drop_font, pdf_drop_obj, pdf_find_item, pdf_font_desc, pdf_new_dict, pdf_new_font_desc,
    pdf_store_item,
};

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
        mupdf_drop_base_context(ctx);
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
