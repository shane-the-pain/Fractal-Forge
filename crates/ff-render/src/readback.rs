// SPDX-License-Identifier: GPL-3.0-or-later

//! Copying results back to the CPU (tests, PNG export, benchmarks), and
//! records back in (an image moved from one device to another).

use ff_core::record::RECORD_SIZE;
use ff_core::PixelRecord;

use crate::RenderTarget;

/// Blocks until `buffer` is mapped for reading, then returns a copy of its bytes.
pub(crate) fn map_and_copy(device: &wgpu::Device, buffer: &wgpu::Buffer) -> Vec<u8> {
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |result| {
        // The receiver only goes away if this function already returned.
        let _ = tx.send(result);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("device poll failed while waiting for readback");
    rx.recv()
        .expect("map_async callback dropped")
        .expect("buffer mapping failed");
    let bytes = buffer.get_mapped_range(..).expect("mapped range").to_vec();
    buffer.unmap();
    bytes
}

/// Reads the first `width × height` records of `target` (blocking).
pub fn read_records(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &RenderTarget,
    width: u32,
    height: u32,
) -> Vec<PixelRecord> {
    let size = u64::from(width) * u64::from(height) * RECORD_SIZE;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("records readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("records readback"),
    });
    encoder.copy_buffer_to_buffer(target.records(), 0, &staging, 0, size);
    queue.submit([encoder.finish()]);
    let bytes = map_and_copy(device, &staging);
    bytemuck::pod_collect_to_vec(&bytes)
}

/// Writes `records` to the start of `target`'s records (as [`read_records`]
/// read them, row stride the image's width); the copy runs with the next
/// submission to `queue`.
pub fn write_records(queue: &wgpu::Queue, target: &RenderTarget, records: &[PixelRecord]) {
    queue.write_buffer(target.records(), 0, bytemuck::cast_slice(records));
}

/// Reads the top-left `width × height` pixels of the output texture (blocking).
/// Values are sRGB-encoded, `0.0..=1.0`; see [`crate::OUTPUT_FORMAT`].
pub fn read_output_rgba(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &RenderTarget,
    width: u32,
    height: u32,
) -> Vec<[f32; 4]> {
    read_output_rgba_at(device, queue, target, [0, 0], width, height)
}

/// [`read_output_rgba`] for the `width × height` pixels from `origin` on.
pub fn read_output_rgba_at(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &RenderTarget,
    origin: [u32; 2],
    width: u32,
    height: u32,
) -> Vec<[f32; 4]> {
    const BYTES_PER_PIXEL: usize = 8; // Rgba16Float
    let unpadded = width * BYTES_PER_PIXEL as u32;
    let padded =
        unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("output readback"),
        size: u64::from(padded) * u64::from(height),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("output readback"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: target.output_texture(),
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: origin[0],
                y: origin[1],
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let bytes = map_and_copy(device, &staging);
    let mut out = Vec::with_capacity(width as usize * height as usize);
    for row in bytes.chunks_exact(padded as usize) {
        let (pixels, _) = row[..unpadded as usize].as_chunks::<BYTES_PER_PIXEL>();
        for px in pixels {
            let (halves, _) = px.as_chunks::<2>();
            let mut rgba = [0.0f32; 4];
            for (channel, half_bits) in rgba.iter_mut().zip(halves) {
                *channel = half::f16::from_le_bytes(*half_bits).to_f32();
            }
            out.push(rgba);
        }
    }
    out
}
