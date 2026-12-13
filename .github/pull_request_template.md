## What and why

<!-- Which milestone (M0, M1, ...) and which acceptance criteria this moves forward. -->

## How it was tested

<!-- Test names, benchmark numbers, screenshots. Rendering changes need golden images. -->

## Checklist

- [ ] One milestone only (SPEC.md "Milestones")
- [ ] `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass
- [ ] `docs/PROGRESS.md` updated with evidence for any acceptance criterion this ticks
- [ ] Spec deviations recorded in `docs/DECISIONS.md`
- [ ] Privacy pass: I read the full diff and it contains no secrets (keys, tokens, passwords, certificates, `.env` files) and no private data (personal emails, home-directory paths, machine names, private files); the gitleaks CI job passes
