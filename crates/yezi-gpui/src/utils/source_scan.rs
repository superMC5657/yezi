//! 静态守卫测试共享的源码扫描器：遍历本 crate `src/**/*.rs` 并返回相对路径与内容。

use std::fs;
use std::path::{Path, PathBuf};

/// 一个 crate 源文件（`rel_path` 相对 `src/`，统一使用 `/` 分隔）。
pub struct SourceFile {
    pub rel_path: String,
    pub content: String,
}

/// 按相对路径排序返回本 crate 全部 Rust 源文件；目录为空时断言失败以防守卫空跑。
pub fn crate_source_files() -> Vec<SourceFile> {
    let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths = Vec::new();
    collect_rs_files(&src_root, &mut paths);
    paths.sort();
    assert!(
        !paths.is_empty(),
        "no Rust sources under {}",
        src_root.display()
    );
    paths
        .into_iter()
        .map(|path| SourceFile {
            rel_path: path
                .strip_prefix(&src_root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/"),
            content: fs::read_to_string(&path).expect("read yezi-gpui source file"),
        })
        .collect()
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}
