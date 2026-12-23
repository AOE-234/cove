use alloc::string::String;
use std::{ffi::OsString, os::windows::ffi::OsStringExt};

use windows::Win32::Graphics::{Direct3D::*, Direct3D12::*, Dxgi::Common::*};

use crate::dynamic::unasked;

/// What a card is called.
pub fn map_adapter_name(name: &[u16; 128]) -> String {
    let len = name.iter().take_while(|&&c| c != 0).count();
    let name = OsString::from_wide(&name[..len]);
    name.to_string_lossy().into_owned()
}

pub fn map_texture_format(format: wgt::TextureFormat) -> DXGI_FORMAT {
    use wgt::TextureFormat as Tf;
    match format {
        Tf::R8Unorm => DXGI_FORMAT_R8_UNORM,
        Tf::Rgba8Unorm => DXGI_FORMAT_R8G8B8A8_UNORM,
        Tf::Rgba8UnormSrgb => DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
        Tf::Bgra8Unorm => DXGI_FORMAT_B8G8R8A8_UNORM,
        _ => unasked(),
    }
}

pub fn map_index_format(format: wgt::IndexFormat) -> DXGI_FORMAT {
    match format {
        wgt::IndexFormat::Uint16 => DXGI_FORMAT_R16_UINT,
        wgt::IndexFormat::Uint32 => DXGI_FORMAT_R32_UINT,
    }
}

pub fn map_vertex_format(format: wgt::VertexFormat) -> DXGI_FORMAT {
    use wgt::VertexFormat as Vf;
    match format {
        Vf::Uint32 => DXGI_FORMAT_R32_UINT,
        Vf::Uint32x4 => DXGI_FORMAT_R32G32B32A32_UINT,
        Vf::Sint32 => DXGI_FORMAT_R32_SINT,
        Vf::Sint32x2 => DXGI_FORMAT_R32G32_SINT,
        Vf::Float32 => DXGI_FORMAT_R32_FLOAT,
        Vf::Float32x2 => DXGI_FORMAT_R32G32_FLOAT,
        Vf::Float32x4 => DXGI_FORMAT_R32G32B32A32_FLOAT,
        _ => unasked(),
    }
}

pub fn map_buffer_descriptor(size: wgt::BufferAddress) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Alignment: 0,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_UNKNOWN,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_NONE,
    }
}

pub fn map_address_mode(mode: wgt::AddressMode) -> D3D12_TEXTURE_ADDRESS_MODE {
    match mode {
        wgt::AddressMode::ClampToEdge => D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        _ => unasked(),
    }
}

pub fn map_filter_mode(mode: wgt::FilterMode) -> D3D12_FILTER_TYPE {
    match mode {
        wgt::FilterMode::Nearest => D3D12_FILTER_TYPE_POINT,
        wgt::FilterMode::Linear => D3D12_FILTER_TYPE_LINEAR,
    }
}

pub fn map_visibility(visibility: wgt::ShaderStages) -> D3D12_SHADER_VISIBILITY {
    match visibility {
        wgt::ShaderStages::VERTEX => D3D12_SHADER_VISIBILITY_VERTEX,
        wgt::ShaderStages::FRAGMENT => D3D12_SHADER_VISIBILITY_PIXEL,
        _ => D3D12_SHADER_VISIBILITY_ALL,
    }
}

pub fn map_buffer_usage_to_state(usage: wgt::BufferUses) -> D3D12_RESOURCE_STATES {
    use wgt::BufferUses as Bu;
    let mut state = D3D12_RESOURCE_STATE_COMMON;

    if usage.intersects(Bu::COPY_SRC) {
        state |= D3D12_RESOURCE_STATE_COPY_SOURCE;
    }
    if usage.intersects(Bu::COPY_DST) {
        state |= D3D12_RESOURCE_STATE_COPY_DEST;
    }
    if usage.intersects(Bu::INDEX) {
        state |= D3D12_RESOURCE_STATE_INDEX_BUFFER;
    }
    if usage.intersects(Bu::VERTEX | Bu::UNIFORM) {
        state |= D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER;
    }
    state
}

pub fn map_texture_usage_to_state(usage: wgt::TextureUses) -> D3D12_RESOURCE_STATES {
    use wgt::TextureUses as Tu;
    let mut state = D3D12_RESOURCE_STATE_COMMON;
    //Note: `RESOLVE_SOURCE` and `RESOLVE_DEST` are not used here
    //Note: `UNINITIALIZED` and `PRESENT` are the same as `COMMON`

    if usage.intersects(Tu::COPY_SRC) {
        state |= D3D12_RESOURCE_STATE_COPY_SOURCE;
    }
    if usage.intersects(Tu::COPY_DST) {
        state |= D3D12_RESOURCE_STATE_COPY_DEST;
    }
    if usage.intersects(Tu::RESOURCE) {
        state |= D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE
            | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    }
    if usage.intersects(Tu::COLOR_TARGET) {
        state |= D3D12_RESOURCE_STATE_RENDER_TARGET;
    }
    state
}

pub fn map_topology(
    topology: wgt::PrimitiveTopology,
) -> (D3D12_PRIMITIVE_TOPOLOGY_TYPE, D3D_PRIMITIVE_TOPOLOGY) {
    match topology {
        wgt::PrimitiveTopology::TriangleList => (
            D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
        ),
        wgt::PrimitiveTopology::TriangleStrip => (
            D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
        ),
        _ => unasked(),
    }
}

fn map_blend_component(
    component: &wgt::BlendComponent,
) -> (D3D12_BLEND_OP, D3D12_BLEND, D3D12_BLEND) {
    fn map_factor(factor: wgt::BlendFactor) -> D3D12_BLEND {
        match factor {
            wgt::BlendFactor::One => D3D12_BLEND_ONE,
            wgt::BlendFactor::SrcAlpha => D3D12_BLEND_SRC_ALPHA,
            wgt::BlendFactor::OneMinusSrcAlpha => D3D12_BLEND_INV_SRC_ALPHA,
            _ => unasked(),
        }
    }

    let operation = match component.operation {
        wgt::BlendOperation::Add => D3D12_BLEND_OP_ADD,
        _ => unasked(),
    };
    (
        operation,
        map_factor(component.src_factor),
        map_factor(component.dst_factor),
    )
}

pub fn map_render_targets(
    color_targets: &[Option<wgt::ColorTargetState>],
) -> [D3D12_RENDER_TARGET_BLEND_DESC; D3D12_SIMULTANEOUS_RENDER_TARGET_COUNT as usize] {
    let unused = D3D12_RENDER_TARGET_BLEND_DESC {
        BlendEnable: false.into(),
        LogicOpEnable: false.into(),
        SrcBlend: D3D12_BLEND_ZERO,
        DestBlend: D3D12_BLEND_ZERO,
        BlendOp: D3D12_BLEND_OP_ADD,
        SrcBlendAlpha: D3D12_BLEND_ZERO,
        DestBlendAlpha: D3D12_BLEND_ZERO,
        BlendOpAlpha: D3D12_BLEND_OP_ADD,
        LogicOp: D3D12_LOGIC_OP_CLEAR,
        RenderTargetWriteMask: 0,
    };
    let mut raw_targets = [unused; D3D12_SIMULTANEOUS_RENDER_TARGET_COUNT as usize];

    for (raw, ct) in raw_targets.iter_mut().zip(color_targets.iter().flatten()) {
        raw.RenderTargetWriteMask = ct.write_mask.bits() as u8;
        if let Some(ref blend) = ct.blend {
            raw.BlendEnable = true.into();
            (raw.BlendOp, raw.SrcBlend, raw.DestBlend) = map_blend_component(&blend.color);
            (raw.BlendOpAlpha, raw.SrcBlendAlpha, raw.DestBlendAlpha) =
                map_blend_component(&blend.alpha);
        }
    }

    raw_targets
}
