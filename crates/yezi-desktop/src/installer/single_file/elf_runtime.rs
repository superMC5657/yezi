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
    walk(file, host, program, bundle_root, &mut Graph::default())
}
#[derive(Default)]
struct Graph {
    musl: bool,
    seen: std::collections::HashSet<std::path::PathBuf>,
    bytes: u64,
}
fn walk<E: FileHeader>(
    file: &ElfFile<'_, E>,
    host: TargetHost,
    program: &Path,
    bundle_root: Option<&Path>,
    graph: &mut Graph,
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
    }
    // musl's loader also supplies the unversioned libc.so. This applies to
    // the main executable and its private libraries, not to every Linux ELF.
    if graph.seen.is_empty() {
        use yezi_assets::DetectedArch::*;
        let musl = match host.arch {
            X86_64 => "/lib/ld-musl-x86_64.so.1",
            X86 => "/lib/ld-musl-i386.so.1",
            Aarch64 => "/lib/ld-musl-aarch64.so.1",
            Riscv64 => "/lib/ld-musl-riscv64.so.1",
            Ppc64le => "/lib/ld-musl-powerpc64le.so.1",
            S390x => "/lib/ld-musl-s390x.so.1",
            _ => "",
        };
        graph.musl = !musl.is_empty()
            && segments
                .iter()
                .any(|h| h.interpreter(endian, data).ok().flatten() == Some(musl.as_bytes()));
    }
    for header in segments {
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
            if super::system_library(DetectedOs::Linux, name) || (graph.musl && name == "libc.so") {
                continue;
            }
            let Some(root) = bundle_root else {
                return Err(format!("程序需要 {name}，请保留完整目录"));
            };
            let lib = private_library_path(program, root, search, name)
                .ok_or_else(|| format!("无法在程序声明的包内加载路径找到 {name}"))?;
            if graph.seen.insert(lib.clone()) {
                // A bounded dependency graph: no production code is loaded or executed.
                use std::io::Read;
                let input = std::fs::File::open(&lib).map_err(super::reason)?;
                let size = input.metadata().map_err(super::reason)?.len();
                graph.bytes = graph.bytes.checked_add(size).ok_or("ELF 依赖过大")?;
                if graph.seen.len() > 64
                    || size > 64 * 1024 * 1024
                    || graph.bytes > 128 * 1024 * 1024
                {
                    return Err("无法在检查上限内验证 ELF 依赖".into());
                }
                let mut raw = Vec::new();
                input
                    .take(size + 1)
                    .read_to_end(&mut raw)
                    .map_err(super::reason)?;
                if raw.len() as u64 != size || raw.get(4..6) != data.get(4..6) {
                    return Err(format!("ELF 程序与库 {name} 的格式不匹配"));
                }
                let machine = file.elf_header().e_machine(endian);
                macro_rules! child {
                    ($inner:expr) => {{
                        let inner = $inner;
                        let e = inner.endian();
                        if inner.elf_header().e_type(e) != elf::ET_DYN
                            || inner.elf_header().e_machine(e) != machine
                        {
                            return Err(format!("不兼容的 ELF 库 {name}"));
                        }
                        walk(&inner, host, &lib, Some(root), graph)?;
                    }};
                }
                match object::File::parse(raw.as_slice()).map_err(super::reason)? {
                    object::File::Elf32(inner) => child!(inner),
                    object::File::Elf64(inner) => child!(inner),
                    _ => return Err(format!("{name} 不是兼容的 ELF 动态库")),
                }
            }
        }
    }
    Ok(pie || has_interpreter)
}

/// Only $ORIGIN-relative search entries prove the library is carried by this
/// particular package. cwd, environment variables and global search paths do not.
fn private_library_path(
    program: &Path,
    root: &Path,
    search: &str,
    name: &str,
) -> Option<std::path::PathBuf> {
    if !matches!(
        Path::new(name).components().collect::<Vec<_>>().as_slice(),
        [Component::Normal(_)]
    ) || name.contains('/')
    {
        return None;
    }
    let origin = program.parent()?;
    let root = root.canonicalize().ok()?;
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
        .find(|lib| lib.starts_with(&root) && lib.is_file())
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
    // Build and run only code written inline in this test; never launch a
    // downloaded program during production inspection.
    use std::{fs, process::Command};
    #[test]
    #[ignore = "run scripts/test-linux-musl-layouts.sh with a musl toolchain"]
    fn real_musl_dynamic_and_static_binaries_follow_the_local_loader() {
        let root = std::path::PathBuf::from(std::env::var_os("YEZI_TEST_MUSL_SAMPLES").unwrap());
        let host = yezi_assets::TargetHost::current();
        let loader = std::path::Path::new("/lib/ld-musl-x86_64.so.1");
        for (sample, needs_loader) in [("static", false), ("dynamic", true), ("glibc", false)] {
            let path = root.join(sample);
            let result = super::super::validate_binary(&path, host);
            if needs_loader && !loader.is_file() {
                assert!(result.unwrap_err().contains("系统加载器"));
            } else {
                result.unwrap();
                let run = Command::new(&path).arg("--version").output().unwrap();
                assert!(run.status.success());
                assert_eq!(run.stdout, b"layout-048\n");
            }
        }
    }
    #[test]
    fn program_headers_validate_sectionless_private_pie_before_deployment() {
        let root = yezi_net::test_support::private_tempdir();
        let here = root.path();
        fs::write(here.join("leaf.c"), "int sample_leaf(void) {return 42;}").unwrap();
        fs::write(
            here.join("private.c"),
            "extern int sample_leaf(void); int answer(void) {return sample_leaf();}",
        )
        .unwrap();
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
                "leaf.c",
                "-Wl,-soname,libleaf048.so",
                "-o",
                "libleaf048.so",
            ],
            vec![
                "-shared",
                "-fPIC",
                "private.c",
                "-L.",
                "-lleaf048",
                "-Wl,-rpath,$ORIGIN",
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
        for (location, leaf) in [
            (None, true),
            (Some("not-searched/libsample048.so"), true),
            (Some("libsample048.so"), false),
            (Some("libsample048.so"), true),
        ] {
            let tar_file = here.join("sample.tar");
            let mut archive = tar::Builder::new(fs::File::create(&tar_file).unwrap());
            let mut names = vec![("tool", "tool")];
            if leaf {
                names.push(("libleaf048.so", "libleaf048.so"));
            }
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
            if location != Some("libsample048.so") || !leaf {
                assert!(output.unwrap_err().contains(if leaf {
                    "libsample048.so"
                } else {
                    "libleaf048.so"
                }));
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
        for n in ["tool", "libsample048.so", "libleaf048.so"] {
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
