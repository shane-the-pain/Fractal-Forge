// SPDX-License-Identifier: GPL-3.0-or-later

//! Bookmarks: favourite images kept between runs.
//!
//! Each bookmark is a small PNG in the `bookmarks` folder next to the
//! settings file, carrying its parameters like any image Fractal Forge
//! saves. So a bookmark opens like a saved image, and copying the PNG
//! somewhere else takes the fractal with it.

use std::path::{Path, PathBuf};

use eframe::egui;

use crate::settings::config_dir;

/// Thumbnail size of bookmark images (longest side, in pixels).
pub const BOOKMARK_SIZE: u32 = 256;

/// One bookmark.
pub struct Bookmark {
    /// Its entry name.
    pub name: String,
    /// Its PNG file.
    pub path: PathBuf,
    /// The PNG as a texture, once loaded.
    pub thumbnail: Option<egui::TextureHandle>,
}

impl std::fmt::Debug for Bookmark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bookmark")
            .field("name", &self.name)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// What the user did in the Bookmarks list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BookmarkAction {
    /// Nothing.
    None,
    /// Open this bookmark's PNG.
    Open(PathBuf),
    /// Bookmark the image on the canvas.
    Add,
    /// Delete bookmark `i`.
    Remove(usize),
}

/// The bookmarks.
#[derive(Debug, Default)]
pub struct Bookmarks {
    /// The folder they live in (none if the OS has no config folder).
    pub dir: Option<PathBuf>,
    /// The bookmarks, oldest first.
    pub items: Vec<Bookmark>,
}

impl Bookmarks {
    /// The bookmarks in the config folder.
    pub fn load() -> Self {
        Self::load_from(config_dir().map(|d| d.join("bookmarks")))
    }

    /// The bookmarks in `dir`, oldest first.
    pub fn load_from(dir: Option<PathBuf>) -> Self {
        let mut items: Vec<(std::time::SystemTime, Bookmark)> = Vec::new();
        if let Some(d) = &dir {
            if let Ok(read) = std::fs::read_dir(d) {
                for e in read.flatten() {
                    let path = e.path();
                    let is_png = path
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("png"));
                    if !is_png {
                        continue;
                    }
                    let when = e
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    let name = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    items.push((
                        when,
                        Bookmark {
                            name,
                            path,
                            thumbnail: None,
                        },
                    ));
                }
            }
        }
        items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
        Self {
            dir,
            items: items.into_iter().map(|(_, b)| b).collect(),
        }
    }

    /// A name not used yet, made from `base`.
    pub fn unique_name(&self, base: &str) -> String {
        let base = ff_formats::par::clean_entry_name(base);
        let taken = |n: &str| self.items.iter().any(|b| b.name.eq_ignore_ascii_case(n));
        if !taken(&base) {
            return base;
        }
        (2..)
            .map(|i| format!("{base}_{i}"))
            .find(|n| !taken(n))
            .expect("some name is free")
    }

    /// Saves a bookmark PNG named `name` (already unique) and lists it.
    pub fn add(&mut self, name: &str, png: &[u8]) -> Result<PathBuf, String> {
        let dir = self
            .dir
            .clone()
            .ok_or("this system has no settings folder for bookmarks")?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(format!("{name}.png"));
        std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
        self.items.push(Bookmark {
            name: name.to_string(),
            path: path.clone(),
            thumbnail: None,
        });
        Ok(path)
    }

    /// Deletes bookmark `i` and its file.
    pub fn remove(&mut self, i: usize) -> Result<(), String> {
        if i >= self.items.len() {
            return Ok(());
        }
        let b = self.items.remove(i);
        match std::fs::remove_file(&b.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("{}: {e}", b.path.display())),
        }
    }

    /// Names matching `needle` (lower case), with their files, for search.
    pub fn matching(&self, needle: &str) -> Vec<(String, PathBuf)> {
        self.items
            .iter()
            .filter(|b| b.name.to_lowercase().contains(needle))
            .map(|b| (b.name.clone(), b.path.clone()))
            .collect()
    }

    /// The Bookmarks section of the Library.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> BookmarkAction {
        let mut action = BookmarkAction::None;
        let ctx = ui.ctx().clone();
        if ui
            .button("⭐ Bookmark this view")
            .on_hover_text("Keep this image here (Cmd/Ctrl+D)")
            .clicked()
        {
            action = BookmarkAction::Add;
        }
        if self.items.is_empty() {
            ui.label(
                egui::RichText::new("Bookmarked images appear here.")
                    .weak()
                    .italics(),
            );
        }
        for (i, b) in self.items.iter_mut().enumerate().rev() {
            if b.thumbnail.is_none() {
                b.thumbnail = load_thumbnail(&ctx, &b.path);
            }
            ui.horizontal(|ui| {
                let size = egui::vec2(56.0, 36.0);
                let r = match &b.thumbnail {
                    Some(t) => ui.add(
                        egui::Image::new(t)
                            .fit_to_exact_size(size)
                            .sense(egui::Sense::click()),
                    ),
                    None => ui.allocate_exact_size(size, egui::Sense::click()).1,
                };
                let label = ui.selectable_label(false, &b.name);
                if r.clicked() || label.clicked() {
                    action = BookmarkAction::Open(b.path.clone());
                }
                label.context_menu(|ui| {
                    if ui.button("Delete bookmark").clicked() {
                        action = BookmarkAction::Remove(i);
                        ui.close();
                    }
                });
            });
        }
        action
    }
}

/// Loads a bookmark PNG as a texture.
fn load_thumbnail(ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture(
        format!("bookmark-{}", path.display()),
        color,
        egui::TextureOptions::LINEAR,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_are_saved_listed_and_deleted() {
        let dir = std::env::temp_dir().join(format!("ff-bookmarks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut b = Bookmarks::load_from(Some(dir.clone()));
        assert!(b.items.is_empty());
        let png = ff_formats::png_meta::encode_png(1, 1, &[1, 2, 3, 255], &[]).unwrap();
        let name = b.unique_name("seahorse view");
        b.add(&name, &png).unwrap();
        let second = b.unique_name("seahorse view");
        assert_ne!(name, second);
        b.add(&second, &png).unwrap();
        let reloaded = Bookmarks::load_from(Some(dir.clone()));
        assert_eq!(reloaded.items.len(), 2);
        assert_eq!(b.matching(&name.to_lowercase()).len(), 2);
        b.remove(0).unwrap();
        assert_eq!(Bookmarks::load_from(Some(dir.clone())).items.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
