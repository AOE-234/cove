use alloc::{string::String, sync::Arc, vec::Vec};

use parking_lot::RwLock;
use windows::{
    core::Interface as _,
    Win32::{Foundation::HWND, Graphics::Dxgi},
};

use super::{conv, D3D12Lib, DxgiLib};
use crate::InstanceError;

impl crate::Instance for super::Instance {
    type A = super::Api;

    unsafe fn init(_desc: &crate::InstanceDescriptor) -> Result<Self, InstanceError> {
        let library = D3D12Lib::new()
            .map_err(|e| InstanceError::with_source(String::from("failed to load d3d12.dll"), e))?;
        let lib_dxgi = DxgiLib::new()
            .map_err(|e| InstanceError::with_source(String::from("failed to load dxgi.dll"), e))?;
        let factory = lib_dxgi.create_factory4().map_err(|e| {
            InstanceError::with_source(String::from("IDXGIFactory4 creation failed"), e)
        })?;

        Ok(Self {
            factory,
            library: Arc::new(library),
            _lib_dxgi: lib_dxgi,
            compiler: Arc::default(),
        })
    }

    unsafe fn create_surface(
        &self,
        _display_handle: raw_window_handle::RawDisplayHandle,
        window_handle: raw_window_handle::RawWindowHandle,
    ) -> Result<super::Surface, InstanceError> {
        match window_handle {
            raw_window_handle::RawWindowHandle::Win32(handle) => Ok(super::Surface {
                factory: self.factory.clone(),
                window: HWND(handle.hwnd.get() as *mut _),
                swap_chain: RwLock::new(None),
            }),
            _ => Err(InstanceError::new(format!(
                "window handle {window_handle:?} is not a Win32 handle"
            ))),
        }
    }

    unsafe fn enumerate_adapters(
        &self,
        surface_hint: Option<&super::Surface>,
    ) -> Vec<crate::ExposedAdapter<super::Api>> {
        // Looking at a graphics card starts it, and a laptop's second one takes
        // long to wake. A window is drawn with the first that can.
        let most = if surface_hint.is_some() {
            1
        } else {
            usize::MAX
        };

        (0..)
            .map_while(|index| match unsafe { self.factory.EnumAdapters1(index) } {
                Ok(adapter) => Some(adapter),
                Err(e) => {
                    if e.code() != Dxgi::DXGI_ERROR_NOT_FOUND {
                        log::error!("Failed enumerating adapters: {e}");
                    }
                    None
                }
            })
            .filter_map(|adapter| adapter.cast::<Dxgi::IDXGIAdapter3>().ok())
            .filter(should_keep_adapter)
            .filter_map(|adapter| super::Adapter::expose(&adapter, &self.library, &self.compiler))
            .take(most)
            .collect()
    }
}

fn should_keep_adapter(adapter: &Dxgi::IDXGIAdapter3) -> bool {
    let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
        return false;
    };

    // The Intel Haswell family of iGPUs had support for the D3D12 API but it was later
    // removed due to a security vulnerability.
    //
    // We are explicitly filtering out all the devices in the family because we are now
    // getting reports of device loss at a later time than at device creation time (`D3D12CreateDevice`).
    //
    // See https://www.intel.com/content/www/us/en/support/articles/000057520/graphics.html
    // This list of device IDs is from https://dgpu-docs.intel.com/devices/hardware-table.html
    let haswell_device_ids = [
        0x0422, 0x0426, 0x042A, 0x042B, 0x042E, 0x0C22, 0x0C26, 0x0C2A, 0x0C2B, 0x0C2E, 0x0A22,
        0x0A2A, 0x0A2B, 0x0D2A, 0x0D2B, 0x0D2E, 0x0A26, 0x0A2E, 0x0D22, 0x0D26, 0x0412, 0x0416,
        0x0D12, 0x041A, 0x041B, 0x0C12, 0x0C16, 0x0C1A, 0x0C1B, 0x0C1E, 0x0A12, 0x0A1A, 0x0A1B,
        0x0D16, 0x0D1A, 0x0D1B, 0x0D1E, 0x041E, 0x0A16, 0x0A1E, 0x0402, 0x0406, 0x040A, 0x040B,
        0x040E, 0x0C02, 0x0C06, 0x0C0A, 0x0C0B, 0x0C0E, 0x0A02, 0x0A06, 0x0A0A, 0x0A0B, 0x0A0E,
        0x0D02, 0x0D06, 0x0D0A, 0x0D0B, 0x0D0E,
    ];
    if desc.VendorId == 0x8086 && haswell_device_ids.contains(&desc.DeviceId) {
        return false;
    }

    // Without any screen, Windows shows its own software card twice, once as
    // though it were a real one. That one is left out.
    if desc.VendorId == 0x1414
        && !Dxgi::DXGI_ADAPTER_FLAG(desc.Flags as i32).contains(Dxgi::DXGI_ADAPTER_FLAG_SOFTWARE)
        && conv::map_adapter_name(&desc.Description).contains("Microsoft Basic Render Driver")
    {
        return false;
    }

    true
}
