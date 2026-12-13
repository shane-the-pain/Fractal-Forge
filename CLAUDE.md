# Fractal Forge: instructions for coding agents

Fractal Forge is a GPL-3.0 desktop fractal explorer inspired by Fractint. `SPEC.md` is the source of truth; read it fully before starting work.

## Ground rules

- Inspired by Fractint, not a clone. Keep what's good, improve where a modern design is better. The one hard compatibility requirement: classic `.frm`, `.par`, `.map`, `.l` and `.ifs` files must load and look right.
- Primary platform is macOS on Apple Silicon (Metal via wgpu). It must build and pass tests there first. Windows and Linux must keep building in CI.
- Stack: Rust stable, Cargo workspace, wgpu + WGSL, egui/eframe + egui_dock. Do not swap these without updating SPEC.md and saying why.
- License: GPL-3.0-or-later. Code from Iterated Dynamics (GPL-3.0) may be reused; credit it in the file header and in `NOTICE.md`, and adapt it to this project's IR and crate APIs instead of copying its structure.
- Do not commit Fractint's own `.frm`/`.map`/`.par` collections. Test fixtures must be original or clearly licensed.

## How to work

- Build one milestone at a time, in order (M0, M1, ... in SPEC.md "Milestones"). A milestone is done only when every acceptance checkbox passes; tick them in `docs/PROGRESS.md` with evidence (test name, benchmark number, screenshot path).
- One pull request per milestone (or smaller), never mixing milestones.
- Every crate gets unit tests. File readers get fuzz targets. Rendering changes get golden-image tests via `ff-cli`.
- Keep `cargo fmt`, `cargo clippy -- -D warnings` and `cargo test --workspace` clean.
- When the spec is ambiguous or wrong, make the better choice, note it in `docs/DECISIONS.md` (date, decision, reason), and carry on.

## Commands

- Build and run: `cargo run -p ff-app --release`
- Tests: `cargo test --workspace`
- Headless render: `cargo run -p ff-cli -- render <file.par> <entry> -o out.png`
