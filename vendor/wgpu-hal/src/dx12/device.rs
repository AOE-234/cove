use alloc::{
    string::{String, ToString as _},
    sync::Arc,
    vec::Vec,
};
use core::{ptr, time::Duration};

use arrayvec::ArrayVec;
use gpu_allocator::MemoryLocation;
use naga::back::hlsl;
use parking_lot::Mutex;
use windows::Win32::{
    Foundation,
    Graphics::{Direct3D12, Dxgi},
    System::Threading,
};

use super::{
    borrow_optional_interface_temporarily, conv, descriptor, result::HResult as _, suballocation,
    view, Event,
};
use crate::{auxil::map_naga_stage, dynamic::unasked};

// this has to match Naga's HLSL backend, and also needs to be null-terminated
const NAGA_LOCATION_SEMANTIC: windows::core::PCSTR = windows::core::PCSTR(c"LOC".as_ptr().cast());

/// A uniform buffer whose place is given anew at each use.
fn is_dynamic(entry: &wgt::BindGroupLayoutEntry) -> bool {
    matches!(
        entry.ty,
        wgt::BindingType::Buffer {
            has_dynamic_offset: true,
            ..
        }
    )
}

fn is_sampler(entry: &wgt::BindGroupLayoutEntry) -> bool {
    matches!(entry.ty, wgt::BindingType::Sampler(_))
}

impl super::Device {
    pub(super) fn new(
        adapter: &super::Adapter,
        present_queue: Direct3D12::ID3D12CommandQueue,
        limits: &wgt::Limits,
    ) -> Result<Self, crate::DeviceError> {
        let raw = adapter.device.clone();

        let idle_fence: Direct3D12::ID3D12Fence =
            unsafe { raw.CreateFence(0, Direct3D12::D3D12_FENCE_FLAG_NONE) }
                .into_device_result("Idle fence creation")?;

        // Note: without `D3D12_HEAP_FLAG_CREATE_NOT_ZEROED`
        // this resource is zeroed by default.
        let mut zero_buffer = None::<Direct3D12::ID3D12Resource>;
        unsafe {
            raw.CreateCommittedResource(
                &suballocation::heap_properties(&adapter.private_caps, MemoryLocation::GpuOnly),
                Direct3D12::D3D12_HEAP_FLAG_NONE,
                &conv::map_buffer_descriptor(super::ZERO_BUFFER_SIZE),
                Direct3D12::D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut zero_buffer,
            )
        }
        .into_device_result("Zero buffer creation")?;

        Ok(super::Device {
            present_queue,
            idle_fence,
            rtv_pool: Mutex::new(descriptor::CpuPool::new(
                raw.clone(),
                Direct3D12::D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            )),
            srv_pool: Mutex::new(descriptor::CpuPool::new(
                raw.clone(),
                Direct3D12::D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            )),
            compiler: Arc::clone(&adapter.compiler),
            shared: Arc::new(super::DeviceShared {
                zero_buffer: zero_buffer.ok_or(crate::DeviceError::Unexpected)?,
                heap_views: descriptor::GeneralHeap::new(
                    &raw,
                    limits.max_non_sampler_bindings as u64,
                )?,
                sampler_heap: super::sampler::SamplerHeap::new(&raw)?,
                private_caps: adapter.private_caps,
                allocator: Mutex::new(suballocation::allocator(&raw)?),
                raw,
                library: Arc::clone(&adapter.library),
            }),
        })
    }

    // Blocks until the dedicated present queue is finished with all of its work.
    //
    // Once this method completes, the surface is able to be resized or deleted.
    pub(super) unsafe fn wait_for_present_queue_idle(&self) -> Result<(), crate::DeviceError> {
        let cur_value = unsafe { self.idle_fence.GetCompletedValue() };
        if cur_value == !0 {
            return Err(crate::DeviceError::Lost);
        }

        let event = Event::create()?;

        let value = cur_value + 1;
        unsafe { self.present_queue.Signal(&self.idle_fence, value) }
            .into_device_result("Signal")?;
        unsafe { self.idle_fence.SetEventOnCompletion(value, event.0) }
            .into_device_result("Set event")?;
        unsafe { Threading::WaitForSingleObject(event.0, Threading::INFINITE) };
        Ok(())
    }

    /// When generating the vertex shader, the fragment stage must be passed if it exists!
    /// Otherwise, the generated HLSL may be incorrect since the fragment shader inputs are
    /// allowed to be a subset of the vertex outputs.
    fn load_shader(
        &self,
        stage: &crate::ProgrammableStage<super::ShaderModule>,
        layout: &super::PipelineLayout,
        naga_stage: naga::ShaderStage,
        fragment_stage: Option<&crate::ProgrammableStage<super::ShaderModule>>,
    ) -> Result<super::CompiledShader, crate::PipelineError> {
        let stage_bit = map_naga_stage(naga_stage);
        let shader = &stage.module.source;

        let frag_ep = fragment_stage
            .map(|stage| {
                hlsl::FragmentEntryPoint::new(&stage.module.source.module, stage.entry_point).ok_or(
                    crate::PipelineError::EntryPoint(naga::ShaderStage::Fragment),
                )
            })
            .transpose()?;
        let (module, info) = naga::back::pipeline_constants::process_overrides(
            &shader.module,
            &shader.info,
            Some((naga_stage, stage.entry_point)),
            stage.constants,
        )
        .map_err(|e| crate::PipelineError::PipelineConstants(stage_bit, format!("HLSL: {e:?}")))?;

        let pipeline_options = hlsl::PipelineOptions {
            entry_point: Some((naga_stage, stage.entry_point.to_string())),
        };

        let mut source = String::new();
        let entry_point = hlsl::Writer::new(&mut source, &layout.naga_options, &pipeline_options)
            .write(&module, &info, frag_ep.as_ref())
            .map_err(|e| crate::PipelineError::Linkage(stage_bit, format!("HLSL: {e:?}")))?
            .entry_point_names
            .pop()
            .ok_or(crate::PipelineError::EntryPoint(naga_stage))?
            .map_err(|e| crate::PipelineError::Linkage(stage_bit, format!("{e}")))?;

        let full_stage = format!(
            "{}_{}",
            naga_stage.to_hlsl_str(),
            layout.naga_options.shader_model.to_str()
        );

        self.compiler
            .compile(&source, &entry_point, &full_stage)
            .map_err(|e| crate::PipelineError::Linkage(stage_bit, e))
    }

    pub fn raw_device(&self) -> &Direct3D12::ID3D12Device {
        &self.shared.raw
    }
}

impl crate::Device for super::Device {
    type A = super::Api;

    unsafe fn create_buffer(
        &self,
        desc: &crate::BufferDescriptor,
    ) -> Result<super::Buffer, crate::DeviceError> {
        let mut size = desc.size;
        if desc.usage.contains(wgt::BufferUses::UNIFORM) {
            size = size
                .next_multiple_of(Direct3D12::D3D12_CONSTANT_BUFFER_DATA_PLACEMENT_ALIGNMENT.into())
        }

        let location = if desc.usage.contains(wgt::BufferUses::MAP_WRITE) {
            MemoryLocation::CpuToGpu
        } else if desc.usage.contains(wgt::BufferUses::MAP_READ) {
            MemoryLocation::GpuToCpu
        } else {
            MemoryLocation::GpuOnly
        };

        let (resource, allocation) = self
            .shared
            .create_resource(&conv::map_buffer_descriptor(size), location)?;

        Ok(super::Buffer {
            resource,
            size,
            allocation,
        })
    }

    unsafe fn destroy_buffer(&self, buffer: super::Buffer) {
        self.shared
            .free_resource(buffer.resource, buffer.allocation);
    }

    unsafe fn map_buffer(
        &self,
        buffer: &super::Buffer,
        range: crate::MemoryRange,
    ) -> Result<crate::BufferMapping, crate::DeviceError> {
        let mut ptr = ptr::null_mut();
        unsafe { buffer.resource.Map(0, None, Some(&mut ptr)) }.into_device_result("Map buffer")?;

        Ok(crate::BufferMapping {
            ptr: ptr::NonNull::new(unsafe { ptr.cast::<u8>().offset(range.start as isize) })
                .ok_or(crate::DeviceError::Unexpected)?,
            is_coherent: true,
        })
    }

    unsafe fn unmap_buffer(&self, buffer: &super::Buffer) {
        unsafe { buffer.resource.Unmap(0, None) };
    }

    unsafe fn create_texture(
        &self,
        desc: &crate::TextureDescriptor,
    ) -> Result<super::Texture, crate::DeviceError> {
        let raw_desc = Direct3D12::D3D12_RESOURCE_DESC {
            Dimension: Direct3D12::D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Alignment: 0,
            Width: desc.size.width as u64,
            Height: desc.size.height,
            DepthOrArraySize: desc.size.depth_or_array_layers as u16,
            MipLevels: 1,
            Format: conv::map_texture_format(desc.format),
            SampleDesc: Dxgi::Common::DXGI_SAMPLE_DESC {
                Count: desc.sample_count,
                Quality: 0,
            },
            Layout: Direct3D12::D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: if desc.usage.contains(wgt::TextureUses::COLOR_TARGET) {
                Direct3D12::D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
            } else {
                Direct3D12::D3D12_RESOURCE_FLAG_NONE
            },
        };

        let (resource, allocation) = self
            .shared
            .create_resource(&raw_desc, MemoryLocation::GpuOnly)?;

        Ok(super::Texture {
            resource,
            format: desc.format,
            layers: desc.size.depth_or_array_layers,
            multisampled: desc.sample_count > 1,
            allocation,
        })
    }

    unsafe fn destroy_texture(&self, texture: super::Texture) {
        self.shared
            .free_resource(texture.resource, texture.allocation);
    }

    unsafe fn create_texture_view(
        &self,
        texture: &super::Texture,
        desc: &crate::TextureViewDescriptor,
    ) -> Result<super::TextureView, crate::DeviceError> {
        let handle_srv = if desc.usage.intersects(wgt::TextureUses::RESOURCE) {
            let raw_desc = view::to_srv(desc);
            let handle = self.srv_pool.lock().alloc_handle()?;
            unsafe {
                self.shared.raw.CreateShaderResourceView(
                    &texture.resource,
                    Some(&raw_desc),
                    handle.raw,
                )
            };
            Some(handle)
        } else {
            None
        };
        let handle_rtv = if desc.usage.intersects(wgt::TextureUses::COLOR_TARGET) {
            let raw_desc = view::to_rtv(desc, texture.multisampled);
            let handle = self.rtv_pool.lock().alloc_handle()?;
            unsafe {
                self.shared.raw.CreateRenderTargetView(
                    &texture.resource,
                    Some(&raw_desc),
                    handle.raw,
                )
            };
            Some(handle)
        } else {
            None
        };

        Ok(super::TextureView {
            raw_format: conv::map_texture_format(desc.format),
            texture: texture.resource.clone(),
            subresource_index: desc.range.base_array_layer,
            handle_srv,
            handle_rtv,
        })
    }

    unsafe fn destroy_texture_view(&self, view: super::TextureView) {
        if let Some(handle) = view.handle_srv {
            self.srv_pool.lock().free_handle(handle);
        }
        if let Some(handle) = view.handle_rtv {
            self.rtv_pool.lock().free_handle(handle);
        }
    }

    unsafe fn create_sampler(
        &self,
        desc: &crate::SamplerDescriptor,
    ) -> Result<super::Sampler, crate::DeviceError> {
        let raw_desc = Direct3D12::D3D12_SAMPLER_DESC {
            Filter: Direct3D12::D3D12_FILTER(
                (conv::map_filter_mode(desc.min_filter).0 << Direct3D12::D3D12_MIN_FILTER_SHIFT)
                    | (conv::map_filter_mode(desc.mag_filter).0
                        << Direct3D12::D3D12_MAG_FILTER_SHIFT)
                    | (conv::map_filter_mode(desc.mipmap_filter).0
                        << Direct3D12::D3D12_MIP_FILTER_SHIFT),
            ),
            AddressU: conv::map_address_mode(desc.address_modes[0]),
            AddressV: conv::map_address_mode(desc.address_modes[1]),
            AddressW: conv::map_address_mode(desc.address_modes[2]),
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: Direct3D12::D3D12_COMPARISON_FUNC_ALWAYS,
            BorderColor: [0.0; 4],
            MinLOD: desc.lod_clamp.start,
            MaxLOD: desc.lod_clamp.end,
        };

        let place = self
            .shared
            .sampler_heap
            .create_sampler(&self.shared.raw, &raw_desc)?;

        Ok(super::Sampler { place })
    }

    unsafe fn destroy_sampler(&self, sampler: super::Sampler) {
        self.shared.sampler_heap.destroy_sampler(sampler.place);
    }

    unsafe fn create_command_encoder(
        &self,
        _desc: &crate::CommandEncoderDescriptor<super::Queue>,
    ) -> Result<super::CommandEncoder, crate::DeviceError> {
        let allocator: Direct3D12::ID3D12CommandAllocator = unsafe {
            self.shared
                .raw
                .CreateCommandAllocator(Direct3D12::D3D12_COMMAND_LIST_TYPE_DIRECT)
        }
        .into_device_result("Command allocator creation")?;

        Ok(super::CommandEncoder {
            allocator,
            shared: Arc::clone(&self.shared),
            list: None,
            free_lists: Vec::new(),
            pass: super::PassState::new(),
            barriers: Vec::new(),
        })
    }

    unsafe fn create_bind_group_layout(
        &self,
        desc: &crate::BindGroupLayoutDescriptor,
    ) -> Result<super::BindGroupLayout, crate::DeviceError> {
        let samplers = desc.entries.iter().filter(|entry| is_sampler(entry));
        assert!(samplers.count() <= 1, "a group shows a shader one sampler");

        let num_views = desc
            .entries
            .iter()
            .filter(|entry| !is_dynamic(entry))
            .count() as u32;

        Ok(super::BindGroupLayout {
            entries: desc.entries.to_vec(),
            cpu_heap_views: if num_views != 0 {
                Some(descriptor::CpuHeap::new(&self.shared.raw, num_views)?)
            } else {
                None
            },
            copy_counts: vec![1; num_views as usize],
        })
    }

    unsafe fn destroy_bind_group_layout(&self, _bg_layout: super::BindGroupLayout) {}

    /// Pipeline layouts are implemented as RootSignature for D3D12.
    ///
    /// Each bind group layout will be one table entry of the root signature,
    /// which holds what the group's textures and buffers are and, last, where
    /// its sampler is in the heap of them all.
    ///
    /// Uniform buffers with dynamic offsets are implemented as root descriptors.
    /// This is easier than trying to patch up the offset on the shader side.
    ///
    /// Root signature layout:
    /// (bind group [0])
    ///   View descriptor table, if any
    ///   Root descriptors (for dynamic offset buffers)
    /// (bind group [1])
    /// ...
    /// Sampler descriptor table, if any
    ///   SamplerState Array: Register=0-2047
    ///   SamplerComparisonState Array: Register=2048-4095
    /// Special constants
    ///
    /// The programs in `compiled` were made for these places.
    unsafe fn create_pipeline_layout(
        &self,
        desc: &crate::PipelineLayoutDescriptor<super::BindGroupLayout>,
    ) -> Result<super::PipelineLayout, crate::DeviceError> {
        let mut binding_map = hlsl::BindingMap::default();
        let mut sampler_buffer_binding_map = hlsl::SamplerIndexBufferBindingMap::default();
        let mut bind_cbv = hlsl::BindTarget::default();
        let mut bind_srv = hlsl::BindTarget::default();
        let mut parameters = Vec::new();

        // `parameters` points into `ranges`, which must have room for all that
        // comes: one for each entry, and two for the heap of samplers.
        let entries = desc.bind_group_layouts.iter().map(|bgl| bgl.entries.len());
        let room = entries.sum::<usize>() + 2;
        let mut ranges = Vec::with_capacity(room);

        let range = |ty, register| Direct3D12::D3D12_DESCRIPTOR_RANGE {
            RangeType: ty,
            NumDescriptors: 1,
            BaseShaderRegister: register,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: Direct3D12::D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
        };
        let table = |ranges: &[Direct3D12::D3D12_DESCRIPTOR_RANGE], visibility| {
            Direct3D12::D3D12_ROOT_PARAMETER {
                ParameterType: Direct3D12::D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: Direct3D12::D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: Direct3D12::D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: visibility,
            }
        };

        let mut bind_group_infos = ArrayVec::new();
        for (group, bgl) in desc.bind_group_layouts.iter().enumerate() {
            let group = group as u32;
            let resource = |entry: &wgt::BindGroupLayoutEntry| naga::ResourceBinding {
                group,
                binding: entry.binding,
            };

            let base_root_index = parameters.len() as super::RootIndex;
            let range_base = ranges.len();
            let mut visibility = wgt::ShaderStages::empty();

            for entry in bgl.entries.iter().filter(|entry| !is_dynamic(entry)) {
                let (ty, target) = match entry.ty {
                    wgt::BindingType::Buffer {
                        ty: wgt::BufferBindingType::Uniform,
                        ..
                    } => (Direct3D12::D3D12_DESCRIPTOR_RANGE_TYPE_CBV, &mut bind_cbv),
                    wgt::BindingType::Texture { .. } => {
                        (Direct3D12::D3D12_DESCRIPTOR_RANGE_TYPE_SRV, &mut bind_srv)
                    }
                    wgt::BindingType::Sampler(_) => continue,
                    _ => unasked(),
                };
                binding_map.insert(resource(entry), *target);
                ranges.push(range(ty, target.register));
                target.register += 1;
                visibility |= entry.visibility;
            }

            if let Some(entry) = bgl.entries.iter().find(|entry| is_sampler(entry)) {
                binding_map.insert(
                    resource(entry),
                    hlsl::BindTarget {
                        // Naga does not use the space field for samplers
                        space: 255,
                        ..Default::default()
                    },
                );
                sampler_buffer_binding_map.insert(hlsl::SamplerIndexBufferKey { group }, bind_srv);
                ranges.push(range(
                    Direct3D12::D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                    bind_srv.register,
                ));
                bind_srv.register += 1;
                visibility = wgt::ShaderStages::all();
            }

            let has_table = ranges.len() > range_base;
            if has_table {
                parameters.push(table(
                    &ranges[range_base..],
                    conv::map_visibility(visibility),
                ));
            }

            let dynamic = || bgl.entries.iter().filter(|entry| is_dynamic(entry));
            let visibility = dynamic().map(|entry| entry.visibility).collect();
            for entry in dynamic() {
                binding_map.insert(
                    resource(entry),
                    hlsl::BindTarget {
                        restrict_indexing: true,
                        ..bind_cbv
                    },
                );
                parameters.push(Direct3D12::D3D12_ROOT_PARAMETER {
                    ParameterType: Direct3D12::D3D12_ROOT_PARAMETER_TYPE_CBV,
                    Anonymous: Direct3D12::D3D12_ROOT_PARAMETER_0 {
                        Descriptor: Direct3D12::D3D12_ROOT_DESCRIPTOR {
                            ShaderRegister: bind_cbv.register,
                            RegisterSpace: 0,
                        },
                    },
                    ShaderVisibility: conv::map_visibility(visibility),
                });
                bind_cbv.register += 1;
            }

            bind_group_infos.push(super::BindGroupInfo {
                base_root_index,
                has_table,
            });
        }

        let sampler_heap_target = hlsl::SamplerHeapBindTargets {
            standard_samplers: hlsl::BindTarget::default(),
            comparison_samplers: hlsl::BindTarget {
                register: 2048,
                ..Default::default()
            },
        };

        let mut sampler_heap_root_index = None;
        if !sampler_buffer_binding_map.is_empty() {
            // We bind two sampler ranges pointing to the same descriptor heap, using two different register ranges.
            //
            // We bind them as normal samplers in registers 0-2047 and comparison samplers in registers 2048-4095.
            // Tier 2 hardware guarantees that the type of sampler only needs to match if the sampler is actually
            // accessed in the shader. As such, we can bind the same array of samplers to both registers.
            //
            // We do this because HLSL does not allow you to alias registers at all.
            let range_base = ranges.len();
            for register in [0, 2048] {
                ranges.push(Direct3D12::D3D12_DESCRIPTOR_RANGE {
                    RangeType: Direct3D12::D3D12_DESCRIPTOR_RANGE_TYPE_SAMPLER,
                    NumDescriptors: 2048,
                    BaseShaderRegister: register,
                    RegisterSpace: 0,
                    OffsetInDescriptorsFromTableStart: 0,
                });
            }
            sampler_heap_root_index = Some(parameters.len() as super::RootIndex);
            parameters.push(table(
                &ranges[range_base..],
                Direct3D12::D3D12_SHADER_VISIBILITY_ALL,
            ));
        }

        // Ensure that we didn't reallocate!
        assert!(ranges.len() <= room);

        let special_constants_root_index = parameters.len() as super::RootIndex;
        parameters.push(Direct3D12::D3D12_ROOT_PARAMETER {
            ParameterType: Direct3D12::D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: Direct3D12::D3D12_ROOT_PARAMETER_0 {
                Constants: Direct3D12::D3D12_ROOT_CONSTANTS {
                    ShaderRegister: bind_cbv.register,
                    RegisterSpace: 0,
                    Num32BitValues: 3, // 0 = first_vertex, 1 = first_instance, 2 = other
                },
            },
            ShaderVisibility: Direct3D12::D3D12_SHADER_VISIBILITY_ALL,
        });

        let blob = self.shared.library.serialize_root_signature(&parameters)?;

        let raw = unsafe {
            self.shared
                .raw
                .CreateRootSignature::<Direct3D12::ID3D12RootSignature>(0, blob.as_slice())
        }
        .into_device_result("Root signature creation")?;

        Ok(super::PipelineLayout {
            shared: super::PipelineLayoutShared {
                signature: Some(raw),
                total_root_elements: parameters.len() as super::RootIndex,
                special_constants_root_index,
                sampler_heap_root_index,
            },
            bind_group_infos,
            naga_options: hlsl::Options {
                shader_model: hlsl::ShaderModel::V5_1,
                binding_map,
                fake_missing_bindings: false,
                special_constants_binding: Some(bind_cbv),
                push_constants_target: None,
                dynamic_storage_buffer_offsets_targets: Default::default(),
                zero_initialize_workgroup_memory: true,
                restrict_indexing: true,
                sampler_heap_target,
                sampler_buffer_binding_map,
                external_texture_binding_map: Default::default(),
                force_loop_bounding: true,
            },
        })
    }

    unsafe fn destroy_pipeline_layout(&self, _pipeline_layout: super::PipelineLayout) {}

    unsafe fn create_bind_group(
        &self,
        desc: &crate::BindGroupDescriptor<
            super::BindGroupLayout,
            super::Buffer,
            super::Sampler,
            super::TextureView,
            super::Unasked,
        >,
    ) -> Result<super::BindGroup, crate::DeviceError> {
        let device = &self.shared.raw;
        let mut dynamic_buffers = Vec::new();
        let mut sampler = None;

        // Each view is written in the layout's own heap, or is already in one
        // of the pools, and `stage` says where.
        let heap = desc.layout.cpu_heap_views.as_ref();
        let mut stage = heap.map(|heap| heap.stage.lock());
        if let Some(stage) = &mut stage {
            stage.clear();
        }
        let mut put = |view: &dyn Fn(Direct3D12::D3D12_CPU_DESCRIPTOR_HANDLE) -> _| {
            if let (Some(heap), Some(stage)) = (heap, &mut stage) {
                let view = view(heap.at(stage.len() as u32));
                stage.push(view);
            }
        };

        for entry in desc.entries {
            let layout = desc
                .layout
                .entries
                .iter()
                .find(|layout_entry| layout_entry.binding == entry.binding)
                .expect("internal error: no layout entry found with binding slot");
            let index = entry.resource_index as usize;

            match layout.ty {
                wgt::BindingType::Buffer { .. } if is_dynamic(layout) => {
                    dynamic_buffers.push(desc.buffers[index].resolve_address());
                }
                wgt::BindingType::Buffer { .. } => {
                    let data = &desc.buffers[index];
                    let raw_desc = Direct3D12::D3D12_CONSTANT_BUFFER_VIEW_DESC {
                        BufferLocation: data.resolve_address(),
                        SizeInBytes: (data.resolve_size() as u32).next_multiple_of(
                            Direct3D12::D3D12_CONSTANT_BUFFER_DATA_PLACEMENT_ALIGNMENT,
                        ),
                    };
                    put(&|view| {
                        unsafe { device.CreateConstantBufferView(Some(&raw_desc), view) };
                        view
                    });
                }
                wgt::BindingType::Texture { .. } => {
                    let handle = desc.textures[index].view.handle_srv.unwrap();
                    put(&|_| handle.raw);
                }
                wgt::BindingType::Sampler { .. } => sampler = Some(desc.samplers[index].place),
                _ => unasked(),
            }
        }

        if let Some(place) = sampler {
            put(&|view| {
                self.shared
                    .sampler_heap
                    .create_place_view(device, place, view);
                view
            });
        }

        let handle_views = stage
            .map(|stage| unsafe {
                descriptor::upload(
                    device,
                    &stage,
                    &self.shared.heap_views,
                    &desc.layout.copy_counts,
                )
            })
            .transpose()?;

        Ok(super::BindGroup {
            handle_views,
            dynamic_buffers,
        })
    }

    unsafe fn destroy_bind_group(&self, group: super::BindGroup) {
        if let Some(dual) = group.handle_views {
            self.shared.heap_views.free_slice(dual);
        }
    }

    unsafe fn create_shader_module(
        &self,
        _desc: &crate::ShaderModuleDescriptor,
        shader: crate::ShaderInput,
    ) -> Result<super::ShaderModule, crate::ShaderError> {
        match shader {
            crate::ShaderInput::Naga(source) => Ok(super::ShaderModule { source }),
            _ => unasked(),
        }
    }

    unsafe fn destroy_shader_module(&self, _module: super::ShaderModule) {}

    unsafe fn create_render_pipeline(
        &self,
        desc: &crate::RenderPipelineDescriptor<
            super::PipelineLayout,
            super::ShaderModule,
            super::Unasked,
        >,
    ) -> Result<super::RenderPipeline, crate::PipelineError> {
        let crate::VertexProcessor::Standard {
            vertex_buffers,
            vertex_stage,
        } = &desc.vertex_processor
        else {
            unasked()
        };

        let (topology_class, topology) = conv::map_topology(desc.primitive.topology);

        let mut rtv_formats = [Dxgi::Common::DXGI_FORMAT_UNKNOWN;
            Direct3D12::D3D12_SIMULTANEOUS_RENDER_TARGET_COUNT as usize];
        for (rtv_format, ct) in rtv_formats
            .iter_mut()
            .zip(desc.color_targets.iter().flatten())
        {
            *rtv_format = conv::map_texture_format(ct.format);
        }

        let fragment_stage = desc.fragment_stage.as_ref();
        let blob_fs = fragment_stage
            .map(|stage| self.load_shader(stage, desc.layout, naga::ShaderStage::Fragment, None))
            .transpose()?;
        let blob_vs = self.load_shader(
            vertex_stage,
            desc.layout,
            naga::ShaderStage::Vertex,
            fragment_stage,
        )?;

        let mut vertex_strides = [None; crate::MAX_VERTEX_BUFFERS];
        let mut input_element_descs = Vec::new();
        for (i, (stride, vbuf)) in vertex_strides
            .iter_mut()
            .zip(vertex_buffers.iter())
            .enumerate()
        {
            *stride = Some(vbuf.array_stride as u32);
            let (slot_class, step_rate) = match vbuf.step_mode {
                wgt::VertexStepMode::Vertex => {
                    (Direct3D12::D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, 0)
                }
                wgt::VertexStepMode::Instance => {
                    (Direct3D12::D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA, 1)
                }
            };
            for attribute in vbuf.attributes {
                input_element_descs.push(Direct3D12::D3D12_INPUT_ELEMENT_DESC {
                    SemanticName: NAGA_LOCATION_SEMANTIC,
                    SemanticIndex: attribute.shader_location,
                    Format: conv::map_vertex_format(attribute.format),
                    InputSlot: i as u32,
                    AlignedByteOffset: attribute.offset as u32,
                    InputSlotClass: slot_class,
                    InstanceDataStepRate: step_rate,
                });
            }
        }

        let raw_desc = Direct3D12::D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: unsafe {
                borrow_optional_interface_temporarily(&desc.layout.shared.signature)
            },
            VS: blob_vs.create_native_shader(),
            PS: blob_fs
                .as_ref()
                .map(super::CompiledShader::create_native_shader)
                .unwrap_or_default(),
            BlendState: Direct3D12::D3D12_BLEND_DESC {
                AlphaToCoverageEnable: false.into(),
                IndependentBlendEnable: true.into(),
                RenderTarget: conv::map_render_targets(desc.color_targets),
            },
            SampleMask: desc.multisample.mask as u32,
            RasterizerState: Direct3D12::D3D12_RASTERIZER_DESC {
                FillMode: Direct3D12::D3D12_FILL_MODE_SOLID,
                CullMode: Direct3D12::D3D12_CULL_MODE_NONE,
                DepthClipEnable: true.into(),
                MultisampleEnable: (desc.multisample.count > 1).into(),
                ..Default::default()
            },
            InputLayout: Direct3D12::D3D12_INPUT_LAYOUT_DESC {
                pInputElementDescs: if input_element_descs.is_empty() {
                    ptr::null()
                } else {
                    input_element_descs.as_ptr()
                },
                NumElements: input_element_descs.len() as u32,
            },
            PrimitiveTopologyType: topology_class,
            NumRenderTargets: desc.color_targets.len() as u32,
            RTVFormats: rtv_formats,
            SampleDesc: Dxgi::Common::DXGI_SAMPLE_DESC {
                Count: desc.multisample.count,
                Quality: 0,
            },
            ..Default::default()
        };

        let raw: Direct3D12::ID3D12PipelineState =
            unsafe { self.shared.raw.CreateGraphicsPipelineState(&raw_desc) }.map_err(|err| {
                crate::PipelineError::Linkage(wgt::ShaderStages::VERTEX_FRAGMENT, err.to_string())
            })?;

        Ok(super::RenderPipeline {
            raw,
            layout: desc.layout.shared.clone(),
            topology,
            vertex_strides,
        })
    }

    unsafe fn destroy_render_pipeline(&self, _pipeline: super::RenderPipeline) {}

    unsafe fn create_fence(&self) -> Result<super::Fence, crate::DeviceError> {
        let raw = unsafe {
            self.shared
                .raw
                .CreateFence(0, Direct3D12::D3D12_FENCE_FLAG_NONE)
        }
        .into_device_result("Fence creation")?;

        Ok(super::Fence { raw })
    }

    unsafe fn destroy_fence(&self, _fence: super::Fence) {}

    unsafe fn get_fence_value(
        &self,
        fence: &super::Fence,
    ) -> Result<crate::FenceValue, crate::DeviceError> {
        Ok(unsafe { fence.raw.GetCompletedValue() })
    }

    unsafe fn wait(
        &self,
        fence: &super::Fence,
        value: crate::FenceValue,
        timeout: Option<Duration>,
    ) -> Result<bool, crate::DeviceError> {
        // We first check if the fence has already reached the value we're waiting for.
        if unsafe { fence.raw.GetCompletedValue() } >= value {
            return Ok(true);
        }

        // Nothing but this fence reaching this value sets the event.
        let event = Event::create()?;
        unsafe { fence.raw.SetEventOnCompletion(value, event.0) }
            .into_device_result("Set event")?;

        let milliseconds = timeout.map_or(Threading::INFINITE, |timeout| {
            u32::try_from(timeout.as_millis()).unwrap_or(Threading::INFINITE)
        });

        match unsafe { Threading::WaitForSingleObject(event.0, milliseconds) } {
            Foundation::WAIT_OBJECT_0 => Ok(true),
            Foundation::WAIT_TIMEOUT => Ok(false),
            other => {
                log::error!("Unexpected wait status: {other:?}");
                Err(crate::DeviceError::Lost)
            }
        }
    }
}
