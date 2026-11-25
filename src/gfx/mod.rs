//! wgpu renderer: instanced quads into an HDR target, half-res bloom, tonemapped composite.

use crate::settings::Settings;
use bytemuck::{Pod, Zeroable};
use std::ops::Range;
use std::sync::Arc;
use winit::window::Window;

pub const K_RECT: f32 = 0.0;
pub const K_WHITE: f32 = 1.0;
pub const K_BLACK: f32 = 2.0;
pub const K_SOFT: f32 = 4.0;
pub const K_BG: f32 = 5.0;
pub const K_RING: f32 = 6.0;
pub const K_BEAM: f32 = 7.0;
pub const K_SHADOW: f32 = 8.0;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable, Default)]
pub struct Quad {
    pub rect: [f32; 4],
    pub color: [f32; 4],
    pub params: [f32; 4],
    pub extra: [f32; 4],
    /// notes: outline width px, outline brightness
    pub extra2: [f32; 4],
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Blend {
    Alpha,
    Add,
}

/// A frame's draw list: one instance buffer, split into batches by blend mode.
#[derive(Default)]
pub struct DrawList {
    pub quads: Vec<Quad>,
    pub batches: Vec<(Blend, Range<u32>)>,
    /// Batches from this index on are drawn after the bloom pass (they don't glow themselves).
    pub overlay_from: Option<usize>,
}

impl DrawList {
    pub fn clear(&mut self) {
        self.quads.clear();
        self.batches.clear();
        self.overlay_from = None;
    }
    /// Everything pushed after this call is drawn on top of the bloom source.
    pub fn begin_overlay(&mut self, b: Blend) {
        let n = self.quads.len() as u32;
        self.batches.push((b, n..n));
        self.overlay_from = Some(self.batches.len() - 1);
    }
    /// Start a new batch with the given blend mode (merges with the previous one if identical).
    pub fn begin(&mut self, b: Blend) {
        let n = self.quads.len() as u32;
        if let Some(last) = self.batches.last_mut() {
            if last.1.end == n && (last.0 == b || last.1.is_empty()) {
                last.0 = b;
                return;
            }
        }
        self.batches.push((b, n..n));
    }
    #[inline]
    pub fn push(&mut self, q: Quad) {
        self.quads.push(q);
        if let Some(last) = self.batches.last_mut() {
            last.1.end = self.quads.len() as u32;
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct Globals {
    screen: [f32; 2],
    time: f32,
    pad: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable, Default)]
struct PostParams {
    dir: [f32; 2],
    threshold: f32,
    knee: f32,
    intensity: f32,
    exposure: f32,
    vignette: f32,
    tonemap: f32,
    texel: [f32; 2],
    pad: [f32; 2],
}

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const MAX_BLUR: usize = 8;

struct Targets {
    scene: wgpu::TextureView,
    bg_bright: wgpu::BindGroup,
    bg_blur_h: Vec<wgpu::BindGroup>,
    bg_blur_v: Vec<wgpu::BindGroup>,
    bg_composite: wgpu::BindGroup,
    half_a: wgpu::TextureView,
    half_b: wgpu::TextureView,
    half_size: (u32, u32),
}

/// egui output for one frame.
pub struct UiPaint {
    pub prims: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    pub ppp: f32,
}

pub struct Gfx {
    egui: egui_wgpu::Renderer,
    p_image: wgpu::RenderPipeline,
    u_image: wgpu::Buffer,
    bg_image: Option<(wgpu::BindGroup, f32)>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub config: wgpu::SurfaceConfiguration,
    present_modes: Vec<wgpu::PresentMode>,
    quad_alpha: wgpu::RenderPipeline,
    quad_add: wgpu::RenderPipeline,
    globals_buf: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    inst_buf: wgpu::Buffer,
    inst_cap: usize,
    post_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    p_bright: wgpu::RenderPipeline,
    p_blur: wgpu::RenderPipeline,
    p_composite: wgpu::RenderPipeline,
    u_bright: wgpu::Buffer,
    u_blur_h: Vec<wgpu::Buffer>,
    u_blur_v: Vec<wgpu::Buffer>,
    u_composite: wgpu::Buffer,
    targets: Targets,
    pub info: String,
}

impl Gfx {
    pub fn new(window: Arc<Window>, s: &Settings) -> Result<Self, String> {
        let backends = match s.display.backend.to_lowercase().as_str() {
            "dx12" => wgpu::Backends::DX12,
            "vulkan" => wgpu::Backends::VULKAN,
            "gl" => wgpu::Backends::GL,
            _ => wgpu::Backends::PRIMARY,
        };
        let mut idesc = wgpu::InstanceDescriptor::new_without_display_handle();
        idesc.backends = backends;
        let instance = wgpu::Instance::new(idesc);
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let ai = adapter.get_info();
        let info = format!("{} ({:?})", ai.name, ai.backend);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("piano-viz"),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface not supported by adapter")?;
        config.format = format;
        config.desired_maximum_frame_latency = s.display.frame_latency.clamp(1, 3);
        config.present_mode = pick_present_mode(&s.display.present_mode, &caps.present_modes);
        config.alpha_mode = caps.alpha_modes[0];
        surface.configure(&device, &config);

        // --- quad pipelines
        let quad_sm = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("quad"),
            source: wgpu::ShaderSource::Wgsl(include_str!("quad.wgsl").into()),
        });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals_buf.as_entire_binding() }],
        });
        let quad_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("quad"),
            bind_group_layouts: &[Some(&globals_layout)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4];
        let mk_quad = |blend: wgpu::BlendState, label: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&quad_layout),
                vertex: wgpu::VertexState {
                    module: &quad_sm,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Quad>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attrs,
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &quad_sm,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let quad_alpha = mk_quad(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING, "quad-alpha");
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let quad_add = mk_quad(wgpu::BlendState { color: add, alpha: add }, "quad-add");
        let inst_cap = 16384;
        let inst_buf = make_inst_buf(&device, inst_cap);

        // --- post pipelines
        let post_sm = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post"),
            source: wgpu::ShaderSource::Wgsl(include_str!("post.wgsl").into()),
        });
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
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[
                tex_entry(0),
                tex_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let post_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post"),
            bind_group_layouts: &[Some(&post_layout)],
            immediate_size: 0,
        });
        let mk_post = |entry: &str, fmt: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&post_pl),
                vertex: wgpu::VertexState {
                    module: &post_sm,
                    entry_point: Some("vs_full"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &post_sm,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: fmt,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let p_bright = mk_post("fs_bright", HDR);
        let p_blur = mk_post("fs_blur", HDR);
        let p_composite = mk_post("fs_composite", format);
        let p_image = mk_post("fs_image", HDR);
        let egui = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let ubuf = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<PostParams>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let u_bright = ubuf("u-bright");
        let u_blur_h: Vec<_> = (0..MAX_BLUR).map(|_| ubuf("u-blur-h")).collect();
        let u_blur_v: Vec<_> = (0..MAX_BLUR).map(|_| ubuf("u-blur-v")).collect();
        let u_composite = ubuf("u-composite");
        let u_image = ubuf("u-image");

        let targets = make_targets(
            &device, &post_layout, &sampler, &u_bright, &u_blur_h, &u_blur_v, &u_composite, config.width, config.height,
        );

        Ok(Self {
            egui,
            p_image,
            u_image,
            bg_image: None,
            surface,
            device,
            queue,
            config,
            present_modes: caps.present_modes,
            quad_alpha,
            quad_add,
            globals_buf,
            globals_bg,
            inst_buf,
            inst_cap,
            post_layout,
            sampler,
            p_bright,
            p_blur,
            p_composite,
            u_bright,
            u_blur_h,
            u_blur_v,
            u_composite,
            targets,
            info,
        })
    }

    /// Set or clear the background picture (RGBA8, sRGB).
    pub fn set_background(&mut self, img: Option<(u32, u32, Vec<u8>)>) {
        let Some((w, h, data)) = img else {
            self.bg_image = None;
            return;
        };
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("background"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            size,
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg-image"),
            layout: &self.post_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: self.u_image.as_entire_binding() },
            ],
        });
        self.bg_image = Some((bg, w as f32 / h.max(1) as f32));
    }

    fn draw_batches(&self, pass: &mut wgpu::RenderPass<'_>, batches: &[(Blend, Range<u32>)]) {
        pass.set_bind_group(0, &self.globals_bg, &[]);
        pass.set_vertex_buffer(0, self.inst_buf.slice(..));
        for (blend, range) in batches {
            if range.is_empty() {
                continue;
            }
            pass.set_pipeline(match blend {
                Blend::Alpha => &self.quad_alpha,
                Blend::Add => &self.quad_add,
            });
            pass.draw(0..4, range.clone());
        }
    }

    /// Upload new/changed menu textures. Call before acquiring the frame.
    pub fn ui_upload(&mut self, t: &mut egui::TexturesDelta) {
        for (id, deltas) in t.set.drain() {
            for delta in deltas.iter() {
                if std::env::var("PV_DEBUG_UI").is_ok() {
                    crate::log!("ui tex {:?} size {:?} pos {:?}", id, delta.image.size(), delta.pos);
                }
                self.egui.update_texture(&self.device, &self.queue, id, delta);
            }
        }
    }

    /// Release menu textures egui no longer needs. Call after the frame is submitted (or skipped).
    pub fn ui_free(&mut self, t: &mut egui::TexturesDelta) {
        for id in t.free.drain() {
            self.egui.free_texture(&id);
        }
        t.clear();
    }

    pub fn has_background(&self) -> bool {
        self.bg_image.is_some()
    }

    pub fn max_texture_side(&self) -> usize {
        self.device.limits().max_texture_dimension_2d as usize
    }

    pub fn present_mode(&self) -> wgpu::PresentMode {
        self.config.present_mode
    }

    pub fn reconfigure(&mut self, s: &Settings) {
        let pm = pick_present_mode(&s.display.present_mode, &self.present_modes);
        let lat = s.display.frame_latency.clamp(1, 3);
        if pm != self.config.present_mode || lat != self.config.desired_maximum_frame_latency {
            self.config.present_mode = pm;
            self.config.desired_maximum_frame_latency = lat;
            self.surface.configure(&self.device, &self.config);
        }
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
        self.targets = make_targets(
            &self.device,
            &self.post_layout,
            &self.sampler,
            &self.u_bright,
            &self.u_blur_h,
            &self.u_blur_v,
            &self.u_composite,
            w,
            h,
        );
    }

    /// Acquire the next swapchain image. This is where vsync/back-pressure blocks, so the caller
    /// should sample input *after* this returns.
    pub fn acquire(&mut self) -> Option<wgpu::SurfaceTexture> {
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) => Some(t),
            wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                drop(t);
                self.surface.configure(&self.device, &self.config);
                None
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                None
            }
            _ => None,
        }
    }

    pub fn render(&mut self, frame: wgpu::SurfaceTexture, list: &DrawList, s: &Settings, time: f32, ui: Option<UiPaint>) {
        let (w, h) = (self.config.width, self.config.height);
        self.queue.write_buffer(
            &self.globals_buf,
            0,
            bytemuck::bytes_of(&Globals { screen: [w as f32, h as f32], time, pad: 0.0 }),
        );
        if list.quads.len() > self.inst_cap {
            self.inst_cap = list.quads.len().next_power_of_two();
            self.inst_buf = make_inst_buf(&self.device, self.inst_cap);
        }
        if !list.quads.is_empty() {
            self.queue.write_buffer(&self.inst_buf, 0, bytemuck::cast_slice(&list.quads));
        }

        let bloom_on = s.bloom.enabled && s.bloom.intensity > 0.0;
        let iters = s.bloom.radius.clamp(1, MAX_BLUR as u32) as usize;
        let (hw, hh) = self.targets.half_size;
        let half_texel = [1.0 / hw as f32, 1.0 / hh as f32];
        let base = PostParams {
            threshold: s.bloom.threshold,
            knee: s.bloom.soft_knee.max(0.001),
            intensity: if bloom_on { s.bloom.intensity } else { 0.0 },
            exposure: s.post.exposure,
            vignette: s.post.vignette,
            tonemap: match s.post.tonemap.to_lowercase().as_str() {
                "none" => 0.0,
                "reinhard" => 2.0,
                _ => 1.0,
            },
            ..Default::default()
        };
        if bloom_on {
            let mut p = base;
            p.texel = [0.5 / w as f32, 0.5 / h as f32];
            self.queue.write_buffer(&self.u_bright, 0, bytemuck::bytes_of(&p));
            for i in 0..iters {
                let spread = 1.0 + i as f32 * 0.75;
                let mut ph = base;
                ph.texel = half_texel;
                ph.dir = [spread, 0.0];
                self.queue.write_buffer(&self.u_blur_h[i], 0, bytemuck::bytes_of(&ph));
                ph.dir = [0.0, spread];
                self.queue.write_buffer(&self.u_blur_v[i], 0, bytemuck::bytes_of(&ph));
            }
        }
        self.queue.write_buffer(&self.u_composite, 0, bytemuck::bytes_of(&base));
        if let Some((_, ia)) = &self.bg_image {
            let sa = w as f32 / h.max(1) as f32;
            let dir = if sa > *ia { [1.0, ia / sa] } else { [sa / ia, 1.0] };
            let p = PostParams { dir, intensity: s.background.image_brightness.max(0.0), ..Default::default() };
            self.queue.write_buffer(&self.u_image, 0, bytemuck::bytes_of(&p));
        }

        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        {
            let mut pass = begin(&mut enc, &self.targets.scene, "scene");
            if let Some((bg, _)) = &self.bg_image {
                pass.set_pipeline(&self.p_image);
                pass.set_bind_group(0, bg, &[]);
                pass.draw(0..3, 0..1);
            }
            let split = list.overlay_from.unwrap_or(list.batches.len());
            self.draw_batches(&mut pass, &list.batches[..split]);
        }
        if bloom_on {
            fullscreen(&mut enc, &self.targets.half_a, &self.p_bright, &self.targets.bg_bright, "bright");
            for i in 0..iters {
                fullscreen(&mut enc, &self.targets.half_b, &self.p_blur, &self.targets.bg_blur_h[i], "blur-h");
                fullscreen(&mut enc, &self.targets.half_a, &self.p_blur, &self.targets.bg_blur_v[i], "blur-v");
            }
        }
        if let Some(split) = list.overlay_from {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.scene,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.draw_batches(&mut pass, &list.batches[split..]);
        }
        fullscreen(&mut enc, &view, &self.p_composite, &self.targets.bg_composite, "composite");
        let mut extra_cmds = Vec::new();
        if let Some(ui) = &ui {
            if !ui.prims.is_empty() {
                let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: ui.ppp };
                extra_cmds = self.egui.update_buffers(&self.device, &self.queue, &mut enc, &ui.prims, &sd);
                let mut pass = enc
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("ui"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    })
                    .forget_lifetime();
                self.egui.render(&mut pass, &ui.prims, &sd);
            }
        }
        extra_cmds.push(enc.finish());
        self.queue.submit(extra_cmds);
        if let Some(mut ui) = ui {
            self.ui_free(&mut ui.textures);
        }
        self.queue.present(frame);
    }
}

fn begin<'a>(enc: &'a mut wgpu::CommandEncoder, target: &'a wgpu::TextureView, label: &'a str) -> wgpu::RenderPass<'a> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

fn fullscreen(
    enc: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    pipe: &wgpu::RenderPipeline,
    bg: &wgpu::BindGroup,
    label: &str,
) {
    let mut pass = begin(enc, target, label);
    pass.set_pipeline(pipe);
    pass.set_bind_group(0, bg, &[]);
    pass.draw(0..3, 0..1);
}

fn pick_present_mode(want: &str, avail: &[wgpu::PresentMode]) -> wgpu::PresentMode {
    use wgpu::PresentMode::*;
    let order: &[wgpu::PresentMode] = match want.to_lowercase().as_str() {
        "fifo" | "vsync" => &[Fifo],
        "mailbox" => &[Mailbox, Immediate, Fifo],
        "auto" => &[Mailbox, Fifo],
        _ => &[Immediate, Mailbox, Fifo],
    };
    order.iter().copied().find(|m| avail.contains(m)).unwrap_or(Fifo)
}

fn make_inst_buf(device: &wgpu::Device, cap: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("instances"),
        size: (cap * std::mem::size_of::<Quad>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn make_tex(device: &wgpu::Device, w: u32, h: u32, label: &str) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

#[allow(clippy::too_many_arguments)]
fn make_targets(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    u_bright: &wgpu::Buffer,
    u_blur_h: &[wgpu::Buffer],
    u_blur_v: &[wgpu::Buffer],
    u_composite: &wgpu::Buffer,
    w: u32,
    h: u32,
) -> Targets {
    let scene = make_tex(device, w, h, "scene");
    let half_size = ((w / 2).max(1), (h / 2).max(1));
    let half_a = make_tex(device, half_size.0, half_size.1, "half-a");
    let half_b = make_tex(device, half_size.0, half_size.1, "half-b");
    let bg = |a: &wgpu::TextureView, b: &wgpu::TextureView, u: &wgpu::Buffer| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(a) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(b) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: u.as_entire_binding() },
            ],
        })
    };
    Targets {
        bg_bright: bg(&scene, &scene, u_bright),
        bg_blur_h: u_blur_h.iter().map(|u| bg(&half_a, &half_a, u)).collect(),
        bg_blur_v: u_blur_v.iter().map(|u| bg(&half_b, &half_b, u)).collect(),
        bg_composite: bg(&scene, &half_a, u_composite),
        scene,
        half_a,
        half_b,
        half_size,
    }
}
