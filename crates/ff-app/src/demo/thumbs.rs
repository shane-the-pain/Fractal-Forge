// SPDX-License-Identifier: GPL-3.0-or-later

//! Looping thumbnails for the Demo picker: a small frame from the middle of
//! each scene of a demo (up to eight, spread over it), shown one after
//! another. They are rendered once, in the background, and cached as PNG
//! files in the config folder under a name made from the demo's contents,
//! so an edited demo gets new ones.

use std::path::{Path, PathBuf};

use eframe::egui_wgpu::wgpu;
use ff_formats::demo::{DemoKind, Loaded};
use image::RgbaImage;

use super::picture::Picture;
use super::scene::{apply_look, scene_doc};
use super::Player;
use crate::document::Document;
use crate::export::render_rgba;

/// A thumbnail frame's size in pixels.
pub const THUMB_SIZE: [u32; 2] = [192, 108];

/// Most frames in a thumbnail.
pub const MAX_FRAMES: usize = 12;

/// Seconds each frame shows.
pub const FRAME_SECONDS: f64 = 1.2;

/// The images a demo's thumbnail shows, at most [`MAX_FRAMES`] and none
/// twice in a row. A Showcase: each step three quarters of the way in (deep
/// in a dive, once a formula is typed), or steps spread over a longer one.
/// A Tour runs on the user's own image, so its scenes, in its first step's
/// look.
pub fn frame_docs(loaded: Loaded) -> Result<Vec<Document>, String> {
    let mut docs: Vec<Document> = Vec::new();
    let mut add = |doc: Document| {
        if docs.last().is_none_or(|last| last.differs_from(&doc)) {
            docs.push(doc);
        }
    };
    if loaded.0.kind == DemoKind::Tour {
        let (demo, scenes, _) = &loaded;
        let look = demo.steps.first().and_then(|s| s.look.as_ref());
        for entry in scenes.par.entries.iter().take(MAX_FRAMES) {
            let mut doc = scene_doc(scenes, &entry.name)?;
            if let Some(look) = look {
                apply_look(&mut doc, look);
            }
            add(doc);
        }
        return Ok(docs);
    }
    let player = Player::offline(loaded)?;
    let timeline = player.timeline();
    let n = player.demo.steps.len();
    let picks: Vec<usize> = if n <= MAX_FRAMES {
        (0..n).collect()
    } else {
        (0..MAX_FRAMES).map(|i| i * n / MAX_FRAMES).collect()
    };
    for i in picks {
        let t = timeline.plans[i].duration.max(0.0) * 0.75;
        let picture = Picture::at(timeline, &player.demo, i, t);
        add(match picture.main_doc() {
            Some(doc) => doc.clone(),
            None => timeline.doc_at(&player.demo, i, t),
        });
    }
    Ok(docs)
}

/// The folder for `loaded`'s thumbnail under `root`: its name and a hash of
/// its contents and the app's version.
pub fn cache_dir(root: &Path, name: &str, loaded: &Loaded) -> PathBuf {
    let (demo, library, _) = loaded;
    let text = format!(
        "{}\n{demo:?}\n{library:?}\n{:?}",
        env!("CARGO_PKG_VERSION"),
        THUMB_SIZE
    );
    // FNV-1a: the same on every machine and Rust version.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let name: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(40)
        .collect();
    root.join(format!("{name}-{hash:016x}"))
}

/// Frames cached in `dir` (`0.png`, `1.png`...), if they are all there.
fn read_cache(dir: &Path) -> Option<Vec<RgbaImage>> {
    let count: usize = std::fs::read_to_string(dir.join("frames.txt"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let frames: Option<Vec<RgbaImage>> = (0..count)
        .map(|i| Some(image::open(dir.join(format!("{i}.png"))).ok()?.to_rgba8()))
        .collect();
    frames.filter(|f| !f.is_empty() && f.iter().all(|i| i.dimensions() == THUMB_SIZE.into()))
}

/// A demo's thumbnail frames: from the cache under `cache` when they are
/// there, otherwise rendered and then written there (a cache that cannot
/// be written is only a lost shortcut).
pub fn thumbnail(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    loaded: Loaded,
    name: &str,
    cache: Option<&Path>,
) -> Result<Vec<RgbaImage>, String> {
    let dir = cache.map(|root| cache_dir(root, name, &loaded));
    if let Some(frames) = dir.as_deref().and_then(read_cache) {
        return Ok(frames);
    }
    let [w, h] = THUMB_SIZE;
    let mut frames = Vec::new();
    for doc in frame_docs(loaded)? {
        let rgba = render_rgba(device, queue, &doc, THUMB_SIZE)?;
        frames.push(RgbaImage::from_raw(w, h, rgba).ok_or("a frame of the wrong size")?);
    }
    if let Some(dir) = dir {
        if std::fs::create_dir_all(&dir).is_ok() {
            let written = frames
                .iter()
                .enumerate()
                .all(|(i, f)| f.save(dir.join(format!("{i}.png"))).is_ok());
            if written {
                let _ = std::fs::write(dir.join("frames.txt"), frames.len().to_string());
            }
        }
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_gpu::gpu;

    #[test]
    fn every_bundled_demo_has_a_few_different_frames() {
        for b in ff_formats::demo::BUNDLED {
            let docs = frame_docs(ff_formats::demo::open(b.id).unwrap()).unwrap();
            assert!(
                (2..=MAX_FRAMES).contains(&docs.len()),
                "{}: {} frames",
                b.id,
                docs.len()
            );
            for pair in docs.windows(2) {
                assert!(pair[0].differs_from(&pair[1]), "{}", b.id);
            }
        }
    }

    #[test]
    fn thumbnails_render_once_and_then_come_from_the_cache() {
        let Some(gpu) = gpu() else { return };
        let root = std::env::temp_dir().join(format!("ff-thumbs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let open = || ff_formats::demo::open("sample").unwrap();
        let first = thumbnail(&gpu.device, &gpu.queue, open(), "sample", Some(&root)).unwrap();
        assert!(first.len() >= 2);
        let dir = cache_dir(&root, "sample", &open());
        assert!(dir.join("frames.txt").exists());
        // Marked, so a frame read back from the cache is recognisable.
        let mut marked = first[0].clone();
        marked.put_pixel(0, 0, image::Rgba([1, 2, 3, 255]));
        marked.save(dir.join("0.png")).unwrap();
        let again = thumbnail(&gpu.device, &gpu.queue, open(), "sample", Some(&root)).unwrap();
        assert_eq!(again.len(), first.len());
        assert_eq!(again[0].get_pixel(0, 0).0, [1, 2, 3, 255]);
        // Another demo, or the same one edited, has another folder.
        assert_ne!(
            cache_dir(&root, "tour", &ff_formats::demo::open("tour").unwrap()),
            dir
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
