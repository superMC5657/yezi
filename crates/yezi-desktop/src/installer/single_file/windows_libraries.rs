//! Check ordinary static imports without loading the downloaded EXE or any DLL.
use object::{Object, ObjectKind};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use yezi_assets::{DetectedOs, TargetHost};

fn imports(obj: &object::File<'_>) -> Result<Vec<String>, String> {
    let mut names = BTreeSet::new();
    for import in obj.import_libraries().map_err(super::reason)? {
        let name =
            std::str::from_utf8(import.map_err(super::reason)?.name()).map_err(super::reason)?;
        if !super::system_library(DetectedOs::Windows, name) {
            if !super::safe_component(name) {
                return Err("PE 导入库名不是本地文件名".into());
            }
            names.insert(name.to_ascii_lowercase());
            if names.len() > 256 {
                return Err("PE 导入库数超过检查上限".into());
            }
        }
    }
    Ok(names.into_iter().collect())
}

pub(super) fn check(
    program: &object::File<'_>,
    path: &Path,
    host: TargetHost,
) -> Result<(), String> {
    #[cfg(windows)]
    let system = (host == crate::installer::local_target_host())
        .then(super::super::platform::windows::system_dir)
        .and_then(Result::ok);
    #[cfg(not(windows))]
    let system: Option<PathBuf> = {
        let _ = host;
        None
    };
    check_layout(program, path, system.as_deref())
}

pub(in crate::installer) fn check_layout(
    program: &object::File<'_>,
    path: &Path,
    system: Option<&Path>,
) -> Result<(), String> {
    let mut pending = imports(program)?;
    if pending.is_empty() {
        return Ok(());
    }
    let mut files: BTreeMap<String, Option<PathBuf>> = BTreeMap::new();
    let dir = path.parent().ok_or("程序缺少父目录")?;
    for item in fs::read_dir(dir).map_err(super::reason)? {
        let item = item.map_err(super::reason)?;
        if let Some(name) = item.file_name().to_str() {
            files
                .entry(name.to_ascii_lowercase())
                .and_modify(|p| *p = None)
                .or_insert_with(|| Some(item.path()));
        }
    }
    let mut checked = BTreeSet::new();
    let mut total = 0;
    while let Some(name) = pending.pop() {
        if !checked.insert(name.clone()) {
            continue;
        }
        let local = files
            .get(&name)
            .map(|v| {
                v.as_ref()
                    .ok_or_else(|| format!("程序依赖 {name} 的名称不唯一"))
            })
            .transpose()?;
        // A file existing in the process's System32 is not proof for a different
        // PE architecture. Read the OS candidate just like a package member.
        let from_system = local.is_none();
        let source = local
            .cloned()
            .or_else(|| system.map(|base| base.join(&name)))
            .filter(|p| p.is_file())
            .ok_or_else(|| format!("缺少可核实的程序依赖 {name}，请使用完整发行包"))?;
        let local = &source;
        let meta = local.symlink_metadata().map_err(super::reason)?;
        if !meta.is_file() || meta.len() > 64 * 1024 * 1024 || checked.len() > 128 {
            return Err(format!("无法在检查上限内核实程序依赖 {name}"));
        }
        total += meta.len();
        if total > 256 * 1024 * 1024 {
            return Err("程序依赖超过检查上限".into());
        }
        let mut raw = Vec::new();
        fs::File::open(local)
            .map_err(super::reason)?
            .take(meta.len() + 1)
            .read_to_end(&mut raw)
            .map_err(super::reason)?;
        let dll = object::File::parse(&*raw).map_err(|e| format!("程序依赖 {name} 无效：{e}"))?;
        if raw.len() as u64 != meta.len()
            || dll.format() != object::BinaryFormat::Pe
            || dll.kind() != ObjectKind::Dynamic
            || dll.architecture() != program.architecture()
            || dll.is_64() != program.is_64()
        {
            return Err(format!("程序依赖 {name} 并非匹配此程序架构的 DLL"));
        }
        if !from_system {
            pending.extend(imports(&dll)?);
        }
    }
    Ok(())
}
