// SPDX-License-Identifier: GPL-3.0-or-later

//! PNG images that carry their own parameters.
//!
//! Fractal Forge writes the `.par` entry of an image (with the formula it
//! uses, embedded as `frm:`) into a text chunk of the PNG, so opening the
//! image later restores the fractal. The chunk is `tEXt` (Latin-1) when the
//! text allows it, as the spec asks, and `iTXt` (UTF-8) otherwise; both are
//! read, as is a compressed `zTXt` chunk.

use std::io::Cursor;

/// The text chunk keyword for the parameters.
pub const PAR_KEYWORD: &str = "fractal-forge.par";

/// The text chunk keyword for the palette, as a `.map` file. It is written
/// when the entry names a map file (`colors=@name.map`), so the image keeps
/// its exact colors without that file.
pub const MAP_KEYWORD: &str = "fractal-forge.map";

/// The text chunk keyword for Fractal Forge's own coloring settings (mode,
/// density, offset and so on), which a `.par` entry cannot say.
pub const LOOK_KEYWORD: &str = "fractal-forge.look";

/// The text of chunk `keyword`, if the PNG has one.
pub fn png_text(bytes: &[u8], keyword: &str) -> Option<String> {
    png_texts(bytes)
        .ok()?
        .into_iter()
        .find(|(k, _)| k == keyword)
        .map(|(_, t)| t)
}

/// The text chunks that store an image's parameters: the `.par` text, the
/// palette as a `.map` file if the entry names one, and `Software`.
pub fn par_chunks(par: &str, palette: &[[u8; 3]]) -> Vec<(&'static str, String)> {
    let mut chunks = vec![("Software", software()), (PAR_KEYWORD, par.to_string())];
    let names_map = crate::ParFile::parse(None, par)
        .entries
        .first()
        .and_then(|e| e.get("colors").map(|a| a.value.trim().starts_with('@')))
        .unwrap_or(false);
    if names_map {
        chunks.push((MAP_KEYWORD, crate::map::write_map(palette)));
    }
    chunks
}

/// The palette stored with the parameters, if the PNG has one.
pub fn png_map(bytes: &[u8]) -> Option<Vec<[u8; 3]>> {
    let text = png_texts(bytes)
        .ok()?
        .into_iter()
        .find(|(k, _)| k == MAP_KEYWORD)?
        .1;
    Some(crate::MapFile::parse(&text).to_256(crate::MapFill::Stretch))
}

/// The `Software` chunk value.
pub fn software() -> String {
    format!("Fractal Forge {}", env!("CARGO_PKG_VERSION"))
}

/// Encodes an 8-bit RGBA image as PNG with the given text chunks.
pub fn encode_png(
    width: u32,
    height: u32,
    rgba: &[u8],
    texts: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    if rgba.len() != width as usize * height as usize * 4 {
        return Err(format!(
            "{} bytes is not a {width}x{height} RGBA image",
            rgba.len()
        ));
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        for &(keyword, text) in texts {
            let latin1 = text.chars().all(|c| (c as u32) < 256);
            if latin1 {
                enc.add_text_chunk(keyword.to_string(), text.to_string())
            } else {
                enc.add_itxt_chunk(keyword.to_string(), text.to_string())
            }
            .map_err(|e| e.to_string())?;
        }
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(rgba).map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Writes a PNG a band of rows at a time, so images too big for memory
/// (a 16K export is a gigabyte of RGBA) stream straight to disk.
pub struct RowWriter<W: std::io::Write + 'static> {
    stream: png::StreamWriter<'static, W>,
    row_bytes: usize,
}

impl<W: std::io::Write + 'static> std::fmt::Debug for RowWriter<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RowWriter")
            .field("row_bytes", &self.row_bytes)
            .finish_non_exhaustive()
    }
}

impl<W: std::io::Write + 'static> RowWriter<W> {
    /// Starts an 8-bit RGBA PNG of `width × height` with `texts` as text
    /// chunks (as [`encode_png`] writes them).
    pub fn new(out: W, width: u32, height: u32, texts: &[(&str, &str)]) -> Result<Self, String> {
        let mut enc = png::Encoder::new(out, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        for &(keyword, text) in texts {
            let latin1 = text.chars().all(|c| (c as u32) < 256);
            if latin1 {
                enc.add_text_chunk(keyword.to_string(), text.to_string())
            } else {
                enc.add_itxt_chunk(keyword.to_string(), text.to_string())
            }
            .map_err(|e| e.to_string())?;
        }
        let writer = enc.write_header().map_err(|e| e.to_string())?;
        let stream = writer.into_stream_writer().map_err(|e| e.to_string())?;
        Ok(Self {
            stream,
            row_bytes: width as usize * 4,
        })
    }

    /// Appends whole rows of RGBA pixels.
    pub fn write_rows(&mut self, rgba: &[u8]) -> Result<(), String> {
        use std::io::Write;
        if !rgba.len().is_multiple_of(self.row_bytes) {
            return Err("partial row".into());
        }
        self.stream.write_all(rgba).map_err(|e| e.to_string())
    }

    /// Finishes the file; fails if rows are missing.
    pub fn finish(self) -> Result<(), String> {
        self.stream.finish().map_err(|e| e.to_string())
    }
}

/// The text chunks before the image data of a PNG file, as keyword and text.
pub fn png_texts(bytes: &[u8]) -> Result<Vec<(String, String)>, String> {
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let reader = decoder.read_info().map_err(|e| e.to_string())?;
    let info = reader.info();
    let mut out = Vec::new();
    for t in &info.uncompressed_latin1_text {
        out.push((t.keyword.clone(), t.text.clone()));
    }
    for t in &info.compressed_latin1_text {
        if let Ok(text) = t.get_text() {
            out.push((t.keyword.clone(), text));
        }
    }
    for t in &info.utf8_text {
        if let Ok(text) = t.get_text() {
            out.push((t.keyword.clone(), text));
        }
    }
    Ok(out)
}

/// The `.par` text stored in a PNG file, if it has one.
pub fn png_par_text(bytes: &[u8]) -> Option<String> {
    png_texts(bytes)
        .ok()?
        .into_iter()
        .find(|(k, _)| k == PAR_KEYWORD)
        .map(|(_, t)| t)
}

/// Whether `bytes` start like a PNG file.
pub fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_writer_streams_the_same_png() {
        let (w, h) = (3u32, 4u32);
        let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i * 7) as u8).collect();
        let texts = [(PAR_KEYWORD, "x { type=mandel }")];
        let whole = encode_png(w, h, &rgba, &texts).unwrap();
        let path = std::env::temp_dir().join(format!("ff-rows-{}.png", std::process::id()));
        {
            let file = std::fs::File::create(&path).unwrap();
            let mut rw = RowWriter::new(file, w, h, &texts).unwrap();
            rw.write_rows(&rgba[..(w * 4) as usize]).unwrap();
            rw.write_rows(&rgba[(w * 4) as usize..]).unwrap();
            rw.finish().unwrap();
        }
        let out = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let decode = |bytes: &[u8]| {
            let mut r = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
            let mut buf = vec![0; r.output_buffer_size().unwrap()];
            r.next_frame(&mut buf).unwrap();
            buf
        };
        assert_eq!(decode(&out), decode(&whole));
        assert_eq!(png_par_text(&out).as_deref(), Some("x { type=mandel }"));
    }

    #[test]
    fn parameters_round_trip_through_a_png() {
        let rgba: Vec<u8> = (0..4 * 3 * 2).map(|i| (i * 10) as u8).collect();
        let par = "View { type=julia params=0.3/0.6 }\n";
        let png = encode_png(
            3,
            2,
            &rgba,
            &[("Software", &software()), (PAR_KEYWORD, par)],
        )
        .unwrap();
        assert!(is_png(&png));
        assert_eq!(png_par_text(&png).as_deref(), Some(par));
        // Non-Latin-1 text goes in an iTXt chunk and still reads back.
        let utf8 = "View { ; ☃ snow\n type=mandel }\n";
        let png = encode_png(3, 2, &rgba, &[(PAR_KEYWORD, utf8)]).unwrap();
        assert_eq!(png_par_text(&png).as_deref(), Some(utf8));
        // The pixels are intact.
        let mut reader = png::Decoder::new(Cursor::new(&png)).read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut buf).unwrap();
        assert_eq!(buf, rgba);
    }

    #[test]
    fn named_maps_travel_with_the_image() {
        let palette: Vec<[u8; 3]> = (0..256).map(|i| [i as u8, 255 - i as u8, 7]).collect();
        let named = par_chunks("A { type=mandel colors=@mine.map }", &palette);
        assert_eq!(named.len(), 3);
        let texts: Vec<(&str, &str)> = named.iter().map(|(k, t)| (*k, t.as_str())).collect();
        let png = encode_png(1, 1, &[0, 0, 0, 255], &texts).unwrap();
        assert_eq!(png_map(&png), Some(palette.clone()));
        // Inline colors need no map.
        assert_eq!(par_chunks("A { colors=000zzz }", &palette).len(), 2);
    }

    #[test]
    fn other_files_have_no_parameters() {
        assert!(png_par_text(b"not a png").is_none());
        let png = encode_png(1, 1, &[1, 2, 3, 4], &[]).unwrap();
        assert!(png_par_text(&png).is_none());
        assert!(encode_png(2, 2, &[0; 4], &[]).is_err());
    }
}
