use windows::Win32::Graphics::Direct3D12::*;

use super::conv;
use crate::dynamic::unasked;

/// Which layers of a texture a view shows: all there are, or the one picture
/// of a texture that is not a pile of them.
enum Shown {
    Whole,
    Layers { first: u32, count: u32 },
}

fn shown(desc: &crate::TextureViewDescriptor) -> Shown {
    let first = desc.range.base_array_layer;
    match desc.dimension {
        wgt::TextureViewDimension::D2 if first == 0 => Shown::Whole,
        wgt::TextureViewDimension::D2 | wgt::TextureViewDimension::D2Array => Shown::Layers {
            first,
            count: desc.range.array_layer_count.unwrap_or(!0),
        },
        _ => unasked(),
    }
}

/// How a shader sees a texture.
pub(super) fn to_srv(desc: &crate::TextureViewDescriptor) -> D3D12_SHADER_RESOURCE_VIEW_DESC {
    let (dimension, view) = match shown(desc) {
        Shown::Whole => (
            D3D12_SRV_DIMENSION_TEXTURE2D,
            D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                    PlaneSlice: 0,
                    ResourceMinLODClamp: 0.0,
                },
            },
        ),
        Shown::Layers { first, count } => (
            D3D12_SRV_DIMENSION_TEXTURE2DARRAY,
            D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2DArray: D3D12_TEX2D_ARRAY_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                    FirstArraySlice: first,
                    ArraySize: count,
                    PlaneSlice: 0,
                    ResourceMinLODClamp: 0.0,
                },
            },
        ),
    };

    D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: conv::map_texture_format(desc.format),
        ViewDimension: dimension,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: view,
    }
}

/// How a texture is drawn on.
pub(super) fn to_rtv(
    desc: &crate::TextureViewDescriptor,
    multisampled: bool,
) -> D3D12_RENDER_TARGET_VIEW_DESC {
    let (dimension, view) = match shown(desc) {
        Shown::Whole if multisampled => (
            D3D12_RTV_DIMENSION_TEXTURE2DMS,
            D3D12_RENDER_TARGET_VIEW_DESC_0::default(),
        ),
        Shown::Whole => (
            D3D12_RTV_DIMENSION_TEXTURE2D,
            D3D12_RENDER_TARGET_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_RTV {
                    MipSlice: 0,
                    PlaneSlice: 0,
                },
            },
        ),
        Shown::Layers { first, count } => (
            D3D12_RTV_DIMENSION_TEXTURE2DARRAY,
            D3D12_RENDER_TARGET_VIEW_DESC_0 {
                Texture2DArray: D3D12_TEX2D_ARRAY_RTV {
                    MipSlice: 0,
                    FirstArraySlice: first,
                    ArraySize: count,
                    PlaneSlice: 0,
                },
            },
        ),
    };

    D3D12_RENDER_TARGET_VIEW_DESC {
        Format: conv::map_texture_format(desc.format),
        ViewDimension: dimension,
        Anonymous: view,
    }
}
