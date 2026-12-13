# Contributing to YeZi

Thank you for considering contributing to **YeZi**!

## Contributor License Agreement (Dual-Licensing Grant)

YeZi is released under `GPL-3.0-only` and also offered under commercial licenses by the copyright holder (`superMC`).

By submitting a pull request, patch, or other contribution to this repository, you agree that:

1. Your contribution is your original work (or you have the necessary rights to submit it).
2. Your contribution is licensed to the public under **`GPL-3.0-only`**.
3. You grant the project maintainer (`superMC`) a perpetual, worldwide, non-exclusive, royalty-free, irrevocable license to use, modify, redistribute, and sublicense your contribution under alternative licenses, including commercial licenses.

This ensures the project stays open source under `GPL-3.0-only` while allowing the maintainer to sustain development through commercial licensing.

## Working on one client

Run commands from the repository root. See [Build from source](README.md#build-from-source) for client setup. The Linux packages for each target are listed in the corresponding release workflow. Use separate worktrees or terminal-specific `CARGO_TARGET_DIR` values for simultaneous builds. Use the default target directory for packaging.

Both apps consume `yezi-core`. Test the shared crates and tools with `cargo test --locked --workspace --exclude yezi-tauri --exclude yezi-gpui`. For cross-client changes, run `pnpm check`, `pnpm build` and `cargo test --locked --workspace`. Set `DEMO_OUT_DIR` to a dedicated absolute output directory when previewing the Demo outside the website repo. Vite empties that directory during the build.

## Pull request checks

The [CI selector](.github/scripts/ci_plan.py) checks both sides of renames. GPUI changes run the native checks. Tauri changes run Web and Tauri checks, with a separate Demo build for Web changes. Both paths include architecture checks. Shared and unclassified paths, pushes to main and manual runs select every job. Documentation-only changes still run the selector tests and the result check.

Run `python3 -B .github/scripts/test_ci_plan.py` when editing selection rules. The **CI Result** check fails if a selected job fails, is cancelled or is skipped. The existing Rust Gate checks mirror its result.
