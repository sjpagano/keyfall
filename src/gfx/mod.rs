//! wgpu renderer: instanced quads into an HDR target, GPU smoke, mip-chain bloom, lens streaks,
//! tonemapped composite.

pub mod fluid;
pub mod glyphs;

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
pub const K_STREAK: f32 = 9.0;
pub const K_SKY: f32 = 10.0;
pub const K_STAR: f32 = 11.0;
pub const K_CONFETTI: f32 = 12.0;
pub const K_INK: f32 = 13.0;
pub const K_GLYPH: f32 = 14.0;
pub const K_INKSHAPE: f32 = 15.0;
pub const K_HAND: f32 = 16.0;
pub const K_HAND_SHADOW: f32 = 17.0;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable, Default)]
pub struct Quad {
    pub rect: [f32; 4],
    pub color: [f32; 4],
    pub params: [f32; 4],
    pub extra: [f32; 4],
    /// notes: outline width px, outline brightness
    pub extra2: [f32; 4],
    /// notes: anchor y px (moves with the note), seed 0..1, sounding 0..1, keyboard edge y px
    pub extra3: [f32; 4],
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
    /// Smoke is drawn just before this batch (after the background).
    pub smoke_at: Option<usize>,
    pub vel_splats: Vec<fluid::Splat>,
    pub dye_splats: Vec<fluid::Splat>,
    /// Seconds since the previous frame (for the smoke simulation).
    pub dt: f32,
    /// Where light shafts radiate from (px), and which way the keyboard is (+1 below, -1 above).
    pub light: [f32; 2],
    pub light_dir: f32,
    /// 0..~1.5: how hard the glitch effect is hitting this frame
    pub glitch: f32,
    /// A band (y from..to, px) kept free of glow, under an opaque overlay panel.
    pub glow_mask: Option<(f32, f32)>,
    /// Batches before this index are the background (sky, gradient).
    pub bg_end: usize,
    /// The playing hands' joints for the shader (see hands.rs), when hands are shown.
    pub hands: Option<Box<crate::hands::Packed>>,
}

impl DrawList {
    /// Stack several scenes' draw lists into this one, one band each (Play together: a piano per
    /// player). `bands[i]` = (list, y offset in px). The first band's background is stretched by
    /// `bg_stretch` to fill the window; the others' backgrounds are left out.
    pub fn stack(&mut self, bands: &[(&DrawList, f32)], bg_stretch: f32) {
        self.clear();
        let Some(&(first, oy0)) = bands.first() else { return };
        self.dt = first.dt;
        self.light = [first.light[0], first.light[1] + oy0];
        self.light_dir = first.light_dir;
        self.glitch = first.glitch;
        self.glow_mask = first.glow_mask.map(|(a, b)| (a + oy0, b + oy0));
        let push = |dst: &mut DrawList, src: &DrawList, range: std::ops::Range<usize>, f: &dyn Fn(&mut Quad)| {
            for &(blend, ref r) in &src.batches[range] {
                let start = dst.quads.len() as u32;
                for q in &src.quads[r.start as usize..r.end as usize] {
                    let mut q = *q;
                    f(&mut q);
                    dst.quads.push(q);
                }
                dst.batches.push((blend, start..dst.quads.len() as u32));
            }
        };
        let shift = |oy: f32| {
            move |q: &mut Quad| {
                q.rect[1] += oy;
                if q.extra3[3] > 0.0 {
                    q.extra3[0] += oy;
                    q.extra3[3] += oy;
                }
            }
        };
        let bg_end = first.bg_end.min(first.batches.len());
        push(self, first, 0..bg_end, &|q: &mut Quad| {
            q.rect[1] *= bg_stretch;
            q.rect[3] *= bg_stretch;
        });
        for (i, &(src, oy)) in bands.iter().enumerate() {
            let pre_end = src.overlay_from.unwrap_or(src.batches.len()).min(src.batches.len());
            let from = src.bg_end.min(pre_end);
            if i == 0 {
                if let Some(sm) = src.smoke_at.filter(|&k| k >= from && k < pre_end) {
                    self.smoke_at = Some(self.batches.len() + (sm - from));
                }
            }
            push(self, src, from..pre_end, &shift(oy));
            for sp in &src.vel_splats {
                self.vel_splats.push(fluid::Splat { pos_r: [sp.pos_r[0], sp.pos_r[1] + oy, sp.pos_r[2], sp.pos_r[3]], value: sp.value });
            }
            for sp in &src.dye_splats {
                self.dye_splats.push(fluid::Splat { pos_r: [sp.pos_r[0], sp.pos_r[1] + oy, sp.pos_r[2], sp.pos_r[3]], value: sp.value });
            }
        }
        for &(src, oy) in bands {
            if let Some(o) = src.overlay_from.filter(|&o| o < src.batches.len()) {
                if self.overlay_from.is_none() {
                    self.overlay_from = Some(self.batches.len());
                }
                push(self, src, o..src.batches.len(), &shift(oy));
            }
        }
    }

    pub fn clear(&mut self) {
        self.quads.clear();
        self.batches.clear();
        self.overlay_from = None;
        self.smoke_at = None;
        self.glow_mask = None;
        self.hands = None;
        self.bg_end = 0;
        self.vel_splats.clear();
        self.dye_splats.clear();
    }
    /// Mark where the smoke layer goes (between what's already pushed and what comes next).
    pub fn mark_smoke(&mut self) {
        let n = self.quads.len() as u32;
        self.batches.push((Blend::Alpha, n..n));
        self.smoke_at = Some(self.batches.len() - 1);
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
    /// note texture: kind, amount, scale px, speed
    tex: [f32; 4],
    /// note shading: bevel, inner glow, approach glow, contact flash
    shade: [f32; 4],
    /// approach range px, unused
    shade2: [f32; 4],
    /// screen-height note colors: top rgb + on, bottom rgb + note area px
    vgrad0: [f32; 4],
    vgrad1: [f32; 4],
    /// note glow color override (w = on)
    glowc: [f32; 4],
    /// note outline color override (w = on)
    rimc: [f32; 4],
    /// pressed-key gradient stops back to front (w of the first = number of stops)
    kp: [[f32; 4]; 4],
    /// key look: flat, unused...
    keys: [f32; 4],
    hands: crate::hands::Packed,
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
    scatter: f32,
    time: f32,
    streaks: f32,
    chromatic: f32,
    grain: f32,
    saturation: f32,
    contrast: f32,
    dither: f32,
    /// composite: light shaft gain, lens dirt amount
    pad2: [f32; 2],
    tint: [f32; 4],
    /// scanlines, pixel size, posterize levels, glitch level
    fx: [f32; 4],
    /// duotone amount
    fx2: [f32; 4],
    duo_lo: [f32; 4],
    duo_hi: [f32; 4],
    /// composite: frosted-glass panels (x0, y0, x1, y1 in pixels)
    glass: [[f32; 4]; 6],
    /// their corner radii (six), then the number of panels
    glass_r: [[f32; 4]; 2],
}

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const MAX_MIPS: usize = 8;
const STREAK_PASSES: usize = 3;
const GLASS_LEVELS: usize = 3;

struct Targets {
    scene: wgpu::TextureView,
    bg_bright: wgpu::BindGroup,
    /// mips[0] is half resolution, each next one half again
    mips: Vec<(wgpu::TextureView, (u32, u32))>,
    /// bg_down[i] reads mips[i] (writes mips[i+1]); bg_up[i] reads mips[i+1] (adds into mips[i])
    bg_down: Vec<wgpu::BindGroup>,
    bg_up: Vec<wgpu::BindGroup>,
    streak: [wgpu::TextureView; 2],
    streak_size: (u32, u32),
    /// first reads mips[1], then ping-pong
    bg_streak: Vec<wgpu::BindGroup>,
    shafts: wgpu::TextureView,
    bg_shafts: wgpu::BindGroup,
    bg_composite: wgpu::BindGroup,
    /// the scene at 1/2, 1/4 and 1/8 size, blurred, for frosted-glass menus
    glass: Vec<(wgpu::TextureView, (u32, u32))>,
    bg_glass: Vec<wgpu::BindGroup>,
}

/// An off-screen render target for video export.
pub struct Offscreen {
    pub w: u32,
    pub h: u32,
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    buf: wgpu::Buffer,
    row: u32,
    targets: Option<Targets>,
    fluid: Option<fluid::Fluid>,
    pub bgra: bool,
}

/// egui output for one frame.
pub struct UiPaint {
    pub prims: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    pub ppp: f32,
    /// frosted-glass areas under the menus: x0, y0, x1, y1, corner radius (pixels)
    pub glass: Vec<[f32; 5]>,
}

pub struct Gfx {
    egui: egui_wgpu::Renderer,
    p_image: wgpu::RenderPipeline,
    u_image: wgpu::Buffer,
    bg_image: Option<(wgpu::BindGroup, f32)>,
    /// the background texture, kept so video frames can be written into it
    bg_tex: Option<wgpu::Texture>,
    /// draw the background picture with this screen-to-picture mapping (scale, offset, brightness)
    /// instead of filling the window: a tutorial video lined up with the keyboard
    pub image_view: Option<([f32; 2], [f32; 2], f32)>,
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
    p_composite: wgpu::RenderPipeline,
    p_down: wgpu::RenderPipeline,
    p_up: wgpu::RenderPipeline,
    p_streak: wgpu::RenderPipeline,
    p_shafts: wgpu::RenderPipeline,
    u_shafts: wgpu::Buffer,
    dirt: wgpu::TextureView,
    u_bright: wgpu::Buffer,
    u_down: Vec<wgpu::Buffer>,
    u_glass: Vec<wgpu::Buffer>,
    u_up: Vec<wgpu::Buffer>,
    u_streak: Vec<wgpu::Buffer>,
    u_composite: wgpu::Buffer,
    targets: Targets,
    fluid: Option<fluid::Fluid>,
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
        // The menus are drawn through a plain (non-sRGB) view of the screen, as egui expects, so
        // their see-through fills blend the way they were designed instead of washing out.
        let ui_format = if format.is_srgb() && adapter.get_downlevel_capabilities().flags.contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS) {
            config.view_formats = vec![format.remove_srgb_suffix()];
            format.remove_srgb_suffix()
        } else {
            format
        };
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
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // note-label glyph atlas (signed distance field)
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
            ],
        });
        let glyph_size = wgpu::Extent3d { width: glyphs::ATLAS_W, height: glyphs::ATLAS_H, depth_or_array_layers: 1 };
        let glyph_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyphs"),
            size: glyph_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &glyph_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            glyphs::ATLAS,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(glyphs::ATLAS_W), rows_per_image: Some(glyphs::ATLAS_H) },
            glyph_size,
        );
        let glyph_view = glyph_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let glyph_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("glyphs"),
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
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&glyph_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&glyph_sampler) },
            ],
        });
        let quad_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("quad"),
            bind_group_layouts: &[Some(&globals_layout)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4];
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
                tex_entry(4),
                tex_entry(5),
                tex_entry(6),
                tex_entry(7),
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
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let mk_post_b = |entry: &str, fmt: wgpu::TextureFormat, blend: Option<wgpu::BlendState>| {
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
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let mk_post = |entry: &str, fmt: wgpu::TextureFormat| mk_post_b(entry, fmt, None);
        let p_bright = mk_post("fs_bright", HDR);
        let p_down = mk_post("fs_down", HDR);
        let p_up = mk_post_b("fs_up", HDR, Some(wgpu::BlendState { color: add, alpha: add }));
        let p_streak = mk_post("fs_streak", HDR);
        let p_shafts = mk_post("fs_shafts", HDR);
        let p_composite = mk_post("fs_composite", format);
        let p_image = mk_post("fs_image", HDR);
        let egui = egui_wgpu::Renderer::new(&device, ui_format, egui_wgpu::RendererOptions::default());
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
        let u_down: Vec<_> = (0..MAX_MIPS).map(|_| ubuf("u-down")).collect();
        let u_up: Vec<_> = (0..MAX_MIPS).map(|_| ubuf("u-up")).collect();
        let u_streak: Vec<_> = (0..STREAK_PASSES).map(|_| ubuf("u-streak")).collect();
        let u_composite = ubuf("u-composite");
        let u_image = ubuf("u-image");
        let u_shafts = ubuf("u-shafts");
        let u_glass: Vec<_> = (0..GLASS_LEVELS).map(|_| ubuf("u-glass")).collect();
        let dirt = make_dirt(&device, &queue);

        let targets = make_targets(
            &device,
            &post_layout,
            &sampler,
            &u_bright,
            &u_down,
            &u_up,
            &u_streak,
            &u_composite,
            &u_shafts,
            &u_glass,
            &dirt,
            config.width,
            config.height,
        );

        Ok(Self {
            egui,
            p_image,
            u_image,
            bg_image: None,
            bg_tex: None,
            image_view: None,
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
            p_composite,
            p_down,
            p_up,
            p_streak,
            p_shafts,
            u_shafts,
            u_glass,
            dirt,
            u_bright,
            u_down,
            u_up,
            u_streak,
            u_composite,
            targets,
            fluid: None,
            info,
        })
    }

    /// Set or clear the background picture (RGBA8, sRGB).
    pub fn set_background(&mut self, img: Option<(u32, u32, Vec<u8>)>) {
        let Some((w, h, data)) = img else {
            self.bg_image = None;
            self.bg_tex = None;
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
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: self.u_image.as_entire_binding() },
            ],
        });
        self.bg_image = Some((bg, w as f32 / h.max(1) as f32));
        self.bg_tex = Some(tex);
    }

    /// Replace the background picture's pixels (a video frame). Same size: just an upload.
    pub fn update_background(&mut self, w: u32, h: u32, data: &[u8]) {
        match &self.bg_tex {
            Some(tex) if tex.width() == w && tex.height() == h => {
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
                    wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                );
            }
            _ => self.set_background(Some((w, h, data.to_vec()))),
        }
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

    /// Drop simulation state (smoke) so a new look starts clean.
    pub fn reset_effects(&mut self) {
        self.fluid = None;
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
            &self.u_down,
            &self.u_up,
            &self.u_streak,
            &self.u_composite,
            &self.u_shafts,
            &self.u_glass,
            &self.dirt,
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
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let ui_view = frame.texture.create_view(&wgpu::TextureViewDescriptor { format: self.config.view_formats.first().copied(), ..Default::default() });
        let (w, h) = (self.config.width, self.config.height);
        self.render_view(&view, Some(&ui_view), w, h, list, s, time, ui);
        self.queue.present(frame);
    }

    /// Start rendering off screen at w x h (video export). Uses its own bloom targets and smoke.
    pub fn offscreen(&self, w: u32, h: u32) -> Offscreen {
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("export"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let row = (w * 4).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("export-readback"),
            size: row as u64 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let targets = make_targets(
            &self.device,
            &self.post_layout,
            &self.sampler,
            &self.u_bright,
            &self.u_down,
            &self.u_up,
            &self.u_streak,
            &self.u_composite,
            &self.u_shafts,
            &self.u_glass,
            &self.dirt,
            w,
            h,
        );
        let bgra = matches!(self.config.format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
        Offscreen { w, h, tex, view, buf, row, targets: Some(targets), fluid: None, bgra }
    }

    /// Render a look's preview picture: like `render_offscreen`, without the user's background picture.
    pub fn render_preview(&mut self, off: &mut Offscreen, list: &DrawList, s: &Settings, time: f32, out: &mut Vec<u8>) {
        let bg = self.bg_image.take();
        self.render_offscreen(off, list, s, time, out);
        self.bg_image = bg;
    }

    /// Render one frame off screen and read it back as tightly packed 4-byte pixels
    /// (BGRA if `off.bgra`, else RGBA).
    pub fn render_offscreen(&mut self, off: &mut Offscreen, list: &DrawList, s: &Settings, time: f32, out: &mut Vec<u8>) {
        let Some(mut t) = off.targets.take() else { return };
        std::mem::swap(&mut self.targets, &mut t);
        std::mem::swap(&mut self.fluid, &mut off.fluid);
        let view = off.view.clone();
        self.render_view(&view, None, off.w, off.h, list, s, time, None);
        std::mem::swap(&mut self.fluid, &mut off.fluid);
        std::mem::swap(&mut self.targets, &mut t);
        off.targets = Some(t);
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("export-copy") });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &off.tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: &off.buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(off.row), rows_per_image: Some(off.h) },
            },
            wgpu::Extent3d { width: off.w, height: off.h, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        let slice = off.buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        {
            let Ok(data) = slice.get_mapped_range() else {
                off.buf.unmap();
                return;
            };
            out.clear();
            out.reserve((off.w * off.h * 4) as usize);
            for y in 0..off.h as usize {
                let r = y * off.row as usize;
                out.extend_from_slice(&data[r..r + off.w as usize * 4]);
            }
        }
        off.buf.unmap();
    }

    /// Render one frame of the scene (and the menu, if given) into `view` at w x h.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    fn render_view(&mut self, view: &wgpu::TextureView, ui_view: Option<&wgpu::TextureView>, w: u32, h: u32, list: &DrawList, s: &Settings, time: f32, ui: Option<UiPaint>) {
        self.queue.write_buffer(
            &self.globals_buf,
            0,
            bytemuck::bytes_of(&note_globals(s, [w as f32, h as f32], time, list.hands.as_deref())),
        );
        if list.quads.len() > self.inst_cap {
            self.inst_cap = list.quads.len().next_power_of_two();
            self.inst_buf = make_inst_buf(&self.device, self.inst_cap);
        }
        if !list.quads.is_empty() {
            self.queue.write_buffer(&self.inst_buf, 0, bytemuck::cast_slice(&list.quads));
        }

        let bloom_on = s.bloom.enabled && s.bloom.intensity > 0.0;
        let streaks_on = s.post.streaks > 0.0 && s.bloom.radius >= 2 && self.targets.mips.len() > 1;
        let levels = (s.bloom.radius.clamp(1, MAX_MIPS as u32) as usize).min(self.targets.mips.len());
        let scatter = s.bloom.scatter.clamp(0.0, 1.0);
        // keep overall bloom energy roughly constant as levels/scatter change
        let norm: f32 = (0..levels).map(|i| scatter.powi(i as i32)).sum::<f32>().max(1.0);
        let tint = crate::scene::hex(&s.post.streak_tint);
        let base = PostParams {
            threshold: s.bloom.threshold,
            knee: s.bloom.soft_knee.max(0.001),
            intensity: if bloom_on { s.bloom.intensity * 1.6 / norm.sqrt() } else { 0.0 },
            exposure: s.post.exposure,
            vignette: s.post.vignette,
            tonemap: match s.post.tonemap.to_lowercase().as_str() {
                "none" => 0.0,
                "reinhard" => 2.0,
                _ => 1.0,
            },
            scatter,
            time,
            streaks: if streaks_on && bloom_on { s.post.streaks } else { 0.0 },
            chromatic: s.post.chromatic.max(0.0),
            grain: s.post.grain.max(0.0),
            saturation: s.post.saturation.max(0.0),
            contrast: s.post.contrast.clamp(0.2, 3.0),
            dither: 1.0 / 255.0,
            tint: [tint[0], tint[1], tint[2], 1.0],
            ..Default::default()
        };
        let shafts_on = bloom_on && s.post.light_shafts > 0.0 && self.targets.mips.len() > 1;
        let mut comp = base;
        let dlo = crate::scene::hex(&s.post.duotone_dark);
        let dhi = crate::scene::hex(&s.post.duotone_light);
        comp.fx = [
            s.post.scanlines.max(0.0),
            if s.post.pixelate >= 1.5 { s.post.pixelate.min(64.0) } else { 0.0 },
            if s.post.posterize >= 2 { s.post.posterize.min(64) as f32 + 1.0 } else { 0.0 },
            list.glitch,
        ];
        comp.fx2 = match list.glow_mask {
            Some((a, b)) => [s.post.duotone.clamp(0.0, 1.0), a / h as f32, b / h as f32, 3.0 / h as f32],
            None => [s.post.duotone.clamp(0.0, 1.0), 3.0, 3.0, 0.5],
        };
        comp.duo_lo = [dlo[0], dlo[1], dlo[2], 1.0];
        comp.duo_hi = [dhi[0], dhi[1], dhi[2], 1.0];
        let glass_n = ui.as_ref().map_or(0, |u| u.glass.len().min(6));
        if let Some(u) = &ui {
            for (i, g) in u.glass.iter().take(6).enumerate() {
                comp.glass[i] = [g[0], g[1], g[2], g[3]];
                comp.glass_r[i / 4][i % 4] = g[4];
            }
        }
        comp.glass_r[1][2] = glass_n as f32;
        if glass_n > 0 {
            for i in 0..GLASS_LEVELS {
                let (sw, sh) = if i == 0 { (w, h) } else { self.targets.glass[i - 1].1 };
                let pg = PostParams { texel: [1.0 / sw as f32, 1.0 / sh as f32], ..Default::default() };
                self.queue.write_buffer(&self.u_glass[i], 0, bytemuck::bytes_of(&pg));
            }
        }
        comp.pad2 = [if shafts_on { s.post.light_shafts * 1.5 } else { 0.0 }, if bloom_on { s.post.lens_dirt.max(0.0) } else { 0.0 }];
        if bloom_on {
            let mut p = base;
            p.texel = [0.5 / w as f32, 0.5 / h as f32];
            self.queue.write_buffer(&self.u_bright, 0, bytemuck::bytes_of(&p));
            for i in 0..levels.saturating_sub(1) {
                let (sw, sh) = self.targets.mips[i].1;
                let mut pd = base;
                pd.texel = [1.0 / sw as f32, 1.0 / sh as f32];
                self.queue.write_buffer(&self.u_down[i], 0, bytemuck::bytes_of(&pd));
                let (sw, sh) = self.targets.mips[i + 1].1;
                let mut pu = base;
                pu.texel = [1.0 / sw as f32, 1.0 / sh as f32];
                self.queue.write_buffer(&self.u_up[i], 0, bytemuck::bytes_of(&pu));
            }
            if streaks_on {
                let (sw, sh) = self.targets.streak_size;
                for i in 0..STREAK_PASSES {
                    let mut ps = base;
                    ps.texel = [1.0 / sw as f32, 1.0 / sh as f32];
                    ps.dir = [[1.5, 4.0, 11.0][i], 0.0];
                    self.queue.write_buffer(&self.u_streak[i], 0, bytemuck::bytes_of(&ps));
                }
            }
        }
        self.queue.write_buffer(&self.u_composite, 0, bytemuck::bytes_of(&comp));
        if shafts_on {
            let mut ps = base;
            ps.dir = [list.light[0] / w as f32, list.light[1] / h as f32];
            ps.scatter = s.post.shaft_length.clamp(0.05, 1.0);
            ps.intensity = 1.0;
            self.queue.write_buffer(&self.u_shafts, 0, bytemuck::bytes_of(&ps));
        }
        if let Some((_, ia)) = &self.bg_image {
            let sa = w as f32 / h.max(1) as f32;
            let dir = if sa > *ia { [1.0, ia / sa] } else { [sa / ia, 1.0] };
            let p = match self.image_view {
                Some((scale, off, k)) => PostParams { dir: scale, texel: off, intensity: k.max(0.0), ..Default::default() },
                None => PostParams { dir, texel: [0.5 - 0.5 * dir[0], 0.5 - 0.5 * dir[1]], intensity: s.background.image_brightness.max(0.0), ..Default::default() },
            };
            self.queue.write_buffer(&self.u_image, 0, bytemuck::bytes_of(&p));
        }

        // smoke simulation state
        let smoke_on = s.smoke.enabled && list.smoke_at.is_some();
        if smoke_on {
            let div = if s.smoke.quality >= 2 { 2 } else { 4 };
            if !self.fluid.as_ref().map(|f| f.matches(w, h, div)).unwrap_or(false) {
                self.fluid = Some(fluid::Fluid::new(&self.device, w, h, div, HDR));
            }
        } else {
            self.fluid = None;
        }

        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        let smoke_bg = if let Some(f) = self.fluid.as_mut() {
            let prm = fluid::Params {
                dt: list.dt,
                linger: s.smoke.linger,
                swirl: s.smoke.swirl,
                intensity: s.smoke.intensity,
                shading: s.smoke.shading,
                light_dir: if list.light_dir < 0.0 { -1.0 } else { 1.0 },
            };
            f.step(&self.device, &self.queue, &mut enc, &list.vel_splats, &list.dye_splats, &prm);
            Some(f.show_bg(&self.device))
        } else {
            None
        };
        {
            let mut pass = begin(&mut enc, &self.targets.scene, "scene");
            if let Some((bg, _)) = &self.bg_image {
                pass.set_pipeline(&self.p_image);
                pass.set_bind_group(0, bg, &[]);
                pass.draw(0..3, 0..1);
            }
            let split = list.overlay_from.unwrap_or(list.batches.len());
            match (list.smoke_at, &smoke_bg, &self.fluid) {
                (Some(at), Some(bg), Some(f)) if at <= split => {
                    self.draw_batches(&mut pass, &list.batches[..at]);
                    pass.set_pipeline(if s.smoke.mode.eq_ignore_ascii_case("ink") { &f.p_show_ink } else { &f.p_show });
                    pass.set_bind_group(0, bg, &[]);
                    pass.draw(0..3, 0..1);
                    self.draw_batches(&mut pass, &list.batches[at..split]);
                }
                _ => self.draw_batches(&mut pass, &list.batches[..split]),
            }
        }
        if bloom_on {
            let t = &self.targets;
            fullscreen(&mut enc, &t.mips[0].0, &self.p_bright, &t.bg_bright, "bright");
            for i in 0..levels.saturating_sub(1) {
                fullscreen(&mut enc, &t.mips[i + 1].0, &self.p_down, &t.bg_down[i], "bloom-down");
            }
            if shafts_on {
                fullscreen(&mut enc, &t.shafts, &self.p_shafts, &t.bg_shafts, "shafts");
            }
            if streaks_on && t.mips.len() > 1 {
                for i in 0..STREAK_PASSES {
                    fullscreen(&mut enc, &t.streak[(i + 1) % 2], &self.p_streak, &t.bg_streak[i], "streak");
                }
            }
            for i in (0..levels.saturating_sub(1)).rev() {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("bloom-up"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &t.mips[i].0,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.p_up);
                pass.set_bind_group(0, &t.bg_up[i], &[]);
                pass.draw(0..3, 0..1);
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
        if glass_n > 0 {
            for i in 0..GLASS_LEVELS {
                fullscreen(&mut enc, &self.targets.glass[i].0, &self.p_down, &self.targets.bg_glass[i], "glass-blur");
            }
        }
        fullscreen(&mut enc, view, &self.p_composite, &self.targets.bg_composite, "composite");
        let mut extra_cmds = Vec::new();
        if let Some(ui) = &ui {
            if !ui.prims.is_empty() {
                let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: ui.ppp };
                extra_cmds = self.egui.update_buffers(&self.device, &self.queue, &mut enc, &ui.prims, &sd);
                let mut pass = enc
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("ui"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: ui_view.unwrap_or(view),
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
        "mailbox" => &[Mailbox, Fifo],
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
    u_down: &[wgpu::Buffer],
    u_up: &[wgpu::Buffer],
    u_streak: &[wgpu::Buffer],
    u_composite: &wgpu::Buffer,
    u_shafts: &wgpu::Buffer,
    u_glass: &[wgpu::Buffer],
    dirt: &wgpu::TextureView,
    w: u32,
    h: u32,
) -> Targets {
    let scene = make_tex(device, w, h, "scene");
    let mut mips = Vec::new();
    let (mut mw, mut mh) = ((w / 2).max(1), (h / 2).max(1));
    for _ in 0..MAX_MIPS {
        mips.push((make_tex(device, mw, mh, "bloom-mip"), (mw, mh)));
        if mw < 8 || mh < 8 {
            break;
        }
        mw = (mw / 2).max(1);
        mh = (mh / 2).max(1);
    }
    let streak_size = mips.get(1).map(|m| m.1).unwrap_or(mips[0].1);
    let streak = [make_tex(device, streak_size.0, streak_size.1, "streak-a"), make_tex(device, streak_size.0, streak_size.1, "streak-b")];
    let shafts_size = mips.get(1).map(|m| m.1).unwrap_or(mips[0].1);
    let shafts = make_tex(device, shafts_size.0, shafts_size.1, "shafts");
    let mut glass = Vec::new();
    let (mut gw, mut gh) = (w, h);
    for _ in 0..GLASS_LEVELS {
        gw = (gw / 2).max(1);
        gh = (gh / 2).max(1);
        glass.push((make_tex(device, gw, gh, "glass"), (gw, gh)));
    }
    let glass_last = &glass[GLASS_LEVELS - 1].0;
    let bg5 = |a: &wgpu::TextureView,
               b: &wgpu::TextureView,
               c: &wgpu::TextureView,
               d: &wgpu::TextureView,
               e: &wgpu::TextureView,
               g: &wgpu::TextureView,
               u: &wgpu::Buffer| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(a) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(b) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(c) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(d) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(e) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(g) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: u.as_entire_binding() },
            ],
        })
    };
    let bg = |a: &wgpu::TextureView, b: &wgpu::TextureView, c: &wgpu::TextureView, u: &wgpu::Buffer| bg5(a, b, c, a, a, a, u);
    let n = mips.len();
    let bg_down = (0..n.saturating_sub(1)).map(|i| bg(&mips[i].0, &mips[i].0, &mips[i].0, &u_down[i])).collect();
    let bg_up = (0..n.saturating_sub(1)).map(|i| bg(&mips[i + 1].0, &mips[i + 1].0, &mips[i + 1].0, &u_up[i])).collect();
    let src = &mips.get(1).unwrap_or(&mips[0]).0;
    let bg_streak = (0..STREAK_PASSES)
        .map(|i| {
            let from = if i == 0 { src } else { &streak[i % 2] };
            bg(from, from, from, &u_streak[i])
        })
        .collect();
    // after STREAK_PASSES passes writing streak[(i+1)%2], the last result is in streak[STREAK_PASSES % 2]
    let bg_composite = bg5(&scene, &mips[0].0, &streak[STREAK_PASSES % 2], &shafts, dirt, glass_last, u_composite);
    let bg_shafts = bg(src, src, src, u_shafts);
    let bg_glass = (0..GLASS_LEVELS)
        .map(|i| {
            let from = if i == 0 { &scene } else { &glass[i - 1].0 };
            bg(from, from, from, &u_glass[i])
        })
        .collect();
    let bg_bright = bg(&scene, &scene, &scene, u_bright);
    Targets {
        glass,
        bg_glass,
        bg_bright,
        mips,
        bg_down,
        bg_up,
        streak,
        streak_size,
        bg_streak,
        shafts,
        bg_shafts,
        bg_composite,
        scene,
    }
}

use crate::scene::hex;

fn note_globals(s: &Settings, screen: [f32; 2], time: f32, hands: Option<&crate::hands::Packed>) -> Globals {
    let n = &s.notes;
    let tex = match n.texture.to_lowercase().as_str() {
        "facets" | "crystal" => 1.0,
        "plasma" | "energy" => 2.0,
        "marble" => 3.0,
        "frost" | "ice" => 4.0,
        "silk" => 5.0,
        "stardust" => 6.0,
        "caustics" | "ripples" | "water" => 7.0,
        _ => 0.0,
    };
    let area = crate::scene::Layout::new(s, screen[0], screen[1]).area;
    Globals {
        screen,
        time,
        pad: 0.0,
        tex: [tex, n.texture_amount.max(0.0), 22.0 * n.texture_scale.clamp(0.1, 10.0), n.texture_speed],
        shade: [n.bevel.max(0.0), n.inner_glow.max(0.0), n.approach_glow.max(0.0), n.contact_flash.max(0.0)],
        shade2: [(area * n.approach_range.clamp(0.01, 1.0)).max(4.0), 0.0, 0.0, 0.0],
        vgrad0: {
            let c = hex(&s.colors.screen_top);
            [c[0], c[1], c[2], if s.colors.scheme.eq_ignore_ascii_case("screen") { 1.0 } else { 0.0 }]
        },
        vgrad1: {
            let c = hex(&s.colors.screen_bottom);
            [c[0], c[1], c[2], area.max(1.0)]
        },
        glowc: opt_color(&n.glow_color),
        rimc: opt_color(&n.outline_color),
        kp: {
            let mut kp = [[0.0f32; 4]; 4];
            let stops: Vec<&String> = s.keys.press_colors.iter().filter(|c| !c.trim().is_empty()).take(4).collect();
            for (i, c) in stops.iter().enumerate() {
                let c = hex(c);
                kp[i] = [c[0], c[1], c[2], 0.0];
            }
            kp[0][3] = stops.len() as f32;
            kp
        },
        keys: [if s.keys.look.eq_ignore_ascii_case("flat") { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
        hands: hands.copied().unwrap_or([[0.0; 4]; crate::hands::HAND_VECS * 2]),
    }
}

fn opt_color(s: &str) -> [f32; 4] {
    if s.trim().is_empty() {
        [0.0; 4]
    } else {
        let c = hex(s);
        [c[0], c[1], c[2], 1.0]
    }
}

/// A procedurally generated "lens dirt" picture: soft bokeh discs, a few rings and faint smudges.
fn make_dirt(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let (w, h) = (640u32, 360u32);
    let mut px = vec![0.0f32; (w * h) as usize];
    let mut rng = 0x2545F4914F6CDD1Du64;
    let mut rnd = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng >> 40) as f32 / (1u64 << 24) as f32
    };
    let blob = |px: &mut Vec<f32>, cx: f32, cy: f32, r: f32, a: f32, ring: f32| {
        let (x0, x1) = ((cx - r - 2.0).max(0.0) as u32, ((cx + r + 2.0) as u32).min(w - 1));
        let (y0, y1) = ((cy - r - 2.0).max(0.0) as u32, ((cy + r + 2.0) as u32).min(h - 1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() / r;
                if d >= 1.0 {
                    continue;
                }
                let disc = 1.0 - ((d - 0.82) / 0.18).clamp(0.0, 1.0).powi(2);
                let rim = (-((d - 0.9) / 0.06).powi(2)).exp() * ring;
                px[(y * w + x) as usize] += a * (disc * (1.0 - ring * 0.6) + rim);
            }
        }
    };
    // large faint smudges
    for _ in 0..10 {
        let (x, y) = (rnd() * w as f32, rnd() * h as f32);
        blob(&mut px, x, y, 60.0 + rnd() * 110.0, 0.05 + rnd() * 0.06, 0.0);
    }
    // bokeh discs, more toward the edges of the frame
    for _ in 0..170 {
        let (x, y) = (rnd() * w as f32, rnd() * h as f32);
        let e = (((x / w as f32 - 0.5).abs() * 2.0).max((y / h as f32 - 0.5).abs() * 2.0)).powf(1.5);
        let r = 3.0 + rnd().powi(3) * 30.0;
        let a = (0.10 + rnd() * 0.35) * (0.35 + 0.65 * e);
        let ring = if rnd() < 0.3 { 0.8 } else { 0.0 };
        blob(&mut px, x, y, r, a, ring);
    }
    let data: Vec<u8> = px
        .iter()
        .flat_map(|v| {
            let b = (v.min(1.0) * 255.0) as u8;
            [b, b, b, 255]
        })
        .collect();
    let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lens-dirt"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &data,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
        size,
    );
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

#[cfg(test)]
mod stack_tests {
    use super::*;

    fn band(note_y: f32) -> DrawList {
        let mut l = DrawList::default();
        l.begin(Blend::Alpha);
        l.push(Quad { rect: [0.0, 0.0, 100.0, 50.0], ..Default::default() }); // background
        l.bg_end = l.batches.len();
        let n = l.quads.len() as u32;
        l.batches.push((Blend::Alpha, n..n));
        l.push(Quad { rect: [10.0, note_y, 5.0, 10.0], extra3: [note_y, 0.0, 0.0, 40.0], ..Default::default() });
        l.begin_overlay(Blend::Alpha);
        l.push(Quad { rect: [0.0, 1.0, 1.0, 1.0], ..Default::default() });
        l
    }

    /// Bands land at their offsets, only the first band's background is kept (stretched to the
    /// window), and every band's overlay comes after every band's scene.
    #[test]
    fn stacked_bands() {
        let (a, b) = (band(20.0), band(30.0));
        let mut out = DrawList::default();
        out.stack(&[(&a, 50.0), (&b, 0.0)], 2.0);
        assert_eq!(out.quads.len(), 5);
        assert_eq!(out.quads[0].rect, [0.0, 0.0, 100.0, 100.0]);
        assert_eq!(out.quads[1].rect[1], 70.0);
        assert_eq!(out.quads[1].extra3[0], 70.0);
        assert_eq!(out.quads[1].extra3[3], 90.0);
        assert_eq!(out.quads[2].rect[1], 30.0);
        assert_eq!(out.quads[2].extra3[3], 40.0);
        let split = out.overlay_from.unwrap();
        let first_overlay = out.batches[split].1.start as usize;
        assert_eq!(first_overlay, 3);
        assert_eq!(out.quads[3].rect[1], 51.0);
        assert_eq!(out.quads[4].rect[1], 1.0);
    }
}
