use core::{mem, ops::Range};

use windows::Win32::{Foundation, Graphics::Direct3D12};

use super::{borrow_interface_temporarily, conv, result::HResult as _};
use crate::CommandEncoder as _;

/// The part of a texture of one layer that `size` reaches from `origin`.
fn make_box(origin: &wgt::Origin3d, size: &crate::CopyExtent) -> Direct3D12::D3D12_BOX {
    Direct3D12::D3D12_BOX {
        left: origin.x,
        top: origin.y,
        right: origin.x + size.width,
        bottom: origin.y + size.height,
        front: 0,
        back: 1,
    }
}

/// One layer of a texture, to copy from or to.
fn layer_of(
    texture: &super::Texture,
    base: &crate::TextureCopyBase,
) -> Direct3D12::D3D12_TEXTURE_COPY_LOCATION {
    Direct3D12::D3D12_TEXTURE_COPY_LOCATION {
        pResource: unsafe { borrow_interface_temporarily(&texture.resource) },
        Type: Direct3D12::D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: Direct3D12::D3D12_TEXTURE_COPY_LOCATION_0 {
            SubresourceIndex: base.array_layer,
        },
    }
}

/// The same picture in a buffer, a row after another.
fn rows_of(
    buffer: &super::Buffer,
    format: wgt::TextureFormat,
    copy: &crate::BufferTextureCopy,
) -> Direct3D12::D3D12_TEXTURE_COPY_LOCATION {
    // What Direct3D 12 asks of every card. The callers start there: iced_wgpu's
    // atlas, and all else at the beginning of a buffer.
    debug_assert_eq!(
        copy.buffer_layout.offset % Direct3D12::D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT as u64,
        0
    );

    let bytes_per_row = copy.buffer_layout.bytes_per_row.unwrap_or_else(|| {
        // this may happen for single-line updates
        copy.size.width * format.block_copy_size(None).unwrap()
    });

    Direct3D12::D3D12_TEXTURE_COPY_LOCATION {
        pResource: unsafe { borrow_interface_temporarily(&buffer.resource) },
        Type: Direct3D12::D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: Direct3D12::D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: Direct3D12::D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: copy.buffer_layout.offset,
                Footprint: Direct3D12::D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: conv::map_texture_format(format),
                    Width: copy.size.width,
                    Height: copy.size.height,
                    Depth: 1,
                    RowPitch: bytes_per_row
                        .next_multiple_of(Direct3D12::D3D12_TEXTURE_DATA_PITCH_ALIGNMENT),
                },
            },
        },
    }
}

fn transition(
    resource: &Direct3D12::ID3D12Resource,
    subresource: u32,
    before: Direct3D12::D3D12_RESOURCE_STATES,
    after: Direct3D12::D3D12_RESOURCE_STATES,
) -> Direct3D12::D3D12_RESOURCE_BARRIER {
    Direct3D12::D3D12_RESOURCE_BARRIER {
        Type: Direct3D12::D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: Direct3D12::D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: Direct3D12::D3D12_RESOURCE_BARRIER_0 {
            Transition: mem::ManuallyDrop::new(Direct3D12::D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: unsafe { borrow_interface_temporarily(resource) },
                Subresource: subresource,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

impl Drop for super::CommandEncoder {
    fn drop(&mut self) {
        unsafe { self.discard_encoding() }
    }
}

impl super::CommandEncoder {
    /// What is being written, between `begin_encoding` and `end_encoding`.
    fn list(&self) -> &Direct3D12::ID3D12GraphicsCommandList {
        self.list.as_ref().unwrap()
    }

    fn place_barriers(&self) {
        if !self.barriers.is_empty() {
            unsafe { self.list().ResourceBarrier(&self.barriers) };
        }
    }

    fn prepare_vertex_buffers(&mut self) {
        while self.pass.dirty_vertex_buffers != 0 {
            let index = self.pass.dirty_vertex_buffers.trailing_zeros();
            self.pass.dirty_vertex_buffers ^= 1 << index;
            unsafe {
                self.list().IASetVertexBuffers(
                    index,
                    Some(&self.pass.vertex_buffers[index as usize..][..1]),
                );
            }
        }
    }

    fn prepare_draw(&mut self, first_vertex: i32, first_instance: u32) {
        self.prepare_vertex_buffers();

        let root_index = self.pass.layout.special_constants_root_index as usize;
        let constants = super::RootElement::SpecialConstantBuffer {
            first_vertex,
            first_instance,
        };
        if self.pass.root_elements[root_index] != constants {
            self.pass.dirty_root_elements |= 1 << root_index;
            self.pass.root_elements[root_index] = constants;
        }
        self.update_root_elements();
    }

    // Note: we have to call this lazily before draw calls. Otherwise, D3D complains
    // about the root parameters being incompatible with root signature.
    fn update_root_elements(&mut self) {
        while self.pass.dirty_root_elements != 0 {
            let list = self.list();
            let index = self.pass.dirty_root_elements.trailing_zeros();

            match self.pass.root_elements[index as usize] {
                super::RootElement::Empty => log::error!("Root index {index} is not bound"),
                super::RootElement::SpecialConstantBuffer {
                    first_vertex,
                    first_instance,
                } => unsafe {
                    list.SetGraphicsRoot32BitConstant(index, first_vertex as u32, 0);
                    list.SetGraphicsRoot32BitConstant(index, first_instance, 1);
                },
                super::RootElement::Table(descriptor) => unsafe {
                    list.SetGraphicsRootDescriptorTable(index, descriptor)
                },
                super::RootElement::DynamicUniformBuffer(address) => unsafe {
                    list.SetGraphicsRootConstantBufferView(index, address)
                },
                super::RootElement::SamplerHeap => unsafe {
                    list.SetGraphicsRootDescriptorTable(index, self.shared.sampler_heap.table)
                },
            }

            self.pass.dirty_root_elements ^= 1 << index;
        }
    }

    fn reset_signature(&mut self, layout: &super::PipelineLayoutShared) {
        self.pass.root_elements[layout.special_constants_root_index as usize] =
            super::RootElement::SpecialConstantBuffer {
                first_vertex: 0,
                first_instance: 0,
            };
        if let Some(root_index) = layout.sampler_heap_root_index {
            self.pass.root_elements[root_index as usize] = super::RootElement::SamplerHeap;
        }
        self.pass.layout = layout.clone();
        self.pass.dirty_root_elements = (1 << layout.total_root_elements) - 1;
    }
}

impl crate::CommandEncoder for super::CommandEncoder {
    type A = super::Api;

    unsafe fn begin_encoding(&mut self, _label: crate::Label) -> Result<(), crate::DeviceError> {
        let kept = loop {
            match self.free_lists.pop() {
                Some(list) if unsafe { list.Reset(&self.allocator, None) }.is_err() => {}
                list => break list,
            }
        };

        self.list = Some(match kept {
            Some(list) => list,
            None => unsafe {
                self.shared.raw.CreateCommandList(
                    0,
                    Direct3D12::D3D12_COMMAND_LIST_TYPE_DIRECT,
                    &self.allocator,
                    None,
                )
            }
            .into_device_result("Create command list")?,
        });
        self.pass.clear();
        Ok(())
    }

    unsafe fn discard_encoding(&mut self) {
        if let Some(list) = self.list.take() {
            if unsafe { list.Close() }.is_ok() {
                self.free_lists.push(list);
            }
        }
    }

    unsafe fn end_encoding(&mut self) -> Result<super::CommandBuffer, crate::DeviceError> {
        let raw = self.list.take().unwrap();
        unsafe { raw.Close() }.into_device_result("GraphicsCommandList::close")?;
        Ok(super::CommandBuffer { raw })
    }

    unsafe fn reset_all<I: Iterator<Item = super::CommandBuffer>>(&mut self, command_buffers: I) {
        self.free_lists
            .extend(command_buffers.map(|cmd_buf| cmd_buf.raw));
        if let Err(e) = unsafe { self.allocator.Reset() } {
            log::error!("ID3D12CommandAllocator::Reset() failed with {e}");
        }
    }

    unsafe fn transition_buffers<'a, T>(&mut self, barriers: T)
    where
        T: Iterator<Item = crate::BufferBarrier<'a, super::Buffer>>,
    {
        self.barriers.clear();

        for barrier in barriers {
            let s0 = conv::map_buffer_usage_to_state(barrier.usage.from);
            let s1 = conv::map_buffer_usage_to_state(barrier.usage.to);
            if s0 != s1 {
                self.barriers.push(transition(
                    &barrier.buffer.resource,
                    Direct3D12::D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    s0,
                    s1,
                ));
            }
        }

        self.place_barriers();
    }

    unsafe fn transition_textures<'a, T>(&mut self, barriers: T)
    where
        T: Iterator<Item = crate::TextureBarrier<'a, super::Texture>>,
    {
        self.barriers.clear();

        for barrier in barriers {
            let s0 = conv::map_texture_usage_to_state(barrier.usage.from);
            let s1 = conv::map_texture_usage_to_state(barrier.usage.to);
            if s0 == s1 {
                continue;
            }

            let texture = barrier.texture;
            let layers = barrier.range.layer_range(texture.layers);
            if layers == (0..texture.layers) {
                // Only one barrier if it affects the whole image.
                self.barriers.push(transition(
                    &texture.resource,
                    Direct3D12::D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    s0,
                    s1,
                ));
            } else {
                self.barriers
                    .extend(layers.map(|layer| transition(&texture.resource, layer, s0, s1)));
            }
        }

        self.place_barriers();
    }

    unsafe fn clear_buffer(&mut self, buffer: &super::Buffer, range: crate::MemoryRange) {
        let mut offset = range.start;
        while offset < range.end {
            let size = super::ZERO_BUFFER_SIZE.min(range.end - offset);
            unsafe {
                self.list().CopyBufferRegion(
                    &buffer.resource,
                    offset,
                    &self.shared.zero_buffer,
                    0,
                    size,
                )
            };
            offset += size;
        }
    }

    unsafe fn copy_buffer_to_buffer<T>(
        &mut self,
        src: &super::Buffer,
        dst: &super::Buffer,
        regions: T,
    ) where
        T: Iterator<Item = crate::BufferCopy>,
    {
        for r in regions {
            unsafe {
                self.list().CopyBufferRegion(
                    &dst.resource,
                    r.dst_offset,
                    &src.resource,
                    r.src_offset,
                    r.size.get(),
                )
            };
        }
    }

    unsafe fn copy_texture_to_texture<T>(
        &mut self,
        src: &super::Texture,
        _src_usage: wgt::TextureUses,
        dst: &super::Texture,
        regions: T,
    ) where
        T: Iterator<Item = crate::TextureCopy>,
    {
        for r in regions {
            unsafe {
                self.list().CopyTextureRegion(
                    &layer_of(dst, &r.dst_base),
                    r.dst_base.origin.x,
                    r.dst_base.origin.y,
                    0,
                    &layer_of(src, &r.src_base),
                    Some(&make_box(&r.src_base.origin, &r.size)),
                )
            };
        }
    }

    unsafe fn copy_buffer_to_texture<T>(
        &mut self,
        src: &super::Buffer,
        dst: &super::Texture,
        regions: T,
    ) where
        T: Iterator<Item = crate::BufferTextureCopy>,
    {
        for r in regions {
            unsafe {
                self.list().CopyTextureRegion(
                    &layer_of(dst, &r.texture_base),
                    r.texture_base.origin.x,
                    r.texture_base.origin.y,
                    0,
                    &rows_of(src, dst.format, &r),
                    Some(&make_box(&wgt::Origin3d::ZERO, &r.size)),
                )
            };
        }
    }

    unsafe fn copy_texture_to_buffer<T>(
        &mut self,
        src: &super::Texture,
        _src_usage: wgt::TextureUses,
        dst: &super::Buffer,
        regions: T,
    ) where
        T: Iterator<Item = crate::BufferTextureCopy>,
    {
        for r in regions {
            unsafe {
                self.list().CopyTextureRegion(
                    &rows_of(dst, src.format, &r),
                    0,
                    0,
                    0,
                    &layer_of(src, &r.texture_base),
                    Some(&make_box(&r.texture_base.origin, &r.size)),
                )
            };
        }
    }

    // render

    unsafe fn begin_render_pass(
        &mut self,
        desc: &crate::RenderPassDescriptor<super::Unasked, super::TextureView>,
    ) -> Result<(), crate::DeviceError> {
        let targets = || desc.color_attachments.iter().flatten();
        let color_views: arrayvec::ArrayVec<_, { crate::MAX_COLOR_ATTACHMENTS }> = targets()
            .map(|cat| cat.target.view.handle_rtv.unwrap().raw)
            .collect();

        let list = self.list.as_ref().unwrap();
        unsafe {
            list.SetDescriptorHeaps(&[
                Some(self.shared.heap_views.raw.clone()),
                Some(self.shared.sampler_heap.raw.clone()),
            ]);
            list.OMSetRenderTargets(
                color_views.len() as u32,
                Some(color_views.as_ptr()),
                false,
                None,
            );
        }

        for (rtv, cat) in color_views.iter().zip(targets()) {
            if !cat.ops.contains(crate::AttachmentOps::LOAD) {
                let value = [
                    cat.clear_value.r as f32,
                    cat.clear_value.g as f32,
                    cat.clear_value.b as f32,
                    cat.clear_value.a as f32,
                ];
                unsafe { list.ClearRenderTargetView(*rtv, &value, None) };
            }
            if let Some(ref target) = cat.resolve_target {
                self.pass.resolves.push(super::PassResolve {
                    src: (
                        cat.target.view.texture.clone(),
                        cat.target.view.subresource_index,
                    ),
                    dst: (target.view.texture.clone(), target.view.subresource_index),
                    format: target.view.raw_format,
                });
            }
        }

        let raw_vp = Direct3D12::D3D12_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: desc.extent.width as f32,
            Height: desc.extent.height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let raw_rect = Foundation::RECT {
            left: 0,
            top: 0,
            right: desc.extent.width as i32,
            bottom: desc.extent.height as i32,
        };
        unsafe { list.RSSetViewports(&[raw_vp]) };
        unsafe { list.RSSetScissorRects(&[raw_rect]) };

        Ok(())
    }

    unsafe fn end_render_pass(&mut self) {
        use Direct3D12::{
            D3D12_RESOURCE_STATE_RENDER_TARGET as RENDER_TARGET,
            D3D12_RESOURCE_STATE_RESOLVE_DEST as RESOLVE_DEST,
            D3D12_RESOURCE_STATE_RESOLVE_SOURCE as RESOLVE_SOURCE,
        };

        // All the targets are expected to be in `COLOR_TARGET` state,
        // but D3D12 has special source/destination states for the resolves.
        self.barriers.clear();
        for super::PassResolve { src, dst, .. } in &self.pass.resolves {
            self.barriers
                .push(transition(&src.0, src.1, RENDER_TARGET, RESOLVE_SOURCE));
            self.barriers
                .push(transition(&dst.0, dst.1, RENDER_TARGET, RESOLVE_DEST));
        }
        self.place_barriers();

        for super::PassResolve { src, dst, format } in &self.pass.resolves {
            unsafe {
                self.list()
                    .ResolveSubresource(&dst.0, dst.1, &src.0, src.1, *format)
            };
        }

        // Flip all the barriers to reverse, back into `COLOR_TARGET`.
        for barrier in self.barriers.iter_mut() {
            let transition = unsafe { &mut *barrier.Anonymous.Transition };
            mem::swap(&mut transition.StateBefore, &mut transition.StateAfter);
        }
        self.place_barriers();

        self.pass.clear();
    }

    unsafe fn set_bind_group(
        &mut self,
        layout: &super::PipelineLayout,
        index: u32,
        group: &super::BindGroup,
        dynamic_offsets: &[wgt::DynamicOffset],
    ) {
        let info = &layout.bind_group_infos[index as usize];
        let mut root_index = info.base_root_index as usize;

        // Bind CBV/SRV descriptor tables
        if info.has_table {
            self.pass.root_elements[root_index] =
                super::RootElement::Table(group.handle_views.unwrap().gpu);
            root_index += 1;
        }

        // Bind root descriptors for dynamic uniform buffers
        for (&address, &offset) in group.dynamic_buffers.iter().zip(dynamic_offsets) {
            self.pass.root_elements[root_index] =
                super::RootElement::DynamicUniformBuffer(address + offset as u64);
            root_index += 1;
        }

        if self.pass.layout.signature == layout.shared.signature {
            self.pass.dirty_root_elements |= (1 << root_index) - (1 << info.base_root_index);
        } else {
            // D3D12 requires full reset on signature change
            self.reset_signature(&layout.shared);
        };
    }

    unsafe fn set_render_pipeline(&mut self, pipeline: &super::RenderPipeline) {
        if self.pass.layout.signature != pipeline.layout.signature {
            // D3D12 requires full reset on signature change
            unsafe {
                self.list()
                    .SetGraphicsRootSignature(pipeline.layout.signature.as_ref())
            };
            self.reset_signature(&pipeline.layout);
        };

        let list = self.list();
        unsafe { list.SetPipelineState(&pipeline.raw) };
        unsafe { list.IASetPrimitiveTopology(pipeline.topology) };

        for (index, (vb, &stride)) in self
            .pass
            .vertex_buffers
            .iter_mut()
            .zip(pipeline.vertex_strides.iter())
            .enumerate()
        {
            if let Some(stride) = stride {
                if vb.StrideInBytes != stride {
                    vb.StrideInBytes = stride;
                    self.pass.dirty_vertex_buffers |= 1 << index;
                }
            }
        }
    }

    unsafe fn set_index_buffer<'a>(
        &mut self,
        binding: crate::BufferBinding<'a, super::Buffer>,
        format: wgt::IndexFormat,
    ) {
        let ibv = Direct3D12::D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: binding.resolve_address(),
            SizeInBytes: binding.resolve_size().try_into().unwrap(),
            Format: conv::map_index_format(format),
        };

        unsafe { self.list().IASetIndexBuffer(Some(&ibv)) }
    }

    unsafe fn set_vertex_buffer<'a>(
        &mut self,
        index: u32,
        binding: crate::BufferBinding<'a, super::Buffer>,
    ) {
        let vb = &mut self.pass.vertex_buffers[index as usize];
        vb.BufferLocation = binding.resolve_address();
        vb.SizeInBytes = binding.resolve_size().try_into().unwrap();
        self.pass.dirty_vertex_buffers |= 1 << index;
    }

    unsafe fn set_viewport(&mut self, rect: &crate::Rect<f32>, depth_range: Range<f32>) {
        let raw_vp = Direct3D12::D3D12_VIEWPORT {
            TopLeftX: rect.x,
            TopLeftY: rect.y,
            Width: rect.w,
            Height: rect.h,
            MinDepth: depth_range.start,
            MaxDepth: depth_range.end,
        };
        unsafe { self.list().RSSetViewports(&[raw_vp]) }
    }

    unsafe fn set_scissor_rect(&mut self, rect: &crate::Rect<u32>) {
        let raw_rect = Foundation::RECT {
            left: rect.x as i32,
            top: rect.y as i32,
            right: (rect.x + rect.w) as i32,
            bottom: (rect.y + rect.h) as i32,
        };
        unsafe { self.list().RSSetScissorRects(&[raw_rect]) }
    }

    unsafe fn draw(
        &mut self,
        first_vertex: u32,
        vertex_count: u32,
        first_instance: u32,
        instance_count: u32,
    ) {
        self.prepare_draw(first_vertex as i32, first_instance);
        unsafe {
            self.list()
                .DrawInstanced(vertex_count, instance_count, first_vertex, first_instance)
        }
    }

    unsafe fn draw_indexed(
        &mut self,
        first_index: u32,
        index_count: u32,
        base_vertex: i32,
        first_instance: u32,
        instance_count: u32,
    ) {
        self.prepare_draw(base_vertex, first_instance);
        unsafe {
            self.list().DrawIndexedInstanced(
                index_count,
                instance_count,
                first_index,
                base_vertex,
                first_instance,
            )
        }
    }
}
