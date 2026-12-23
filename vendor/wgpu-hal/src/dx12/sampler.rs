//! Every sampler there is, in one heap that is always bound whole.

use alloc::vec::Vec;

use parking_lot::Mutex;
use windows::Win32::Graphics::{Direct3D12::*, Dxgi};

use super::{conv, result::HResult};

/// As many as the shaders are told of, and as one heap may hold.
const MOST: u32 = D3D12_MAX_SHADER_VISIBLE_SAMPLER_HEAP_SIZE;

pub(super) struct SamplerHeap {
    pub raw: ID3D12DescriptorHeap,
    /// What a pipeline binds the heap by.
    pub table: D3D12_GPU_DESCRIPTOR_HANDLE,
    start: D3D12_CPU_DESCRIPTOR_HANDLE,
    stride: usize,
    /// The places nothing is at.
    free: Mutex<Vec<u32>>,
    /// The numbers from nothing up to `MOST`. A shader reads there which place
    /// in the heap is its own.
    places: ID3D12Resource,
}

impl SamplerHeap {
    pub fn new(device: &ID3D12Device) -> Result<Self, crate::DeviceError> {
        let desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER,
            NumDescriptors: MOST,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        };
        let raw = unsafe { device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&desc) }
            .into_device_result("Sampler descriptor heap creation")?;

        Ok(Self {
            table: unsafe { raw.GetGPUDescriptorHandleForHeapStart() },
            start: unsafe { raw.GetCPUDescriptorHandleForHeapStart() },
            stride: unsafe {
                device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER)
            } as usize,
            raw,
            // Reverse so that samplers get allocated starting from zero.
            free: Mutex::new((0..MOST).rev().collect()),
            places: Self::places(device)?,
        })
    }

    fn places(device: &ID3D12Device) -> Result<ID3D12Resource, crate::DeviceError> {
        let size = MOST as usize * size_of::<u32>();
        let mut places = None::<ID3D12Resource>;
        unsafe {
            device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_UPLOAD,
                    ..Default::default()
                },
                D3D12_HEAP_FLAG_NONE,
                &conv::map_buffer_descriptor(size as u64),
                D3D12_RESOURCE_STATE_GENERIC_READ,
                None,
                &mut places,
            )
        }
        .into_device_result("Sampler place buffer creation")?;
        let places = places.ok_or(crate::DeviceError::Unexpected)?;

        let mut mapping = core::ptr::null_mut();
        unsafe { places.Map(0, None, Some(&mut mapping)) }.into_device_result("Map")?;
        let mapping = mapping.cast::<u32>();
        for place in 0..MOST {
            unsafe { mapping.add(place as usize).write(place) };
        }
        unsafe { places.Unmap(0, None) };

        Ok(places)
    }

    /// Puts a sampler in the heap, and says where.
    pub fn create_sampler(
        &self,
        device: &ID3D12Device,
        desc: &D3D12_SAMPLER_DESC,
    ) -> Result<u32, crate::DeviceError> {
        let place = self.free.lock().pop().ok_or_else(|| {
            log::error!("There is no room for more than {MOST} samplers");
            crate::DeviceError::OutOfMemory
        })?;

        let handle = D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.start.ptr + self.stride * place as usize,
        };
        unsafe { device.CreateSampler(desc, handle) };

        Ok(place)
    }

    pub fn destroy_sampler(&self, place: u32) {
        self.free.lock().push(place);
    }

    /// Writes at `view` what tells a shader which sampler is its own.
    pub fn create_place_view(
        &self,
        device: &ID3D12Device,
        place: u32,
        view: D3D12_CPU_DESCRIPTOR_HANDLE,
    ) {
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: Dxgi::Common::DXGI_FORMAT_UNKNOWN,
            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV {
                    FirstElement: place as u64,
                    NumElements: 1,
                    StructureByteStride: size_of::<u32>() as u32,
                    Flags: D3D12_BUFFER_SRV_FLAG_NONE,
                },
            },
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        };
        unsafe { device.CreateShaderResourceView(&self.places, Some(&desc), view) };
    }
}
