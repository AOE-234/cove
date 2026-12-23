use crate::core::{Rectangle, Size};

use std::sync::{Arc, Mutex};

/// The pictures kept for the next frame; a window rarely needs more sizes.
const KEPT: usize = 4;

/// The points of each pixel that a shape covers or not.
pub const SAMPLES: u32 = 4;

#[derive(Debug, Clone)]
pub struct Pipeline {
    format: wgpu::TextureFormat,
    raw: wgpu::RenderPipeline,
    constants: wgpu::BindGroup,
    texture_layout: wgpu::BindGroupLayout,
    /// Used last, first.
    targets: Arc<Mutex<Vec<Targets>>>,
}

impl Pipeline {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Pipeline {
        let sampler =
            device.create_sampler(&wgpu::SamplerDescriptor::default());

        let constant_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("iced_wgpu::triangle:msaa uniforms layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(
                        wgpu::SamplerBindingType::NonFiltering,
                    ),
                    count: None,
                }],
            });

        let constants = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("iced_wgpu::triangle::msaa uniforms bind group"),
            layout: &constant_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Sampler(&sampler),
            }],
        });

        let texture_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("iced_wgpu::triangle::msaa texture layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float {
                            filterable: false,
                        },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }],
            });

        let layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("iced_wgpu::triangle::msaa pipeline layout"),
                push_constant_ranges: &[],
                bind_group_layouts: &[&constant_layout, &texture_layout],
            });

        let shader =
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("iced_wgpu triangle blit_shader"),
                source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(
                    include_str!("../shader/blit.wgsl"),
                )),
            });

        let pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("iced_wgpu::triangle::msaa pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options:
                        wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(
                            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
                        ),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options:
                        wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Cw,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: 1,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview: None,
                cache: None,
            });

        Self {
            format,
            raw: pipeline,
            constants,
            texture_layout,
            targets: Arc::default(),
        }
    }

    /// Somewhere to draw shapes that cover `region` of the window. Clearing,
    /// smoothing and copying it costs by its size, on a graphics card without
    /// memory of its own above all, so it is little larger than they are.
    pub fn targets(&self, device: &wgpu::Device, region: Size<u32>) -> Targets {
        let mut kept = self.targets.lock().expect("Lock MSAA targets");

        let area =
            |size: Size<u32>| u64::from(size.width) * u64::from(size.height);
        let size = Size::new(roomy(region.width), roomy(region.height));
        let found = kept.iter().position(|targets| {
            region.width <= targets.size.width
                && region.height <= targets.size.height
                && area(targets.size) <= 2 * area(size)
        });

        let targets = match found {
            Some(index) => kept.remove(index),
            None => {
                kept.truncate(KEPT - 1);

                let most = device.limits().max_texture_dimension_2d;

                Targets::new(
                    device,
                    self.format,
                    &self.texture_layout,
                    Size::new(size.width.min(most), size.height.min(most)),
                )
            }
        };

        kept.insert(0, targets.clone());
        targets
    }

    /// Lays the shapes drawn on `targets` over `region` of `window`.
    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        window: &wgpu::TextureView,
        targets: &Targets,
        region: Rectangle<u32>,
    ) {
        let mut render_pass =
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("iced_wgpu::triangle::msaa render pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: window,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

        render_pass.set_viewport(
            region.x as f32,
            region.y as f32,
            targets.size.width as f32,
            targets.size.height as f32,
            0.0,
            1.0,
        );
        render_pass.set_scissor_rect(
            region.x,
            region.y,
            region.width,
            region.height,
        );
        render_pass.set_pipeline(&self.raw);
        render_pass.set_bind_group(0, &self.constants, &[]);
        render_pass.set_bind_group(1, &targets.bind_group, &[]);
        render_pass.draw(0..6, 0..1);
    }
}

pub fn render_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    targets: &Targets,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("iced_wgpu.triangle.render_pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &targets.attachment,
            depth_slice: None,
            resolve_target: Some(&targets.resolve),
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Discard,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    })
}

/// `length` with some room, so that shapes that grow or move a little keep
/// using the same picture.
fn roomy(length: u32) -> u32 {
    length.next_multiple_of((length.next_power_of_two() / 4).max(64))
}

#[derive(Debug, Clone)]
pub struct Targets {
    attachment: wgpu::TextureView,
    resolve: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    size: Size<u32>,
}

impl Targets {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        texture_layout: &wgpu::BindGroupLayout,
        size: Size<u32>,
    ) -> Targets {
        let extent = wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        };

        let attachment = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("iced_wgpu::triangle::msaa attachment"),
            size: extent,
            mip_level_count: 1,
            sample_count: SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });

        let resolve = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("iced_wgpu::triangle::msaa resolve target"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });

        let attachment =
            attachment.create_view(&wgpu::TextureViewDescriptor::default());

        let resolve =
            resolve.create_view(&wgpu::TextureViewDescriptor::default());

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("iced_wgpu::triangle::msaa texture bind group"),
            layout: texture_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&resolve),
            }],
        });

        Targets {
            attachment,
            resolve,
            bind_group,
            size,
        }
    }
}
