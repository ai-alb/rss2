//! The block matcher on the graphics card (html `gpuS.match` 3899). The blocks and windows are made on
//! the processor exactly as for `block::match_block`; the card only searches them.

use std::cell::{Cell, RefCell};
use std::sync::mpsc::channel;

use eframe::wgpu;

use super::block::Match;
use crate::align::gpu::checked;

/// Grey values as the card takes them: f32 minus 128.
fn words<'a>(values: impl Iterator<Item = &'a f64>) -> Vec<u8> {
    values.flat_map(|&v| (v as f32 - 128.0).to_le_bytes()).collect()
}

/// Blocks per submit: short enough for the Windows GPU watchdog.
pub const BATCH: usize = 64;

pub struct Matcher {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipe: wgpu::ComputePipeline,
    /// The card has agreed with the processor in this run.
    pub trusted: Cell<bool>,
    /// Batches matched on the card.
    pub batches: Cell<usize>,
    /// Why the card was given up. It is not used after that.
    pub failed: RefCell<Option<String>>,
}

impl Matcher {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Result<Self, String> {
        let (pipe, error) = checked(&device, || {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("match"),
                source: wgpu::ShaderSource::Wgsl(include_str!("match.wgsl").into()),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("match"),
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: wgpu::PipelineCompilationOptions { zero_initialize_workgroup_memory: false, ..Default::default() },
                cache: None,
            })
        });
        match error {
            Some(why) => Err(why),
            None => Ok(Self { device, queue, pipe, trusted: Cell::new(false), batches: Cell::new(0), failed: RefCell::new(None) }),
        }
    }

    pub fn usable(&self) -> bool {
        self.failed.borrow().is_none()
    }

    /// Matches up to `BATCH` pairs of block (t x t) and window (t + 2r square).
    pub fn run(&self, pairs: &[(Vec<f64>, Vec<f64>)], t: usize, r: usize) -> Result<Vec<Option<Match>>, String> {
        let (out, error) = checked(&self.device, || self.dispatch(pairs, t, r));
        match error {
            Some(why) => Err(why),
            None => out,
        }
    }

    fn buffer(&self, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("match"), size, usage, mapped_at_creation: false })
    }

    fn upload(&self, data: &[u8]) -> wgpu::Buffer {
        let buffer = self.buffer(data.len() as u64, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        self.queue.write_buffer(&buffer, 0, data);
        buffer
    }

    fn dispatch(&self, pairs: &[(Vec<f64>, Vec<f64>)], t: usize, r: usize) -> Result<Vec<Option<Match>>, String> {
        let params: Vec<u8> = [t as u32, r as u32, 0, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let input = [
            self.upload(&params),
            self.upload(&words(pairs.iter().flat_map(|p| &p.0))),
            self.upload(&words(pairs.iter().flat_map(|p| &p.1))),
        ];
        let size = pairs.len() as u64 * 16;
        let out = self.buffer(size, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let read = self.buffer(size, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        let all = [&input[0], &input[1], &input[2], &out];
        let entries: Vec<wgpu::BindGroupEntry> =
            all.iter().enumerate().map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("match"),
            layout: &self.pipe.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.pipe);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(pairs.len() as u32, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&out, 0, &read, 0, size);
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
        let view = read.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
        let values: Vec<f64> = view.chunks_exact(4).map(|b| f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))).collect();
        drop(view);
        read.unmap();
        Ok(values.chunks_exact(4).map(|v| (v[3] > 0.5).then(|| Match { dx: v[0], dy: v[1], score: v[2] })).collect())
    }
}
