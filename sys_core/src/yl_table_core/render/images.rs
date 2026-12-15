//! 图片和图标按实例共享纹理数组。第 0 号表示不绘制，外部图层从 1 开始编号。
use super::TableRenderer;
use wgpu::*;
pub(super) fn bind(
    device: &Device,
    queue: &Queue,
    pipeline: &RenderPipeline,
    side: u32,
    bytes: &[u8],
) -> BindGroup {
    let layers = bytes.len() as u32 / (side * side * 4);
    let size = Extent3d {
        width: side,
        height: side,
        depth_or_array_layers: layers,
    };
    let texture = device.create_texture(&TextureDescriptor {
        label: Some("表格图片与图标"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        bytes,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(side * 4),
            rows_per_image: Some(side),
        },
        size,
    );
    let view = texture.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    });
    device.create_bind_group(&BindGroupDescriptor {
        label: Some("表格图片采样"),
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[BindGroupEntry {
            binding: 0,
            resource: BindingResource::TextureView(&view),
        }],
    })
}
impl TableRenderer {
    /// 每张图片使用相同边长的 RGBA 存储，显示时按原始宽高比恢复前景图片比例。
    pub fn set_render_images(
        &mut self,
        side: u32,
        bytes: &[u8],
        ratios: &[f32],
    ) -> Result<(), String> {
        if !(1..=1024).contains(&side)
            || !(1..=64).contains(&ratios.len())
            || bytes.len() != side as usize * side as usize * 4 * ratios.len()
            || ratios.iter().any(|v| !v.is_finite() || *v <= 0.)
        {
            return Err("图片尺寸、宽高比或 RGBA 数据长度无效".into());
        }
        self.images = bind(&self.device, &self.queue, &self.pipeline, side, bytes);
        self.ratios = ratios.to_vec();
        self.dirty.extend(self.cells.keys().copied());
        self.clock.invalidate();
        Ok(())
    }
}
