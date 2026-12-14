// SPDX-License-Identifier: GPL-3.0-or-later

//! GPU resources that one rendered image lives in.

use std::sync::atomic::{AtomicU64, Ordering};

use ff_core::record::RECORD_SIZE;

/// Format of the color pass output: RGBA half float holding display-ready,
/// sRGB-encoded values.
///
/// egui samples native textures as gamma-encoded color, and PNG wants sRGB, so the
/// color pass encodes once at the end. Half float (rather than 8-bit) keeps about
/// 11 bits per channel for the 16-bit TIFF export planned for M5; EXR export will
/// decode back to linear.
pub const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// A record buffer plus the output texture the color pass writes.
///
/// A target has a *capacity*; each render uses an active size no larger than that,
/// so a window being resized does not reallocate every frame. Records are stored
/// row-major with a row stride equal to the active width.
#[derive(Debug)]
pub struct RenderTarget {
    capacity: (u32, u32),
    generation: u64,
    records: wgpu::Buffer,
    /// A second record buffer for [`crate::ShiftPass`], made on first use.
    spare: Option<wgpu::Buffer>,
    output: wgpu::Texture,
    output_view: wgpu::TextureView,
}

impl RenderTarget {
    /// Allocates a target able to hold `width × height` pixels.
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let records = Self::records_buffer(device, width, height);
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("color output"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OUTPUT_FORMAT,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let output_view = output.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            capacity: (width, height),
            generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
            records,
            spare: None,
            output,
            output_view,
        }
    }

    fn records_buffer(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pixel records"),
            size: Self::records_bytes(width, height),
            // COPY_DST: an image rendered on another device is copied in.
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// The second record buffer, made now if it was not yet.
    pub(crate) fn take_spare(&mut self, device: &wgpu::Device) -> wgpu::Buffer {
        let (w, h) = self.capacity;
        self.spare
            .take()
            .unwrap_or_else(|| Self::records_buffer(device, w, h))
    }

    /// Makes `records` the record buffer, keeping the old one as the spare.
    /// Passes see a new [`Self::generation`], so they bind the new buffer.
    pub(crate) fn swap_records(&mut self, records: wgpu::Buffer) {
        self.spare = Some(std::mem::replace(&mut self.records, records));
        self.generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
    }

    /// Bytes needed for `width × height` records.
    pub fn records_bytes(width: u32, height: u32) -> u64 {
        u64::from(width) * u64::from(height) * RECORD_SIZE
    }

    /// The most pixels one target can hold under `limits`.
    pub fn max_pixels(limits: &wgpu::Limits) -> u64 {
        limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size)
            / RECORD_SIZE
    }

    /// Allocated size in pixels.
    pub fn capacity(&self) -> (u32, u32) {
        self.capacity
    }

    /// Whether an image of `width × height` fits.
    pub fn fits(&self, width: u32, height: u32) -> bool {
        width <= self.capacity.0 && height <= self.capacity.1
    }

    /// Unique per allocation (and per [`crate::ShiftPass::shift`]); lets
    /// passes cache bind groups.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The per-pixel record buffer.
    pub fn records(&self) -> &wgpu::Buffer {
        &self.records
    }

    /// The output texture.
    pub fn output_texture(&self) -> &wgpu::Texture {
        &self.output
    }

    /// A view of the whole output texture (storage binding and sampling).
    pub fn output_view(&self) -> &wgpu::TextureView {
        &self.output_view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_bytes_and_limits() {
        assert_eq!(RenderTarget::records_bytes(1920, 1080), 1920 * 1080 * 16);
        let defaults = wgpu::Limits::default();
        // The WebGPU default binding size (128 MiB) just holds 4K UHD but not a 5K
        // Retina canvas, hence the raised limits in device_descriptor.
        assert!(RenderTarget::max_pixels(&defaults) >= 3840 * 2160);
        assert!(RenderTarget::max_pixels(&defaults) < 5120 * 2880);
    }
}
