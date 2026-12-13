#!/usr/bin/env bash
set -euo pipefail

case "$SCOPE" in
  core) packages=(--workspace --exclude yezi-tauri --exclude yezi-gpui) ;;
  gpui) packages=(-p yezi-gpui) ;;
  web|tauri) packages=(-p yezi-tauri) ;;
  workspace) packages=(--workspace) ;;
  *) echo "Unknown Rust scope: $SCOPE" >&2; exit 1 ;;
esac

if [[ "$RUNNER_OS" == Linux ]]; then
  deps=(build-essential pkg-config libssl-dev)
  if [[ "$SCOPE" == tauri || "$SCOPE" == web || "$SCOPE" == workspace ]]; then
    deps+=(libwebkit2gtk-4.1-dev curl wget file patchelf libxdo-dev libayatana-appindicator3-dev librsvg2-dev)
  fi
  if [[ "$SCOPE" == gpui || "$SCOPE" == workspace ]]; then
    deps+=(libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libx11-dev libx11-xcb-dev libwayland-dev libvulkan-dev libfontconfig1-dev libfreetype6-dev)
  fi
  sudo apt-get update -qq
  sudo apt-get install -y --no-install-recommends "${deps[@]}"
  cargo fmt --all -- --check
fi

cargo clippy --locked "${packages[@]}" --all-targets -- -D warnings
cargo test --locked "${packages[@]}"

# Workspace and core already run the architecture and packaging tests.
if [[ "$RUNNER_OS" == Linux && "$SCOPE" != workspace && "$SCOPE" != core ]]; then
  cargo test --locked -p yezi-core --test architecture_guards
  if [[ "$SCOPE" == gpui ]]; then
    cargo test --locked -p xtask
  fi
fi
