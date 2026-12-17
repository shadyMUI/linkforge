//! wgpu renderer: NV12 planes to an RGB swap-chain image.
//!
//! The luma plane is an `R8Unorm` texture and the interleaved chroma plane is
//! an `Rg8Unorm` texture. A fragment shader converts BT.709 limited-range YUV
//! to RGB and applies the display rotation. No CPU readback happens: the two
//! planes are uploaded with `Queue::write_texture` and sampled on the GPU.

use crate::decode::Nv12Frame;
use crate::toolbar::{self, Bar, Button, BUTTONS};
use thiserror::Error;

/// Renderer failures.
#[derive(Debug, Error)]
pub enum RenderError {
    /// No GPU adapter matches the window surface.
    #[error("no suitable GPU adapter: {0}")]
    NoAdapter(String),
    /// The adapter could not create a device.
    #[error("GPU device request failed: {0}")]
    Device(String),
    /// The window surface has no default configuration.
    #[error("the GPU adapter does not support this window surface")]
    UnsupportedSurface,
}

const SHADER: &str = r#"
struct Globals {
    scale: vec2<f32>,
    rotation: u32,
    flags: u32,
};

@group(0) @binding(0) var tex_y: texture_2d<f32>;
@group(0) @binding(1) var tex_uv: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var<uniform> globals: Globals;

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VsOut {
    // Two triangles and not one large one: the picture is scaled to fit, and
    // a larger triangle would draw outside it.
    var positions = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
    );
    let position = positions[index];
    var out: VsOut;
    out.position = vec4<f32>(position.x * globals.scale.x, position.y * globals.scale.y, 0.0, 1.0);
    out.uv = vec2<f32>(position.x * 0.5 + 0.5, 0.5 - position.y * 0.5);
    return out;
}

fn rotate_uv(uv: vec2<f32>, rotation: u32) -> vec2<f32> {
    switch rotation {
        case 1u: { return vec2<f32>(uv.y, 1.0 - uv.x); }
        case 2u: { return vec2<f32>(1.0 - uv.x, 1.0 - uv.y); }
        case 3u: { return vec2<f32>(1.0 - uv.y, uv.x); }
        default: { return uv; }
    }
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let uv = rotate_uv(in.uv, globals.rotation);
    let luma_sample = textureSample(tex_y, samp, uv).r;
    let chroma = textureSample(tex_uv, samp, uv).rg;
    let luma = (luma_sample - 0.0625) * 1.164;
    let u = chroma.r - 0.5;
    let v = chroma.g - 0.5;
    var rgb = vec3<f32>(
        luma + 1.793 * v,
        luma - 0.213 * u - 0.533 * v,
        luma + 2.112 * u,
    );
    if (globals.flags & 1u) != 0u {
        rgb = vec3<f32>(0.0);
    }
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
"#;

/// How the bar under the picture looks in one frame.
#[derive(Debug, Clone, Copy)]
pub struct BarState {
    /// Where the bar is.
    pub bar: Bar,
    /// Button under the mouse.
    pub hovered: Option<Button>,
    /// Buttons that are switched on.
    pub active: [bool; BUTTONS.len()],
}

/// Pipeline of the bar under the picture.
struct BarRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
}

impl BarRenderer {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("linkforge-bar-shader"),
            source: wgpu::ShaderSource::Wgsl(toolbar::SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("linkforge-bar-bind-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("linkforge-bar-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("linkforge-bar-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("linkforge-bar-uniform"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("linkforge-bar-bind-group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self {
            pipeline,
            bind_group,
            uniform,
        }
    }

    fn write(&self, queue: &wgpu::Queue, state: &BarState) {
        let hovered = state
            .hovered
            .and_then(|button| BUTTONS.iter().position(|item| *item == button))
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(-1);
        let active = state
            .active
            .iter()
            .enumerate()
            .fold(0u32, |mask, (index, on)| mask | u32::from(*on) << index);
        let factor = state.bar.factor.max(0.1);
        let mut bytes = [0u8; 32];
        bytes[0..4].copy_from_slice(&(state.bar.width / factor).to_le_bytes());
        bytes[4..8].copy_from_slice(&(state.bar.height / factor).to_le_bytes());
        bytes[8..12].copy_from_slice(&(state.bar.button_width() / factor).to_le_bytes());
        bytes[12..16].copy_from_slice(&hovered.to_le_bytes());
        bytes[16..20].copy_from_slice(&active.to_le_bytes());
        queue.write_buffer(&self.uniform, 0, &bytes);
    }
}

/// GPU state for one mirroring window.
pub struct Renderer {
    bar: BarRenderer,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    y_texture: wgpu::Texture,
    uv_texture: wgpu::Texture,
    y_view: wgpu::TextureView,
    uv_view: wgpu::TextureView,
    width: u32,
    height: u32,
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl Renderer {
    /// Build the pipeline, sampler and initial 1x1 textures.
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let width = width.max(2);
        let height = height.max(2);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("linkforge-mirror-shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("linkforge-mirror-bind-layout"),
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
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("linkforge-mirror-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("linkforge-mirror-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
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
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linkforge-mirror-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("linkforge-mirror-uniform"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let (y_texture, y_view) = create_plane(device, width, height, wgpu::TextureFormat::R8Unorm);
        let (uv_texture, uv_view) = create_plane(
            device,
            width.div_ceil(2),
            height / 2,
            wgpu::TextureFormat::Rg8Unorm,
        );

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("linkforge-mirror-bind-group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&y_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&uv_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });

        Ok(Self {
            bar: BarRenderer::new(device, format),
            pipeline,
            bind_group_layout,
            bind_group,
            sampler,
            uniform,
            y_texture,
            uv_texture,
            y_view,
            uv_view,
            width,
            height,
        })
    }

    /// Current texture width.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Current texture height.
    pub fn height(&self) -> u32 {
        self.height
    }

    fn rebuild_planes(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let width = width.max(2);
        let height = height.max(2);
        let (y_texture, y_view) = create_plane(device, width, height, wgpu::TextureFormat::R8Unorm);
        let (uv_texture, uv_view) = create_plane(
            device,
            width.div_ceil(2),
            height / 2,
            wgpu::TextureFormat::Rg8Unorm,
        );
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("linkforge-mirror-bind-group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&y_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&uv_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.uniform.as_entire_binding(),
                },
            ],
        });
        self.y_texture = y_texture;
        self.uv_texture = uv_texture;
        self.y_view = y_view;
        self.uv_view = uv_view;
        self.bind_group = bind_group;
        self.width = width;
        self.height = height;
    }

    /// Upload one NV12 frame. Textures are recreated when the frame size
    /// differs from the current allocation.
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Nv12Frame) {
        if frame.width != self.width || frame.height != self.height {
            self.rebuild_planes(device, frame.width, frame.height);
        }
        // The shader samples `width / height` texels; a plane with a larger
        // stride still has the visible row length at the start of each row.
        upload_plane(
            queue,
            &self.y_texture,
            &frame.y,
            frame.y_stride,
            frame.width,
            frame.height,
        );
        upload_plane(
            queue,
            &self.uv_texture,
            &frame.uv,
            frame.uv_stride,
            // One Rg8 texel holds the U and V samples of two pixels.
            frame.width.div_ceil(2),
            frame.height / 2,
        );
    }

    /// Draw the newest frame into `view`.
    ///
    /// `scale` is the letterbox factor in clip space (1.0 fills the axis),
    /// `rotation` is the quarter-turn count from `VIDEO_CONFIG`, and
    /// `screen_off` blacks out the image while the phone display is off. The
    /// picture fills the part of the window above the bar.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        scale: [f32; 2],
        rotation: u8,
        screen_off: bool,
        bar: &BarState,
    ) {
        self.bar.write(queue, bar);
        let mut globals = [0u8; 16];
        globals[0..4].copy_from_slice(&scale[0].to_le_bytes());
        globals[4..8].copy_from_slice(&scale[1].to_le_bytes());
        globals[8..12].copy_from_slice(&u32::from(rotation % 4).to_le_bytes());
        globals[12..16].copy_from_slice(&u32::from(screen_off).to_le_bytes());
        queue.write_buffer(&self.uniform, 0, &globals);

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("linkforge-mirror-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("linkforge-mirror-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let Bar {
                width, top, height, ..
            } = bar.bar;
            if top >= 1.0 {
                pass.set_viewport(0.0, 0.0, width, top, 0.0, 1.0);
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.draw(0..6, 0..1);
            }
            pass.set_viewport(0.0, top, width, height, 0.0, 1.0);
            pass.set_pipeline(&self.bar.pipeline);
            pass.set_bind_group(0, &self.bar.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit(std::iter::once(encoder.finish()));
    }
}

fn create_plane(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("linkforge-mirror-plane"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn upload_plane(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    data: &[u8],
    stride: u32,
    width: u32,
    height: u32,
) {
    if width == 0 || height == 0 || data.is_empty() {
        return;
    }
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(stride),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}
