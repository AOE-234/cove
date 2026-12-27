//! A PDF is held in memory whole, and MuPDF jumps between its two ends to
//! read it. Past 2 GB such a jump once landed 4 GB away (`vendor/PATCHES.md`).

/// Farther than 32 bits can count.
const FAR: usize = (1 << 31) + (1 << 20);

#[test]
#[allow(unsafe_code)]
fn a_jump_across_two_gigabytes_lands_where_it_should() {
    // These take no memory until they are read.
    let mut bytes = vec![0_u8; FAR + 2];
    bytes[1] = b'x';
    let mut read = 0_u8;
    // SAFETY: `bytes` outlive the stream. Each place is checked before
    // anything is read there, so that a wrong jump only fails the test.
    unsafe {
        let ctx = mupdf_sys::mupdf_new_base_context();
        let file = mupdf_sys::fz_open_memory(ctx, bytes.as_ptr(), bytes.len());
        for (jump, from, lands) in [
            (0, 2, bytes.len()),
            (1, 0, 1),
            (FAR as i64, 1, FAR + 1),
            (-(FAR as i64), 1, 1),
        ] {
            mupdf_sys::fz_seek(ctx, file, jump, from);
            assert_eq!((*file).rp.cast_const(), bytes.as_ptr().wrapping_add(lands));
        }
        mupdf_sys::fz_read(ctx, file, &raw mut read, 1);
        mupdf_sys::fz_drop_stream(ctx, file);
        mupdf_sys::fz_drop_context(ctx);
    }
    assert_eq!(read, b'x');
}
