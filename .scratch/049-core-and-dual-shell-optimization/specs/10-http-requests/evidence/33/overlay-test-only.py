#!/usr/bin/env python3
"""Apply test-only 33 capture sources to a *private already archived tree*, not the repository."""
from pathlib import Path
import argparse

PATCH = """
    #[cfg(feature = "test-support")]
    pub fn install_s33_test_fixture(
        &self, kind: PoolKind, snap: &ProxySnapshot, extra: &[String], client: Client
    ) {
        let key = (kind, snap.signature(extra));
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(existing, _)| existing != &key);
        assert!(self.slot(&key).set(Ok(client)).is_ok());
    }

"""


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("archive", type=Path)
    parser.add_argument("--negatives", action="store_true")
    args = parser.parse_args()
    archive = args.archive.resolve()
    here = Path(__file__).resolve().parent
    # Do not run a git command or touch a real worktree.
    assert not (archive / ".git").exists()
    assert (archive / "Cargo.lock").is_file() and (archive / "crates").is_dir()
    registry = archive / "crates/yezi-net/src/client_registry.rs"
    txt = registry.read_text()
    anchor = '    #[cfg(feature = "test-support")]\n    pub fn install_download_fixture'
    assert txt.count(anchor) == 1 and "install_s33_test_fixture" not in txt
    registry.write_text(txt.replace(anchor, PATCH + anchor))
    for sources, target in [
        (["detail-blackbox.capture.rs"] + (["detail-negatives.capture.rs"] if args.negatives else []),
         "repositories/detail_service_tests.rs"),
        (["daily-blackbox.capture.rs"], "trends/tests.rs"),
    ]:
        path = archive / "crates/yezi-catalog/src" / target
        original = path.read_text()
        assert "S33_" not in original
        path.write_text(original + "".join("\n" + (here/source).read_text() for source in sources))


if __name__ == "__main__":
    main()
