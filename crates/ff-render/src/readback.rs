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

/// Reads the records of the `width × height` image in `target` (blocking),
/// in plain row order whatever its ring origin ([`RenderTarget::ring`]).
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
    unwrap_ring(
        bytemuck::pod_collect_to_vec(&bytes),
        target.ring(),
        [width, height],
    )
}

/// Puts records kept from the ring origin `ring` back in plain row order.
fn unwrap_ring(stored: Vec<PixelRecord>, ring: [u32; 2], [w, h]: [u32; 2]) -> Vec<PixelRecord> {
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 {
        return stored;
    }
    let (rx, ry) = (ring[0] as usize % w, ring[1] as usize % h);
    if (rx, ry) == (0, 0) {
        return stored;
    }
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = &stored[(y + ry) % h * w..][..w];
        out.extend_from_slice(&row[rx..]);
        out.extend_from_slice(&row[..rx]);
    }
    out
}

/// Writes `records` to the start of `target`'s records (as [`read_records`]
/// read them, row stride the image's width) and sets its ring origin to
/// `[0, 0]` to match; the copy runs with the next submission to `queue`.
pub fn write_records(queue: &wgpu::Queue, target: &mut RenderTarget, records: &[PixelRecord]) {
    target.set_ring([0, 0]);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(n: usize) -> Vec<PixelRecord> {
        (0..n)
            .map(|i| PixelRecord {
                iter: i as f32,
                ..PixelRecord::default()
            })
            .collect()
    }

    #[test]
    fn records_kept_from_a_ring_origin_come_back_in_row_order() {
        let [w, h] = [5u32, 3u32];
        // Pixel (x, y) kept at ((y + 1) mod 3) · 5 + (x + 2) mod 5.
        let ring = [2, 1];
        let mut stored = vec![PixelRecord::default(); 15];
        for y in 0..h {
            for x in 0..w {
                let at = ((y + ring[1]) % h * w + (x + ring[0]) % w) as usize;
                stored[at].iter = (y * w + x) as f32;
            }
        }
        let values: Vec<f32> = unwrap_ring(stored, ring, [w, h])
            .iter()
            .map(|r| r.iter)
            .collect();
        let expected: Vec<f32> = (0..15).map(|i| i as f32).collect();
        assert_eq!(values, expected);
        // Plain row order is left alone.
        let plain = numbered(15);
        assert_eq!(unwrap_ring(plain.clone(), [0, 0], [w, h]), plain);
    }
}
