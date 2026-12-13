# Fractal Forge: instructions for coding agents

Fractal Forge is a GPL-3.0 desktop fractal explorer inspired by Fractint. `SPEC.md` is the source of truth; read it fully before starting work.

## Ground rules

- Inspired by Fractint, not a clone. Keep what's good, improve where a modern design is better. The one hard compatibility requirement: classic `.frm`, `.par`, `.map`, `.l` and `.ifs` files must load and look right.
- Primary platform is macOS on Apple Silicon (Metal via wgpu). It must build and pass tests there first. Windows and Linux must keep building in CI.
- Stack: Rust stable, Cargo workspace, wgpu + WGSL, egui/eframe + egui_dock. Do not swap these without updating SPEC.md and saying why.
- License: GPL-3.0-or-later. Code from Iterated Dynamics (GPL-3.0) may be reused; credit it in the file header and in `NOTICE.md`, and adapt it to this project's IR and crate APIs instead of copying its structure.
- Do not commit Fractint's own `.frm`/`.map`/`.par` collections. Test fixtures must be original or clearly licensed.

## Public repository: no secrets, no private data

This repository is public. Anything committed, including history, is visible to everyone and cannot be fully taken back.

- Never commit secrets: API keys, tokens, passwords, private keys, signing certificates, notarization or app-store credentials, `.env` files. Code that needs one reads it at runtime from an environment variable, the OS keychain or a CI secret; document the variable's name, never its value.
- Never commit private information: personal email addresses, names of private people, home-directory paths (`/Users/<name>/...`, `C:\Users\<name>\...`), machine names, logins, or anyone's private files and fractal collections.
- The `Secret scan (gitleaks)` CI job must pass on every change. Install the pre-commit hook (`pre-commit install`, see `.pre-commit-config.yaml`) so a leak is blocked before the commit exists.
- Every review, by a person or an agent, includes a privacy pass over the full diff for secrets, personal data and private paths, in addition to the automated scan. The pull request template has the checkbox.
- If a secret is ever committed or pushed, treat it as compromised: revoke or rotate it first, then remove it from history.

## How to work

- Build one milestone at a time, in order (M0, M1, ... in SPEC.md "Milestones"). A milestone is done only when every acceptance checkbox passes; tick them in `docs/PROGRESS.md` with evidence (test name, benchmark number, screenshot path).
- One pull request per milestone (or smaller), never mixing milestones.
- Every crate gets unit tests. File readers get fuzz targets. Rendering changes get golden-image tests via `ff-cli`.
- Keep `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and the gitleaks scan clean.
- When the spec is ambiguous or wrong, make the better choice, note it in `docs/DECISIONS.md` (date, decision, reason), and carry on.

## Commands

- Build and run: `cargo run -p ff-app --release` (add `-- --backend metal|vulkan|dx12|gl` to force a backend)
- Tests: `cargo test --workspace` (GPU tests skip without an adapter unless `FF_REQUIRE_GPU=1`, as in CI)
- Regenerate golden images after an intended rendering change: `UPDATE_GOLDEN=1 cargo test -p ff-cli --test golden`, then review the PNG diff
- Headless render: `cargo run -p ff-cli --release -- render --center-mag=-0.5/0/0.6667 -o out.png`; from M1/M3: `ff-cli render <file.par> <entry> -o out.png`
- Benchmark (M0 target, 1920×1080 default view under 16 ms): `cargo run -p ff-cli --release -- bench`
- Secret scan: `gitleaks git --config .gitleaks.toml .` (also runs in CI and as a pre-commit hook)
