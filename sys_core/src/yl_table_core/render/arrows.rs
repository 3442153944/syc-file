//! 所有单元格共用一张透明度纹理。上下箭头分层存放，缩小时不会采到另一枚图标。
use wgpu::*;

pub(super) struct Arrows {
    texture: Texture,
    pub bindings: BindGroup,
    pub enabled: [f32; 2],
}

impl Arrows {
    pub fn new(device: &Device, pipeline: &RenderPipeline) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("步进箭头透明度"),
            size: Extent3d {
                width: 32,
                height: 32,
                depth_or_array_layers: 2,
            },
            mip_level_count: 3,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });
        let bindings = device.create_bind_group(&BindGroupDescriptor {
            label: Some("步进箭头采样"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&sampler),
                },
            ],
        });
        Self {
            texture,
            bindings,
            enabled: [0.; 2],
        }
    }
    pub fn upload(&mut self, queue: &Queue, icons: &[Vec<u8>; 2]) {
        for (layer, icon) in icons.iter().enumerate() {
            self.enabled[layer] = if icon.is_empty() { 0. } else { 1. };
            if icon.is_empty() {
                continue;
            }
            // 只在更换图标时构造 32、16、8 三档覆盖率，保留细边缘的部分透明像素。
            let mut pixels = icon.clone();
            for level in 0..3 {
                let n = 32 >> level;
                queue.write_texture(
                    TexelCopyTextureInfo {
                        texture: &self.texture,
                        mip_level: level,
                        origin: Origin3d {
                            x: 0,
                            y: 0,
                            z: layer as u32,
                        },
                        aspect: TextureAspect::All,
                    },
                    &pixels,
                    TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(n),
                        rows_per_image: None,
                    },
                    Extent3d {
                        width: n,
                        height: n,
                        depth_or_array_layers: 1,
                    },
                );
                if level == 2 {
                    break;
                }
                let stride = n as usize;
                for y in 0..stride / 2 {
                    for x in 0..stride / 2 {
                        let i = 2 * (y * stride + x);
                        let sum = pixels[i] as u16
                            + pixels[i + 1] as u16
                            + pixels[i + stride] as u16
                            + pixels[i + stride + 1] as u16;
                        pixels[y * stride / 2 + x] = ((sum + 2) / 4) as u8;
                    }
                }
                pixels.truncate(stride * stride / 4);
            }
        }
    }
}
