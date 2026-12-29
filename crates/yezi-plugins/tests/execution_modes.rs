//! Opt-in Windows lab. All inputs are disposable, with no package source or user profile.
#![cfg(all(windows, target_arch = "x86_64"))]

#[path = "execution_modes/process.rs"]
mod process;
#[path = "execution_modes/sample.rs"]
mod sample;
use sample::{Lab, Mode};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the client-pinned YEZI_TEST_BUN_EXE in an isolated profile"]
async fn shared_bun() {
    measure(Mode::Shared, serde_json::json!({"own":true,"local":true,"peer":true,"write":true,"loopback":true,"child":true})).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the client-pinned YEZI_TEST_BUN_EXE in an isolated profile"]
async fn windows_container() {
    measure(Mode::Container, serde_json::json!({"own":true,"local":false,"peer":false,"write":false,"loopback":false,"child":false})).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the client-pinned YEZI_TEST_BUN_EXE in an isolated profile"]
async fn restricted_module() {
    measure(
        Mode::Wasm,
        serde_json::json!({"imports":0,"denied":["file","peer","write","loopback","child"]}),
    )
    .await;
}

async fn measure(mode: Mode, expected: serde_json::Value) {
    let lab = Lab::prepare(mode).await;
    for trial in 1..=5 {
        let run = tokio::time::timeout(Duration::from_secs(30), lab.measure())
            .await
            .expect("lab timeout");
        assert_eq!(run.counts, [2, 1, 1]);
        assert!(run.peak_kib > 0);
        assert!(run.stopped);
        println!(
            "LAB {mode:?} {trial} {} {} {} {} {}",
            run.setup_us, run.start_us, run.peak_kib, run.cancel_us, run.probe
        );
        assert_eq!(run.probe, expected);
    }
    lab.finish().await;
}
