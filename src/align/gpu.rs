//! The search on the graphics card (html `gpuS.search` 2461-2500). Only the sums are made there;
//! search.rs turns them into scores and checks the winner on the processor.

use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use eframe::wgpu;

use super::search::Window;

/// Sample tests per submit: short enough for the Windows GPU watchdog.
const BUDGET: f64 = 3e8;
const MOST_ANCHORS: usize = 16;

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipe: wgpu::ComputePipeline,
}

pub enum Stop {
    Cancelled,
    /// This pass does not fit the card: the processor does it, later passes may use the card again.
    TooBig,
    /// The card cannot be relied on.
    Failed(String),
}

/// Longest wait for the card before the cancel flag is looked at again.
const SLICE: Duration = Duration::from_millis(250);
/// Longest time the card may take over one submit or one error check before it is given up.
const GIVE_UP: Duration = Duration::from_secs(20);
const NO_ANSWER: &str = "The graphics card did not answer.";

/// Waits until the card has finished what was submitted. Looks at `cancel` (when there is one) every quarter
/// second and gives the card up after `GIVE_UP`, so a lost card cannot hold the thread for ever.
pub fn wait_for_card(device: &wgpu::Device, cancel: Option<&AtomicBool>) -> Result<(), Stop> {
    let began = Instant::now();
    loop {
        match device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(SLICE) }) {
            Ok(_) => return Ok(()),
            Err(wgpu::PollError::Timeout) => {
                if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                    return Err(Stop::Cancelled);
                }
                if began.elapsed() > GIVE_UP {
                    return Err(Stop::Failed(NO_ANSWER.to_string()));
                }
            }
            Err(e) => return Err(Stop::Failed(e.to_string())),
        }
    }
}

/// Runs `work` and returns the first error the card reported for it.
pub fn checked<T>(device: &wgpu::Device, work: impl FnOnce() -> T) -> (T, Option<String>) {
    let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let out = work();
    // popped in reverse order of pushing
    let a = block_on(validation.pop());
    let b = block_on(internal.pop());
    let c = block_on(memory.pop());
    let silent = a.is_none() || b.is_none() || c.is_none();
    let found = a.flatten().or(b.flatten()).or(c.flatten()).map(|e| e.to_string());
    (out, found.or_else(|| silent.then(|| NO_ANSWER.to_string())))
}

/// Waits for a future of the native backend; these are ready at once or very soon. `None` when the card
/// has not answered after `GIVE_UP`.
fn block_on<F: Future>(future: F) -> Option<F::Output> {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    let began = Instant::now();
    loop {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return Some(out);
        }
        if began.elapsed() > GIVE_UP {
            return None;
        }
        std::thread::yield_now();
    }
}

fn bytes_of(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

impl Gpu {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Result<Self, String> {
        let (pipe, error) = checked(&device, || {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("search"),
                source: wgpu::ShaderSource::Wgsl(include_str!("search.wgsl").into()),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("search"),
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: wgpu::PipelineCompilationOptions { zero_initialize_workgroup_memory: false, ..Default::default() },
                cache: None,
            })
        });
        match error {
            Some(why) => Err(why),
            None => Ok(Self { device, queue, pipe }),
        }
    }

    fn buffer(&self, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("search"), size, usage, mapped_at_creation: false })
    }

    /// A storage buffer holding `data`, padded to whole words.
    fn upload(&self, mut data: Vec<u8>) -> wgpu::Buffer {
        data.resize(data.len().next_multiple_of(4).max(16), 0);
        let buffer = self.buffer(data.len() as u64, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        self.queue.write_buffer(&buffer, 0, &data);
        buffer
    }

    /// The six sums (n, sa, sb, saa, sbb, sab) of every candidate: for each tilt, row by row.
    pub fn sums(&self, w: &Window, m: i64, cancel: &AtomicBool) -> Result<Vec<f32>, Stop> {
        let (samples, anchors, tilts) = (w.samples.u.len(), w.anchors.len(), w.angles.len());
        let side = (2 * m + 1) as usize;
        let limits = self.device.limits();
        let most = limits.max_storage_buffer_binding_size.min(limits.max_buffer_size);
        let out_size = tilts as u64 * (side * side) as u64 * 24;
        let pixels: u64 = w.anchors.iter().map(|a| a.gray.a.len().next_multiple_of(4) as u64).sum();
        let groups = limits.max_compute_workgroups_per_dimension as usize;
        if anchors > MOST_ANCHORS || side > groups || out_size > most || pixels > most || samples as u64 * 8 > most {
            return Err(Stop::TooBig);
        }
        let (result, error) = checked(&self.device, || self.dispatch(w, m, out_size, cancel));
        match error {
            Some(why) => Err(Stop::Failed(why)),
            None => result,
        }
    }

    fn dispatch(&self, w: &Window, m: i64, out_size: u64, cancel: &AtomicBool) -> Result<Vec<f32>, Stop> {
        let (samples, anchors, tilts) = (w.samples, w.anchors, w.angles.len());
        let count = samples.u.len();
        let side = (2 * m + 1) as u32;

        let mut table = vec![0.0_f32; 16 * anchors.len()];
        let mut pixels: Vec<u8> = Vec::new();
        let mut params = vec![0.0_f32; 40 + tilts];
        params[0] = count as f32;
        params[1] = anchors.len() as f32;
        params[2] = m as f32;
        params[3] = w.step as f32;
        for (i, (a, row)) in anchors.iter().zip(table.chunks_exact_mut(16)).enumerate() {
            let shape = [a.c, a.s, a.hw, a.hh, a.cw, a.ch, a.fx, a.fy];
            for (to, from) in row.iter_mut().zip(shape) {
                *to = from as f32;
            }
            row[8] = f32::from_bits(a.gray.w as u32);
            row[9] = f32::from_bits(a.gray.h as u32);
            row[10] = f32::from_bits((pixels.len() / 4) as u32);
            pixels.extend_from_slice(&a.gray.a);
            pixels.resize(pixels.len().next_multiple_of(4), 0);
            params[8 + 2 * i] = (w.centre.x - a.x) as f32;
            params[9 + 2 * i] = (w.centre.y - a.y) as f32;
        }
        for (to, &da) in params[40..].iter_mut().zip(w.angles) {
            *to = (w.centre.th + da) as f32;
        }
        let points: Vec<u8> = samples.u.iter().zip(&samples.v).flat_map(|(u, v)| [u.to_le_bytes(), v.to_le_bytes()]).flatten().collect();

        let param_buffer = self.upload(bytes_of(&params));
        let buffers = [self.upload(points), self.upload(samples.g.clone()), self.upload(bytes_of(&table)), self.upload(pixels)];
        let out = self.buffer(out_size, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let read = self.buffer(out_size, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        let all = [&buffers[0], &buffers[1], &buffers[2], &buffers[3], &param_buffer, &out];
        let entries: Vec<wgpu::BindGroupEntry> =
            all.iter().enumerate().map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("search"),
            layout: &self.pipe.get_bind_group_layout(0),
            entries: &entries,
        });

        let load = f64::from(side) * f64::from(side) * count as f64 * anchors.len() as f64;
        // A tilt that is over the budget on its own (Wide range) goes in several submits of whole rows (review R90, design
        // D84): the card is the window's device and Windows resets a card whose job runs about 2 s. Same sums, same output.
        let per = ((BUDGET / load) as usize).max(1);
        let rows = if load > BUDGET { ((BUDGET / (load / f64::from(side))) as usize).clamp(1, side as usize) } else { side as usize };
        for first in (0..tilts).step_by(per) {
            for top in (0..side as usize).step_by(rows) {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Stop::Cancelled);
                }
                // word 6: the first tilt of this submit, word 7: the first row
                let mut words = [0u8; 8];
                words[..4].copy_from_slice(&(first as f32).to_le_bytes());
                words[4..].copy_from_slice(&(top as f32).to_le_bytes());
                self.queue.write_buffer(&param_buffer, 24, &words);
                let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                {
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                    pass.set_pipeline(&self.pipe);
                    pass.set_bind_group(0, &group, &[]);
                    pass.dispatch_workgroups(side, rows.min(side as usize - top) as u32, per.min(tilts - first) as u32);
                }
                self.queue.submit([encoder.finish()]);
                wait_for_card(&self.device, Some(cancel))?;
            }
        }

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_buffer_to_buffer(&out, 0, &read, 0, out_size);
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        wait_for_card(&self.device, Some(cancel))?;
        rx.recv().map_err(|e| Stop::Failed(e.to_string()))?.map_err(|e| Stop::Failed(e.to_string()))?;
        let view = read.slice(..).get_mapped_range().map_err(|e| Stop::Failed(e.to_string()))?;
        let sums = view.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        drop(view);
        read.unmap();
        Ok(sums)
    }
}
