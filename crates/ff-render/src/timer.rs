// SPDX-License-Identifier: GPL-3.0-or-later

//! GPU frame timing with timestamp queries.
//!
//! The timer brackets one frame's compute passes: the first pass writes a timestamp
//! when it begins and the last pass when it ends. Results are read back without
//! stalling: [`GpuTimer::resolve`] copies them into a mappable buffer,
//! [`GpuTimer::after_submit`] requests the mapping, and a later
//! [`GpuTimer::try_take_ms`] collects the value once the GPU is done. While a
//! reading is in flight, [`GpuTimer::frame_writes`] returns `None` and that frame
//! goes untimed.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

const QUERY_BYTES: u64 = 2 * 8;

const MAP_PENDING: u8 = 0;
const MAP_READY: u8 = 1;
const MAP_FAILED: u8 = 2;

#[derive(Debug)]
enum Phase {
    Idle,
    Written,
    Resolved,
    Mapping(Arc<AtomicU8>),
}

/// Timestamp writes for the first and last pass of a frame.
#[derive(Debug)]
pub struct TimerWrites<'a> {
    /// Pass this to the frame's first compute pass.
    pub first: wgpu::ComputePassTimestampWrites<'a>,
    /// Pass this to the frame's last compute pass.
    pub last: wgpu::ComputePassTimestampWrites<'a>,
    /// Pass this instead when the frame has a single pass.
    pub only: wgpu::ComputePassTimestampWrites<'a>,
}

/// Measures GPU time between the start of a frame's first pass and the end of its last.
#[derive(Debug)]
pub struct GpuTimer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    period_ns: f64,
    phase: Phase,
}

impl GpuTimer {
    /// Creates a timer, or `None` if the device lacks `TIMESTAMP_QUERY`.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("frame timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("timestamp resolve"),
            size: QUERY_BYTES,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("timestamp readback"),
            size: QUERY_BYTES,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Some(Self {
            queries,
            resolve,
            readback,
            period_ns: f64::from(queue.get_timestamp_period()),
            phase: Phase::Idle,
        })
    }

    /// Timestamp writes for this frame, or `None` while a reading is in flight.
    pub fn frame_writes(&mut self) -> Option<TimerWrites<'_>> {
        if !matches!(self.phase, Phase::Idle) {
            return None;
        }
        self.phase = Phase::Written;
        Some(TimerWrites {
            first: wgpu::ComputePassTimestampWrites {
                query_set: &self.queries,
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: None,
            },
            last: wgpu::ComputePassTimestampWrites {
                query_set: &self.queries,
                beginning_of_pass_write_index: None,
                end_of_pass_write_index: Some(1),
            },
            only: wgpu::ComputePassTimestampWrites {
                query_set: &self.queries,
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: Some(1),
            },
        })
    }

    /// Encodes the copy of this frame's timestamps; call after the last pass.
    pub fn resolve(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if !matches!(self.phase, Phase::Written) {
            return;
        }
        encoder.resolve_query_set(&self.queries, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, QUERY_BYTES);
        self.phase = Phase::Resolved;
    }

    /// Requests the readback mapping; call after the encoder was submitted.
    pub fn after_submit(&mut self) {
        if !matches!(self.phase, Phase::Resolved) {
            return;
        }
        let state = Arc::new(AtomicU8::new(MAP_PENDING));
        let flag = Arc::clone(&state);
        self.readback
            .map_async(wgpu::MapMode::Read, .., move |result| {
                flag.store(
                    if result.is_ok() {
                        MAP_READY
                    } else {
                        MAP_FAILED
                    },
                    Ordering::Release,
                );
            });
        self.phase = Phase::Mapping(state);
    }

    /// Whether a reading is waiting for the GPU.
    pub fn is_pending(&self) -> bool {
        matches!(self.phase, Phase::Mapping(_))
    }

    /// The last frame's GPU time in milliseconds, once available. Needs the device
    /// to be polled (eframe does this every frame; headless code calls `poll`).
    pub fn try_take_ms(&mut self) -> Option<f64> {
        let Phase::Mapping(state) = &self.phase else {
            return None;
        };
        match state.load(Ordering::Acquire) {
            MAP_PENDING => None,
            MAP_READY => {
                let ticks: [u64; 2] = {
                    let view = self.readback.get_mapped_range(..).ok()?;
                    let (words, _) = view.as_chunks::<8>();
                    let mut t = [0u64; 2];
                    for (dst, src) in t.iter_mut().zip(words) {
                        *dst = u64::from_le_bytes(*src);
                    }
                    t
                };
                self.readback.unmap();
                self.phase = Phase::Idle;
                let elapsed = ticks[1].wrapping_sub(ticks[0]);
                // A wrapped or reordered pair is garbage; drop it.
                (ticks[1] >= ticks[0]).then(|| elapsed as f64 * self.period_ns / 1e6)
            }
            _ => {
                self.phase = Phase::Idle;
                None
            }
        }
    }
}
