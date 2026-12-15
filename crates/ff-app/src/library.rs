// SPDX-License-Identifier: GPL-3.0-or-later

//! Files the user opened (dropped on the window, picked with Open, or named on
//! the command line), folders the Library indexes, and the Library panel that
//! lists them next to the built-in types.

use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};

use eframe::egui::{self, RichText};
use ff_color::Palette;
use ff_core::attractor::{AttractorType, ATTRACTOR_TYPES};
use ff_core::drawn::Drawn;
use ff_formats::disk::{FileKind, IndexedFile};
use ff_formats::par::EmbeddedKind;
use ff_formats::{disk, png_meta, resolve, ParFile};
use ff_formula::builtins::{BuiltinType, Group, BUILTIN_TYPES};
use ff_formula::{FormulaError, FrmFile};

use crate::document::{Document, Source};
use crate::learn::guide::{self as field_guide, Shown};

/// A file's parsed contents.
#[derive(Debug)]
pub enum FileContent {
    /// Formulas.
    Frm(FrmFile),
    /// Saved images, with any embedded formulas.
    Par(ParFile),
    /// L-systems (`.l`) or iterated function systems (`.ifs`): their names.
    Drawn(Vec<String>),
}

/// An opened file.
#[derive(Debug)]
pub struct LoadedFile {
    /// Where it is.
    pub path: PathBuf,
    /// Its file name, for display.
    pub name: String,
    /// What is in it.
    pub content: FileContent,
    /// For a PNG: the palette stored with its parameters, used for the map
    /// file its entry names.
    pub stored_map: Option<Vec<[u8; 3]>>,
    /// For a PNG: Fractal Forge's coloring settings (see
    /// [`Document::look_text`]).
    pub stored_look: Option<String>,
}

/// Reads a `.frm` or `.par` file, or the parameters a PNG image carries.
/// Other extensions are read as `.par` when they have entries with `type=`,
/// else as formulas.
pub fn load(path: &Path) -> Result<LoadedFile, String> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "png" {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let text = png_meta::png_par_text(&bytes)
            .ok_or_else(|| format!("{name} has no Fractal Forge parameters"))?;
        return Ok(LoadedFile {
            path: path.to_path_buf(),
            name: name.clone(),
            content: FileContent::Par(ParFile::parse(Some(&name), &text)),
            stored_map: png_meta::png_map(&bytes),
            stored_look: png_meta::png_text(&bytes, png_meta::LOOK_KEYWORD),
        });
    }
    let text = disk::read_text(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let content = match ext.as_str() {
        "frm" => FileContent::Frm(FrmFile::parse(Some(&name), &text)),
        "par" => FileContent::Par(ParFile::parse(Some(&name), &text)),
        "l" => FileContent::Drawn(disk::entry_names(FileKind::LSystem, &text)),
        "ifs" => FileContent::Drawn(disk::entry_names(FileKind::Ifs, &text)),
        _ => {
            let par = ParFile::parse(Some(&name), &text);
            if par.entries.iter().any(|e| e.get("type").is_some()) {
                FileContent::Par(par)
            } else {
                FileContent::Frm(FrmFile::parse(Some(&name), &text))
            }
        }
    };
    let count = match &content {
        FileContent::Frm(f) => f.entries.len(),
        FileContent::Par(p) => p.entries.len() + p.embedded.len(),
        FileContent::Drawn(names) => names.len(),
    };
    if count == 0 {
        return Err(format!("{name}: no entries found"));
    }
    Ok(LoadedFile {
        path: path.to_path_buf(),
        name,
        content,
        stored_map: None,
        stored_look: None,
    })
}

/// Something to show in the inspector after an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// A formula did not compile: the error and the offending line.
    FormulaError {
        /// The error, with file, entry, line and column.
        text: String,
        /// The line it points at.
        line: String,
        /// The column it points at, from 1.
        col: u32,
    },
    /// Anything else that went wrong.
    Error(String),
    /// Something the user should know.
    Info(String),
}

impl Message {
    fn formula(e: &FormulaError, source: &str) -> Message {
        let line = source
            .lines()
            .nth(e.pos.line.saturating_sub(1) as usize)
            .unwrap_or("")
            .to_string();
        Message::FormulaError {
            text: e.to_string(),
            line,
            col: e.pos.col,
        }
    }
}

/// What the user picked in the Library (or dragged onto the canvas).
#[derive(Clone, Debug)]
pub enum Pick {
    /// A built-in type.
    Builtin(&'static BuiltinType),
    /// Formula `j` of opened file `i`.
    Formula(usize, usize),
    /// Embedded formula `j` of opened `.par` file `i`.
    Embedded(usize, usize),
    /// Entry `j` of opened `.par` file `i`.
    ParEntry(usize, usize),
    /// A file in an indexed folder, and the entry name (none for a `.map`).
    Indexed(PathBuf, FileKind, Option<String>),
    /// Entry `j` of opened `.l` or `.ifs` file `i`.
    Drawn(usize, usize),
    /// An attractor.
    Attractor(&'static AttractorType),
    /// Formula `j` of file `i` of My formulas.
    Mine(usize, usize),
}

/// A folder the Library indexes, with what was found in it.
#[derive(Debug)]
pub struct Folder {
    /// The folder.
    pub root: PathBuf,
    /// Its classic files, once indexed.
    pub files: Vec<IndexedFile>,
    /// Still indexing in the background.
    pending: Option<mpsc::Receiver<Vec<IndexedFile>>>,
}

impl Folder {
    /// Starts indexing `root` in the background.
    pub fn index(root: PathBuf) -> Folder {
        let (tx, rx) = mpsc::channel();
        let dir = root.clone();
        std::thread::spawn(move || {
            let _ = tx.send(disk::index_folder(&dir));
        });
        Folder {
            root,
            files: Vec::new(),
            pending: Some(rx),
        }
    }

    /// Whether indexing is still running.
    pub fn indexing(&self) -> bool {
        self.pending.is_some()
    }

    /// Picks up the result of indexing; returns true when it just arrived.
    fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        match rx.try_recv() {
            Ok(files) => {
                self.files = files;
                self.pending = None;
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                true
            }
        }
    }

    fn label(&self) -> String {
        self.root.file_name().map_or_else(
            || self.root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }
}

/// Opened files, indexed folders and what was last picked.
#[derive(Debug, Default)]
pub struct Library {
    /// Opened files, newest last.
    pub files: Vec<LoadedFile>,
    /// Indexed folders.
    pub folders: Vec<Folder>,
    /// The search box.
    pub search: String,
    /// The latest message for the inspector.
    pub message: Option<Message>,
    /// The highlighted search result (Up/Down move it, Enter opens it).
    pub selected: usize,
    /// The files of My formulas (see [`crate::formula::mine`]).
    pub mine: Vec<LoadedFile>,
    /// Where My formulas lives; `None` lists none (tests, no settings folder).
    pub mine_dir: Option<PathBuf>,
    /// The files of My rules (see [`crate::rules::mine`]), with their rule
    /// names.
    pub rules: Vec<(PathBuf, Vec<String>)>,
    /// Where My rules lives; `None` lists none (tests, no settings folder).
    pub rules_dir: Option<PathBuf>,
}

/// Most search results listed at once.
const MAX_RESULTS: usize = 300;

impl Library {
    /// Starts indexing `root`, unless it is already indexed.
    pub fn add_folder(&mut self, root: PathBuf) {
        if !self.folders.iter().any(|f| f.root == root) {
            self.folders.push(Folder::index(root));
        }
    }

    /// Reads the files of My formulas again.
    pub fn reload_mine(&mut self) {
        self.mine = self
            .mine_dir
            .as_deref()
            .map(crate::formula::mine::files)
            .unwrap_or_default()
            .iter()
            .filter_map(|p| match load(p) {
                Ok(f) => Some(f),
                // An empty file (being written, or a formula deleted from
                // it) is not an error worth a message.
                Err(e) => {
                    log::info!("My formulas: {e}");
                    None
                }
            })
            .collect();
    }

    /// Reads the files of My rules again.
    pub fn reload_rules(&mut self) {
        self.rules = self
            .rules_dir
            .as_deref()
            .map(crate::rules::mine::files)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| {
                let text = disk::read_text(&p).ok()?;
                let kind = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ifs")) {
                    FileKind::Ifs
                } else {
                    FileKind::LSystem
                };
                let names = disk::entry_names(kind, &text);
                (!names.is_empty()).then_some((p, names))
            })
            .collect();
    }

    /// Picks up finished indexing; returns true while any is still running.
    pub fn poll(&mut self) -> bool {
        for f in &mut self.folders {
            f.poll();
        }
        self.folders.iter().any(Folder::indexing)
    }

    /// Opens a file the user picked or dropped. A `.map` file becomes the
    /// palette and a PNG image with parameters is shown at once; other files
    /// are listed in the Library for the user to pick an entry.
    pub fn open_file(&mut self, path: &Path, doc: &mut Document) {
        match FileKind::of(path) {
            Some(FileKind::Map) => self.apply_map(path, doc),
            _ => {
                let png = path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("png"));
                if let Some(i) = self.open(path) {
                    if png {
                        if let FileContent::Par(p) = &self.files[i].content {
                            if !p.entries.is_empty() {
                                self.apply(Pick::ParEntry(i, 0), doc);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Shows the image a PNG with parameters (a bookmark) holds, without
    /// listing the file under Opened files.
    pub fn open_image_entry(&mut self, path: &Path, doc: &mut Document) {
        match load(path) {
            Ok(file) => {
                self.files.push(file);
                let i = self.files.len() - 1;
                self.apply(Pick::ParEntry(i, 0), doc);
                self.files.remove(i);
            }
            Err(e) => self.message = Some(Message::Error(e)),
        }
    }

    fn apply_map(&mut self, path: &Path, doc: &mut Document) {
        match disk::read_map(path) {
            Ok((colors, warnings)) => {
                let name = path
                    .file_name()
                    .map_or_else(|| "palette".into(), |n| n.to_string_lossy().into_owned());
                doc.set_map_palette(&name, Palette::new(colors));
                self.message = if warnings.is_empty() {
                    None
                } else {
                    Some(Message::Info(warnings.join("\n")))
                };
            }
            Err(e) => self.message = Some(Message::Error(e)),
        }
    }

    /// Opens `path`, replacing an already open copy. Returns the file's index.
    pub fn open(&mut self, path: &Path) -> Option<usize> {
        match load(path) {
            Ok(file) => {
                self.files.retain(|f| f.path != file.path);
                self.files.push(file);
                self.message = None;
                Some(self.files.len() - 1)
            }
            Err(e) => {
                self.message = Some(Message::Error(e));
                None
            }
        }
    }

    /// Opens `path` and, if `entry` is given, applies that entry to `doc`.
    pub fn open_and_apply(&mut self, path: &Path, entry: Option<&str>, doc: &mut Document) {
        let Some(i) = self.open(path) else { return };
        let Some(entry) = entry else { return };
        let pick = match &self.files[i].content {
            FileContent::Frm(f) => f
                .entries
                .iter()
                .position(|e| e.name.eq_ignore_ascii_case(entry))
                .map(|j| Pick::Formula(i, j)),
            FileContent::Par(p) => p
                .entries
                .iter()
                .position(|e| e.name.eq_ignore_ascii_case(entry))
                .map(|j| Pick::ParEntry(i, j))
                .or_else(|| {
                    p.formulas
                        .entries
                        .iter()
                        .position(|e| e.name.eq_ignore_ascii_case(entry))
                        .map(|j| Pick::Embedded(i, j))
                }),
            FileContent::Drawn(names) => names
                .iter()
                .position(|n| n.eq_ignore_ascii_case(entry))
                .map(|j| Pick::Drawn(i, j)),
        };
        match pick {
            Some(pick) => self.apply(pick, doc),
            None => {
                self.message = Some(Message::Error(format!(
                    "{} has no entry `{entry}`",
                    self.files[i].name
                )))
            }
        }
    }

    /// Shows entry `name` of the `.l` or `.ifs` file at `path`.
    fn apply_drawn_file(&mut self, path: &Path, name: &str, doc: &mut Document) {
        match disk::load_drawn(path, Some(name)) {
            Ok((d, warnings)) => {
                doc.set_drawn(d.drawn);
                if !warnings.is_empty() {
                    self.message = Some(Message::Info(format!("{name}: {}", warnings.join("\n"))));
                }
            }
            Err(e) => self.message = Some(Message::Error(e)),
        }
    }

    /// Shows an L-system or IFS defined inside the `.par` file at `path`
    /// (`lsys:name` or `ifs:name`).
    fn apply_embedded_drawn(
        &mut self,
        path: &Path,
        kind: EmbeddedKind,
        name: &str,
        doc: &mut Document,
    ) {
        let text = match disk::read_text(path) {
            Ok(t) => t,
            Err(e) => {
                self.message = Some(Message::Error(format!("{}: {e}", path.display())));
                return;
            }
        };
        let par = ParFile::parse(None, &text);
        let Some(e) = par
            .embedded
            .iter()
            .find(|e| e.kind == kind && e.name.eq_ignore_ascii_case(name))
        else {
            self.message = Some(Message::Error(format!("no `{name}` in {}", path.display())));
            return;
        };
        let file = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let parsed = match kind {
            EmbeddedKind::LSystem => ff_formats::lsys::find(&e.text, name).map(|l| {
                (
                    l.system.map(|s| Drawn::LSystem {
                        system: Arc::new(s),
                        file: file.clone(),
                    }),
                    l.warnings,
                )
            }),
            EmbeddedKind::Ifs => ff_formats::ifs::find(&e.text, name).map(|f| {
                (
                    f.system.map(|s| Drawn::Ifs {
                        system: Arc::new(s),
                        file: file.clone(),
                    }),
                    f.warnings,
                )
            }),
            EmbeddedKind::Formula => None,
        };
        match parsed {
            Some((Ok(d), warnings)) => {
                doc.set_drawn(d);
                if !warnings.is_empty() {
                    self.message = Some(Message::Info(warnings.join("\n")));
                }
            }
            Some((Err(err), _)) => self.message = Some(Message::Error(err)),
            None => self.message = Some(Message::Error(format!("no `{name}` in {file}"))),
        }
    }

    /// Shows what was picked.
    pub fn apply(&mut self, pick: Pick, doc: &mut Document) {
        self.message = None;
        match pick {
            Pick::Builtin(t) => doc.set_builtin(t),
            Pick::Attractor(t) => doc.set_drawn(Drawn::Attractor(t)),
            Pick::Drawn(i, j) => {
                let file = &self.files[i];
                let FileContent::Drawn(names) = &file.content else {
                    return;
                };
                let path = file.path.clone();
                let name = names[j].clone();
                self.apply_drawn_file(&path, &name, doc);
            }
            Pick::Indexed(path, kind, entry) => match kind {
                FileKind::Map => self.apply_map(&path, doc),
                FileKind::LSystem | FileKind::Ifs => {
                    let Some(name) = entry else { return };
                    self.apply_drawn_file(&path, &name, doc);
                }
                FileKind::Par | FileKind::Frm => {
                    let entry = entry.map(|e| match e.split_once(':') {
                        Some((prefix, name)) if prefix.eq_ignore_ascii_case("frm") => {
                            name.to_string()
                        }
                        _ => e,
                    });
                    if let Some((prefix, name)) = entry.as_deref().and_then(|e| e.split_once(':')) {
                        let kind = match prefix.to_ascii_lowercase().as_str() {
                            "lsys" => Some(EmbeddedKind::LSystem),
                            "ifs" => Some(EmbeddedKind::Ifs),
                            _ => None,
                        };
                        if let Some(kind) = kind {
                            self.apply_embedded_drawn(&path, kind, name, doc);
                            return;
                        }
                    }
                    self.open_and_apply(&path, entry.as_deref(), doc);
                }
            },
            Pick::Formula(i, j) | Pick::Embedded(i, j) | Pick::Mine(i, j) => {
                let files = if matches!(pick, Pick::Mine(..)) {
                    &self.mine
                } else {
                    &self.files
                };
                let Some(file) = files.get(i) else { return };
                let (frm, text) = match &file.content {
                    FileContent::Frm(f) => (f, f.text.as_str()),
                    FileContent::Par(p) => (&p.formulas, p.formulas.text.as_str()),
                    FileContent::Drawn(_) => return,
                };
                let Some(entry) = frm.entries.get(j) else {
                    return;
                };
                match frm.compile(entry) {
                    Ok(program) => {
                        doc.set_formula(Arc::new(program), file.name.clone(), frm.definition(entry))
                    }
                    Err(e) => self.message = Some(Message::formula(&e, text)),
                }
            }
            Pick::ParEntry(i, j) => {
                let file = &self.files[i];
                let FileContent::Par(par) = &file.content else {
                    return;
                };
                let view = par.entries[j].view();
                let mut notes: Vec<String> = view.warnings.iter().map(|w| w.to_string()).collect();
                // Formula files: ones already open first, then the folders of
                // the .par file and of the open formula files.
                let mut dirs: Vec<PathBuf> = Vec::new();
                if let Some(d) = file.path.parent() {
                    dirs.push(d.to_path_buf());
                }
                for f in &self.files {
                    if let Some(d) = f.path.parent() {
                        if !dirs.iter().any(|x| x == d) {
                            dirs.push(d.to_path_buf());
                        }
                    }
                }
                let open_files = &self.files;
                let mut open = |name: &str| -> Result<FrmFile, String> {
                    let bare = name.rsplit(['/', '\\']).next().unwrap_or(name);
                    if let Some(f) = open_files
                        .iter()
                        .find(|f| f.name.eq_ignore_ascii_case(bare))
                    {
                        if let FileContent::Frm(frm) = &f.content {
                            return Ok(frm.clone());
                        }
                    }
                    let path = disk::find_file(name, &dirs).ok_or_else(|| {
                        format!("formula file `{name}` not found; drop it on the window too")
                    })?;
                    let text =
                        disk::read_text(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                    Ok(FrmFile::parse(file_name.as_deref(), &text))
                };
                let mut open_text = |name: &str| -> Result<(String, String), String> {
                    let path = disk::find_file(name, &dirs)
                        .ok_or_else(|| format!("`{name}` not found; drop it on the window too"))?;
                    let text =
                        disk::read_text(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                    let file_name = path
                        .file_name()
                        .map_or_else(|| name.to_string(), |n| n.to_string_lossy().into_owned());
                    Ok((file_name, text))
                };
                let resolved = match ff_formats::resolve_drawn(&view, &par.embedded, &mut open_text)
                {
                    Some(r) => r,
                    None => resolve(&view, &par.formulas, &mut open),
                };
                match resolved {
                    Ok(mut r) => {
                        if let Some(stored) = &file.stored_map {
                            if r.coloring.map_name.is_some() {
                                r.coloring.palette = Some(stored.clone());
                            }
                        }
                        if let (Some(name), None) =
                            (r.coloring.map_name.clone(), &r.coloring.palette)
                        {
                            match disk::load_map(&name, &dirs) {
                                Ok((colors, warnings)) => {
                                    r.coloring.palette = Some(colors);
                                    notes.extend(warnings);
                                }
                                Err(e) => notes.push(e),
                            }
                        }
                        doc.apply_resolved(&r);
                        doc.loaded_from(&par.entries[j], &view, Some(file.path.clone()));
                        if let Some(look) = &file.stored_look {
                            doc.apply_look(look);
                        }
                        notes.extend(r.warnings);
                        if !notes.is_empty() {
                            self.message = Some(Message::Info(notes.join("\n")));
                        }
                    }
                    Err(ff_formats::ResolveError::Formula(e)) => {
                        let text = match &e.file {
                            Some(f) if !f.eq_ignore_ascii_case(&file.name) => {
                                open(f).map(|f| f.text).unwrap_or_default()
                            }
                            _ => par.formulas.text.clone(),
                        };
                        self.message = Some(Message::formula(&e, &text));
                    }
                    Err(e) => self.message = Some(Message::Error(e.to_string())),
                }
            }
        }
    }

    /// The Library panel: what to do besides picks it applies itself.
    /// `bookmarks` are the bookmarks' names and files, for search;
    /// `focus_search` puts the keyboard in the search box.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        doc: &mut Document,
        bookmarks: &[(String, PathBuf)],
        focus_search: bool,
    ) -> LibraryAction {
        let mut pick = None;
        let mut action = LibraryAction::None;
        ui.add_space(4.0);
        let mut search_box = None;
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    // A fixed id: the panes around the box change as a search
                    // starts, and an automatic id would change with them,
                    // taking the keyboard focus away mid-word.
                    .id(egui::Id::unique("library-search"))
                    .hint_text("🔍 Search (Cmd/Ctrl+F or /)")
                    .desired_width(ui.available_width() - 28.0),
            );
            if focus_search {
                r.request_focus();
            }
            if r.changed() {
                self.selected = 0;
            }
            if !self.search.is_empty() && ui.small_button("✕").on_hover_text("Clear").clicked() {
                self.search.clear();
            }
            search_box = Some(r);
        });
        ui.add_space(2.0);
        if !self.search.trim().is_empty() {
            let hits = self.search_hits(bookmarks);
            if let Some(r) = &search_box {
                if r.has_focus() {
                    let (down, up) = ui.input(|i| {
                        (
                            i.key_pressed(egui::Key::ArrowDown),
                            i.key_pressed(egui::Key::ArrowUp),
                        )
                    });
                    if down {
                        self.selected = (self.selected + 1).min(hits.len().saturating_sub(1));
                    }
                    if up {
                        self.selected = self.selected.saturating_sub(1);
                    }
                }
                let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if entered {
                    match hits.get(self.selected).map(|(_, h)| h.clone()) {
                        Some(Hit::Pick(p)) => pick = Some(p),
                        Some(Hit::Bookmark(path)) => action = LibraryAction::OpenBookmark(path),
                        Some(Hit::Guide(page)) => action = LibraryAction::Guide(page),
                        None => {}
                    }
                }
            }
            if let Some(hit) = self.results_ui(ui, &hits) {
                match hit {
                    Hit::Pick(p) => pick = Some(p),
                    Hit::Bookmark(path) => action = LibraryAction::OpenBookmark(path),
                    Hit::Guide(page) => action = LibraryAction::Guide(page),
                }
            }
            if let Some(pick) = pick {
                self.apply(pick, doc);
            }
            return action;
        }
        let current = match &doc.source {
            Source::Builtin(t) => Some(t.name),
            Source::Drawn(ff_core::drawn::Drawn::Attractor(t)) => Some(t.name),
            Source::Formula { .. } | Source::Drawn(_) => None,
        };
        self.mine_ui(ui, &mut pick, &mut action);
        self.rules_ui(ui, &mut pick, &mut action);
        // Opened files and library folders come first once there are any:
        // they are what the user came for.
        let files_first = !self.files.is_empty() || !self.folders.is_empty();
        if !self.files.is_empty() {
            self.files_ui(ui, &mut pick, &mut action);
        }
        if !self.folders.is_empty() {
            self.folders_ui(ui, &mut pick, &mut action);
        }
        for (group, title) in [
            (Group::Classic, "Classic types"),
            (Group::Functions, "Function types"),
            (Group::Newton, "Newton types"),
        ] {
            egui::CollapsingHeader::new(title)
                .default_open(group == Group::Classic && !files_first)
                .show(ui, |ui| {
                    for t in BUILTIN_TYPES.iter().filter(|t| t.group == group) {
                        ui.horizontal(|ui| {
                            let r = ui
                                .selectable_label(current == Some(t.name), t.name)
                                .on_hover_text(type_hover(t.title, t.name));
                            if r.clicked() {
                                pick = Some(Pick::Builtin(t));
                            }
                            r.context_menu(|ui| {
                                if ui
                                    .button("Edit a copy")
                                    .on_hover_text("Open this type as a formula of your own in the formula editor")
                                    .clicked()
                                {
                                    action = LibraryAction::CopyBuiltin(t.name);
                                    ui.close();
                                }
                            });
                            if let Some(page) = about_button(ui, field_guide::page_id(t.name)) {
                                action = LibraryAction::Guide(page);
                            }
                        });
                    }
                });
        }
        if self.files.is_empty() {
            self.files_ui(ui, &mut pick, &mut action);
        }
        if self.folders.is_empty() {
            self.folders_ui(ui, &mut pick, &mut action);
        }
        egui::CollapsingHeader::new("Attractors")
            .default_open(false)
            .show(ui, |ui| {
                for t in ATTRACTOR_TYPES {
                    ui.horizontal(|ui| {
                        let r = ui
                            .selectable_label(current == Some(t.name), t.title)
                            .interact(egui::Sense::drag());
                        r.dnd_set_drag_payload(Pick::Attractor(t));
                        if r.on_hover_text(type_hover(t.name, t.name)).clicked() {
                            pick = Some(Pick::Attractor(t));
                        }
                        if let Some(page) = about_button(ui, field_guide::page_id(t.name)) {
                            action = LibraryAction::Guide(page);
                        }
                    });
                }
                ui.label(
                    RichText::new(
                        "L-systems and IFS come from .l and .ifs files: drop them on the \
                         window or add your Fractint folder.",
                    )
                    .weak()
                    .small(),
                );
            });
        if let Some(pick) = pick {
            self.apply(pick, doc);
        }
        action
    }

    /// My formulas: the user's own, saved from the formula editor.
    fn mine_ui(&self, ui: &mut egui::Ui, pick: &mut Option<Pick>, action: &mut LibraryAction) {
        let header = egui::CollapsingHeader::new("My formulas")
            .default_open(true)
            .show(ui, |ui| {
                if self.mine.is_empty() {
                    ui.label(
                        RichText::new(
                            "Formulas you write in the formula editor are kept here. \
                             Right-click any type or formula and choose Edit a copy, \
                             or start a new one:",
                        )
                        .weak()
                        .italics(),
                    );
                }
                for (i, file) in self.mine.iter().enumerate() {
                    let FileContent::Frm(f) = &file.content else {
                        continue;
                    };
                    for (j, e) in f.entries.iter().enumerate() {
                        let r = ui
                            .selectable_label(false, format!("ƒ {}", e.name))
                            .interact(egui::Sense::drag())
                            .on_hover_text(format!(
                                "{}\nClick to show it; double-click or right-click to edit",
                                file.name
                            ));
                        r.dnd_set_drag_payload(Pick::Mine(i, j));
                        if r.double_clicked() {
                            *action = LibraryAction::EditFormula(file.path.clone(), e.name.clone());
                        } else if r.clicked() {
                            *pick = Some(Pick::Mine(i, j));
                        }
                        r.context_menu(|ui| {
                            if ui.button("Edit").clicked() {
                                *action =
                                    LibraryAction::EditFormula(file.path.clone(), e.name.clone());
                                ui.close();
                            }
                            if ui.button("Edit a copy").clicked() {
                                *action = LibraryAction::CopyFormula {
                                    name: e.name.clone(),
                                    definition: f.definition(e).to_string(),
                                };
                                ui.close();
                            }
                        });
                    }
                }
                ui.menu_button("➕ New formula", |ui| {
                    for (k, t) in ff_formula::templates::TEMPLATES.iter().enumerate() {
                        if ui.button(t.title).on_hover_text(t.about).clicked() {
                            *action = LibraryAction::NewFormula(k);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("Write a formula of your own, from a template");
            });
        header.header_response.on_hover_text(
            self.mine_dir
                .as_ref()
                .map_or_else(String::new, |d| d.display().to_string()),
        );
    }

    /// My rules: L-systems and IFS saved from the Rules panel.
    fn rules_ui(&self, ui: &mut egui::Ui, pick: &mut Option<Pick>, action: &mut LibraryAction) {
        let header = egui::CollapsingHeader::new("My rules")
            .default_open(true)
            .show(ui, |ui| {
                if self.rules.is_empty() {
                    ui.label(
                        RichText::new(
                            "L-systems and IFS you change in the Rules panel are kept here. \
                             Right-click one and choose Edit a copy, or start a new one:",
                        )
                        .weak()
                        .italics(),
                    );
                }
                for (path, names) in &self.rules {
                    let ifs = path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("ifs"));
                    let (icon, kind) = if ifs {
                        ("🍃", FileKind::Ifs)
                    } else {
                        ("🌿", FileKind::LSystem)
                    };
                    for name in names {
                        let entry = Pick::Indexed(path.clone(), kind, Some(name.clone()));
                        let r = ui
                            .selectable_label(false, format!("{icon} {name}"))
                            .interact(egui::Sense::drag())
                            .on_hover_text(format!(
                                "{}\nClick to show it; double-click or right-click to edit",
                                path.file_name()
                                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                            ));
                        r.dnd_set_drag_payload(entry.clone());
                        if r.double_clicked() {
                            *action = LibraryAction::EditRule(path.clone(), name.clone());
                        } else if r.clicked() {
                            *pick = Some(entry.clone());
                        }
                        r.context_menu(|ui| {
                            if ui.button("Edit").clicked() {
                                *action = LibraryAction::EditRule(path.clone(), name.clone());
                                ui.close();
                            }
                            if ui.button("Edit a copy").clicked() {
                                *action = LibraryAction::CopyRule(RuleRef::File(
                                    path.clone(),
                                    kind,
                                    name.clone(),
                                ));
                                ui.close();
                            }
                        });
                    }
                }
                ui.menu_button("➕ New rule", |ui| {
                    if ui.button("L-system").clicked() {
                        *action = LibraryAction::NewRule(crate::rules::Kind::LSystem);
                        ui.close();
                    }
                    if ui.button("IFS").clicked() {
                        *action = LibraryAction::NewRule(crate::rules::Kind::Ifs);
                        ui.close();
                    }
                })
                .response
                .on_hover_text("Write an L-system or IFS of your own in the Rules panel");
            });
        header.header_response.on_hover_text(
            self.rules_dir
                .as_ref()
                .map_or_else(String::new, |d| d.display().to_string()),
        );
    }

    /// Indexed folders, their files and entries.
    fn folders_ui(
        &mut self,
        ui: &mut egui::Ui,
        pick: &mut Option<Pick>,
        action: &mut LibraryAction,
    ) {
        egui::CollapsingHeader::new("Library folders")
            .default_open(true)
            .show(ui, |ui| {
                if self.folders.is_empty() {
                    ui.label(
                        RichText::new("Add your Fractint folder to browse its files here.")
                            .weak()
                            .italics(),
                    );
                }
                for (i, folder) in self.folders.iter().enumerate() {
                    let title = if folder.indexing() {
                        format!("{} (indexing…)", folder.label())
                    } else {
                        format!("{} ({} files)", folder.label(), folder.files.len())
                    };
                    let header = egui::CollapsingHeader::new(title)
                        .id_salt(("folder", i))
                        .default_open(self.folders.len() == 1)
                        .show(ui, |ui| {
                            for (j, file) in folder.files.iter().enumerate() {
                                file_ui(ui, file, (i, j), pick, action);
                            }
                        });
                    header.header_response.context_menu(|ui| {
                        if ui.button("Index again").clicked() {
                            *action = LibraryAction::Reindex(folder.root.clone());
                            ui.close();
                        }
                        if ui.button("Remove from the Library").clicked() {
                            *action = LibraryAction::RemoveFolder(folder.root.clone());
                            ui.close();
                        }
                    });
                    header
                        .header_response
                        .on_hover_text(format!("{}\nRight-click for options", folder.root.display()));
                }
                if ui
                    .button("➕ Add folder…")
                    .on_hover_text("Index a folder of .par, .frm, .map, .l and .ifs files, such as your old Fractint folder")
                    .clicked()
                {
                    *action = LibraryAction::AddFolder;
                }
            });
    }

    /// Entries matching the search box, across built-in types, opened
    /// files, indexed folders and bookmarks.
    fn search_hits(&self, bookmarks: &[(String, PathBuf)]) -> Vec<(String, Hit)> {
        let needle = self.search.trim().to_lowercase();
        let hit = |s: &str| s.to_lowercase().contains(&needle);
        let mut hits: Vec<(String, Hit)> = Vec::new();
        for (name, path) in bookmarks {
            if hit(name) {
                hits.push((
                    format!("⭐ {name}  ·  bookmark"),
                    Hit::Bookmark(path.clone()),
                ));
            }
        }
        for t in BUILTIN_TYPES.iter() {
            if hit(t.name) || hit(t.title) {
                hits.push((
                    format!("{}  ·  built-in", t.name),
                    Hit::Pick(Pick::Builtin(t)),
                ));
            }
        }
        for t in ATTRACTOR_TYPES {
            if hit(t.name) || hit(t.title) {
                hits.push((
                    format!("{}  ·  attractor", t.title),
                    Hit::Pick(Pick::Attractor(t)),
                ));
            }
        }
        for page in ff_formats::learn::field_guide().search(&needle) {
            hits.push((
                format!("🧭 {}  ·  Field guide", page.title),
                Hit::Guide(Shown::Page(page.id.clone())),
            ));
        }
        for (i, file) in self.mine.iter().enumerate() {
            if let FileContent::Frm(f) = &file.content {
                for (j, e) in f.entries.iter().enumerate() {
                    if hit(&e.name) {
                        hits.push((
                            format!("{}  ·  My formulas", e.name),
                            Hit::Pick(Pick::Mine(i, j)),
                        ));
                    }
                }
            }
        }
        for (i, file) in self.files.iter().enumerate() {
            let names: Vec<(String, Pick)> = match &file.content {
                FileContent::Frm(f) => f
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(j, e)| (e.name.clone(), Pick::Formula(i, j)))
                    .collect(),
                FileContent::Par(p) => p
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(j, e)| (e.name.clone(), Pick::ParEntry(i, j)))
                    .chain(
                        p.formulas
                            .entries
                            .iter()
                            .enumerate()
                            .map(|(j, e)| (format!("frm:{}", e.name), Pick::Embedded(i, j))),
                    )
                    .collect(),
                FileContent::Drawn(names) => names
                    .iter()
                    .enumerate()
                    .map(|(j, n)| (n.clone(), Pick::Drawn(i, j)))
                    .collect(),
            };
            for (name, p) in names {
                if hit(&name) {
                    hits.push((format!("{name}  ·  {}", file.name), Hit::Pick(p)));
                }
            }
        }
        for folder in &self.folders {
            for file in &folder.files {
                let file_hit = hit(&file.relative);
                if file.kind == FileKind::Map && file_hit {
                    hits.push((
                        format!("🎨 {}", file.relative),
                        Hit::Pick(Pick::Indexed(file.path.clone(), file.kind, None)),
                    ));
                }
                for name in &file.entries {
                    if hits.len() >= MAX_RESULTS {
                        return hits;
                    }
                    if hit(name) || file_hit {
                        hits.push((
                            format!("{name}  ·  {}", file.relative),
                            Hit::Pick(Pick::Indexed(
                                file.path.clone(),
                                file.kind,
                                Some(name.clone()),
                            )),
                        ));
                    }
                }
            }
        }
        hits.truncate(MAX_RESULTS);
        hits
    }

    /// The search results; returns the one clicked.
    fn results_ui(&self, ui: &mut egui::Ui, hits: &[(String, Hit)]) -> Option<Hit> {
        let mut clicked = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (k, (label, hit)) in hits.iter().enumerate() {
                let r = ui
                    .selectable_label(k == self.selected, label)
                    .interact(egui::Sense::drag());
                if let Hit::Pick(p) = hit {
                    r.dnd_set_drag_payload(p.clone());
                }
                if k == self.selected {
                    r.scroll_to_me(None);
                }
                if r.clicked() {
                    clicked = Some(hit.clone());
                }
            }
            if hits.is_empty() {
                ui.label(RichText::new("Nothing matches.").weak().italics());
            } else if hits.len() >= MAX_RESULTS {
                ui.label(
                    RichText::new(format!("First {MAX_RESULTS} matches; type more to narrow."))
                        .weak()
                        .small(),
                );
            } else {
                ui.label(
                    RichText::new("↑/↓ and Enter open a result; drag one onto the canvas.")
                        .weak()
                        .small(),
                );
            }
        });
        clicked
    }

    /// The opened files and their entries.
    fn files_ui(&self, ui: &mut egui::Ui, pick: &mut Option<Pick>, action: &mut LibraryAction) {
        egui::CollapsingHeader::new("Opened files")
            .default_open(true)
            .show(ui, |ui| {
                if self.files.is_empty() {
                    ui.label(
                        RichText::new(
                            "Drop .par, .frm, .l or .ifs files on the window to open them.",
                        )
                        .weak()
                        .italics(),
                    );
                }
                for (i, file) in self.files.iter().enumerate() {
                    egui::CollapsingHeader::new(&file.name)
                        .id_salt(("file", i))
                        .default_open(true)
                        .show(ui, |ui| match &file.content {
                            FileContent::Frm(f) => {
                                for (j, e) in f.entries.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        let r = ui
                                            .selectable_label(false, &e.name)
                                            .interact(egui::Sense::drag());
                                        r.dnd_set_drag_payload(Pick::Formula(i, j));
                                        if r.clicked() {
                                            *pick = Some(Pick::Formula(i, j));
                                        }
                                        copy_menu(&r, f, e, action);
                                        // Its own page needs it on screen; until
                                        // then, how formulas work.
                                        if let Some(page) =
                                            about_button(ui, field_guide::page_id("formula"))
                                        {
                                            *action = LibraryAction::Guide(page);
                                        }
                                    });
                                }
                            }
                            FileContent::Par(p) => {
                                for (j, e) in p.entries.iter().enumerate() {
                                    let hover = e.comments.first().cloned().unwrap_or_default();
                                    ui.horizontal(|ui| {
                                        let r = ui
                                            .selectable_label(false, &e.name)
                                            .interact(egui::Sense::drag());
                                        r.dnd_set_drag_payload(Pick::ParEntry(i, j));
                                        let r = if hover.is_empty() {
                                            r
                                        } else {
                                            r.on_hover_text(hover)
                                        };
                                        if r.clicked() {
                                            *pick = Some(Pick::ParEntry(i, j));
                                        }
                                        let page = e
                                            .view()
                                            .fractal_type
                                            .as_deref()
                                            .and_then(field_guide::page_id);
                                        if let Some(page) = about_button(ui, page) {
                                            *action = LibraryAction::Guide(page);
                                        }
                                    });
                                }
                                for (j, e) in p.formulas.entries.iter().enumerate() {
                                    let r = ui.selectable_label(false, format!("frm:{}", e.name));
                                    if r.clicked() {
                                        *pick = Some(Pick::Embedded(i, j));
                                    }
                                    copy_menu(&r, &p.formulas, e, action);
                                }
                                for e in p
                                    .embedded
                                    .iter()
                                    .filter(|e| e.kind != EmbeddedKind::Formula)
                                {
                                    let label = e.to_text_name();
                                    if ui.selectable_label(false, &label).clicked() {
                                        *pick = Some(Pick::Indexed(
                                            file.path.clone(),
                                            FileKind::Par,
                                            Some(label),
                                        ));
                                    }
                                }
                            }
                            FileContent::Drawn(names) => {
                                let kind = if file.name.to_ascii_lowercase().ends_with(".l") {
                                    "lsystem"
                                } else {
                                    "ifs"
                                };
                                for (j, name) in names.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        let r = ui
                                            .selectable_label(false, name)
                                            .interact(egui::Sense::drag());
                                        r.dnd_set_drag_payload(Pick::Drawn(i, j));
                                        if r.clicked() {
                                            *pick = Some(Pick::Drawn(i, j));
                                        }
                                        rule_copy_menu(&r, RuleRef::Opened(i, j), action);
                                        if let Some(page) =
                                            about_button(ui, field_guide::page_id(kind))
                                        {
                                            *action = LibraryAction::Guide(page);
                                        }
                                    });
                                }
                            }
                        });
                }
            });
    }

    /// Whether `name` is an entry of the `.par` file at `path` (any case).
    pub fn file_has_entry(path: &Path, name: &str) -> bool {
        disk::read_text(path)
            .map(|t| ParFile::parse(None, &t).find(name).is_some())
            .unwrap_or(false)
    }

    /// Shows the latest message, if any; returns false once dismissed.
    pub fn message_ui(&mut self, ui: &mut egui::Ui) {
        let Some(message) = &self.message else { return };
        let mut dismiss = false;
        let (fill, title) = match message {
            Message::Info(_) => (
                egui::Color32::from_rgba_unmultiplied(80, 140, 220, 40),
                "Note",
            ),
            _ => (
                egui::Color32::from_rgba_unmultiplied(220, 80, 60, 50),
                "Error",
            ),
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(4.0)
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("✕").on_hover_text("Dismiss").clicked() {
                            dismiss = true;
                        }
                    });
                });
                match message {
                    Message::FormulaError { text, line, col } => {
                        ui.label(text);
                        let caret = format!("{}^", " ".repeat(col.saturating_sub(1) as usize));
                        ui.label(RichText::new(format!("{line}\n{caret}")).monospace());
                    }
                    Message::Error(text) | Message::Info(text) => {
                        ui.label(text);
                    }
                }
            });
        if dismiss {
            self.message = None;
        }
    }
}

/// What the Library panel asks the app to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryAction {
    /// Nothing.
    None,
    /// Ask for a folder to index.
    AddFolder,
    /// Index this folder again.
    Reindex(PathBuf),
    /// Stop indexing this folder.
    RemoveFolder(PathBuf),
    /// Open a bookmark (a PNG with parameters).
    OpenBookmark(PathBuf),
    /// Open the Field guide at a page ("About this type", or a search
    /// result).
    Guide(Shown),
    /// A new formula from template `n` in the formula editor.
    NewFormula(usize),
    /// Edit formula `name` of a file in My formulas.
    EditFormula(PathBuf, String),
    /// Edit a copy of the built-in type with this name.
    CopyBuiltin(&'static str),
    /// Edit a copy of a formula from an opened file.
    CopyFormula {
        /// Its name.
        name: String,
        /// Its text.
        definition: String,
    },
    /// Edit a copy of formula `name` of a `.frm` file in a library folder.
    CopyIndexed(PathBuf, String),
    /// Edit rule `name` of a file in My rules.
    EditRule(PathBuf, String),
    /// Show this L-system or IFS, then edit a copy of it.
    CopyRule(RuleRef),
    /// A new rule in the Rules panel.
    NewRule(crate::rules::Kind),
}

/// An L-system or IFS in the Library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleRef {
    /// Entry `j` of opened `.l` or `.ifs` file `i`.
    Opened(usize, usize),
    /// An entry of a `.l` or `.ifs` file on disk.
    File(PathBuf, FileKind, String),
}

impl RuleRef {
    /// What to pick to show it.
    pub fn pick(&self) -> Pick {
        match self {
            RuleRef::Opened(i, j) => Pick::Drawn(*i, *j),
            RuleRef::File(p, k, n) => Pick::Indexed(p.clone(), *k, Some(n.clone())),
        }
    }
}

/// A search result.
#[derive(Clone, Debug)]
enum Hit {
    /// Something in the Library.
    Pick(Pick),
    /// A bookmark's PNG.
    Bookmark(PathBuf),
    /// A Field guide page.
    Guide(Shown),
}

/// The "About this type" button at the right of a Library row: the page
/// to open when it was clicked.
fn about_button(ui: &mut egui::Ui, page: Option<Shown>) -> Option<Shown> {
    let page = page?;
    let mut clicked = None;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui
            .small_button(RichText::new("🧭").weak())
            .on_hover_text("About this type: its Field guide page")
            .clicked()
        {
            clicked = Some(page);
        }
    });
    clicked
}

/// A type's tooltip: its title and its Field guide line.
fn type_hover(title: &str, name: &str) -> String {
    match field_guide::line_for_type(name) {
        Some(line) => format!("{title}\n\n{line}"),
        None => title.to_string(),
    }
}

/// One indexed file: a header with its entries, or a palette.
fn file_ui(
    ui: &mut egui::Ui,
    file: &IndexedFile,
    id: (usize, usize),
    pick: &mut Option<Pick>,
    action: &mut LibraryAction,
) {
    let icon = match file.kind {
        FileKind::Par => "🖼",
        FileKind::Frm => "ƒ",
        FileKind::Map => "🎨",
        FileKind::LSystem => "🌿",
        FileKind::Ifs => "🍃",
    };
    if file.kind == FileKind::Map {
        if ui
            .selectable_label(false, format!("{icon} {}", file.relative))
            .on_hover_text("Use this palette")
            .clicked()
        {
            *pick = Some(Pick::Indexed(file.path.clone(), file.kind, None));
        }
        return;
    }
    egui::CollapsingHeader::new(format!("{icon} {} ({})", file.relative, file.entries.len()))
        .id_salt(("indexed", id))
        .default_open(false)
        .show(ui, |ui| {
            for name in &file.entries {
                let r = ui
                    .selectable_label(false, name)
                    .interact(egui::Sense::drag());
                let entry = Pick::Indexed(file.path.clone(), file.kind, Some(name.clone()));
                r.dnd_set_drag_payload(entry.clone());
                if r.clicked() {
                    *pick = Some(entry);
                }
                if file.kind == FileKind::Frm {
                    r.context_menu(|ui| {
                        if ui.button("Edit a copy").clicked() {
                            *action = LibraryAction::CopyIndexed(file.path.clone(), name.clone());
                            ui.close();
                        }
                    });
                } else if matches!(file.kind, FileKind::LSystem | FileKind::Ifs) {
                    rule_copy_menu(
                        &r,
                        RuleRef::File(file.path.clone(), file.kind, name.clone()),
                        action,
                    );
                }
            }
        });
}

/// The right-click menu of an L-system or IFS: Edit a copy, in the Rules
/// panel.
fn rule_copy_menu(r: &egui::Response, entry: RuleRef, action: &mut LibraryAction) {
    r.context_menu(|ui| {
        if ui
            .button("Edit a copy")
            .on_hover_text("Copy this rule into My rules and change it in the Rules panel")
            .clicked()
        {
            *action = LibraryAction::CopyRule(entry.clone());
            ui.close();
        }
    });
}

/// The right-click menu of a formula in a file that is not in My
/// formulas: Edit a copy.
fn copy_menu(
    r: &egui::Response,
    file: &FrmFile,
    entry: &ff_formula::FormulaEntry,
    action: &mut LibraryAction,
) {
    r.context_menu(|ui| {
        if ui
            .button("Edit a copy")
            .on_hover_text("Copy this formula into My formulas and open it in the formula editor")
            .clicked()
        {
            *action = LibraryAction::CopyFormula {
                name: entry.name.clone(),
                definition: file.definition(entry).to_string(),
            };
            ui.close();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own: tests run in parallel, and each removes
    /// its folder when it is done.
    fn temp_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ff-app-lib-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn temp(dir: &Path, name: &str, text: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn search_finds_field_guide_pages() {
        let mut lib = Library {
            search: "julia".into(),
            ..Library::default()
        };
        let pages = |lib: &Library| -> Vec<String> {
            lib.search_hits(&[])
                .into_iter()
                .filter_map(|(_, hit)| match hit {
                    Hit::Guide(Shown::Page(id)) => Some(id),
                    _ => None,
                })
                .collect()
        };
        // Types and pages together: the julia types first, then the pages.
        let hits = lib.search_hits(&[]);
        assert!(hits
            .iter()
            .any(|(_, h)| matches!(h, Hit::Pick(Pick::Builtin(t)) if t.name == "julia")));
        let found = pages(&lib);
        assert!(found.contains(&"julia".to_string()), "{found:?}");
        assert!(found.contains(&"mandelbrot-julia".to_string()), "{found:?}");
        // By a page's keywords and its types, whatever the case.
        lib.search = "Fern".into();
        assert!(pages(&lib).contains(&"ifs".to_string()));
        lib.search = "kamtorus".into();
        assert_eq!(pages(&lib), ["orbit-maps"]);
        lib.search = "no such thing".into();
        assert!(lib.search_hits(&[]).is_empty());
    }

    #[test]
    fn l_and_ifs_files_open_and_their_entries_draw() {
        let dir = temp_dir("drawn");
        let l = temp(
            &dir,
            "plants.l",
            "Stick {\n Angle 4\n Axiom F\n F=F+F-F\n}\nBroken {\n Angle 4\n}\n",
        );
        let ifs = temp(
            &dir,
            "shapes.ifs",
            "half {\n .5 0 0 .5 0 0 .5\n .5 0 0 .5 .5 .5 .5\n}\n",
        );
        let par = temp(
            &dir,
            "drawn.par",
            "Plant { type=lsystem lfile=plants.l lname=stick params=3 }\n\
             Own { type=lsystem lname=Mine }\n\
             lsys:Mine {\n Angle 6\n Axiom F++F\n}\n",
        );
        let mut lib = Library::default();
        let mut doc = Document::default();
        let i = lib.open(&l).unwrap();
        assert!(matches!(&lib.files[i].content, FileContent::Drawn(n) if n.len() == 2));
        lib.apply(Pick::Drawn(i, 0), &mut doc);
        assert_eq!(lib.message, None);
        assert_eq!(doc.drawn().map(Drawn::type_name), Some("lsystem"));
        lib.apply(Pick::Drawn(i, 1), &mut doc);
        assert!(matches!(lib.message, Some(Message::Error(_))), "no axiom");

        lib.apply(
            Pick::Indexed(ifs, FileKind::Ifs, Some("half".into())),
            &mut doc,
        );
        assert_eq!(doc.drawn().map(Drawn::type_name), Some("ifs"));

        lib.open_and_apply(&par, Some("plant"), &mut doc);
        assert_eq!(lib.message, None);
        assert_eq!(doc.drawn_params()[0], 3.0);
        assert_eq!(doc.origin.as_ref().map(|o| o.name.as_str()), Some("Plant"));
        lib.open_and_apply(&par, Some("own"), &mut doc);
        assert!(doc.title().starts_with("Mine"), "{}", doc.title());
        lib.apply(
            Pick::Indexed(par, FileKind::Par, Some("lsys:Mine".into())),
            &mut doc,
        );
        assert!(doc.title().starts_with("Mine"));

        let t = ff_core::attractor::find("henon").unwrap();
        lib.apply(Pick::Attractor(t), &mut doc);
        assert_eq!(doc.drawn().map(Drawn::type_name), Some("henon"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn par_entries_find_formula_files_next_to_them() {
        let dir = temp_dir("formulas");
        let frm = temp(&dir, "mine.frm", "Good { z = pixel: z = z * z + p1, |z| <= 4 }\nBad { z = pixel: z = z +* 2, |z| < 4 }\n");
        let par = temp(
            &dir,
            "views.par",
            "View { type=formula formulafile=mine.frm formulaname=Good params=0.3/0.5 maxiter=77 }\n\
             Broken { type=formula formulafile=mine.frm formulaname=Bad }\n",
        );
        let mut lib = Library::default();
        let mut doc = Document::default();
        lib.open_and_apply(&par, Some("view"), &mut doc);
        assert_eq!(lib.message, None);
        assert_eq!(doc.title(), "Good (mine.frm)");
        assert_eq!(doc.max_iter(), 77);
        lib.open_and_apply(&par, Some("broken"), &mut doc);
        match &lib.message {
            Some(Message::FormulaError { line, col, .. }) => {
                assert!(line.contains("z +* 2"), "{line}");
                assert_eq!(*col, 25);
            }
            other => panic!("{other:?}"),
        }
        lib.open_and_apply(&frm, Some("bad"), &mut doc);
        assert!(matches!(lib.message, Some(Message::FormulaError { .. })));
        assert_eq!(lib.files.len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn folders_index_in_the_background_and_entries_open() {
        let dir = std::env::temp_dir().join(format!("ff-app-folder-{}", std::process::id()));
        let sub = dir.join("pars");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(
            sub.join("v.par"),
            "Seen { type=julia params=0.1/0.2 colors=@blue.map }\nlsys:Tree { Axiom F }\n",
        )
        .unwrap();
        std::fs::write(dir.join("blue.map"), "0 0 255\n0 0 128\n").unwrap();
        std::fs::write(dir.join("notes.txt"), "not indexed").unwrap();
        let mut lib = Library::default();
        lib.add_folder(dir.clone());
        lib.add_folder(dir.clone());
        assert_eq!(lib.folders.len(), 1);
        let start = std::time::Instant::now();
        while lib.poll() {
            assert!(start.elapsed().as_secs() < 10, "indexing never finished");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let files = lib.folders[0].files.clone();
        let names: Vec<&str> = files.iter().map(|f| f.relative.as_str()).collect();
        assert_eq!(names, ["blue.map", "pars/v.par"]);
        assert_eq!(files[1].entries, ["Seen", "lsys:Tree"]);
        // Picking the entry loads it. Its map is looked up next to the .par
        // file, so here it is missing and the entry loads with a note.
        let mut doc = Document::default();
        lib.apply(
            Pick::Indexed(files[1].path.clone(), FileKind::Par, Some("Seen".into())),
            &mut doc,
        );
        assert_eq!(doc.builtin().map(|t| t.name), Some("julia"));
        assert_eq!(doc.origin.as_ref().map(|o| o.name.as_str()), Some("Seen"));
        // Picking the map uses it as the palette, and saving names it.
        let map = files[0].path.clone();
        lib.apply(Pick::Indexed(map, FileKind::Map, None), &mut doc);
        assert_eq!(doc.palette.get(0), [0, 0, 255]);
        assert_eq!(doc.save_state().colors.as_deref(), Some("@blue.map"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn png_images_open_with_their_parameters() {
        let doc = {
            let mut d = Document::default();
            d.view.mag = 3.0;
            d.base_max_iter = 345;
            d.auto_max_iter = false;
            d
        };
        let text = doc.par_text("FromPng", &["saved by a test".into()]);
        let png = ff_formats::png_meta::encode_png(
            1,
            1,
            &[0, 0, 0, 255],
            &[(ff_formats::png_meta::PAR_KEYWORD, &text)],
        )
        .unwrap();
        let dir = std::env::temp_dir().join(format!("ff-app-png-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("image.png");
        std::fs::write(&path, png).unwrap();
        let mut lib = Library::default();
        let mut opened = Document::default();
        lib.open_file(&path, &mut opened);
        assert_eq!(lib.message, None);
        assert_eq!(opened.max_iter(), 345);
        assert_eq!(opened.view, doc.view);
        assert_eq!(opened.origin.as_ref().unwrap().name, "FromPng");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
