// SPDX-License-Identifier: GPL-3.0-or-later

//! The GPU thumbnailer shrinks the output texture by averaging boxes of pixels.

use ff_render::{BackendChoice, GpuContext, RenderTarget, Thumbnailer};

#[test]
fn thumbnails_average_the_output() {
    let ctx = match GpuContext::new_headless(BackendChoice::Auto) {
        Ok(ctx) => ctx,
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            return;
        }
    };
    let (w, h) = (64u32, 32u32);
    let target = RenderTarget::new(&ctx.device, w, h);
    // Left half red, right half alternating blue and black columns (as f16).
    const ONE: u16 = 0x3c00;
    let mut texels = Vec::with_capacity((w * h * 4) as usize);
    for _y in 0..h {
        for x in 0..w {
            let px: [u16; 4] = if x < w / 2 {
                [ONE, 0, 0, ONE]
            } else if x % 2 == 0 {
                [0, 0, ONE, ONE]
            } else {
                [0, 0, 0, ONE]
            };
            texels.extend_from_slice(&px);
        }
    }
    ctx.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: target.output_texture(),
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(&texels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 8),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    let thumbs = Thumbnailer::new(&ctx.device);
    let job = thumbs.request(&ctx.device, &ctx.queue, &target, [w, h], 16);
    let (tw, th, rgba) = job.wait(&ctx.device).expect("thumbnail");
    assert_eq!((tw, th), (16, 8));
    let px = |x: u32, y: u32| {
        let i = ((y * tw + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };
    assert_eq!(px(0, 0), [255, 0, 0, 255]);
    assert_eq!(px(7, 7), [255, 0, 0, 255]);
    // Half blue, half black: 0.5 rounds to 128 (or 127).
    let right = px(12, 3);
    assert_eq!(right[0], 0);
    assert!((127..=128).contains(&right[2]), "{right:?}");
}
