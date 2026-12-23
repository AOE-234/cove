use alloc::{string::String, sync::Arc, vec::Vec};

use parking_lot::Mutex;
use windows::Win32::Graphics::{Direct3D12, Dxgi};

use super::{conv, result::HResult as _, shader_compilation::Compiler, D3D12Lib};

/// What a card says of itself. `None` is a card that does not know the question.
fn ask<T: Default>(
    device: &Direct3D12::ID3D12Device,
    question: Direct3D12::D3D12_FEATURE,
) -> Option<T> {
    let mut answer = T::default();
    unsafe {
        device.CheckFeatureSupport(question, <*mut _>::cast(&mut answer), size_of::<T>() as u32)
    }
    .ok()?;
    Some(answer)
}

impl super::Adapter {
    /// Starts the card. `None` is one that cannot draw Cove.
    pub(super) fn expose(
        adapter: &Dxgi::IDXGIAdapter3,
        library: &Arc<D3D12Lib>,
        compiler: &Arc<Compiler>,
    ) -> Option<crate::ExposedAdapter<super::Api>> {
        let device = library.create_device(adapter).ok()??;
        let desc = unsafe { adapter.GetDesc1() }.ok()?;

        let options: Direct3D12::D3D12_FEATURE_DATA_D3D12_OPTIONS =
            ask(&device, Direct3D12::D3D12_FEATURE_D3D12_OPTIONS)?;
        if options.ResourceBindingTier.0 < Direct3D12::D3D12_RESOURCE_BINDING_TIER_2.0 {
            // Tier 2 is what lets a shader be shown every sampler there is.
            return None;
        }

        let architecture: Direct3D12::D3D12_FEATURE_DATA_ARCHITECTURE =
            ask(&device, Direct3D12::D3D12_FEATURE_ARCHITECTURE)?;
        let unified_memory = architecture.UMA.as_bool();

        // A card that knows this question can make memory without clearing it. See
        // https://devblogs.microsoft.com/directx/coming-to-directx-12-more-control-over-memory-allocation/
        let heap_create_not_zeroed = ask::<Direct3D12::D3D12_FEATURE_DATA_D3D12_OPTIONS7>(
            &device,
            Direct3D12::D3D12_FEATURE_D3D12_OPTIONS7,
        )
        .is_some();

        let name = conv::map_adapter_name(&desc.Description);
        let private_caps = super::PrivateCapabilities {
            unified_memory,
            heap_create_not_zeroed,
            // See https://github.com/gfx-rs/wgpu/issues/3552
            suballocation_supported: !name.contains("Iris(R) Xe"),
        };

        Some(crate::ExposedAdapter {
            adapter: super::Adapter {
                device,
                library: Arc::clone(library),
                private_caps,
                compiler: Arc::clone(compiler),
            },
            info: wgt::AdapterInfo {
                backend: wgt::Backend::Dx12,
                name,
                vendor: desc.VendorId,
                device: desc.DeviceId,
                device_type: if Dxgi::DXGI_ADAPTER_FLAG(desc.Flags as i32)
                    .contains(Dxgi::DXGI_ADAPTER_FLAG_SOFTWARE)
                {
                    wgt::DeviceType::Cpu
                } else if unified_memory {
                    wgt::DeviceType::IntegratedGpu
                } else {
                    wgt::DeviceType::DiscreteGpu
                },
                driver: String::new(),
                driver_info: String::new(),
            },
            features: wgt::Features::empty(),
            capabilities: crate::Capabilities {
                // Less than any card here can do, and all Cove asks for.
                limits: wgt::Limits::default(),
                alignments: crate::Alignments {
                    buffer_copy_offset: const {
                        wgt::BufferSize::new(
                            Direct3D12::D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT as u64,
                        )
                        .unwrap()
                    },
                    buffer_copy_pitch: const {
                        wgt::BufferSize::new(Direct3D12::D3D12_TEXTURE_DATA_PITCH_ALIGNMENT as u64)
                            .unwrap()
                    },
                    // Direct3D correctly bounds-checks all array accesses:
                    // https://microsoft.github.io/DirectX-Specs/d3d/archive/D3D11_3_FunctionalSpec.htm#18.6.8.2%20Device%20Memory%20Reads
                    uniform_bounds_check_alignment: const { wgt::BufferSize::new(1).unwrap() },
                    raw_tlas_instance_size: 0,
                    ray_tracing_scratch_buffer_alignment: 1,
                },
                downlevel: wgt::DownlevelCapabilities::default(),
            },
        })
    }
}

impl crate::Adapter for super::Adapter {
    type A = super::Api;

    unsafe fn open(
        &self,
        _features: wgt::Features,
        limits: &wgt::Limits,
        _memory_hints: &wgt::MemoryHints,
    ) -> Result<crate::OpenDevice<super::Api>, crate::DeviceError> {
        let queue: Direct3D12::ID3D12CommandQueue = unsafe {
            self.device
                .CreateCommandQueue(&Direct3D12::D3D12_COMMAND_QUEUE_DESC {
                    Type: Direct3D12::D3D12_COMMAND_LIST_TYPE_DIRECT,
                    Priority: Direct3D12::D3D12_COMMAND_QUEUE_PRIORITY_NORMAL.0,
                    Flags: Direct3D12::D3D12_COMMAND_QUEUE_FLAG_NONE,
                    NodeMask: 0,
                })
        }
        .into_device_result("Queue creation")?;

        Ok(crate::OpenDevice {
            device: super::Device::new(self, queue.clone(), limits)?,
            queue: super::Queue {
                raw: queue,
                temp_lists: Mutex::new(Vec::new()),
            },
        })
    }

    unsafe fn surface_capabilities(
        &self,
        _surface: &super::Surface,
    ) -> Option<crate::SurfaceCapabilities> {
        Some(crate::SurfaceCapabilities {
            formats: vec![wgt::TextureFormat::Bgra8Unorm],
            // See https://learn.microsoft.com/en-us/windows/win32/api/dxgi/nf-dxgi-idxgidevice1-setmaximumframelatency
            maximum_frame_latency: 1..=16,
            usage: wgt::TextureUses::COLOR_TARGET
                | wgt::TextureUses::COPY_SRC
                | wgt::TextureUses::COPY_DST,
            present_modes: vec![wgt::PresentMode::Fifo],
            composite_alpha_modes: vec![wgt::CompositeAlphaMode::Opaque],
        })
    }
}
