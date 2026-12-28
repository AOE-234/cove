#![allow(unsafe_code, reason = "Calls MuPDF's own streams")]

use mupdf_sys::{
    fz_drop_buffer, fz_drop_context, fz_drop_stream, fz_new_buffer_from_shared_data,
    fz_open_buffer, fz_seek, fz_tell, mupdf_new_base_context,
};

#[test]
fn places_beyond_two_gigabytes_of_a_file_in_memory_are_found() {
    const GB: i64 = 1 << 30;
    let start = 0_u8;
    // SAFETY: Seeking only counts. None of the 5 GB this buffer claims is read.
    let found = unsafe {
        let ctx = mupdf_new_base_context();
        assert!(!ctx.is_null());
        let buffer = fz_new_buffer_from_shared_data(ctx, &raw const start, 5 << 30);
        let stream = fz_open_buffer(ctx, buffer);
        let found = [(3 * GB, 0), (-3 * GB, 1), (5 * GB, 0), (0, 0), (-GB, 2)].map(|(to, from)| {
            fz_seek(ctx, stream, to, from);
            fz_tell(ctx, stream)
        });
        fz_drop_stream(ctx, stream);
        fz_drop_buffer(ctx, buffer);
        fz_drop_context(ctx);
        found
    };
    assert_eq!(found, [3 * GB, 0, 5 * GB, 0, 4 * GB]);
}
