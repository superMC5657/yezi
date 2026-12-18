#!/usr/bin/env python3
"""Prepare (and explicitly launch) an isolated native YeZi asset smoke test.

Run from a checkout whose 39 changes are committed. No launch by default. For
the offline acceptance lane, disconnect networking on the native test machine
before using --launch. Prerequisites: the normal Tauri build toolchain and
already-installed frozen frontend dependencies. Do not use a user data profile.
"""
from __future__ import annotations

import argparse
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile


LIB = r"""
pub mod commands;
mod event_bridge;
mod icon_codec;
mod window_size;
pub mod z_log;
use std::sync::Arc;
use tauri::{Manager, State};
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};
use base64::Engine as _;

fn png(second: bool) -> Vec<u8> {
    let src = if second {
        "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAEklEQVR4AQEHAPj/AP///////xTyBfvbLQ9EAAAAKXRFWHRDb21tZW50AHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eJgnFhcAAAAASUVORK5CYII="
    } else {
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAAD0lEQVR4AQEEAPv/AP///wX+Av5JZm4rAAAALHRFWHRDb21tZW50AHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eLxgX9sAAAAASUVORK5CYII="
    };
    base64::engine::general_purpose::STANDARD.decode(src).unwrap()
}
#[tauri::command]
fn probe_replace(rt: State<'_, Arc<CoreRuntime>>) -> Result<(), String> {
    let dir = rt.icons().icons_dir();
    let replacement = dir.join("replacement.png");
    std::fs::write(&replacement, png(true)).and_then(|_| std::fs::rename(replacement, dir.join("probe.png")))
        .map_err(|e| e.to_string())
}
#[tauri::command]
fn probe_result(result: serde_json::Value) -> Result<(), String> {
    let root = std::env::var_os("YEZI_NATIVE_PROBE")
        .map(std::path::PathBuf::from).ok_or("probe root missing")?;
    let json = serde_json::to_vec_pretty(&result).map_err(|e| e.to_string())?;
    std::fs::write(root.join("native-result.json"), json).map_err(|e| e.to_string())
}

pub fn run() {
    let _ = yezi_core::config::set_process_channel(yezi_core::ReleaseChannel::Stable);
    let root: std::path::PathBuf = std::env::var_os("YEZI_NATIVE_PROBE").expect("probe root missing").into();
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("yezi-asset", icon_codec::handle_asset_protocol)
        .setup(move |app| {
            let mut opts = BootstrapOptions::new(tauri::async_runtime::handle().inner().clone());
            opts.background_tasks = false;
            opts.init_logger = false;
            opts.register_protocol = false;
            opts.data_dir = Some(root.join("probe-data"));
            opts.cache_dir = Some(root.join("probe-cache"));
            let rt = CoreRuntime::bootstrap(opts).map_err(|e| std::io::Error::other(e.to_string()))?;
            let path = rt.icons().icons_dir().join("probe.png");
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(&path, png(false))?;
            rt.state.db()?.upsert_icon_cycle(&yezi_core::db::AppIconCycle {
                app_id: "fixture/probe".into(), owner: "fixture".into(), repo: "probe".into(),
                level: 2, l2_url: "https://example.invalid/probe.png".into(),
                selected_url: "https://example.invalid/probe.png".into(), cache_file: "probe.png".into(),
                updated_at: 1_700_000_000, ..Default::default()
            })?;
            app.manage(Arc::new(icon_codec::AssetRoots::new(rt.paths.data_dir.clone(), rt.paths.cache_dir.clone())));
            app.manage(rt);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![commands::get_confirmed_icons_batch, probe_replace, probe_result])
        .run(tauri::generate_context!())
        .expect("native smoke could not launch");
}
"""

JS = r"""
import { invoke } from '@tauri-apps/api/core';
import { isVersionedAssetUrl } from './services/localAssetUrl';
const output = document.querySelector('pre');
const say = message => { output.textContent = JSON.stringify(message, null, 2); };
const timebox = (p, name) => Promise.race([p, new Promise((_, reject) => setTimeout(() => reject(Error(name)), 6000))]);
async function image(url, width) {
  const img = new Image();
  img.src = url;
  await timebox(img.decode(), 'image decode timed out');
  document.body.append(img);
  if (img.naturalWidth !== width || img.naturalHeight !== 1) throw Error('wrong image dimensions');
  return [img.naturalWidth, img.naturalHeight];
}
async function rejectedImage(url) {
  const img = new Image();
  return timebox(new Promise(resolve => {
    img.onload = () => resolve(false);
    img.onerror = () => resolve(true);
    img.src = url;
  }), 'stale image neither decoded nor rejected');
}
const icon = async () => (await invoke('get_confirmed_icons_batch', { ids: ['fixture/probe'] }))[0];
(async () => {
let result;
try {
  const first = await icon();
  if (!isVersionedAssetUrl(first)) throw Error('the temporary native target was not enabled');
  const beforeSize = await image(first, 1);
  await invoke('probe_replace');
  const replacement = await icon();
  if (!isVersionedAssetUrl(replacement) || replacement === first) throw Error('same-length replacement did not change URL');
  const afterSize = await image(replacement, 2);
  // Tamper with only the revision; a fresh string that never hit the browser
  // cache must be rejected. Existing immutable cached URLs may still display.
  const wrongRevision = first.replace(/v=[a-f0-9]+$/, x => x === 'v=0000000000000000' ? 'v=0000000000000001' : 'v=0000000000000000');
  if (!(await rejectedImage(wrongRevision))) throw Error('an unissued revision decoded');
  const csp = timebox(new Promise(resolve => {
    document.addEventListener('securitypolicyviolation', (e) => {
      if (e.effectiveDirective === 'img-src' && e.blockedURI.includes('external-probe.invalid')) resolve(e.effectiveDirective);
    });
    const img = new Image();
    img.src = 'https://external-probe.invalid/blocked.png';
    document.body.append(img);
  }), 'no CSP image-block event');
  result = { passed:true, first, replacement, beforeSize, afterSize, rejectedUnissuedRevision:true, externalImageDirective:await csp };
} catch (error) {
  result = { passed:false, error:String(error), stack:String(error.stack||'') };
}
say(result);
await invoke('probe_result', {result});
})().catch(error => say({passed:false,error:String(error)}));
"""


def run(args, cwd, *, env=None):
    subprocess.run(args, cwd=cwd, env=env, check=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--launch", action="store_true")
    parser.add_argument("--ref", default="HEAD", help="exact source commit to archive (default: HEAD)")
    parser.add_argument("--patch", type=Path, help="optional local 39 patch to a clean HEAD export")
    args = parser.parse_args()
    repo = Path(subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip())
    root = Path(tempfile.mkdtemp(prefix="yezi-native-asset-probe-"))
    revision = subprocess.check_output(
        ["git", "rev-parse", "--verify", "--end-of-options", args.ref + "^{commit}"], cwd=repo, text=True
    ).strip()
    payload = subprocess.check_output(["git", "archive", revision], cwd=repo)
    with tarfile.open(fileobj=io.BytesIO(payload)) as files:
        files.extractall(root, filter="data")
    if args.patch:
        run(["git", "apply", str(args.patch.resolve())], root)
    app = root / "apps/tauri"
    tauri = app / "src-tauri"
    codec = tauri / "src/icon_codec.rs"
    source = codec.read_text(encoding="utf-8")
    empty_gate = "const VERIFIED_WEBVIEWS: &[(&str, &str)] = &[];"
    if source.count(empty_gate) != 1:
        raise SystemExit("Expected the unopened #39 release gate; refusing to prepare a different tree.")
    # Only this isolated probe enables its compile target. No release or user setting changes.
    codec.write_text(source.replace(empty_gate, "const VERIFIED_WEBVIEWS: &[(&str, &str)] = &[(std::env::consts::OS, std::env::consts::ARCH)];"), encoding="utf-8")
    config_file = tauri / "tauri.conf.json"
    config = json.loads(config_file.read_text(encoding="utf-8"))
    config["build"].pop("devUrl", None)
    config["build"]["frontendDist"] = "../dist"
    config["identifier"] = "com.yezi.asset-native-probe"
    config_file.write_text(json.dumps(config, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    (tauri / "src/lib.rs").write_text(LIB, encoding="utf-8")
    (app / "src/NativeAssetProbe.ts").write_text(JS, encoding="utf-8")
    (app / "index.html").write_text(
        '<!doctype html><meta charset="utf-8"><title>YeZi native asset probe</title>'
        '<pre>Running native asset checks…</pre><script type="module" src="/src/NativeAssetProbe.ts"></script>',
        encoding="utf-8",
    )
    print(f"Isolated probe: {root}", flush=True)
    print(f"Source commit: {revision}", flush=True)
    print(f"Expected native result: {root / 'native-result.json'}", flush=True)
    if not args.launch:
        return
    pnpm = shutil.which("pnpm")
    if pnpm is None:
        raise SystemExit("pnpm not found; install the normal frozen build prerequisites first.")
    env = dict(os.environ, YEZI_NATIVE_PROBE=str(root))
    env.setdefault("CARGO_TARGET_DIR", str(root / "target"))
    # All installs are offline and lock-verified; no dependency fetch or config edits in the user's tree.
    run([pnpm, "install", "--offline", "--frozen-lockfile"], root, env=env)
    run([pnpm, "--dir", "apps/tauri", "exec", "vite", "build"], root, env=env)
    run(["cargo", "run", "--offline", "--locked", "-p", "yezi-tauri"], root, env=env)
    result = json.loads((root / "native-result.json").read_text(encoding="utf-8"))
    if not result.get("passed"):
        raise SystemExit(f"Native asset smoke failed: {result}")


if __name__ == "__main__":
    main()
