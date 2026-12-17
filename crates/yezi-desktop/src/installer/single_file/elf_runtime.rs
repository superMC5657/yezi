//! Runtime evidence lives in ELF program headers, not section names: packagers
//! can remove all section headers without changing a working executable.
use object::elf;
use object::read::elf::{Dyn, ElfFile, FileHeader, ProgramHeader};
use std::path::{Component, Path};
use yezi_assets::{DetectedOs, TargetHost};

/// Returns true for dynamic executables (including static PIE), not ordinary DSOs.
pub(super) fn inspect<E: FileHeader>(
    file: &ElfFile<'_, E>,
    host: TargetHost,
    program: &Path,
    bundle_root: Option<&Path>,
) -> Result<bool, String> {
    let endian = file.endian();
    let data = file.data();
    let segments = file.elf_program_headers();
    let mut pie = false;
    let mut has_interpreter = false;
    let mut has_dynamic = false;
    for header in segments {
        if let Some(raw) = header.interpreter(endian, data).map_err(super::reason)? {
            if has_interpreter {
                return Err("多个 ELF 加载器，不支持此构建".into());
            }
            has_interpreter = true;
            let path = Path::new(std::str::from_utf8(raw).map_err(super::reason)?);
            if !path
                .components()
                .all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
                || ![
                    "/lib",
                    "/lib64",
                    "/lib32",
                    "/usr/lib",
                    "/usr/lib64",
                    "/usr/lib32",
                ]
                .iter()
                .any(|base| path.starts_with(base))
            {
                return Err("无法确认 ELF 加载器位置".into());
            }
            if cfg!(target_os = "linux") && host == TargetHost::current() && !path.is_file() {
                return Err(format!("缺少此构建所需的系统加载器：{}", path.display()));
            }
        }
        let Some(entries) = header.dynamic(endian, data).map_err(super::reason)? else {
            continue;
        };
        if has_dynamic {
            return Err("ELF 动态段不唯一".into());
        }
        has_dynamic = true;
        let mut needed = Vec::new();
        let (mut runpath, mut rpath) = (None, None);
        let (mut strtab, mut strsz) = (None, None);
        let mut terminated = false;
        for entry in entries {
            let val = entry.val(endian);
            match entry.tag(endian) {
                elf::DT_NULL => {
                    terminated = true;
                    break;
                }
                elf::DT_FLAGS_1 => pie |= elf::DynamicFlags1(val).contains(elf::DF_1_PIE),
                elf::DT_NEEDED => needed.push(val),
                elf::DT_RUNPATH => runpath = Some(val),
                elf::DT_RPATH => rpath = Some(val),
                elf::DT_STRTAB => strtab = Some(val),
                elf::DT_STRSZ => strsz = Some(val),
                _ => {}
            }
        }
        if !terminated {
            return Err("ELF 动态段不完整".into());
        }
        if needed.is_empty() {
            continue;
        }
        let (addr, len) = strtab.zip(strsz).ok_or("ELF 缺少依赖字符串表")?;
        let mut strings = None;
        for seg in segments.iter().filter(|s| s.p_type(endian) == elf::PT_LOAD) {
            if let Some(table) = seg
                .data_range(endian, data, addr, len)
                .map_err(|_| "ELF 动态段范围无效")?
            {
                strings = Some(table);
                break;
            }
        }
        let strings = strings.ok_or("ELF 依赖字符串表不在可加载段内")?;
        let string = |offset| {
            usize::try_from(offset)
                .ok()
                .and_then(|off| strings.get(off..))
                .and_then(|tail| std::ffi::CStr::from_bytes_until_nul(tail).ok())
                .and_then(|n| n.to_str().ok())
                .filter(|s| !s.is_empty())
                .ok_or("ELF 动态字符串无效")
        };
        let search = runpath.or(rpath).map(string).transpose()?.unwrap_or("");
        for offset in needed {
            let name = string(offset)?;
            if super::system_library(DetectedOs::Linux, name) {
                continue;
            }
            let Some(root) = bundle_root else {
                return Err(format!("程序需要 {name}，请保留完整目录"));
            };
            if !private_library_present(program, root, search, name) {
                return Err(format!("无法在程序声明的包内加载路径找到 {name}"));
            }
        }
    }
    Ok(pie || has_interpreter)
}

/// Only $ORIGIN-relative search entries prove the library is carried by this
/// particular package. cwd, environment variables and global search paths do not.
fn private_library_present(program: &Path, root: &Path, search: &str, name: &str) -> bool {
    if !matches!(
        Path::new(name).components().collect::<Vec<_>>().as_slice(),
        [Component::Normal(_)]
    ) || name.contains('/')
    {
        return false;
    }
    let Some(origin) = program.parent() else {
        return false;
    };
    let Ok(root) = root.canonicalize() else {
        return false;
    };
    search
        .split(':')
        .filter_map(|entry| {
            let suffix = entry
                .strip_prefix("${ORIGIN}")
                .or_else(|| entry.strip_prefix("$ORIGIN"))?;
            let sub = if suffix.is_empty() {
                ""
            } else {
                suffix.strip_prefix('/')?
            };
            if sub.contains('$') || Path::new(sub).is_absolute() {
                return None;
            }
            origin.join(sub).join(name).canonicalize().ok()
        })
        .any(|lib| lib.starts_with(&root) && lib.is_file())
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
    // Build and run only code written inline in this test; never launch a
    // downloaded program during production inspection.
    use std::{fs, process::Command};
    #[test]
    fn program_headers_validate_sectionless_private_pie_before_deployment() {
        let root = yezi_net::test_support::private_tempdir();
        let here = root.path();
        fs::write(here.join("private.c"), "int answer(void) {return 42;}").unwrap();
        fs::write(
            here.join("tool.c"),
            r#"#include <stdio.h>
#include <string.h>
extern int answer(void); int main(int n,char** a) {if(answer()!=42)return 1; if(n==1)return 0; if(n==2 && strcmp(a[1],"--version")==0){puts("fixture-v42");return 0;}return 2;}"#,
        )
        .unwrap();
        for args in [
            vec![
                "-shared",
                "-fPIC",
                "private.c",
                "-Wl,-soname,libsample048.so",
                "-o",
                "libsample048.so",
            ],
            vec![
                "-fPIE",
                "-pie",
                "tool.c",
                "-L.",
                "-lsample048",
                "-Wl,-rpath,$ORIGIN",
                "-o",
                "tool",
            ],
        ] {
            assert!(Command::new("cc")
                .args(args)
                .current_dir(here)
                .status()
                .unwrap()
                .success());
        }
        fs::write(here.join("standalone.c"), "int main(void){return 0;}").unwrap();
        assert!(Command::new("cc")
            .args(["standalone.c", "-o", "standalone"])
            .current_dir(here)
            .status()
            .unwrap()
            .success());
        super::super::validate_binary(&here.join("standalone"), yezi_assets::TargetHost::current())
            .unwrap();
        assert!(Command::new(here.join("standalone"))
            .status()
            .unwrap()
            .success());
        let tool = here.join("tool");
        let mut contents = fs::read(&tool).unwrap();
        assert_eq!(&contents[..5], b"\x7fELF\x02");
        contents[40..48].fill(0); // e_shoff
        contents[60..64].fill(0); // e_shnum, e_shstrndx
        fs::write(&tool, contents).unwrap();
        let host = yezi_assets::TargetHost::current();
        assert!(super::super::validate_binary(&tool, host).is_err());
        super::super::validate_bundled_binary(&tool, here, host).unwrap();
        assert!(Command::new(&tool)
            .current_dir(here)
            .status()
            .unwrap()
            .success());
        // Exercise the real staged installer in a private temporary root.
        use crate::installer::{portable as p, review, AssetKind};
        for location in [
            None,
            Some("not-searched/libsample048.so"),
            Some("libsample048.so"),
        ] {
            let tar_file = here.join("sample.tar");
            let mut archive = tar::Builder::new(fs::File::create(&tar_file).unwrap());
            let mut names = vec![("tool", "tool")];
            if let Some(location) = location {
                names.push(("libsample048.so", location));
            }
            for (name, stored) in names {
                let bytes = fs::read(here.join(name)).unwrap();
                let mut h = tar::Header::new_gnu();
                h.set_mode(if name == "tool" { 0o755 } else { 0o644 });
                h.set_size(bytes.len() as u64);
                h.set_cksum();
                archive
                    .append_data(&mut h, format!("release/{stored}"), bytes.as_slice())
                    .unwrap();
            }
            archive.finish().unwrap();
            drop(archive);
            let dest = here.join("deployed");
            let output = p::install_portable_archive_entry(
                &tar_file,
                &AssetKind::PortableTarball,
                "tool",
                "fixture/tool",
                &dest,
                p::DEFAULT_EXTRACT_LIMITS,
                p::StagingPolicy {
                    host,
                    shortcuts: p::ShortcutPolicy::Never,
                    destination: p::DirectoryDestination::Fresh,
                    journal: review::Previous::fixture(),
                    validate: p::validate_staged_program,
                },
            );
            if location != Some("libsample048.so") {
                assert!(output.unwrap_err().contains("libsample048.so"));
                assert!(!dest.exists());
                continue;
            }
            let output = output.unwrap();
            assert_eq!(output.main, dest.join("tool"));
            assert!(dest.join("libsample048.so").is_file());
            assert!(Command::new(output.main)
                .current_dir(dest)
                .status()
                .unwrap()
                .success());
        }
        // Each supported transport is actually decoded by the production
        // installer, rather than asserting an extension or inspecting bytes only.
        use std::io::Write;
        let tar = fs::read(here.join("sample.tar")).unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&tar).unwrap();
        let gz = gz.finish().unwrap();
        let mut xz = xz2::write::XzEncoder::new(Vec::new(), 1);
        xz.write_all(&tar).unwrap();
        for (name, data) in [
            ("sample.tar.gz", gz.clone()),
            ("sample.tgz", gz),
            ("sample.tar.xz", xz.finish().unwrap()),
        ] {
            fs::write(here.join(name), data).unwrap();
        }
        let mut zip = zip::ZipWriter::new(fs::File::create(here.join("sample.zip")).unwrap());
        for n in ["tool", "libsample048.so"] {
            zip.start_file(
                format!("release/{n}"),
                zip::write::SimpleFileOptions::default().unix_permissions(if n == "tool" {
                    0o755
                } else {
                    0o644
                }),
            )
            .unwrap();
            zip.write_all(&fs::read(here.join(n)).unwrap()).unwrap();
        }
        zip.finish().unwrap();
        for name in ["sample.zip", "sample.tar.gz", "sample.tgz", "sample.tar.xz"] {
            let dest = here.join(format!("installed-{name}"));
            let kind = if name.ends_with(".zip") {
                AssetKind::PortableZip
            } else {
                AssetKind::PortableTarball
            };
            let out = p::install_portable_archive_entry(
                &here.join(name),
                &kind,
                "tool",
                "fixture/tool",
                &dest,
                p::DEFAULT_EXTRACT_LIMITS,
                p::StagingPolicy {
                    host,
                    shortcuts: p::ShortcutPolicy::Never,
                    destination: p::DirectoryDestination::Fresh,
                    journal: review::Previous::fixture(),
                    validate: p::validate_staged_program,
                },
            )
            .unwrap();
            let found = Command::new(out.main)
                .arg("--version")
                .current_dir(&dest)
                .output()
                .unwrap();
            assert!(found.status.success(), "{name}");
            assert_eq!(found.stdout, b"fixture-v42\n");
        }
    }
}
