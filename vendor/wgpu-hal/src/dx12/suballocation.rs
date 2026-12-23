use gpu_allocator::{
    d3d12::{AllocationCreateDesc, Allocator, AllocatorCreateDesc, ID3D12DeviceVersion},
    AllocationSizes, MemoryLocation,
};
use windows::Win32::Graphics::Direct3D12::*;

use super::{result::HResult as _, DeviceShared, PrivateCapabilities};

/// The piece of a larger one that a buffer or a texture is in. `None` has a
/// piece of its own.
pub(super) type Allocation = Option<gpu_allocator::d3d12::Allocation>;

pub(super) fn allocator(device: &ID3D12Device) -> Result<Allocator, crate::DeviceError> {
    const MB: u64 = 1024 * 1024;

    // Memory is had from Windows this much at once, on the card and beside it.
    Ok(Allocator::new(&AllocatorCreateDesc {
        device: ID3D12DeviceVersion::Device(device.clone()),
        debug_settings: Default::default(),
        allocation_sizes: AllocationSizes::new(8 * MB, 4 * MB),
    })?)
}

impl DeviceShared {
    pub(super) fn create_resource(
        &self,
        desc: &D3D12_RESOURCE_DESC,
        location: MemoryLocation,
    ) -> Result<(ID3D12Resource, Allocation), crate::DeviceError> {
        let mut resource = None;

        let allocation = if self.private_caps.suballocation_supported {
            let info = unsafe {
                self.raw
                    .GetResourceAllocationInfo(0, core::slice::from_ref(desc))
            };

            // Windows' software card says nothing at all for what is too large
            // for it, and is lost when it is asked for that much.
            if info.SizeInBytes == 0 {
                return Err(crate::DeviceError::OutOfMemory);
            }

            let mut allocator = self.allocator.lock();
            let allocation = allocator.allocate(&AllocationCreateDesc {
                name: "",
                location,
                size: info.SizeInBytes,
                alignment: info.Alignment,
                resource_category: desc.into(),
            })?;

            let placed = unsafe {
                self.raw.CreatePlacedResource(
                    allocation.heap(),
                    allocation.offset(),
                    desc,
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                    &mut resource,
                )
            }
            .into_device_result("Placed resource creation");

            if let Err(error) = placed {
                give_back(&mut allocator, allocation);
                return Err(error);
            }
            Some(allocation)
        } else {
            unsafe {
                self.raw.CreateCommittedResource(
                    &heap_properties(&self.private_caps, location),
                    if self.private_caps.heap_create_not_zeroed {
                        D3D12_HEAP_FLAG_CREATE_NOT_ZEROED
                    } else {
                        D3D12_HEAP_FLAG_NONE
                    },
                    desc,
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                    &mut resource,
                )
            }
            .into_device_result("Committed resource creation")?;
            None
        };

        Ok((resource.ok_or(crate::DeviceError::Unexpected)?, allocation))
    }

    pub(super) fn free_resource(&self, resource: ID3D12Resource, allocation: Allocation) {
        // Make sure the resource is released before we free the allocation.
        drop(resource);

        if let Some(allocation) = allocation {
            give_back(&mut self.allocator.lock(), allocation);
        }
    }
}

fn give_back(allocator: &mut Allocator, allocation: gpu_allocator::d3d12::Allocation) {
    if let Err(error) = allocator.free(allocation) {
        log::error!("Failed to give graphics memory back: {error}");
    }
}

/// Memory of its own for one thing.
pub(super) fn heap_properties(
    private_caps: &PrivateCapabilities,
    location: MemoryLocation,
) -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_CUSTOM,
        CPUPageProperty: match location {
            MemoryLocation::CpuToGpu => D3D12_CPU_PAGE_PROPERTY_WRITE_COMBINE,
            MemoryLocation::GpuToCpu => D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryLocation::GpuOnly | MemoryLocation::Unknown => {
                D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE
            }
        },
        // On dedicated GPUs, we only use L1 for GPU-only allocations.
        MemoryPoolPreference: if location == MemoryLocation::GpuOnly && !private_caps.unified_memory
        {
            D3D12_MEMORY_POOL_L1
        } else {
            D3D12_MEMORY_POOL_L0
        },
        CreationNodeMask: 0,
        VisibleNodeMask: 0,
    }
}

impl From<gpu_allocator::AllocationError> for crate::DeviceError {
    fn from(error: gpu_allocator::AllocationError) -> Self {
        match error {
            gpu_allocator::AllocationError::OutOfMemory => Self::OutOfMemory,
            error => {
                log::error!("No graphics memory could be had: {error}");
                Self::Lost
            }
        }
    }
}
