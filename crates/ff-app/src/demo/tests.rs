// SPDX-License-Identifier: GPL-3.0-or-later

//! The player against the app's real state, without a window: snapshot and
//! restore, the Showcase's keys and clock, and the bundled demos' anchors
//! and key chips.

use eframe::egui::{self, Event, Key, Modifiers, RawInput};
use egui_dock::DockState;
use ff_formats::demo::{self as format, Piece, BUNDLED};

use super::*;
use crate::app::default_dock;
use crate::colors::Cycling;

/// The app state a demo can touch, owned.
struct World {
    doc: Document,
    history: History,
    dock: DockState<Tab>,
    tab: InspectorTab,
    settings: Settings,
    view: CanvasState,
    cycling: Cycling,
    preview: bool,
    bookmarks: crate::bookmarks::Bookmarks,
}

impl World {
    /// A world someone has been using: a zoomed view, history with an
    /// undone entry, panels moved, light theme, another tool, and so on.
    fn lived_in() -> Self {
        let mut doc = Document::default();
        let mut history = History::new(&doc);
        for (re, mag) in [(-0.6, 2.0), (-0.7, 9.0), (-0.75, 40.0)] {
            doc.view.center.re = re;
            doc.view.mag = mag;
            doc.sync_precise_center();
            history.commit(&doc);
        }
        history.undo(&mut doc);
        doc.colors.cycle = 17.0;
        let mut view = CanvasState::new(Tool::Pan, Quality::Half, true);
        view.orbits = true;
        view.size = [800, 600];
        view.zoom_box = Some(ZoomBox::new([800, 600]));
        Self {
            doc,
            history,
            dock: DockState::new(vec![Tab::Canvas, Tab::Library, Tab::Inspector]),
            tab: InspectorTab::Palette,
            settings: Settings {
                light_theme: true,
                crosshair: true,
                julia_preview: true,
                ..Settings::default()
            },
            view,
            cycling: Cycling {
                playing: true,
                direction: -1.0,
                speed: 8.0,
            },
            preview: true,
            bookmarks: crate::bookmarks::Bookmarks::default(),
        }
    }

    fn host(&mut self) -> Host<'_> {
        Host {
            doc: &mut self.doc,
            history: &mut self.history,
            dock: &mut self.dock,
            inspector_tab: &mut self.tab,
            settings: &mut self.settings,
            view: &mut self.view,
            cycling: &mut self.cycling,
            julia_preview: &mut self.preview,
            bookmarks: &mut self.bookmarks,
        }
    }

    /// Everything a demo must put back, as text.
    fn fingerprint(&self) -> String {
        let v = &self.view;
        format!(
            "{:?}\n{}\n{:?}\n{:?}\n{:?}\n{:?} {:?} {} {} {:?}\n{:?} {}",
            self.doc,
            self.history.fingerprint(),
            self.dock,
            self.tab,
            self.settings,
            v.tool,
            v.quality,
            v.crosshair,
            v.orbits,
            v.zoom_box,
            self.cycling,
            self.preview
        )
    }

    /// What a user (or a demo) might change while it plays.
    fn stir(&mut self) {
        self.doc.view.mag *= 3.0;
        self.doc.sync_precise_center();
        self.history.commit(&self.doc);
        self.dock = default_dock(true);
        self.tab = InspectorTab::Coloring;
        self.settings.light_theme = false;
        self.settings.history_limit = 33;
        self.view.tool = Tool::Box;
        self.view.quality = Quality::Full;
        self.view.crosshair = false;
        self.view.orbits = false;
        self.view.zoom_box = None;
        self.cycling.playing = !self.cycling.playing;
        self.preview = false;
    }
}

/// A short Tour, so the tests cover both kinds before the bundled Tour
/// exists.
const TOUR: &str = r#"
[demo]
id = "mini-tour"
title = "Mini tour"
kind = "tour"
par = "mini.par"

[[step]]
name = "Hello"
load = "Whole"
look = { palette = "Ice", mode = "smooth" }
title = "Hello"
text = "Press {key:Undo} to go back."
anchor = "canvas"

[[step]]
name = "Colors"
cycle = { on = true, speed = 20.0 }
title = "Colors"
text = "Pick a palette."
anchor = ["tab:Palette", "action:CyclePlay"]
until = { event = "palette_changed" }

[[step]]
name = "Bye"
title = "Done"
text = "That's all."
buttons = ["Evolver", "demo:sample", "keep", "back"]
"#;

const TOUR_PAR: &str = "Whole {\n reset type=mandel center-mag=-0.5/0/0.6666667 maxiter=300\n}\n";

fn tour() -> Loaded {
    format::load(Some("mini.ffdemo"), TOUR, Some("mini.par"), Some(TOUR_PAR)).unwrap()
}

/// Every demo the tests play: the bundled ones and the mini tour.
fn all_demos() -> Vec<Loaded> {
    let mut out: Vec<Loaded> = BUNDLED
        .iter()
        .map(|b| format::open(b.id).unwrap())
        .collect();
    out.push(tour());
    out
}

fn key_input(keys: &[Key]) -> RawInput {
    RawInput {
        events: keys
            .iter()
            .map(|&key| Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .collect(),
        ..RawInput::default()
    }
}

/// Runs one frame of a window-less egui.
fn frame(ctx: &egui::Context, input: RawInput, f: impl FnMut(&mut egui::Ui)) {
    ctx.run_ui(input, f).drop_without_applying_deltas();
}

/// Presses `keys` in a frame and returns the commands the player read.
fn press(player: &mut Player, keys: &[Key]) -> Vec<Command> {
    let ctx = egui::Context::default();
    let mut commands = Vec::new();
    frame(&ctx, key_input(keys), |ui| {
        commands = if player.is_showcase() {
            player.showcase_keys(ui.ctx())
        } else {
            player.tour_keys(ui.ctx())
        };
    });
    commands
}

/// Runs `commands`; returns how the demo ended, if it did.
fn run(player: &mut Player, world: &mut World, commands: Vec<Command>) -> Option<(Exit, Then)> {
    commands
        .into_iter()
        .find_map(|c| player.command(c, &mut world.host()))
}

/// M7a: "Every bundled demo validates", including what only the app can
/// check: its timeline builds, its anchors are names the app records, and
/// its key chips name commands that have keys.
#[test]
fn bundled_demos_validate() {
    let recorded_prefixes = ["action:", "tab:", "panel:", "status:", "field:"];
    for b in BUNDLED {
        let (demo, scenes, warnings) =
            format::open(b.id).unwrap_or_else(|e| panic!("{}: {e:?}", b.id));
        assert!(warnings.is_empty(), "{}: {warnings:?}", b.id);
        assert!(!demo.steps.is_empty());
        Timeline::build(&demo, &scenes, &Document::default())
            .unwrap_or_else(|e| panic!("{}: {e}", b.id));
        for step in &demo.steps {
            for a in &step.anchor {
                let ok =
                    a.name == "canvas" || recorded_prefixes.iter().any(|p| a.name.starts_with(p));
                assert!(ok, "{}: anchor {}", b.id, a.name);
                if let Some(name) = a.name.strip_prefix("action:") {
                    assert!(actions::by_name(name).is_some(), "{name}");
                }
            }
        }
        for (_, text) in demo.texts() {
            for piece in format::parse_text(text).unwrap() {
                if let Piece::Key(name) = piece {
                    let action = actions::by_name(&name).unwrap();
                    let info = actions::info(action);
                    assert!(
                        info.shortcut.or(info.classic).is_some(),
                        "{name} has no key"
                    );
                }
            }
        }
    }
}

/// M7a: "Leaving a demo with Esc at any step restores the document, history
/// position, dock layout and settings exactly."
#[test]
fn esc_at_any_step_restores_everything() {
    for loaded in all_demos() {
        let id = loaded.0.id.clone();
        for step in 0..loaded.0.steps.len() {
            let mut world = World::lived_in();
            let before = world.fingerprint();
            let mut player = Player::start(loaded.clone(), &mut world.host(), 0).unwrap();
            run(&mut player, &mut world, vec![Command::Seek(step)]);
            for _ in 0..25 {
                player.tick(&mut world.host(), 0.1);
            }
            world.stir();
            player.tick(&mut world.host(), 0.1);
            let commands = press(&mut player, &[Key::Escape]);
            let (exit, then) = run(&mut player, &mut world, commands)
                .unwrap_or_else(|| panic!("{id} step {step}: Esc did not leave"));
            assert_eq!((exit, then), (Exit::Restore, Then::Nothing));
            player.finish(&mut world.host(), exit);
            assert!(
                world.fingerprint() == before,
                "{id} step {step}: the app was not put back"
            );
        }
    }
}

/// "Keep this view" and "Explore from here": the panels and settings go
/// back, but the image on screen stays, as one new History entry.
#[test]
fn keeping_the_view_adds_one_history_entry() {
    for loaded in all_demos() {
        let mut world = World::lived_in();
        let before = World::lived_in();
        let mut player = Player::start(loaded, &mut world.host(), 0).unwrap();
        for _ in 0..40 {
            player.tick(&mut world.host(), 0.25);
        }
        world.stir();
        let shown = world.doc.clone();
        player.finish(&mut world.host(), Exit::Keep);
        assert!(!world.doc.differs_from(&shown));
        assert_eq!(
            world.history.entries().len(),
            // The lived-in history was cut at its undone entry, then
            // this view was added.
            before.history.entries().len(),
        );
        assert!(!world
            .history
            .entries()
            .last()
            .unwrap()
            .doc
            .differs_from(&shown));
        assert_eq!(world.dock.iter_all_tabs().count(), 3);
        assert_eq!(format!("{:?}", world.dock), format!("{:?}", before.dock));
        assert_eq!(world.settings, before.settings);
        assert_eq!(world.tab, before.tab);
    }
}

#[test]
fn a_showcase_plays_to_its_end_card_without_touching_history() {
    let mut world = World::lived_in();
    let history = world.history.fingerprint();
    let mut player = Player::start(format::open("sample").unwrap(), &mut world.host(), 0).unwrap();
    assert!(player.is_showcase() && player.stage());
    assert!(!world.cycling.playing, "cycling follows the timeline");
    let total = player.demo.seconds();
    let mut t = 0.0;
    let mut steps_seen = vec![0];
    while t < total + 1.0 {
        player.tick(&mut world.host(), 0.1);
        t += 0.1;
        if steps_seen.last() != Some(&player.step) {
            steps_seen.push(player.step);
        }
    }
    assert_eq!(steps_seen, vec![0, 1, 2]);
    assert_eq!(player.state, State::Finished);
    assert!(!player.stage(), "the last step shows the panels");
    // The glide arrived.
    assert!((world.doc.view.mag - 160.0).abs() < 1e-6);
    assert_eq!(world.history.fingerprint(), history);
    // Space on the end card plays again.
    let commands = press(&mut player, &[Key::Space]);
    assert!(run(&mut player, &mut world, commands).is_none());
    assert_eq!((player.state, player.step), (State::Playing, 0));
}

#[test]
fn showcase_keys_pause_change_scenes_and_go_no_further() {
    let mut world = World::lived_in();
    let mut player = Player::start(format::open("sample").unwrap(), &mut world.host(), 0).unwrap();
    // Space pauses: the clock stops, and the control bar stays up.
    let commands = press(&mut player, &[Key::Space]);
    assert!(commands.contains(&Command::TogglePause));
    run(&mut player, &mut world, commands);
    assert_eq!(player.state, State::Paused);
    let t = player.t;
    player.tick(&mut world.host(), 0.2);
    assert_eq!(player.t, t);
    assert!(player.controls_visible());
    // Right goes to the next scene, Left back to the one before.
    let commands = press(&mut player, &[Key::ArrowRight]);
    run(&mut player, &mut world, commands);
    assert_eq!(player.step, 1);
    let commands = press(&mut player, &[Key::ArrowLeft]);
    run(&mut player, &mut world, commands);
    assert_eq!(player.step, 0);
    // Other keys only show the controls, and never reach the app.
    let ctx = egui::Context::default();
    frame(&ctx, key_input(&[Key::C, Key::Z, Key::Num1]), |ui| {
        let commands = player.showcase_keys(ui.ctx());
        assert_eq!(commands, vec![Command::ShowControls]);
        assert!(ui.input(|i| i.events.is_empty()));
        assert!(actions::pressed(ui.ctx(), &[]).is_empty());
    });
    // E explores from here.
    let commands = press(&mut player, &[Key::E]);
    assert_eq!(
        run(&mut player, &mut world, commands),
        Some((Exit::Keep, Then::Nothing))
    );
}

#[test]
fn a_tour_steps_with_next_and_back_and_its_buttons_end_it() {
    let mut world = World::lived_in();
    let mut player = Player::start(tour(), &mut world.host(), 0).unwrap();
    assert!(!player.is_showcase() && !player.stage());
    assert!(player.records_history());
    // The first step loads its scene with its look on the live document.
    assert_eq!(world.doc.palette_name, "Ice");
    assert_eq!(world.doc.max_iter(), 300);
    // A tour waits for the user: time alone never moves it on.
    for _ in 0..100 {
        player.tick(&mut world.host(), 0.25);
    }
    assert_eq!(player.step, 0);
    run(&mut player, &mut world, vec![Command::Next]);
    assert_eq!(player.step, 1);
    assert!(world.cycling.playing);
    assert_eq!(world.cycling.speed, 20.0);
    run(&mut player, &mut world, vec![Command::Back]);
    assert_eq!(player.step, 0);
    run(&mut player, &mut world, vec![Command::Seek(2)]);
    // Only an Esc nobody else used leaves a tour.
    let ctx = egui::Context::default();
    frame(&ctx, key_input(&[Key::Escape]), |ui| {
        ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        assert!(player.tour_keys(ui.ctx()).is_empty());
    });
    for (button, ending) in [
        ("keep", (Exit::Keep, Then::Nothing)),
        ("back", (Exit::Restore, Then::Nothing)),
        ("Evolver", (Exit::Keep, Then::Run(Action::Evolver))),
        (
            "demo:sample",
            (Exit::Restore, Then::Start(Source::Bundled("sample"))),
        ),
    ] {
        assert_eq!(
            run(
                &mut player,
                &mut world,
                vec![Command::Button(button.into())]
            ),
            Some(ending)
        );
    }
    assert_eq!(button_label("Evolver"), "Evolver");
    assert_eq!(button_label("keep"), "Keep this view");
}

/// M7a: "Key chips show the platform's real shortcut for every {key:...}
/// used in bundled demos (test against ACTIONS)."
#[test]
fn key_chips_show_this_platforms_keys() {
    use egui::os::OperatingSystem;
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    // Fonts load with the first frame.
    frame(&ctx, RawInput::default(), |_| {});
    for (os, undo) in [
        (OperatingSystem::Mac, ["⌘Z", "Cmd+Z"]),
        (OperatingSystem::Windows, ["Ctrl+Z", "Ctrl+Z"]),
        (OperatingSystem::Nix, ["Ctrl+Z", "Ctrl+Z"]),
    ] {
        ctx.set_os(os);
        let chip = rich::chip_text(&ctx, "Undo");
        assert!(undo.contains(&chip.as_str()), "{chip} on {os:?}");
        // The same text as the Undo menu entry.
        let menu = actions::keys_text(&ctx, actions::info(Action::Undo));
        assert!(menu.starts_with(&chip), "{menu} vs {chip}");
        assert_eq!(rich::chip_text(&ctx, "JuliaToggle"), "Space");
        let mut texts: Vec<String> = Vec::new();
        for loaded in all_demos() {
            texts.extend(loaded.0.texts().into_iter().map(|(_, t)| t.to_string()));
        }
        for text in &texts {
            for piece in format::parse_text(text).unwrap() {
                let Piece::Key(name) = piece else { continue };
                let info = actions::info(actions::by_name(&name).unwrap());
                let want = actions::shortcut_text(&ctx, &info.shortcut.or(info.classic).unwrap());
                let chip = rich::chip_text(&ctx, &name);
                assert_eq!(chip, want, "{name} on {os:?}");
                assert!(!chip.is_empty());
                let shown = rich::plain(&ctx, text, &LiveValues::default());
                assert!(shown.contains(&chip), "{shown}");
                assert!(!shown.contains('{'), "{shown}");
            }
        }
    }
}

#[test]
fn live_values_read_the_document() {
    let mut doc = Document::default();
    doc.view.mag = 1.6e41;
    let v = LiveValues::of(&doc);
    assert_eq!(rich::live_text(format::Live::Mag, &v), "10^41");
    doc.view.mag = 160.0;
    let v = LiveValues::of(&doc);
    assert_eq!(rich::live_text(format::Live::Mag, &v), "10^2.2");
    assert_eq!(rich::live_text(format::Live::Type, &v), doc.title());
    assert_eq!(
        rich::live_text(format::Live::Iterations, &v),
        doc.max_iter().to_string()
    );
    let ctx = egui::Context::default();
    assert_eq!(
        rich::plain(&ctx, "Now at {mag}, with {iterations} iterations.", &v),
        format!("Now at 10^2.2, with {} iterations.", doc.max_iter())
    );
}

#[test]
fn sources_find_bundled_demos_and_files() {
    assert_eq!(Source::from_arg("sample"), Source::Bundled("sample"));
    assert_eq!(Source::from_arg("SAMPLE"), Source::Bundled("sample"));
    assert_eq!(
        Source::from_arg("my/own.ffdemo"),
        Source::File(PathBuf::from("my/own.ffdemo"))
    );
    let broken = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ff-cli/tests/fixtures/broken.ffdemo");
    let errors = Source::File(broken).load().unwrap_err();
    assert!(errors.iter().all(|e| e.line > 0), "{errors:?}");
}

/// `doc` rendered whole at `size` for export, as 8-bit sRGB RGBA.
fn render(gpu: &ff_render::GpuContext, doc: &Document, size: [u32; 2]) -> Vec<u8> {
    crate::export::render_rgba(&gpu.device, &gpu.queue, doc, size).unwrap()
}

/// M7c: "Explore from here" works in every scene and leaves an editable
/// document that saves and reloads as the same image: early in each scene
/// and late in it (deep in the dive, after the evolver has picked, once the
/// formula is typed), E keeps the image on screen as the document, with the
/// panels back and one History entry. That document saves as a PNG with its
/// parameters (Save image) that opens as the same image, and as a `.par`
/// entry that carries its formula or drawing rules, so it loads with no
/// bundled file.
#[test]
fn explore_from_here_in_every_scene_saves_and_reloads() {
    let gpu = crate::test_gpu::gpu();
    let dir = std::env::temp_dir().join(format!("ff-explore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let steps = format::open("showcase").unwrap().0.steps.len();
    for i in 0..steps {
        for late in [false, true] {
            let mut world = World::lived_in();
            let before = World::lived_in();
            let mut player =
                Player::start(format::open("showcase").unwrap(), &mut world.host(), 0).unwrap();
            assert!(run(&mut player, &mut world, vec![Command::Seek(i)]).is_none());
            let duration = player.timeline().plans[i].duration;
            let into = if late { duration * 0.8 } else { 2.0 };
            let mut t = 0.0;
            while t + 1e-9 < into {
                let dt = (into - t).min(0.25);
                player.tick(&mut world.host(), dt);
                t += dt;
            }
            let scene = format!("{} at {into:.1} s", player.current().name);
            assert_eq!(player.position().0, i, "{scene}: still in the scene");
            let shown = player.shown_doc();
            let commands = press(&mut player, &[Key::E]);
            let (exit, then) = run(&mut player, &mut world, commands).expect("E explores");
            assert_eq!(then, Then::Nothing);
            player.finish(&mut world.host(), exit);

            // The image on screen is the document, one History entry on
            // top of what was there, with the panels and settings back.
            assert!(!world.doc.differs_from(&shown), "{scene}");
            let last = world.history.entries().last().unwrap();
            assert!(!last.doc.differs_from(&shown), "{scene}");
            assert_eq!(
                world.history.entries().len(),
                before.history.entries().len(),
                "{scene}"
            );
            assert_eq!(format!("{:?}", world.dock), format!("{:?}", before.dock));
            assert_eq!(world.settings, before.settings, "{scene}");
            let doc = world.doc.clone();
            // Editable: a formula, L-system or IFS keeps its definition
            // (attractors are built in).
            let name = ff_formats::par::clean_entry_name(&doc.suggested_name());
            let (entry, definition) = doc.par_entry(&name, &[]);
            let defined = match doc.drawn() {
                Some(d) => !matches!(d, ff_core::drawn::Drawn::Attractor(_)),
                None => doc.builtin().is_none(),
            };
            assert_eq!(definition.is_some(), defined, "{scene}: its definition");

            // Save parameters: the entry loads with nothing but itself.
            let par = dir.join(format!("scene-{i}-{late}.par"));
            let mut saved = doc.clone();
            crate::saving::save_par(&mut saved, &par, &name, &[]).unwrap();
            let mut lib = crate::library::Library::default();
            let mut back = Document::default();
            lib.open_and_apply(&par, Some(&entry.name), &mut back);
            assert_eq!(lib.message, None, "{scene}");
            assert_eq!(back.view, doc.view, "{scene}");
            let (a, b) = (doc.save_state(), back.save_state());
            assert_eq!(
                (&a.fractal_type, &a.formula_name, a.params),
                (&b.fractal_type, &b.formula_name, b.params),
                "{scene}"
            );
            assert_eq!(back.max_iter(), doc.max_iter(), "{scene}");

            // Save image: the PNG opens as the same image (its inline
            // palette holds 6 bits per channel, as in Fractint).
            let size = [96, 54];
            let mut quantized = doc.clone();
            if quantized.palette_map.is_none() {
                let colors: Vec<[u8; 3]> = doc
                    .palette
                    .resized(256)
                    .colors()
                    .iter()
                    .map(|c| c.map(|v| ff_color::six_to_eight(ff_color::eight_to_six(v))))
                    .collect();
                quantized.palette = ff_color::Palette::new(colors);
            }
            let pixels = match &gpu {
                Some(gpu) => render(gpu, &quantized, size),
                None => vec![0; (size[0] * size[1] * 4) as usize],
            };
            let png = dir.join(format!("scene-{i}-{late}.png"));
            let bytes =
                crate::saving::encode_image(&doc, &name, &[], size[0], size[1], &pixels).unwrap();
            std::fs::write(&png, bytes).unwrap();
            let mut lib = crate::library::Library::default();
            let mut reopened = Document::default();
            lib.open_and_apply(&png, Some(&entry.name), &mut reopened);
            assert_eq!(lib.message, None, "{scene}");
            assert_eq!(reopened.view, doc.view, "{scene}");
            assert_eq!(reopened.colors, quantized.colors, "{scene}");
            if let Some(gpu) = &gpu {
                let again = render(gpu, &reopened, size);
                let differ = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(again.as_chunks::<4>().0)
                    .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 2))
                    .count();
                // Past f64 depths the saved center has 8 more digits than
                // the magnification needs, a millionth of a pixel off,
                // which moves a few pixels on the chaotic boundary.
                let per_mille = if doc.view.mag > 1e12 { 10 } else { 1 };
                assert!(
                    differ * 1000 <= per_mille * (size[0] * size[1]) as usize,
                    "{scene}: {differ} pixels differ after reopening"
                );
                let lit = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[..3] != pixels[..3])
                    .count();
                assert!(lit > 50, "{scene}: a blank image");
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// M7c: the Notes panel's live values follow the show: `{mag}` and
/// `{precision}` in the deep dive's notes read the image on screen as the
/// dive goes deeper, with no braces left.
#[test]
fn notes_read_the_image_on_screen() {
    let mut world = World::lived_in();
    let mut player =
        Player::start(format::open("showcase").unwrap(), &mut world.host(), 0).unwrap();
    let dive = player
        .demo
        .steps
        .iter()
        .position(|s| s.name == "The deep dive")
        .unwrap();
    assert!(run(&mut player, &mut world, vec![Command::Seek(dive)]).is_none());
    let notes = player.current().notes.clone().unwrap();
    assert!(notes.contains("{mag}") && notes.contains("{precision}"));
    let ctx = egui::Context::default();
    let mut seen = Vec::new();
    for _ in 0..3 {
        for _ in 0..40 {
            player.tick(&mut world.host(), 0.25);
        }
        assert_eq!(player.position().0, dive);
        let doc = player.shown_doc();
        let mut values = LiveValues::of(&doc);
        values.precision = super::frames::precision_text(&doc, [1920, 1080]);
        let text = rich::plain(&ctx, &notes, &values);
        assert!(!text.contains('{'), "{text}");
        assert!(
            text.contains(&rich::live_text(format::Live::Mag, &values)),
            "{text}"
        );
        assert!(text.contains(&values.precision), "{text}");
        seen.push(text);
    }
    seen.dedup();
    assert_eq!(seen.len(), 3, "the values move with the dive: {seen:#?}");
}
