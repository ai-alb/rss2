//! The wgpu side of the canvas: textures of the pieces and the two draw pipelines
//! (normal = top piece wins, see-through = pieces multiplied, as the html's canvas `multiply`).
//!
//! Each piece has a preview texture (2048 px on the long side at most, with mip levels) from the start.
//! A full size texture is made only when the zoom needs more than the preview shows, and dropped
//! again, least recently used first, when more than `FULL_CAP` bytes would be held.
//! A scan too big for one texture is drawn as tiles instead (`tiles.rs`, `tile_plan.rs`).

mod tile_plan;
mod tiles;

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use eframe::egui::PaintCallbackInfo;
use eframe::egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};
use eframe::wgpu;

use crate::io::decode::Scan;
use crate::io::thumb::Thumb;

/// Most bytes of full size textures held at once, as the html's 1.2e9.
const FULL_CAP: u64 = 1_200_000_000;
/// Rows of a full size scan converted and uploaded in one go.
const STRIP: usize = 256;
/// Bytes of one vertex: position (2 floats) and texture coordinate (2 floats).
const VERTEX: usize = 16;

const SHADER: &str = "
struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@location(0) p: vec2<f32>, @location(1) uv: vec2<f32>) -> Out {
    var o: Out;
    o.pos = vec4<f32>(p, 0.0, 1.0);
    o.uv = uv;
    return o;
}

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;

@fragment
fn fs(i: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(tex, smp, i.uv).rgb, 1.0);
}
";

/// One piece to draw this frame.
pub struct Draw {
    pub id: u32,
    pub scan: Arc<Scan>,
    /// Corners in the callback's normalised coordinates, from the piece's top left, clockwise.
    pub ndc: [[f32; 2]; 4],
    /// Texture coordinates of those corners: the cropped part of the scan.
    pub uv: [[f32; 2]; 4],
    /// The zoom needs more detail than the preview has.
    pub want_full: bool,
    /// Pixels are shown as they are (zoomed in), else smoothed.
    pub sharp: bool,
}

/// Everything one frame of the canvas needs; `paint` draws it.
pub struct Frame {
    pub draws: Vec<Draw>,
    /// Ids of all pieces on the sheet: textures of other pieces are dropped.
    pub alive: Vec<u32>,
    pub multiply: bool,
}

struct Tex {
    _texture: wgpu::Texture,
    smooth: wgpu::BindGroup,
    sharp: wgpu::BindGroup,
    bytes: u64,
}

struct Slot {
    /// The scan the textures were made from: a reshaped scan is a new one and gets new textures.
    src: Weak<Scan>,
    preview: Tex,
    full: Option<Tex>,
    /// Tiles of a scan too big for one texture, by grid cell.
    tiles: HashMap<(u32, u32), tiles::Held>,
    /// Frame number of the last use.
    used: u64,
}

impl Slot {
    /// Bytes of the full size texture and the tiles.
    fn held(&self) -> u64 {
        self.full.as_ref().map_or(0, |t| t.bytes) + self.tiles.values().map(tiles::Held::bytes).sum::<u64>()
    }
}

pub struct Gpu {
    layout: wgpu::BindGroupLayout,
    normal: wgpu::RenderPipeline,
    multiply: wgpu::RenderPipeline,
    smooth: wgpu::Sampler,
    sharp: wgpu::Sampler,
    verts: wgpu::Buffer,
    verts_cap: u64,
    slots: HashMap<u32, Slot>,
    full_bytes: u64,
    frame: u64,
    max_dim: u32,
    /// Tile quads of this frame's draws, by draw (empty: not drawn as tiles).
    placed: Vec<Vec<tiles::Placed>>,
    ctx: eframe::egui::Context,
}

/// Puts the pipelines into egui's callback resources. False when the window has no wgpu.
pub fn install(cc: &eframe::CreationContext<'_>) -> bool {
    let Some(state) = cc.wgpu_render_state.as_ref() else {
        return false;
    };
    let gpu = Gpu::new(&state.device, state.target_format, cc.egui_ctx.clone());
    state.renderer.write().callback_resources.insert(gpu);
    true
}

impl Gpu {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, ctx: eframe::egui::Context) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pieces"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("piece layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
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
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("piece pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        // the result is the picture times what is already there: white stays white, ink stays dark
        let times = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::Zero,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        };
        let pipeline = |label: &str, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: VERTEX as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2],
                    })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let sampler = |label: &str, filter: wgpu::FilterMode, mip: wgpu::MipmapFilterMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                mipmap_filter: mip,
                ..Default::default()
            })
        };
        let cap = (6 * VERTEX * 64) as u64;
        Self {
            normal: pipeline("pieces normal", None),
            multiply: pipeline("pieces see-through", Some(times)),
            smooth: sampler("smooth", wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear),
            sharp: sampler("sharp", wgpu::FilterMode::Nearest, wgpu::MipmapFilterMode::Nearest),
            verts: vertex_buffer(device, cap),
            verts_cap: cap,
            layout,
            slots: HashMap::new(),
            full_bytes: 0,
            frame: 0,
            max_dim: device.limits().max_texture_dimension_2d,
            placed: Vec::new(),
            ctx,
        }
    }

    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Frame) {
        self.frame += 1;
        // textures of removed pieces go
        let full_bytes = &mut self.full_bytes;
        self.slots.retain(|id, slot| {
            let keep = frame.alive.contains(id);
            if !keep {
                *full_bytes -= slot.held();
            }
            keep
        });
        // every piece drawn now is marked as used before any texture is made, so none of them is dropped for room
        for d in &frame.draws {
            if self.slots.get(&d.id).is_some_and(|s| !std::ptr::eq(s.src.as_ptr(), Arc::as_ptr(&d.scan))) {
                if let Some(old) = self.slots.remove(&d.id) {
                    self.full_bytes -= old.held();
                }
            }
            if !self.slots.contains_key(&d.id) {
                let preview = self.make_preview(device, queue, &d.scan.preview);
                self.slots.insert(d.id, Slot { src: Arc::downgrade(&d.scan), preview, full: None, tiles: HashMap::new(), used: self.frame });
            }
            if let Some(slot) = self.slots.get_mut(&d.id) {
                slot.used = self.frame;
            }
        }
        let plain: Vec<&Draw> = frame.draws.iter().filter(|d| d.want_full && !self.tiled(&d.scan)).collect();
        for d in plain {
            self.make_full(device, queue, d);
        }
        self.make_tiles(device, queue, frame);
        self.write_vertices(device, queue, &frame.draws);
    }

    fn make_preview(&self, device: &wgpu::Device, queue: &wgpu::Queue, t: &Thumb) -> Tex {
        let levels = mip_levels(t.w, t.h);
        let texture = new_texture(device, t.w, t.h, levels);
        write_level(queue, &texture, 0, 0, t.w, t.h, &t.rgba);
        let (mut cur, mut w, mut h) = (t.rgba.clone(), t.w as usize, t.h as usize);
        for level in 1..levels {
            (cur, w, h) = half(&cur, w, h);
            write_level(queue, &texture, level, 0, w as u32, h as u32, &cur);
        }
        self.tex(device, texture, texture_bytes(t.w, t.h))
    }

    /// Makes the full size texture of a piece when it fits the device, the budget and the scan has data.
    fn make_full(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, d: &Draw) {
        let scan = &d.scan;
        let missing = self.slots.get(&d.id).is_some_and(|s| s.full.is_none());
        let usable = scan.w.max(scan.h) <= self.max_dim && scan.data.len() >= scan.w as usize * scan.h as usize * usize::from(scan.channels);
        if !missing || !usable {
            return;
        }
        let bytes = texture_bytes(scan.w, scan.h);
        // make room: drop the textures used longest ago, never one that is drawn now
        while self.full_bytes + bytes > FULL_CAP {
            if !self.evict() {
                return;
            }
        }
        let texture = upload_full(device, queue, scan);
        let tex = self.tex(device, texture, bytes);
        self.full_bytes += bytes;
        if let Some(slot) = self.slots.get_mut(&d.id) {
            slot.full = Some(tex);
        }
    }

    fn tex(&self, device: &wgpu::Device, texture: wgpu::Texture, bytes: u64) -> Tex {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = |sampler: &wgpu::Sampler| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("piece"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
                ],
            })
        };
        Tex { smooth: group(&self.smooth), sharp: group(&self.sharp), _texture: texture, bytes }
    }

    fn write_vertices(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, draws: &[Draw]) {
        if draws.is_empty() {
            return;
        }
        let mut bytes = Vec::with_capacity(draws.len() * 6 * VERTEX);
        for d in draws {
            // two triangles per piece
            for k in [0usize, 1, 2, 0, 2, 3] {
                for v in [d.ndc[k][0], d.ndc[k][1], d.uv[k][0], d.uv[k][1]] {
                    bytes.extend_from_slice(&v.to_ne_bytes());
                }
            }
        }
        tiles::push_vertices(&self.placed, &mut bytes);
        let need = bytes.len() as u64;
        if need > self.verts_cap {
            self.verts_cap = need.next_power_of_two();
            self.verts = vertex_buffer(device, self.verts_cap);
        }
        queue.write_buffer(&self.verts, 0, &bytes);
    }

    fn paint(&self, pass: &mut wgpu::RenderPass<'static>, frame: &Frame) {
        if frame.draws.is_empty() {
            return;
        }
        pass.set_pipeline(if frame.multiply { &self.multiply } else { &self.normal });
        pass.set_vertex_buffer(0, self.verts.slice(..));
        // the tile quads follow the one quad of each draw in the vertex buffer
        let mut next = (frame.draws.len() * 6) as u32;
        for (i, d) in frame.draws.iter().enumerate() {
            let Some(slot) = self.slots.get(&d.id) else {
                continue;
            };
            let quads = self.placed.get(i).map_or(&[][..], |q| q.as_slice());
            if !quads.is_empty() {
                next = self.paint_tiles(pass, d, quads, next);
                continue;
            }
            let tex = match &slot.full {
                Some(full) if d.want_full => full,
                _ => &slot.preview,
            };
            pass.set_bind_group(0, if d.sharp { &tex.sharp } else { &tex.smooth }, &[]);
            let first = (i * 6) as u32;
            pass.draw(first..first + 6, 0..1);
        }
    }
}

impl CallbackTrait for Frame {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(gpu) = resources.get_mut::<Gpu>() {
            gpu.prepare(device, queue, self);
        }
        Vec::new()
    }

    fn paint(&self, _info: PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &CallbackResources) {
        if let Some(gpu) = resources.get::<Gpu>() {
            gpu.paint(pass, self);
        }
    }
}

fn vertex_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("piece vertices"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Number of mip levels down to one pixel.
fn mip_levels(w: u32, h: u32) -> u32 {
    32 - w.max(h).max(1).leading_zeros()
}

/// Bytes of the texture with all its mip levels (a third more than the first level).
fn texture_bytes(w: u32, h: u32) -> u64 {
    u64::from(w) * u64::from(h) * 4 * 4 / 3
}

fn new_texture(device: &wgpu::Device, w: u32, h: u32, levels: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("piece"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Writes `rows` rows of RGBA, `w` pixels wide, into a mip level starting at row `y`.
fn write_level(queue: &wgpu::Queue, texture: &wgpu::Texture, level: u32, y: u32, w: u32, rows: u32, rgba: &[u8]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture, mip_level: level, origin: wgpu::Origin3d { x: 0, y, z: 0 }, aspect: wgpu::TextureAspect::All },
        rgba,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(rows) },
        wgpu::Extent3d { width: w, height: rows, depth_or_array_layers: 1 },
    );
}

/// The next mip level of an RGBA picture: every 2 x 2 pixels averaged (a last odd row or column is dropped).
fn half(src: &[u8], w: usize, h: usize) -> (Vec<u8>, usize, usize) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        let (y0, y1) = (2 * y, (2 * y + 1).min(h - 1));
        for x in 0..nw {
            let (x0, x1) = (2 * x, (2 * x + 1).min(w - 1));
            let at = [(y0 * w + x0) * 4, (y0 * w + x1) * 4, (y1 * w + x0) * 4, (y1 * w + x1) * 4];
            for c in 0..4 {
                let sum: u32 = at.iter().map(|&i| u32::from(src[i + c])).sum();
                out[(y * nw + x) * 4 + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    (out, nw, nh)
}

/// The first mip level of a scan straight from its grey or RGB bytes, as RGBA.
fn half_scan(scan: &Scan) -> (Vec<u8>, usize, usize) {
    let (w, h, ch) = (scan.w as usize, scan.h as usize, usize::from(scan.channels));
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let rgb = |i: usize| -> [u32; 3] {
        let p = &scan.data[i * ch..i * ch + ch];
        if ch >= 3 {
            [u32::from(p[0]), u32::from(p[1]), u32::from(p[2])]
        } else {
            [u32::from(p[0]); 3]
        }
    };
    let mut out = vec![255u8; nw * nh * 4];
    for y in 0..nh {
        let (y0, y1) = (2 * y, (2 * y + 1).min(h - 1));
        for x in 0..nw {
            let (x0, x1) = (2 * x, (2 * x + 1).min(w - 1));
            let corners = [rgb(y0 * w + x0), rgb(y0 * w + x1), rgb(y1 * w + x0), rgb(y1 * w + x1)];
            for c in 0..3 {
                let sum: u32 = corners.iter().map(|p| p[c]).sum();
                out[(y * nw + x) * 4 + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    (out, nw, nh)
}

/// Uploads a whole scan as RGBA with all mip levels. The caller checked that the data is complete.
fn upload_full(device: &wgpu::Device, queue: &wgpu::Queue, scan: &Scan) -> wgpu::Texture {
    let (w, h, ch) = (scan.w as usize, scan.h as usize, usize::from(scan.channels));
    let levels = mip_levels(scan.w, scan.h);
    let texture = new_texture(device, scan.w, scan.h, levels);
    // level 0 in strips of rows: the RGBA copy of the whole scan is never held
    let mut strip = vec![255u8; w * STRIP.min(h) * 4];
    let mut y = 0;
    while y < h {
        let rows = STRIP.min(h - y);
        for r in 0..rows {
            for x in 0..w {
                let (i, o) = (((y + r) * w + x) * ch, (r * w + x) * 4);
                if ch >= 3 {
                    strip[o..o + 3].copy_from_slice(&scan.data[i..i + 3]);
                } else {
                    strip[o..o + 3].fill(scan.data[i]);
                }
            }
        }
        write_level(queue, &texture, 0, y as u32, scan.w, rows as u32, &strip[..w * rows * 4]);
        y += rows;
    }
    if levels > 1 {
        let (mut cur, mut cw, mut chh) = half_scan(scan);
        for level in 1..levels {
            write_level(queue, &texture, level, 0, cw as u32, chh as u32, &cur);
            if level + 1 < levels {
                (cur, cw, chh) = half(&cur, cw, chh);
            }
        }
    }
    texture
}
