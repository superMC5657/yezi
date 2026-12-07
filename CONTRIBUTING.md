# Contributing to YeZi

Thank you for considering contributing to **YeZi**!

## Contributor License Agreement (Dual-Licensing Grant)

YeZi is released under `GPL-3.0-only` and also offered under commercial licenses by the copyright holder (`superMC`).

By submitting a pull request, patch, or other contribution to this repository, you agree that:

1. Your contribution is your original work (or you have the necessary rights to submit it).
2. Your contribution is licensed to the public under **`GPL-3.0-only`**.
3. You grant the project maintainer (`superMC`) a perpetual, worldwide, non-exclusive, royalty-free, irrevocable license to use, modify, redistribute, and sublicense your contribution under alternative licenses, including commercial licenses.

This ensures the project stays open source under `GPL-3.0-only` while allowing the maintainer to sustain development through commercial licensing.

## Development

- Workspace layout: `crates/yezi-core` (UI-free core library), `crates/yezi-gpui` (native GPUI desktop client, binary `yezi`), and `xtask` (pure-Rust packaging and release tooling).
- Shared configuration and seed catalog live at the repository root (`config.toml`, `catalog.json`).
- Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` before submitting changes.
- Use `cargo xtask bundle` to build platform installers/archives and `cargo xtask icons` to regenerate icons from `packaging/icons/source/`.
