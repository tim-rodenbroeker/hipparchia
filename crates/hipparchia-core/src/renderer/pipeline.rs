//! Render pipeline: vertex format, WGSL shader and the [`Renderer`] holding
//! the pipeline plus the resolution uniform.

use wgpu::util::DeviceExt;

/// One vertex: pixel-space position + linear RGBA color.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 2],
    pub color: [f32; 4],
}

impl Vertex {
    /// Create a vertex from a pixel-space position and a linear RGBA color.
    pub fn new(x: f32, y: f32, color: [f32; 4]) -> Self {
        Vertex { pos: [x, y], color }
    }
}

/// One vertex of a textured image quad (`image`/`image_size`): pixel-space
/// position + texture uv.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ImageVertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
}

/// Resolution uniform bound at group 0 / binding 0: canvas size in pixels.
/// Padded to 16 bytes to satisfy uniform-buffer alignment rules.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ResUniform {
    size: [f32; 4], // xy = canvas size in pixels, zw = padding
}

/// WGSL source shared by the vertex and fragment stage. The vertex stage maps
/// y-down pixel coordinates to clip space using the resolution uniform; the
/// fragment stage passes the vertex color through unchanged.
const SHADER: &str = r#"
struct Res {
    size: vec2<f32>,
};
@group(0) @binding(0) var<uniform> res: Res;

struct VsIn {
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    // pixel coords (y down) -> clip space (y up)
    let ndc = vec2<f32>(
        in.position.x / res.size.x * 2.0 - 1.0,
        1.0 - in.position.y / res.size.y * 2.0,
    );
    out.clip = vec4<f32>(ndc, 0.0, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return in.color;
}
"#;

/// Shader for textured image quads: same pixel->clip mapping via the shared
/// resolution uniform (group 0), plus a texture + sampler (group 1) that the
/// fragment stage samples with the interpolated uv.
const IMAGE_SHADER: &str = r#"
struct Res {
    size: vec2<f32>,
};
@group(0) @binding(0) var<uniform> res: Res;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VsIn {
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let ndc = vec2<f32>(
        in.position.x / res.size.x * 2.0 - 1.0,
        1.0 - in.position.y / res.size.y * 2.0,
    );
    out.clip = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = in.uv;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, in.uv);
}
"#;

/// Pipeline + shared uniform, created once per target format. Fills and
/// strokes are both triangle lists (strokes are emitted as quads, see the
/// `shapes` module).
pub struct Renderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    res_buffer: wgpu::Buffer,
    /// pipeline + bind group layout for textured image quads
    image_pipeline: wgpu::RenderPipeline,
    image_bind_group_layout: wgpu::BindGroupLayout,
}

impl Renderer {
    /// Build the shader module, resolution uniform and the render pipeline for
    /// the given target `format`. Called once per render target.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hipparchia-shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let res_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hipparchia-res"),
            size: std::mem::size_of::<ResUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hipparchia-res-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hipparchia-res-bind-group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: res_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hipparchia-pipeline-layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        // One vertex buffer layout matching `Vertex`: vec2 position at offset 0,
        // vec4 color at offset 8 (24 bytes stride).
        let vertex_buffers = [wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 8,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }];

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hipparchia-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &vertex_buffers,
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        // --- image pipeline: same res uniform at group 0, texture+sampler at group 1 ---
        let image_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hipparchia-image-shader"),
            source: wgpu::ShaderSource::Wgsl(IMAGE_SHADER.into()),
        });
        let image_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("hipparchia-image-layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let image_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hipparchia-image-pipeline-layout"),
            bind_group_layouts: &[&bind_group_layout, &image_bind_group_layout],
            push_constant_ranges: &[],
        });
        let image_vertex_buffers = [wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ImageVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 8,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        }];
        let image_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hipparchia-image-pipeline"),
            layout: Some(&image_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &image_shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &image_vertex_buffers,
            },
            fragment: Some(wgpu::FragmentState {
                module: &image_shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        Renderer {
            pipeline,
            bind_group,
            res_buffer,
            image_pipeline,
            image_bind_group_layout,
        }
    }

    /// Record one frame into `encoder`: clear `view` with `clear`, then draw
    /// `fills` and `strokes` (both triangle lists) with the shared pipeline.
    /// `size` is the canvas size in pixels, uploaded as the resolution uniform.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        size: (u32, u32),
        clear: wgpu::Color,
        fills: &[Vertex],
        strokes: &[Vertex],
        images: &[crate::image::ResolvedImageDraw],
        image_assets: &[crate::image::Image],
    ) {
        // upload the canvas size for the vertex shader
        queue.write_buffer(
            &self.res_buffer,
            0,
            bytemuck::bytes_of(&ResUniform {
                size: [size.0 as f32, size.1 as f32, 0.0, 0.0],
            }),
        );

        // one fresh vertex buffer per frame and command list (MVP: no pooling)
        let fill_buffer = (!fills.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("hipparchia-fill-verts"),
                contents: bytemuck::cast_slice(fills),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        let stroke_buffer = (!strokes.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("hipparchia-stroke-verts"),
                contents: bytemuck::cast_slice(strokes),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("hipparchia-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
        });

        // single pass: fills first, then images, strokes on top
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_pipeline(&self.pipeline);
        if let Some(buf) = &fill_buffer {
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..fills.len() as u32, 0..1);
        }
        // image quads: 6 vertices per draw (two triangles), uv-mapped corners
        if !images.is_empty() {
            pass.set_pipeline(&self.image_pipeline);
            for draw in images {
                let img = &image_assets[draw.image];
                let Some(gpu) = &img.gpu else {
                    continue;
                };
                let c = draw.corners;
                let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
                let verts = [
                    ImageVertex { pos: c[0], uv: uv[0] },
                    ImageVertex { pos: c[1], uv: uv[1] },
                    ImageVertex { pos: c[2], uv: uv[2] },
                    ImageVertex { pos: c[0], uv: uv[0] },
                    ImageVertex { pos: c[2], uv: uv[2] },
                    ImageVertex { pos: c[3], uv: uv[3] },
                ];
                let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("hipparchia-image-verts"),
                    contents: bytemuck::cast_slice(&verts),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("hipparchia-image-bind-group"),
                    layout: &self.image_bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&gpu.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&gpu.sampler),
                        },
                    ],
                });
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_bind_group(1, &bind_group, &[]);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..6, 0..1);
            }
            // back to the shape pipeline for strokes
            pass.set_pipeline(&self.pipeline);
        }
        if let Some(buf) = &stroke_buffer {
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..strokes.len() as u32, 0..1);
        }
    }
}
