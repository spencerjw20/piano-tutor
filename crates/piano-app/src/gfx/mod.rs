//! GPU renderer: HDR scene with bloom, tone-mapped composite, then a crisp UI
//! pass with frosted-glass panels that sample a blurred copy of the scene.

pub mod paint;
pub mod text;

use bytemuck::{Pod, Zeroable};
use paint::{Glyph, Layer, Painter, Shape};
use std::sync::Arc;

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const BLOOM_LEVELS: usize = 6;
const BLUR_LEVELS: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    screen: [f32; 2],
    time: f32,
    scale: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BgUniform {
    screen: [f32; 2],
    time: f32,
    hit_y: f32,
    warmth: f32,
    dim: f32,
    pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostUniform {
    texel: [f32; 2],
    threshold: f32,
    intensity: f32,
    vignette: f32,
    exposure: f32,
    time: f32,
    pad: f32,
}

pub struct PostSettings {
    pub bloom: f32,
    pub threshold: f32,
    pub vignette: f32,
    pub exposure: f32,
}

impl Default for PostSettings {
    fn default() -> Self {
        PostSettings {
            bloom: 0.9,
            threshold: 1.05,
            vignette: 0.9,
            exposure: 1.0,
        }
    }
}

struct Tex {
    _tex: wgpu::Texture,
    view: wgpu::TextureView,
    w: u32,
    h: u32,
}

fn make_tex(device: &wgpu::Device, w: u32, h: u32, format: wgpu::TextureFormat, label: &str) -> Tex {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    Tex {
        _tex: tex,
        view,
        w: w.max(1),
        h: h.max(1),
    }
}

struct PostPass {
    bind: wgpu::BindGroup,
    _buf: wgpu::Buffer,
}

struct SizedResources {
    w: u32,
    h: u32,
    hdr: Tex,
    bloom: Vec<Tex>,
    blur: Vec<Tex>,
    prefilter: PostPass,
    down: Vec<PostPass>,
    up: Vec<PostPass>,
    blur_down: Vec<PostPass>,
    composite: PostPass,
    composite_buf: wgpu::Buffer,
    globals_bind: wgpu::BindGroup,
}

pub struct Renderer {
    pub device: Arc<wgpu::Device>,
    pub queue: Arc<wgpu::Queue>,
    globals_buf: wgpu::Buffer,
    bg_buf: wgpu::Buffer,
    globals_layout: wgpu::BindGroupLayout,
    atlas_layout: wgpu::BindGroupLayout,
    post_layout: wgpu::BindGroupLayout,
    bg_bind: wgpu::BindGroup,
    bg_pipe: wgpu::RenderPipeline,
    shapes_hdr: wgpu::RenderPipeline,
    shapes_hdr_add: wgpu::RenderPipeline,
    text_hdr: wgpu::RenderPipeline,
    shapes_out: wgpu::RenderPipeline,
    shapes_out_add: wgpu::RenderPipeline,
    text_out: wgpu::RenderPipeline,
    prefilter_pipe: wgpu::RenderPipeline,
    down_pipe: wgpu::RenderPipeline,
    up_pipe: wgpu::RenderPipeline,
    composite_pipe: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    atlas_tex: wgpu::Texture,
    atlas_bind: wgpu::BindGroup,
    shape_buf: wgpu::Buffer,
    shape_cap: u64,
    glyph_buf: wgpu::Buffer,
    glyph_cap: u64,
    sized: Option<SizedResources>,
    pub post: PostSettings,
    atlas_generation: u64,
}

fn blend_alpha() -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
    }
}

fn blend_add() -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
    }
}

impl Renderer {
    pub fn new(device: Arc<wgpu::Device>, queue: Arc<wgpu::Queue>, out_format: wgpu::TextureFormat, atlas_size: u32) -> Self {
        let shapes_src = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shapes"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/shapes.wgsl").into()),
        });
        let text_src = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("text"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/text.wgsl").into()),
        });
        let bg_src = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("background"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/background.wgsl").into()),
        });
        let post_src = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post.wgsl").into()),
        });

        let uniform_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let samp_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };

        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[uniform_entry(0), tex_entry(1), samp_entry(2)],
        });
        let atlas_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("atlas"),
            entries: &[tex_entry(0), samp_entry(1)],
        });
        let bg_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bg"),
            entries: &[uniform_entry(0)],
        });
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[uniform_entry(0), tex_entry(1), samp_entry(2), tex_entry(3)],
        });

        let shapes_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shapes"),
            bind_group_layouts: &[Some(&globals_layout)],
            immediate_size: 0,
        });
        let text_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("text"),
            bind_group_layouts: &[Some(&globals_layout), Some(&atlas_layout)],
            immediate_size: 0,
        });
        let bg_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bg"),
            bind_group_layouts: &[Some(&bg_layout)],
            immediate_size: 0,
        });
        let post_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post"),
            bind_group_layouts: &[Some(&post_layout)],
            immediate_size: 0,
        });

        let shape_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4];
        let glyph_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];

        let inst_pipe = |layout: &wgpu::PipelineLayout,
                         module: &wgpu::ShaderModule,
                         attrs: &[wgpu::VertexAttribute],
                         stride: u64,
                         format,
                         blend,
                         label| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: stride,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: attrs,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let ss = std::mem::size_of::<Shape>() as u64;
        let gs = std::mem::size_of::<Glyph>() as u64;
        let shapes_hdr = inst_pipe(&shapes_layout, &shapes_src, &shape_attrs, ss, HDR, blend_alpha(), "shapes_hdr");
        let shapes_hdr_add = inst_pipe(&shapes_layout, &shapes_src, &shape_attrs, ss, HDR, blend_add(), "shapes_hdr_add");
        let text_hdr = inst_pipe(&text_layout, &text_src, &glyph_attrs, gs, HDR, blend_alpha(), "text_hdr");
        let shapes_out = inst_pipe(
            &shapes_layout,
            &shapes_src,
            &shape_attrs,
            ss,
            out_format,
            blend_alpha(),
            "shapes_out",
        );
        let shapes_out_add = inst_pipe(
            &shapes_layout,
            &shapes_src,
            &shape_attrs,
            ss,
            out_format,
            blend_add(),
            "shapes_out_add",
        );
        let text_out = inst_pipe(&text_layout, &text_src, &glyph_attrs, gs, out_format, blend_alpha(), "text_out");

        let full_pipe =
            |layout: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, fs: &str, format, blend: Option<wgpu::BlendState>, label| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some("vs"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module,
                        entry_point: Some(fs),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            };
        let bg_pipe = full_pipe(&bg_pl, &bg_src, "fs", HDR, None, "bg");
        let prefilter_pipe = full_pipe(&post_pl, &post_src, "fs_prefilter", HDR, None, "prefilter");
        let down_pipe = full_pipe(&post_pl, &post_src, "fs_down", HDR, None, "down");
        let up_pipe = full_pipe(&post_pl, &post_src, "fs_up", HDR, Some(blend_add()), "up");
        let composite_pipe = full_pipe(&post_pl, &post_src, "fs_composite", out_format, None, "composite");

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bg_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bg"),
            size: std::mem::size_of::<BgUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bg_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg"),
            layout: &bg_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: bg_buf.as_entire_binding(),
            }],
        });

        let atlas_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("atlas"),
            size: wgpu::Extent3d {
                width: atlas_size,
                height: atlas_size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("atlas"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let atlas_view = atlas_tex.create_view(&Default::default());
        let atlas_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("atlas"),
            layout: &atlas_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&atlas_sampler),
                },
            ],
        });

        let shape_cap = 4096;
        let glyph_cap = 8192;
        let shape_buf = Self::inst_buffer(&device, shape_cap * ss, "shapes");
        let glyph_buf = Self::inst_buffer(&device, glyph_cap * gs, "glyphs");

        Renderer {
            device,
            queue,
            globals_buf,
            bg_buf,
            globals_layout,
            atlas_layout,
            post_layout,
            bg_bind,
            bg_pipe,
            shapes_hdr,
            shapes_hdr_add,
            text_hdr,
            shapes_out,
            shapes_out_add,
            text_out,
            prefilter_pipe,
            down_pipe,
            up_pipe,
            composite_pipe,
            sampler,
            atlas_tex,
            atlas_bind,
            shape_buf,
            shape_cap,
            glyph_buf,
            glyph_cap,
            sized: None,
            post: PostSettings::default(),
            atlas_generation: u64::MAX,
        }
    }

    fn inst_buffer(device: &wgpu::Device, size: u64, label: &str) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn post_pass(&self, src: &wgpu::TextureView, extra: &wgpu::TextureView, u: PostUniform, label: &str) -> PostPass {
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: std::mem::size_of::<PostUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&buf, 0, bytemuck::bytes_of(&u));
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.post_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(extra),
                },
            ],
        });
        PostPass { bind, _buf: buf }
    }

    fn ensure_size(&mut self, w: u32, h: u32) {
        if let Some(s) = &self.sized {
            if s.w == w && s.h == h {
                return;
            }
        }
        let d = &self.device;
        let hdr = make_tex(d, w, h, HDR, "hdr");
        let mut bloom = Vec::new();
        let (mut bw, mut bh) = (w / 2, h / 2);
        for i in 0..BLOOM_LEVELS {
            bloom.push(make_tex(d, bw.max(1), bh.max(1), HDR, &format!("bloom{i}")));
            bw /= 2;
            bh /= 2;
        }
        let mut blur = Vec::new();
        let (mut cw, mut ch) = (w / 2, h / 2);
        for i in 0..BLUR_LEVELS {
            blur.push(make_tex(d, cw.max(1), ch.max(1), HDR, &format!("blur{i}")));
            cw /= 2;
            ch /= 2;
        }
        let pu = |src: &Tex| PostUniform {
            texel: [1.0 / src.w as f32, 1.0 / src.h as f32],
            threshold: self.post.threshold,
            intensity: self.post.bloom,
            vignette: self.post.vignette,
            exposure: self.post.exposure,
            time: 0.0,
            pad: 0.0,
        };
        let prefilter = self.post_pass(&hdr.view, &hdr.view, pu(&hdr), "prefilter");
        let mut down = Vec::new();
        for i in 1..BLOOM_LEVELS {
            down.push(self.post_pass(&bloom[i - 1].view, &hdr.view, pu(&bloom[i - 1]), "down"));
        }
        let mut up = Vec::new();
        for i in (0..BLOOM_LEVELS - 1).rev() {
            up.push(self.post_pass(&bloom[i + 1].view, &hdr.view, pu(&bloom[i + 1]), "up"));
        }
        let mut blur_down = Vec::new();
        blur_down.push(self.post_pass(&hdr.view, &hdr.view, pu(&hdr), "blur0"));
        for i in 1..BLUR_LEVELS {
            blur_down.push(self.post_pass(&blur[i - 1].view, &hdr.view, pu(&blur[i - 1]), "blur"));
        }
        let composite = self.post_pass(&hdr.view, &bloom[0].view, pu(&hdr), "composite");
        let composite_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("composite-u"),
            size: 4,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        let globals_bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &self.globals_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.globals_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&blur[BLUR_LEVELS - 1].view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        self.sized = Some(SizedResources {
            w,
            h,
            hdr,
            bloom,
            blur,
            prefilter,
            down,
            up,
            blur_down,
            composite,
            composite_buf,
            globals_bind,
        });
    }

    fn upload_atlas(&mut self, painter: &mut Painter) {
        let size = painter.text.atlas_size();
        if painter.text.generation != self.atlas_generation {
            painter.text.dirty = Some((0, size));
            self.atlas_generation = painter.text.generation;
        }
        if let Some((y0, y1)) = painter.text.dirty.take() {
            let y1 = y1.min(size);
            if y1 > y0 {
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.atlas_tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: 0, y: y0, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &painter.text.pixels[(y0 * size) as usize..(y1 * size) as usize],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(size),
                        rows_per_image: Some(y1 - y0),
                    },
                    wgpu::Extent3d {
                        width: size,
                        height: y1 - y0,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }

    /// Render a frame into `target` (sized `w` x `h` physical pixels).
    pub fn render(&mut self, painter: &mut Painter, target: &wgpu::TextureView, w: u32, h: u32) {
        self.ensure_size(w, h);
        self.upload_atlas(painter);

        // Gather instances: scene layers then UI layers, recording ranges.
        let mut shapes: Vec<Shape> = Vec::new();
        let mut glyphs: Vec<Glyph> = Vec::new();
        struct Range {
            s: (u32, u32),
            a: (u32, u32),
            g: (u32, u32),
        }
        let mut collect = |layers: &[Layer], n: usize| -> Vec<Range> {
            layers[..n]
                .iter()
                .map(|l| {
                    let s0 = shapes.len() as u32;
                    shapes.extend_from_slice(&l.shapes);
                    let a0 = shapes.len() as u32;
                    shapes.extend_from_slice(&l.add);
                    let g0 = glyphs.len() as u32;
                    glyphs.extend_from_slice(&l.glyphs);
                    Range {
                        s: (s0, a0),
                        a: (a0, shapes.len() as u32),
                        g: (g0, glyphs.len() as u32),
                    }
                })
                .collect()
        };
        let scene_ranges = collect(&painter.scene, painter.scene_n);
        let ui_ranges = collect(&painter.ui, painter.ui_n);

        let ss = std::mem::size_of::<Shape>() as u64;
        let gs = std::mem::size_of::<Glyph>() as u64;
        if shapes.len() as u64 > self.shape_cap {
            self.shape_cap = (shapes.len() as u64).next_power_of_two();
            self.shape_buf = Self::inst_buffer(&self.device, self.shape_cap * ss, "shapes");
        }
        if glyphs.len() as u64 > self.glyph_cap {
            self.glyph_cap = (glyphs.len() as u64).next_power_of_two();
            self.glyph_buf = Self::inst_buffer(&self.device, self.glyph_cap * gs, "glyphs");
        }
        if !shapes.is_empty() {
            self.queue.write_buffer(&self.shape_buf, 0, bytemuck::cast_slice(&shapes));
        }
        if !glyphs.is_empty() {
            self.queue.write_buffer(&self.glyph_buf, 0, bytemuck::cast_slice(&glyphs));
        }

        let globals = Globals {
            screen: [w as f32, h as f32],
            time: painter.time,
            scale: painter.scale,
        };
        self.queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));
        let bgu = BgUniform {
            screen: [w as f32, h as f32],
            time: painter.time,
            hit_y: painter.bg.hit_y * painter.scale,
            warmth: painter.bg.warmth,
            dim: painter.bg.dim,
            pad: [0.0; 2],
        };
        self.queue.write_buffer(&self.bg_buf, 0, bytemuck::bytes_of(&bgu));

        let s = self.sized.as_ref().unwrap();
        // Composite uniform gets the live time and settings.
        let cu = PostUniform {
            texel: [1.0 / w as f32, 1.0 / h as f32],
            threshold: self.post.threshold,
            intensity: self.post.bloom,
            vignette: self.post.vignette,
            exposure: self.post.exposure,
            time: painter.time,
            pad: 0.0,
        };
        self.queue.write_buffer(&s.composite._buf, 0, bytemuck::bytes_of(&cu));
        let _ = &s.composite_buf;

        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });

        let draw_layers = |pass: &mut wgpu::RenderPass,
                           ranges: &[Range],
                           sp: &wgpu::RenderPipeline,
                           ap: &wgpu::RenderPipeline,
                           tp: &wgpu::RenderPipeline| {
            for r in ranges {
                if r.s.1 > r.s.0 {
                    pass.set_pipeline(sp);
                    pass.set_vertex_buffer(0, self.shape_buf.slice(..));
                    pass.draw(0..6, r.s.0..r.s.1);
                }
                if r.a.1 > r.a.0 {
                    pass.set_pipeline(ap);
                    pass.set_vertex_buffer(0, self.shape_buf.slice(..));
                    pass.draw(0..6, r.a.0..r.a.1);
                }
                if r.g.1 > r.g.0 {
                    pass.set_pipeline(tp);
                    pass.set_bind_group(1, &self.atlas_bind, &[]);
                    pass.set_vertex_buffer(0, self.glyph_buf.slice(..));
                    pass.draw(0..6, r.g.0..r.g.1);
                }
            }
        };

        // 1. Scene into HDR.
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &s.hdr.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.bg_pipe);
            pass.set_bind_group(0, &self.bg_bind, &[]);
            pass.draw(0..3, 0..1);
            pass.set_bind_group(0, &s.globals_bind, &[]);
            draw_layers(&mut pass, &scene_ranges, &self.shapes_hdr, &self.shapes_hdr_add, &self.text_hdr);
        }

        let full = |enc: &mut wgpu::CommandEncoder,
                    pipe: &wgpu::RenderPipeline,
                    bind: &wgpu::BindGroup,
                    dst: &wgpu::TextureView,
                    load: wgpu::LoadOp<wgpu::Color>| {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("post"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);

        // 2. Bloom chain.
        full(&mut enc, &self.prefilter_pipe, &s.prefilter.bind, &s.bloom[0].view, clear);
        for i in 1..BLOOM_LEVELS {
            full(&mut enc, &self.down_pipe, &s.down[i - 1].bind, &s.bloom[i].view, clear);
        }
        for (k, i) in (0..BLOOM_LEVELS - 1).rev().enumerate() {
            full(&mut enc, &self.up_pipe, &s.up[k].bind, &s.bloom[i].view, wgpu::LoadOp::Load);
        }
        // 3. Blur chain for frosted glass.
        for i in 0..BLUR_LEVELS {
            full(&mut enc, &self.down_pipe, &s.blur_down[i].bind, &s.blur[i].view, clear);
        }
        // 4. Composite to the output.
        full(&mut enc, &self.composite_pipe, &s.composite.bind, target, clear);

        // 5. UI.
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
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
                multiview_mask: None,
            });
            pass.set_bind_group(0, &s.globals_bind, &[]);
            draw_layers(&mut pass, &ui_ranges, &self.shapes_out, &self.shapes_out_add, &self.text_out);
        }

        self.queue.submit(Some(enc.finish()));
        let _ = (&self.atlas_layout, &s.blur);
    }
}
