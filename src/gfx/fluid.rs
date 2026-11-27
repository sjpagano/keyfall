//! GPU smoke: a small stable-fluids solver run in fragment passes at a fraction of the screen
//! resolution, then added into the HDR scene so it picks up bloom. Everything stays on the GPU;
//! the CPU only uploads a handful of splats per frame, so it doesn't touch input latency.

use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable, Default, Debug)]
pub struct Splat {
    /// x, y in screen px, radius x/y in px
    pub pos_r: [f32; 4],
    /// velocity (px/s in xy) or dye color (rgb). For velocity, w > 0 means "pull toward this
    /// velocity with strength w (0..1)" instead of adding to it.
    pub value: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable, Default)]
struct FP {
    texel: [f32; 2],
    dt: f32,
    vel_keep: f32,
    dye_keep: f32,
    swirl: f32,
    p_keep: f32,
    intensity: f32,
    screen: [f32; 2],
    pad: [f32; 2],
}

const FMT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const JACOBI: usize = 24;

pub struct Params {
    pub dt: f32,
    pub linger: f32,
    pub swirl: f32,
    pub intensity: f32,
    /// volumetric lighting amount 0..1
    pub shading: f32,
    /// +1 when the keyboard (the light) is below the smoke, -1 when above
    pub light_dir: f32,
}

struct Tex {
    view: wgpu::TextureView,
}

pub struct Fluid {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    ubuf: wgpu::Buffer,
    p_curl: wgpu::RenderPipeline,
    p_vort: wgpu::RenderPipeline,
    p_div: wgpu::RenderPipeline,
    p_pscale: wgpu::RenderPipeline,
    p_jacobi: wgpu::RenderPipeline,
    p_gradsub: wgpu::RenderPipeline,
    p_adv_vel: wgpu::RenderPipeline,
    p_adv_dye: wgpu::RenderPipeline,
    pub p_show: wgpu::RenderPipeline,
    /// ink mode: darkens the scene (multiplies by 1 - absorption)
    pub p_show_ink: wgpu::RenderPipeline,
    p_splat: wgpu::RenderPipeline,
    p_splat_set: wgpu::RenderPipeline,
    splat_buf: wgpu::Buffer,
    splat_cap: usize,
    size: (u32, u32),
    screen: (u32, u32),
    vel: [Tex; 2],
    dye: [Tex; 2],
    prs: [Tex; 2],
    div: Tex,
    curl: Tex,
    /// which of the ping-pong pair holds the current state
    cur_vel: usize,
    cur_dye: usize,
    cur_prs: usize,
    pub divisor: u32,
}

impl Fluid {
    pub fn new(device: &wgpu::Device, w: u32, h: u32, divisor: u32, scene_fmt: wgpu::TextureFormat) -> Self {
        let sm = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluid"),
            source: wgpu::ShaderSource::Wgsl(include_str!("fluid.wgsl").into()),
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
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid"),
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
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluid"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let add_state = wgpu::BlendState { color: add, alpha: add };
        let mk = |entry: &str, fmt: wgpu::TextureFormat, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &sm,
                    entry_point: Some("vs_full"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &sm,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: fmt, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
        let mk_splat = |entry: &str, blend: wgpu::BlendState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &sm,
                    entry_point: Some("vs_splat"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Splat>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attrs,
                    })],
                },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &sm,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: FMT, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let p_splat = mk_splat("fs_splat", add_state);
        let p_splat_set = mk_splat("fs_splat_set", wgpu::BlendState::ALPHA_BLENDING);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fluid"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluid-u"),
            size: std::mem::size_of::<FP>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let splat_cap = 1024;
        let divisor = divisor.max(1);
        let size = ((w / divisor).max(8), (h / divisor).max(8));
        let mk_tex = |label: &str| Tex { view: make_tex(device, size.0, size.1, label) };
        Self {
            p_curl: mk("fs_curl", FMT, None),
            p_vort: mk("fs_vorticity", FMT, None),
            p_div: mk("fs_divergence", FMT, None),
            p_pscale: mk("fs_pscale", FMT, None),
            p_jacobi: mk("fs_jacobi", FMT, None),
            p_gradsub: mk("fs_gradsub", FMT, None),
            p_adv_vel: mk("fs_advect_vel", FMT, None),
            p_adv_dye: mk("fs_advect_dye", FMT, None),
            p_show: mk("fs_show", scene_fmt, Some(add_state)),
            p_show_ink: mk(
                "fs_show_ink",
                scene_fmt,
                Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Zero,
                        dst_factor: wgpu::BlendFactor::OneMinusSrc,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Zero,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
            ),
            p_splat,
            p_splat_set,
            splat_buf: make_splat_buf(device, splat_cap),
            splat_cap,
            layout,
            sampler,
            ubuf,
            size,
            screen: (w, h),
            vel: [mk_tex("vel0"), mk_tex("vel1")],
            dye: [mk_tex("dye0"), mk_tex("dye1")],
            prs: [mk_tex("prs0"), mk_tex("prs1")],
            div: mk_tex("div"),
            curl: mk_tex("curl"),
            cur_vel: 0,
            cur_dye: 0,
            cur_prs: 0,
            divisor,
        }
    }

    pub fn matches(&self, w: u32, h: u32, divisor: u32) -> bool {
        self.screen == (w, h) && self.divisor == divisor.max(1)
    }

    fn bg(&self, device: &wgpu::Device, a: &wgpu::TextureView, b: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(a) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(b) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: self.ubuf.as_entire_binding() },
            ],
        })
    }

    /// Run one simulation step. `vel_splats` values are px/s, `dye_splats` are linear rgb.
    pub fn step(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        vel_splats: &[Splat],
        dye_splats: &[Splat],
        prm: &Params,
    ) {
        let dt = prm.dt.clamp(0.0005, 1.0 / 30.0);
        let (sw, sh) = (self.size.0 as f32, self.size.1 as f32);
        let linger = prm.linger.max(0.05);
        let fp = FP {
            texel: [1.0 / sw, 1.0 / sh],
            dt,
            vel_keep: (-dt / (linger * 0.9 + 0.3)).exp(),
            dye_keep: (-dt * 2.3 / linger).exp(),
            swirl: prm.swirl.max(0.0),
            p_keep: 0.8,
            intensity: prm.intensity,
            screen: [self.screen.0 as f32, self.screen.1 as f32],
            pad: [prm.shading.clamp(0.0, 1.0), prm.light_dir],
        };
        queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&fp));

        // splats (velocity converted from px/s to sim texels/s)
        let k = 1.0 / self.divisor as f32;
        let n = vel_splats.len() + dye_splats.len();
        if n > self.splat_cap {
            self.splat_cap = n.next_power_of_two();
            self.splat_buf = make_splat_buf(device, self.splat_cap);
        }
        let conv = |s: &Splat| Splat { pos_r: s.pos_r, value: [s.value[0] * k, s.value[1] * k, 0.0, s.value[3]] };
        let adds: Vec<Splat> = vel_splats.iter().filter(|s| s.value[3] <= 0.0).map(conv).collect();
        let sets: Vec<Splat> = vel_splats.iter().filter(|s| s.value[3] > 0.0).map(conv).collect();
        if n > 0 {
            let mut all: Vec<Splat> = Vec::with_capacity(n);
            all.extend_from_slice(&adds);
            all.extend_from_slice(&sets);
            all.extend_from_slice(dye_splats);
            queue.write_buffer(&self.splat_buf, 0, bytemuck::cast_slice(&all));
        }
        let (na, ns) = (adds.len() as u32, sets.len() as u32);
        let nv = na + ns;
        let nd = dye_splats.len() as u32;
        let dummy = self.bg(device, &self.div.view, &self.div.view);
        if nv > 0 {
            let mut pass = begin(enc, &self.vel[self.cur_vel].view, true, "splat-vel");
            pass.set_bind_group(0, &dummy, &[]);
            pass.set_vertex_buffer(0, self.splat_buf.slice(..));
            if na > 0 {
                pass.set_pipeline(&self.p_splat);
                pass.draw(0..4, 0..na);
            }
            if ns > 0 {
                pass.set_pipeline(&self.p_splat_set);
                pass.draw(0..4, na..nv);
            }
        }
        if nd > 0 {
            let mut pass = begin(enc, &self.dye[self.cur_dye].view, true, "splat-dye");
            pass.set_pipeline(&self.p_splat);
            pass.set_bind_group(0, &dummy, &[]);
            pass.set_vertex_buffer(0, self.splat_buf.slice(..));
            pass.draw(0..4, nv..nv + nd);
        }

        let v0 = self.cur_vel;
        let v1 = 1 - v0;
        // curl, vorticity -> vel[v1]
        let bg = self.bg(device, &self.vel[v0].view, &self.vel[v0].view);
        full(enc, &self.curl.view, &self.p_curl, &bg, "curl");
        let bg = self.bg(device, &self.vel[v0].view, &self.curl.view);
        full(enc, &self.vel[v1].view, &self.p_vort, &bg, "vorticity");
        // divergence of vel[v1]
        let bg = self.bg(device, &self.vel[v1].view, &self.vel[v1].view);
        full(enc, &self.div.view, &self.p_div, &bg, "divergence");
        // pressure: warm start then jacobi
        let mut pc = self.cur_prs;
        let bg = self.bg(device, &self.prs[pc].view, &self.prs[pc].view);
        full(enc, &self.prs[1 - pc].view, &self.p_pscale, &bg, "pscale");
        pc = 1 - pc;
        let bgs = [self.bg(device, &self.prs[0].view, &self.div.view), self.bg(device, &self.prs[1].view, &self.div.view)];
        for _ in 0..JACOBI {
            full(enc, &self.prs[1 - pc].view, &self.p_jacobi, &bgs[pc], "jacobi");
            pc = 1 - pc;
        }
        self.cur_prs = pc;
        // subtract gradient -> vel[v0]
        let bg = self.bg(device, &self.vel[v1].view, &self.prs[pc].view);
        full(enc, &self.vel[v0].view, &self.p_gradsub, &bg, "gradsub");
        // advect velocity -> vel[v1]
        let bg = self.bg(device, &self.vel[v0].view, &self.vel[v0].view);
        full(enc, &self.vel[v1].view, &self.p_adv_vel, &bg, "advect-vel");
        self.cur_vel = v1;
        // advect dye by the new velocity
        let d0 = self.cur_dye;
        let bg = self.bg(device, &self.dye[d0].view, &self.vel[v1].view);
        full(enc, &self.dye[1 - d0].view, &self.p_adv_dye, &bg, "advect-dye");
        self.cur_dye = 1 - d0;
    }

    /// Bind group for drawing the current dye into the scene with `p_show`.
    pub fn show_bg(&self, device: &wgpu::Device) -> wgpu::BindGroup {
        let d = &self.dye[self.cur_dye].view;
        self.bg(device, d, d)
    }
}

fn begin<'a>(enc: &'a mut wgpu::CommandEncoder, target: &'a wgpu::TextureView, load: bool, label: &'a str) -> wgpu::RenderPass<'a> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: if load { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) },
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

fn full(enc: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, pipe: &wgpu::RenderPipeline, bg: &wgpu::BindGroup, label: &str) {
    let mut pass = begin(enc, target, false, label);
    pass.set_pipeline(pipe);
    pass.set_bind_group(0, bg, &[]);
    pass.draw(0..3, 0..1);
}

fn make_tex(device: &wgpu::Device, w: u32, h: u32, label: &str) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FMT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

fn make_splat_buf(device: &wgpu::Device, cap: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("splats"),
        size: (cap * std::mem::size_of::<Splat>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
