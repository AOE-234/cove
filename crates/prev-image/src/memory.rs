//! How much memory this Mac has.

/// The memory installed, as `sysctl hw.memsize` reports it.
#[expect(
    unsafe_code,
    reason = "Read installed memory from the macOS sysctl interface"
)]
pub fn installed() -> Option<usize> {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            old_length: *mut usize,
            new: *mut c_void,
            new_length: usize,
        ) -> c_int;
    }
    let mut bytes: u64 = 0;
    let mut length = std::mem::size_of::<u64>();
    // SAFETY: `hw.memsize` is a 64-bit integer, written into `bytes`, whose
    // size `length` gives; nothing is set.
    let status = unsafe {
        sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut bytes).cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && length == std::mem::size_of::<u64>() && bytes > 0)
        .then(|| usize::try_from(bytes).unwrap_or(usize::MAX))
}
