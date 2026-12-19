//! Tiles for scans too big for one texture (design D86, review R94): a side over the card's texture limit,
//! or a full size texture over `FULL_CAP`. Geometry: `tile_plan.rs`. Each tile is its own texture with mip levels.
//! Only tiles the screen shows are made, one a frame (the frame asks for the next one); a tile not made yet,
//! or one that does not fit the budget, shows the preview in its place.

use eframe::wgpu;

use super::tile_plan::{self, TILE};
use super::{half, mip_levels, new_texture, texture_bytes, write_level, Draw, Frame, Gpu, Tex, FULL_CAP};
use crate::io::decode::Scan;

/// A tile texture held on the card.
pub(super) struct Held {
    tex: Tex,
    /// Frame number of the last use.
    used: u64,
}

impl Held {
    pub(super) fn bytes(&self) -> u64 {
        self.tex.bytes
    }
}

/// One tile quad of a draw, ready for the vertex buffer.
pub(super) struct Placed {
    cell: (u32, u32),
    ndc: [[f32; 2]; 4],
    uv: [[f32; 2]; 4],
}

/// Adds the six vertices of every tile quad, in draw order (`Gpu::paint_tiles` reads them in the same order).
pub(super) fn push_vertices(placed: &[Vec<Placed>], bytes: &mut Vec<u8>) {
    for q in placed.iter().flatten() {
        for k in [0usize, 1, 2, 0, 2, 3] {
            for v in [q.ndc[k][0], q.ndc[k][1], q.uv[k][0], q.uv[k][1]] {
                bytes.extend_from_slice(&v.to_ne_bytes());
            }
        }
    }
}

/// The part of the scan a draw shows, in pixels, from its texture coordinates.
fn crop_px(d: &Draw) -> [u32; 4] {
    let (w, h) = (d.scan.w as f32, d.scan.h as f32);
    let px = |f: f32, side: f32, max: u32| ((f * side).round() as u32).min(max);
    [px(d.uv[0][0], w, d.scan.w), px(d.uv[0][1], h, d.scan.h), px(d.uv[2][0], w, d.scan.w), px(d.uv[2][1], h, d.scan.h)]
}

impl Gpu {
    /// The scan is drawn as tiles: it cannot be one texture (side over the limit, or over the budget).
    pub(super) fn tiled(&self, scan: &Scan) -> bool {
        self.max_dim >= TILE + 2 && (scan.w.max(scan.h) > self.max_dim || texture_bytes(scan.w, scan.h) > FULL_CAP)
    }

    /// Plans the tile quads of every tiled draw and makes the next missing tile (one a frame).
    pub(super) fn make_tiles(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Frame) {
        let now = self.frame;
        let plans: Vec<_> = frame
            .draws
            .iter()
            .map(|d| {
                let complete = d.scan.data.len() >= d.scan.w as usize * d.scan.h as usize * usize::from(d.scan.channels);
                if d.want_full && complete && self.slots.contains_key(&d.id) && self.tiled(&d.scan) {
                    tile_plan::plan(d.scan.w, d.scan.h, crop_px(d), &d.ndc)
                } else {
                    Vec::new()
                }
            })
            .collect();
        // tiles in view are marked as used before any is made, so none of them is dropped for room
        for (d, quads) in frame.draws.iter().zip(&plans) {
            let Some(slot) = self.slots.get_mut(&d.id) else {
                continue;
            };
            for q in quads {
                if let Some(held) = slot.tiles.get_mut(&q.cell) {
                    held.used = now;
                }
            }
        }
        let (mut made, mut more) = (false, false);
        for (d, quads) in frame.draws.iter().zip(&plans) {
            for q in quads {
                if self.slots.get(&d.id).is_none_or(|s| s.tiles.contains_key(&q.cell)) {
                    continue;
                }
                if made {
                    more = true;
                } else {
                    made = self.make_tile(device, queue, d, q.cell);
                }
            }
        }
        if more {
            self.ctx.request_repaint();
        }
        self.placed = frame
            .draws
            .iter()
            .zip(&plans)
            .map(|(d, quads)| {
                let (w, h, slot) = (d.scan.w, d.scan.h, self.slots.get(&d.id));
                let place = |q: &tile_plan::Quad| {
                    let ready = slot.is_some_and(|s| s.tiles.contains_key(&q.cell));
                    let uv = if ready { tile_plan::tile_uv(w, h, q.cell, q.inner) } else { tile_plan::preview_uv(w, h, q.inner) };
                    Placed { cell: q.cell, ndc: q.ndc, uv }
                };
                quads.iter().map(place).collect()
            })
            .collect();
    }

    /// Makes one tile when it fits the budget (older textures go for room). False when it does not fit.
    fn make_tile(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, d: &Draw, cell: (u32, u32)) -> bool {
        let r = tile_plan::region(d.scan.w, d.scan.h, cell);
        let bytes = texture_bytes(r[2] - r[0], r[3] - r[1]);
        while self.full_bytes + bytes > FULL_CAP {
            if !self.evict() {
                return false;
            }
        }
        let texture = upload_tile(device, queue, &d.scan, r);
        let tex = self.tex(device, texture, bytes);
        let Some(slot) = self.slots.get_mut(&d.id) else {
            return false;
        };
        slot.tiles.insert(cell, Held { tex, used: self.frame });
        self.full_bytes += bytes;
        true
    }

    /// Drops the full texture or the tile used longest ago, never one used this frame. False when none can go.
    pub(super) fn evict(&mut self) -> bool {
        let now = self.frame;
        let mut oldest: Option<(u64, u32, Option<(u32, u32)>)> = None;
        for (id, s) in &self.slots {
            if s.full.is_some() && s.used < now && oldest.is_none_or(|o| s.used < o.0) {
                oldest = Some((s.used, *id, None));
            }
            for (cell, held) in &s.tiles {
                if held.used < now && oldest.is_none_or(|o| held.used < o.0) {
                    oldest = Some((held.used, *id, Some(*cell)));
                }
            }
        }
        let Some((_, id, cell)) = oldest else {
            return false;
        };
        let Some(slot) = self.slots.get_mut(&id) else {
            return false;
        };
        let bytes = match cell {
            None => slot.full.take().map_or(0, |t| t.bytes),
            Some(c) => slot.tiles.remove(&c).map_or(0, |h| h.bytes()),
        };
        self.full_bytes -= bytes;
        true
    }

    /// Draws the tile quads of draw `d`, whose first vertex is `first`; returns the vertex after its last quad.
    pub(super) fn paint_tiles(&self, pass: &mut wgpu::RenderPass<'static>, d: &Draw, quads: &[Placed], first: u32) -> u32 {
        let mut next = first;
        let slot = self.slots.get(&d.id);
        for q in quads {
            // the preview takes the place of a tile that is not made
            let tex = slot.and_then(|s| s.tiles.get(&q.cell).map(|h| &h.tex).or(Some(&s.preview)));
            if let Some(tex) = tex {
                pass.set_bind_group(0, if d.sharp { &tex.sharp } else { &tex.smooth }, &[]);
                pass.draw(next..next + 6, 0..1);
            }
            next += 6;
        }
        next
    }
}

/// Uploads the scan pixels `r` (x0, y0, x1, y1) as one RGBA texture with all mip levels. The caller checked that the data is complete.
fn upload_tile(device: &wgpu::Device, queue: &wgpu::Queue, scan: &Scan, r: [u32; 4]) -> wgpu::Texture {
    let (w, ch) = (scan.w as usize, usize::from(scan.channels));
    let (tw, th) = ((r[2] - r[0]) as usize, (r[3] - r[1]) as usize);
    let mut rgba = vec![255u8; tw * th * 4];
    for y in 0..th {
        let from = ((r[1] as usize + y) * w + r[0] as usize) * ch;
        let src = &scan.data[from..from + tw * ch];
        let dst = &mut rgba[y * tw * 4..(y + 1) * tw * 4];
        if ch >= 3 {
            for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(ch)) {
                d[..3].copy_from_slice(&s[..3]);
            }
        } else {
            for (d, s) in dst.chunks_exact_mut(4).zip(src) {
                d[..3].fill(*s);
            }
        }
    }
    let levels = mip_levels(tw as u32, th as u32);
    let texture = new_texture(device, tw as u32, th as u32, levels);
    write_level(queue, &texture, 0, 0, tw as u32, th as u32, &rgba);
    let (mut cur, mut cw, mut chh) = (rgba, tw, th);
    for level in 1..levels {
        (cur, cw, chh) = half(&cur, cw, chh);
        write_level(queue, &texture, level, 0, cw as u32, chh as u32, &cur);
    }
    texture
}
