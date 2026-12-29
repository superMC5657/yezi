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

Run commands from the repository root with Rust 1.92 or later. Install the platform dependencies for your client. The Linux packages for each target are listed in the corresponding release workflow.

**Native preview** (`apps/gpui`) requires the GPUI platform libraries.

```sh
cargo run --locked -p yezi-gpui
cargo test --locked -p yezi-gpui
```

**Stable desktop** (`apps/tauri`) requires Node.js 22, the pnpm version pinned in package.json and the Tauri platform prerequisites. Use `pnpm dev` for Web development.

```sh
pnpm install --frozen-lockfile
pnpm check
pnpm tauri dev
pnpm tauri build
```

Use separate worktrees or terminal-specific `CARGO_TARGET_DIR` values for simultaneous builds. Use the default target directory for packaging.

Both apps consume `yezi-core`. Test the shared crates and tools with `cargo test --locked --workspace --exclude yezi-tauri --exclude yezi-gpui`. For cross-client changes, run `pnpm check`, `pnpm build` and `cargo test --locked --workspace`. Set `DEMO_OUT_DIR` to a dedicated absolute output directory when previewing the Demo outside the website repo. Vite empties that directory during the build.

On Windows, use [`private_tempdir()`](crates/yezi-net/src/test_support.rs) for fixtures that need private backup permissions. It creates an owner-only directory under `%LOCALAPPDATA%\yezi-tests\` and requires an absolute `LOCALAPPDATA` path. Keep the returned guard alive until all file and database handles have closed so it can remove the fixture. Do not create test directories directly in the user's home directory.

## Pull request checks

The [CI selector](.github/scripts/ci_plan.py) checks both sides of renames. Documentation-only PRs run the selector tests and the result check. Other PRs run one Windows, Linux and macOS matrix. GPUI-only changes skip Web setup. Tauri changes run the frontend checks and build, including the Demo when Web files change. Linux checks formatting, architecture and the applicable packaging contracts.

Shared, mixed-client and unclassified changes run the full workspace. Pushes to main and manual runs of [CI](.github/workflows/ci.yml) always require the full workspace, Web and Demo for the release gate. Require **CI Result** in branch protection. It rejects missing, cancelled, failed or unexpectedly skipped jobs. The three **Rust Gate** checks run the actual platform builds. Run `python3 -B .github/scripts/test_ci_plan.py` to test selection, gate results and Cargo commands.

Use [Independent builds](.github/workflows/independent-builds.yml) from the Actions tab to check core, GPUI and Tauri separately on clean runners across all three platforms. Only Tauri installs frontend dependencies. The desktop jobs build local packages without updater signing or publication. This manual workflow cannot satisfy the release gate.
