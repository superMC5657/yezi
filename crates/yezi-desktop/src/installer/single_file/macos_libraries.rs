//! Conservative proof for ordinary relocatable Mach-O layouts; never invoke dyld.
use object::{
    read::macho::{LoadCommandVariant, MachHeader, MachOFile},
    Object, ObjectKind,
};
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use yezi_assets::{DetectedArch, DetectedOs};

fn paths<'a, M: MachHeader>(file: &MachOFile<'a, M>) -> Result<Vec<&'a str>, String> {
    let mut result = Vec::new();
    let mut iter = file.macho_load_commands().map_err(super::reason)?;
    while let Some(command) = iter.next().map_err(super::reason)? {
        if let LoadCommandVariant::Rpath(r) = command.variant().map_err(super::reason)? {
            if result.len() >= 128 {
                return Err("Mach-O 搜索路径过多".into());
            }
            result.push(
                std::str::from_utf8(
                    command
                        .string(file.endian(), r.path)
                        .map_err(super::reason)?,
                )
                .map_err(super::reason)?,
            );
        }
    }
    Ok(result)
}

struct Inspection<'a> {
    root: PathBuf,
    entry: &'a Path,
    arch: DetectedArch,
    seen: BTreeSet<PathBuf>,
    bytes: u64,
}

impl Inspection<'_> {
    fn anchored(&self, value: &str, loader: &Path) -> Option<PathBuf> {
        for (prefix, origin) in [
            ("@executable_path", self.entry.parent()?),
            ("@loader_path", loader.parent()?),
        ] {
            if value == prefix {
                return Some(origin.into());
            }
            if let Some(tail) = value.strip_prefix(prefix).and_then(|x| x.strip_prefix('/')) {
                if !Path::new(tail).is_absolute() {
                    return Some(origin.join(tail));
                }
            }
        }
        None
    }
    fn visit(&mut self, source: &object::File<'_>, loader: &Path) -> Result<(), String> {
        let mut rpaths = None;
        for dep in source.import_libraries().map_err(super::reason)? {
            let name =
                std::str::from_utf8(dep.map_err(super::reason)?.name()).map_err(super::reason)?;
            if super::system_library(DetectedOs::MacOS, name) {
                continue;
            }
            let mut choices = Vec::new();
            if let Some(path) = self.anchored(name, loader) {
                choices.push(path);
            } else if let Some(tail) = name
                .strip_prefix("@rpath/")
                .filter(|x| !Path::new(x).is_absolute())
            {
                if rpaths.is_none() {
                    rpaths = Some(match source {
                        object::File::MachO32(m) => paths(m)?,
                        object::File::MachO64(m) => paths(m)?,
                        _ => return Err("不是 Mach-O 文件".into()),
                    });
                }
                for &entry in rpaths.as_deref().unwrap_or_default() {
                    if let Some(base) = self.anchored(entry, loader) {
                        choices.push(base.join(tail));
                    }
                }
            }
            let lib = choices
                .iter()
                .find_map(|p| p.canonicalize().ok())
                .filter(|p| p.starts_with(&self.root) && p.is_file())
                .ok_or_else(|| format!("无法核实包内动态库 {name}"))?;
            if !self.seen.insert(lib.clone()) {
                continue;
            }
            let f = fs::File::open(&lib).map_err(super::reason)?;
            let size = f.metadata().map_err(super::reason)?.len();
            self.bytes = self.bytes.checked_add(size).ok_or("Mach-O 动态库过大")?;
            if self.seen.len() > 64 || size > 64 * 1024 * 1024 || self.bytes > 128 * 1024 * 1024 {
                return Err("无法在检查上限内验证 Mach-O 动态库".into());
            }
            let mut b = Vec::new();
            f.take(size + 1)
                .read_to_end(&mut b)
                .map_err(super::reason)?;
            if b.len() as u64 != size {
                return Err("Mach-O 动态库已改变".into());
            }
            let slice = super::macos_slices::native(&b, self.arch)?;
            let target = object::File::parse(slice).map_err(super::reason)?;
            if target.format() != object::BinaryFormat::MachO
                || target.kind() != ObjectKind::Dynamic
                || target.architecture() != source.architecture()
            {
                return Err(format!("动态库 {name} 与本机程序不匹配"));
            }
            self.visit(&target, &lib)?;
        }
        Ok(())
    }
}
pub(super) fn check(
    file: &object::File<'_>,
    path: &Path,
    root: &Path,
    arch: DetectedArch,
) -> Result<(), String> {
    Inspection {
        root: root.canonicalize().map_err(super::reason)?,
        entry: path,
        arch,
        seen: BTreeSet::new(),
        bytes: 0,
    }
    .visit(file, path)
}
