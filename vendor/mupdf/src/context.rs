use std::sync::{LazyLock, Mutex};

use mupdf_sys::*;

/// The context every thread's own is a copy of. They share the store of
/// decoded pictures and fonts.
struct Base(*mut fz_context);

// SAFETY: it is only ever copied, under the lock.
unsafe impl Send for Base {}

static BASE: LazyLock<Mutex<Base>> = LazyLock::new(|| {
    // SAFETY: called once, and the font functions have the signatures MuPDF wants.
    unsafe {
        let base = mupdf_new_base_context();
        assert!(!base.is_null(), "no memory to start MuPDF");
        fz_install_load_system_font_funcs(
            base,
            Some(crate::system_font::load_system_font),
            Some(crate::system_font::load_system_cjk_font),
            None,
        );
        Mutex::new(Base(base))
    }
});

struct Local(*mut fz_context);

impl Local {
    fn new() -> Self {
        let base = BASE.lock().unwrap();
        // SAFETY: the base context lives as long as the program.
        let local = unsafe { fz_clone_context(base.0) };
        assert!(!local.is_null(), "no memory to start MuPDF");
        Self(local)
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: made by this thread, which is ending.
        unsafe { fz_drop_context(self.0) };
    }
}

thread_local! {
    static LOCAL: Local = Local::new();
}

/// This thread's context.
pub(crate) fn context() -> *mut fz_context {
    LOCAL.with(|local| local.0)
}
