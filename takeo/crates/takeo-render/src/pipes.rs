//! Pipelines, bind groups and the pool of temporary textures.

use bytemuck::{Pod, Zeroable};
use wgpu::*;

/// Never an `*Srgb` format: blending happens on the gamma-encoded values.
pub const RGBA: TextureFormat = TextureFormat::Rgba8Unorm;
pub const TARGET: TextureUsages = TextureUsages::RENDER_ATTACHMENT
    .union(TextureUsages::TEXTURE_BINDING)
    .union(TextureUsages::COPY_SRC);

/// Mirror of `Inst` in the shader, where the fields are described.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Inst {
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub bound: [f32; 4],
    pub c0: [f32; 4],
    pub c1: [f32; 4],
    pub e: [f32; 4],
    pub n: [f32; 4],
    pub aux: [f32; 4],
    pub xf: [f32; 4],
    pub tgt: [f32; 4],
}
impl Default for Inst {
    fn default() -> Self {
        Self {
            rect: [0.0; 4],
            uv: [0.0, 0.0, 1.0, 1.0],
            bound: [0.0, 0.0, 1.0, 1.0],
            c0: [0.0; 4],
            c1: [0.0; 4],
            e: [0.0; 4],
            n: [2.0; 4],
            aux: [0.0; 4],
            xf: [1.0, 0.0, 1.0, 0.0],
            tgt: [0.0; 4],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pipe {
    Shape,
    Shadow,
    Mesh,
    Stroke,
    Spotlight,
    Sprite,
    Tint,
    Glyph,
    Smear,
    Video,
    /// Clears a shape out of what is below, to replace it with `SpriteAdd`.
    Erase,
    SpriteAdd,
    Down,
    Half,
    Gauss,
    Blocks,
    Group,
    Tilt,
    ToY,
    ToUv,
}
const COUNT: usize = Pipe::ToUv as usize + 1;

pub struct Pipes {
    pipes: [RenderPipeline; COUNT],
    pub insts_l: BindGroupLayout,
    rgba_l: BindGroupLayout,
    video_l: BindGroupLayout,
    linear: Sampler,
}

impl Pipes {
    pub fn new(d: &Device) -> Self {
        let module = d.create_shader_module(ShaderModuleDescriptor {
            label: Some("takeo"),
            source: ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let entry = |binding, visibility, ty| BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let tex = |b| {
            let ty = BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            };
            entry(b, ShaderStages::FRAGMENT, ty)
        };
        let buffer = |ty| BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let samp = entry(
            0,
            ShaderStages::FRAGMENT,
            BindingType::Sampler(SamplerBindingType::Filtering),
        );
        let layout = |label, entries: &[_]| {
            d.create_bind_group_layout(&BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let storage = buffer(BufferBindingType::Storage { read_only: true });
        let insts_l = layout("insts", &[entry(0, ShaderStages::VERTEX_FRAGMENT, storage)]);
        let rgba_l = layout("rgba", &[samp, tex(1)]);
        let yuv = entry(3, ShaderStages::FRAGMENT, buffer(BufferBindingType::Uniform));
        let video_l = layout("video", &[samp, tex(1), tex(2), yuv]);

        let over = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let comp = |src_factor, dst_factor, operation| BlendComponent {
            src_factor,
            dst_factor,
            operation,
        };
        let both = |c| Some(BlendState { color: c, alpha: c });
        let max = both(comp(BlendFactor::One, BlendFactor::One, BlendOperation::Max));
        let add = both(comp(BlendFactor::One, BlendFactor::One, BlendOperation::Add));
        let erase = both(comp(
            BlendFactor::Zero,
            BlendFactor::OneMinusSrcAlpha,
            BlendOperation::Add,
        ));
        let darken = Some(BlendState {
            color: comp(
                BlendFactor::Zero,
                BlendFactor::OneMinusSrcAlpha,
                BlendOperation::Add,
            ),
            alpha: comp(BlendFactor::Zero, BlendFactor::One, BlendOperation::Add),
        });
        let make = |fs: &'static str, group1: Option<&BindGroupLayout>, format, blend| {
            let mut groups = vec![Some(&insts_l)];
            groups.extend(group1.map(Some));
            let layout = d.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some(fs),
                bind_group_layouts: &groups,
                immediate_size: 0,
            });
            let vs = if matches!(fs, "fs_group" | "fs_tilt") {
                "vs_group"
            } else {
                "vs_quad"
            };
            d.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&layout),
                vertex: VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: PrimitiveState {
                    topology: PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(ColorTargetState {
                        format,
                        blend,
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        // Same order as `Pipe`.
        let pipes = [
            make("fs_shape", None, RGBA, over),
            make("fs_shadow", None, RGBA, over),
            make("fs_mesh", None, RGBA, over),
            make("fs_stroke", None, RGBA, max),
            make("fs_spotlight", None, RGBA, darken),
            make("fs_sprite", Some(&rgba_l), RGBA, over),
            make("fs_tint", Some(&rgba_l), RGBA, over),
            make("fs_glyph", Some(&rgba_l), RGBA, over),
            make("fs_smear", Some(&rgba_l), RGBA, over),
            make("fs_video", Some(&video_l), RGBA, over),
            make("fs_shape", None, RGBA, erase),
            make("fs_sprite", Some(&rgba_l), RGBA, add),
            make("fs_down", Some(&rgba_l), RGBA, None),
            make("fs_half", Some(&rgba_l), RGBA, None),
            make("fs_gauss", Some(&rgba_l), RGBA, None),
            make("fs_blocks", Some(&rgba_l), RGBA, None),
            make("fs_group", Some(&rgba_l), RGBA, over),
            make("fs_tilt", Some(&rgba_l), RGBA, over),
            make("fs_to_y", Some(&rgba_l), TextureFormat::R8Unorm, None),
            make("fs_to_uv", Some(&rgba_l), TextureFormat::Rg8Unorm, None),
        ];
        let linear = d.create_sampler(&SamplerDescriptor {
            label: Some("linear"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            // Only acts where a shader passes gradients, that is, on tilted groups.
            anisotropy_clamp: 8,
            ..Default::default()
        });
        Self {
            pipes,
            insts_l,
            rgba_l,
            video_l,
            linear,
        }
    }
    pub fn get(&self, p: Pipe) -> &RenderPipeline {
        &self.pipes[p as usize]
    }
    pub fn bind_rgba(&self, d: &Device, v: &TextureView) -> BindGroup {
        d.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &self.rgba_l,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::Sampler(&self.linear),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(v),
                },
            ],
        })
    }
    pub fn bind_video(&self, d: &Device, y: &TextureView, uv: &TextureView, yuv: &Buffer) -> BindGroup {
        d.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &self.video_l,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::Sampler(&self.linear),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(y),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::TextureView(uv),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: yuv.as_entire_binding(),
                },
            ],
        })
    }
}

pub fn texture(
    d: &Device,
    label: &str,
    (w, h): (u32, u32),
    mips: u32,
    format: TextureFormat,
    usage: TextureUsages,
) -> Texture {
    d.create_texture(&TextureDescriptor {
        label: Some(label),
        size: Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: mips,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}
pub fn view(t: &Texture) -> TextureView {
    t.create_view(&Default::default())
}
pub fn write(q: &Queue, t: &Texture, (x, y): (u32, u32), data: &[u8], stride: u32, (w, h): (u32, u32)) {
    let mut to = t.as_image_copy();
    to.origin = Origin3d { x, y, z: 0 };
    let layout = TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(stride),
        rows_per_image: None,
    };
    q.write_texture(
        to,
        data,
        layout,
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
}
pub fn mip_count(w: u32, h: u32) -> u32 {
    32 - w.max(h).max(1).leading_zeros()
}

/// A colour texture that can be drawn to and sampled.
pub struct Surface {
    pub size: (u32, u32),
    pub bind: BindGroup,
    /// One per mip level: view to draw to, and the same level to read from.
    pub levels: Vec<(TextureView, BindGroup)>,
    pub texture: Texture,
}
impl Surface {
    pub fn new(
        d: &Device,
        pipes: &Pipes,
        label: &str,
        size: (u32, u32),
        mips: u32,
        usage: TextureUsages,
    ) -> Self {
        let texture = texture(d, label, size, mips, RGBA, usage);
        let levels = (0..mips)
            .map(|k| {
                let v = texture.create_view(&TextureViewDescriptor {
                    base_mip_level: k,
                    mip_level_count: Some(1),
                    ..Default::default()
                });
                let b = pipes.bind_rgba(d, &v);
                (v, b)
            })
            .collect();
        Self {
            size,
            bind: pipes.bind_rgba(d, &view(&texture)),
            levels,
            texture,
        }
    }
    pub fn level_size(&self, k: u32) -> (u32, u32) {
        ((self.size.0 >> k).max(1), (self.size.1 >> k).max(1))
    }
}

/// Temporary textures, reused between and within frames. Passes run in the order they are recorded, so a surface
/// may be given back as soon as the last pass that reads it is recorded.
#[derive(Default)]
pub struct Pool {
    free: Vec<(Surface, u64)>,
    clock: u64,
}
impl Pool {
    /// Sizes are rounded up so that an animation that changes size by a pixel keeps its texture.
    pub fn get(&mut self, d: &Device, pipes: &Pipes, (w, h): (u32, u32), mips: bool) -> Surface {
        let max = d.limits().max_texture_dimension_2d;
        let up = |v: u32| if mips { v } else { v.next_multiple_of(64) }.clamp(1, max);
        let size = (up(w), up(h));
        let levels = if mips { mip_count(size.0, size.1) } else { 1 };
        let fits = |s: &Surface| s.size == size && s.levels.len() as u32 == levels;
        match self.free.iter().position(|(s, _)| fits(s)) {
            Some(i) => self.free.swap_remove(i).0,
            None => Surface::new(d, pipes, "temporary", size, levels, TARGET),
        }
    }
    pub fn put(&mut self, s: Surface) {
        self.free.push((s, self.clock));
    }
    pub fn end_frame(&mut self) {
        self.clock += 1;
        let now = self.clock;
        self.free.retain(|(_, used)| now - used < 30);
    }
}
