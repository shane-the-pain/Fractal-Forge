// SPDX-License-Identifier: GPL-3.0-or-later

//! Image export besides PNG: 16-bit TIFF, written strip by strip as rows
//! arrive (uncompressed), and OpenEXR (linear light, half float, ZIP
//! compressed), written from memory.
//! Both carry the `.par` text, in TIFF's `ImageDescription` tag and EXR's
//! `comments` attribute.

use std::io::{Seek, Write};

use exr::prelude::{
    Encoding, Image, Layer, LayerAttributes, SpecificChannels, Text, Vec2, WritableImage,
};
use tiff::encoder::colortype::RGB16;
use tiff::encoder::TiffEncoder;
use tiff::tags::Tag;

/// Rows per TIFF strip.
const TIFF_STRIP_ROWS: u32 = 32;

/// `text` with every character TIFF's ASCII tags (or EXR's Latin-1 text)
/// cannot hold replaced by `?`.
fn plain_text(text: &str, latin1: bool) -> String {
    text.chars()
        .map(|c| match c {
            '\0' => ' ',
            c if c.is_ascii() || (latin1 && u32::from(c) < 256) => c,
            _ => '?',
        })
        .collect()
}

/// Writes a `width`×`height` RGB TIFF with 16 bits a channel to `out`.
/// `produce` is called once with a sink for the pixels, top to bottom, any
/// number of whole rows at a time (`[r, g, b]` per pixel); it must hand
/// over exactly `height` rows. `description` goes in `ImageDescription`.
pub fn write_tiff16<W: Write + Seek>(
    out: W,
    width: u32,
    height: u32,
    description: &str,
    software: &str,
    produce: impl FnOnce(&mut dyn FnMut(&[[u16; 3]]) -> Result<(), String>) -> Result<(), String>,
) -> Result<(), String> {
    let err = |e: tiff::TiffError| e.to_string();
    if width == 0 || height == 0 {
        return Err("an image needs at least one pixel".into());
    }
    // Uncompressed: the tiff crate compresses only images written whole,
    // and a 16K image does not fit in memory at 16 bits a channel.
    let mut encoder = TiffEncoder::new(out).map_err(err)?;
    let mut image = encoder.new_image::<RGB16>(width, height).map_err(err)?;
    image.rows_per_strip(TIFF_STRIP_ROWS).map_err(err)?;
    image
        .encoder()
        .write_tag(
            Tag::ImageDescription,
            plain_text(description, false).as_str(),
        )
        .map_err(err)?;
    image
        .encoder()
        .write_tag(Tag::Software, plain_text(software, false).as_str())
        .map_err(err)?;
    let row = width as usize;
    let strip = row * TIFF_STRIP_ROWS as usize * 3;
    let mut pending: Vec<u16> = Vec::with_capacity(strip);
    let mut rows = 0u64;
    {
        let mut sink = |pixels: &[[u16; 3]]| -> Result<(), String> {
            if !pixels.len().is_multiple_of(row) {
                return Err("rows must be whole".into());
            }
            rows += (pixels.len() / row) as u64;
            if rows > u64::from(height) {
                return Err("more rows than the image has".into());
            }
            for p in pixels {
                pending.extend_from_slice(p);
                if pending.len() == strip {
                    image.write_strip(&pending).map_err(err)?;
                    pending.clear();
                }
            }
            Ok(())
        };
        produce(&mut sink)?;
    }
    if rows != u64::from(height) {
        return Err(format!("{rows} of {height} rows arrived"));
    }
    if !pending.is_empty() {
        image.write_strip(&pending).map_err(err)?;
    }
    image.finish().map_err(err)
}

/// Writes `pixels` (linear light, `[r, g, b]`, rows top to bottom) as an
/// OpenEXR file with half-float channels and ZIP compression.
pub fn write_exr<W: Write + Seek>(
    out: W,
    width: u32,
    height: u32,
    pixels: &[[f32; 3]],
    comments: &str,
    software: &str,
) -> Result<(), String> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || pixels.len() != w * h {
        return Err(format!(
            "{} pixels for a {width}×{height} image",
            pixels.len()
        ));
    }
    let channels = SpecificChannels::rgb(|Vec2(x, y): Vec2<usize>| {
        let [r, g, b] = pixels[y * w + x];
        (
            exr::prelude::f16::from_f32(r),
            exr::prelude::f16::from_f32(g),
            exr::prelude::f16::from_f32(b),
        )
    });
    let attributes = LayerAttributes {
        comments: Text::new_or_none(plain_text(comments, true)),
        software_name: Text::new_or_none(plain_text(software, true)),
        ..LayerAttributes::default()
    };
    let layer = Layer::new((w, h), attributes, Encoding::SMALL_LOSSLESS, channels);
    Image::from_layer(layer)
        .write()
        .to_buffered(out)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn tiff_strips_add_up_to_the_image() {
        let (w, h) = (5u32, 70u32);
        let mut out = Cursor::new(Vec::new());
        write_tiff16(
            &mut out,
            w,
            h,
            "Seed { type=mandel }",
            "Fractal Forge",
            |sink| {
                // Uneven batches of rows, as an export's strips come.
                let mut y = 0;
                for n in [3, 40, 27] {
                    let rows: Vec<[u16; 3]> = (y..y + n)
                        .flat_map(|y| (0..w).map(move |x| [x as u16 * 1000, y as u16 * 900, 65535]))
                        .collect();
                    sink(&rows)?;
                    y += n;
                }
                Ok(())
            },
        )
        .unwrap();
        let bytes = out.into_inner();
        let mut decoder = tiff::decoder::Decoder::new(Cursor::new(&bytes)).unwrap();
        assert_eq!(decoder.dimensions().unwrap(), (w, h));
        let description = decoder.get_tag_ascii_string(Tag::ImageDescription).unwrap();
        assert_eq!(description, "Seed { type=mandel }");
        let tiff::decoder::DecodingResult::U16(data) = decoder.read_image().unwrap() else {
            panic!("16-bit samples expected");
        };
        assert_eq!(data.len(), (w * h * 3) as usize);
        let at = |x: u32, y: u32| &data[((y * w + x) * 3) as usize..][..3];
        assert_eq!(at(4, 69), &[4000, 62100, 65535]);
        assert_eq!(at(0, 3), &[0, 2700, 65535]);
    }

    #[test]
    fn tiff_wants_every_row() {
        let mut out = Cursor::new(Vec::new());
        let short = write_tiff16(&mut out, 2, 4, "", "", |sink| sink(&[[0; 3]; 6]));
        assert!(short.unwrap_err().contains("3 of 4"));
        let mut out = Cursor::new(Vec::new());
        let ragged = write_tiff16(&mut out, 2, 4, "", "", |sink| sink(&[[0; 3]; 3]));
        assert!(ragged.is_err());
    }

    #[test]
    fn exr_holds_the_pixels_and_the_parameters() {
        use exr::prelude::read_first_rgba_layer_from_file;
        let (w, h) = (6u32, 4u32);
        let pixels: Vec<[f32; 3]> = (0..w * h)
            .map(|i| [i as f32 / 24.0, 0.5, 1.0 - i as f32 / 24.0])
            .collect();
        let path = std::env::temp_dir().join(format!("ff-exr-test-{}.exr", std::process::id()));
        let file = std::fs::File::create(&path).unwrap();
        write_exr(
            std::io::BufWriter::new(file),
            w,
            h,
            &pixels,
            "Seed { type=mandel }",
            "Fractal Forge",
        )
        .unwrap();
        let image = read_first_rgba_layer_from_file(
            &path,
            |size, _| vec![[0f32; 4]; size.0 * size.1],
            |buf, pos, (r, g, b, a): (f32, f32, f32, f32)| {
                buf[pos.1 * 6 + pos.0] = [r, g, b, a];
            },
        )
        .unwrap();
        std::fs::remove_file(&path).unwrap();
        let layer = &image.layer_data;
        assert_eq!(layer.size, Vec2(6, 4));
        let px = layer.channel_data.pixels[3 * 6 + 5];
        assert!((px[0] - 23.0 / 24.0).abs() < 1e-3 && (px[1] - 0.5).abs() < 1e-3);
        let comments = layer.attributes.comments.as_ref().unwrap().to_string();
        assert_eq!(comments, "Seed { type=mandel }");
    }
}
