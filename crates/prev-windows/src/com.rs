//! COM, the way most of the Windows desktop is reached. Each thread that
//! uses it has to say so first.

use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};

/// Keeps COM ready on this thread until dropped.
pub(crate) struct Ready(bool);

pub(crate) fn ready() -> Ready {
    // SAFETY: paired with CoUninitialize below when it counted. A thread
    // set up the other way already (RPC_E_CHANGED_MODE) can use COM too.
    Ready(
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok(),
    )
}

impl Drop for Ready {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: matches the successful CoInitializeEx of this thread.
            unsafe { CoUninitialize() };
        }
    }
}
