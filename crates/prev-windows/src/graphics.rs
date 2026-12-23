//! Noticing when the graphics card goes away. Windows takes it from every
//! program when its driver is updated or stops answering, or when a laptop
//! switches cards. Everything drawn with it has to be made anew then; no
//! document is affected.

use std::ffi::c_void;
use std::sync::Mutex;
use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::core::Interface;

static DEVICE: Mutex<Option<ID3D12Device>> = Mutex::new(None);

fn device() -> std::sync::MutexGuard<'static, Option<ID3D12Device>> {
    DEVICE.lock().unwrap_or_else(|error| error.into_inner())
}

/// Cove draws with this device from now on.
///
/// # Safety
/// `raw` is a live `ID3D12Device`.
pub unsafe fn draws_with(raw: *mut c_void) {
    // SAFETY: as promised; the copy counts as a use of its own.
    *device() = unsafe { ID3D12Device::from_raw_borrowed(&raw) }.cloned();
}

/// Lets go of the device, before what drew with it is dropped.
pub fn done() {
    device().take();
}

/// Whether the device Cove draws with is gone.
pub fn lost() -> bool {
    // SAFETY: a live object, asked for its state.
    device()
        .as_ref()
        .is_some_and(|device| unsafe { device.GetDeviceRemovedReason() }.is_err())
}

/// Takes the device away, as Windows would, and says what came of it. To
/// try what follows.
#[cfg(feature = "trials")]
pub fn lose() -> &'static str {
    use windows::Win32::Graphics::Direct3D12::ID3D12Device5;
    // Nothing of it is kept here: DirectX is unloaded before drawing begins
    // anew, and letting go of a device after that ends the program.
    if let Some(device) = &*device()
        && let Ok(device) = device.cast::<ID3D12Device5>()
    {
        // SAFETY: a live object; every later use of it reports that it is gone.
        unsafe { device.RemoveDevice() };
    }
    if !lost() {
        return "the graphics card could not be taken away";
    }
    for _ in 0..200 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        if device().is_some() && !lost() {
            return "the graphics card went away and drawing began anew";
        }
    }
    "the graphics card went away and drawing did not begin again"
}
