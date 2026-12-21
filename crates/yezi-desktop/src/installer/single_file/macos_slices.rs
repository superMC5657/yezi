//! Prefer the native CPU slice. Only an observed guest runtime permits falling
//! back when that slice is absent. Identity always hashes the entire archive member.
use object::read::macho::{FatArch, MachOFatFile32, MachOFatFile64};
use object::{Architecture, FileKind};
use yezi_assets::{DetectedArch, TargetHost};

#[cfg(test)]
fn native(bytes: &[u8], arch: DetectedArch) -> Result<&[u8], String> {
    for_target(bytes, arch, None)
}

pub(super) fn executable(bytes: &[u8], host: TargetHost) -> Result<&[u8], String> {
    let guest = host
        .supports_guest(DetectedArch::X86_64)
        .then_some(Architecture::X86_64);
    for_target(bytes, host.arch, guest)
}

fn for_target(
    bytes: &[u8],
    arch: DetectedArch,
    guest: Option<Architecture>,
) -> Result<&[u8], String> {
    let arch = match arch {
        DetectedArch::X86_64 => Architecture::X86_64,
        DetectedArch::Aarch64 => Architecture::Aarch64,
        _ => return Err("未识别的 macOS 宿主架构".into()),
    };
    match FileKind::parse(bytes).map_err(super::reason)? {
        FileKind::MachOFat32 => select(
            bytes,
            MachOFatFile32::parse(bytes)
                .map_err(super::reason)?
                .arches(),
            arch,
            guest,
        ),
        FileKind::MachOFat64 => select(
            bytes,
            MachOFatFile64::parse(bytes)
                .map_err(super::reason)?
                .arches(),
            arch,
            guest,
        ),
        _ => Ok(bytes),
    }
}

fn select<'a, A: FatArch>(
    bytes: &'a [u8],
    arches: &[A],
    native: Architecture,
    guest: Option<Architecture>,
) -> Result<&'a [u8], String> {
    let arch = if arches.iter().any(|slice| slice.architecture() == native) {
        native
    } else {
        guest.unwrap_or(native)
    };
    let mut matches = arches.iter().filter(|slice| slice.architecture() == arch);
    let target = matches.next().ok_or("通用程序缺少本机 CPU 切片")?;
    if matches.next().is_some() {
        return Err("本机 CPU 切片不唯一，需要在目标 Mac 核对".into());
    }
    let body = target.data(bytes).map_err(super::reason)?;
    // Never allow the fat table to substitute for the selected file's actual CPU.
    let file = object::File::parse(body).map_err(super::reason)?;
    use object::Object;
    if file.format() != object::BinaryFormat::MachO || file.architecture() != arch {
        return Err("通用程序切片与实际程序不匹配".into());
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use crate::installer::single_file::validate_binary;
    use sha2::{Digest, Sha256};
    use yezi_assets::{DetectedArch as A, DetectedOs as O, TargetHost};

    // Cross-toolchains can stage genuine ld-linked files using this same entry.
    #[test]
    #[ignore = "run scripts/test-macos-portable-fixture.sh with macOS build tools"]
    fn native_and_universal_linker_products_are_inspected_without_launching() {
        let root = std::path::PathBuf::from(
            std::env::var_os("YEZI_TEST_MACHO_SAMPLES").expect("fixture directory"),
        );
        let fat = root.join("tool-universal");
        let expected = hex::encode(Sha256::digest(std::fs::read(&fat).unwrap()));
        let bytes = std::fs::read(&fat).unwrap();
        // Either ordinary FAT/FAT64 direction; the original second slice
        // remains stored but is no longer advertised as a supported target.
        assert_eq!(&bytes[4..8], &2u32.to_be_bytes());
        let mut single = bytes.clone();
        single[4..8].copy_from_slice(&1u32.to_be_bytes());
        let first = u32::from_be_bytes(bytes[8..12].try_into().unwrap());
        let missing = if first == 0x0100_0007 {
            A::Aarch64
        } else {
            A::X86_64
        };
        assert!(super::native(&single, missing).is_err());
        assert!(super::native(&bytes[..12], A::X86_64).is_err());
        let silicon = TargetHost::new(O::MacOS, A::Aarch64);
        let silicon_with_intel = silicon.with_confirmed_guest(A::X86_64);
        let arm = std::fs::read(root.join("tool-arm64")).unwrap();
        let intel = std::fs::read(root.join("tool-x86_64")).unwrap();
        assert_eq!(super::executable(&bytes, silicon_with_intel).unwrap(), arm);
        if missing == A::Aarch64 {
            assert!(super::executable(&single, silicon).is_err());
            assert_eq!(
                super::executable(&single, silicon_with_intel).unwrap(),
                intel
            );
        }
        for (name, arch, other) in [
            ("tool-x86_64", A::X86_64, A::Aarch64),
            ("tool-arm64", A::Aarch64, A::X86_64),
        ] {
            let host = TargetHost::new(O::MacOS, arch);
            validate_binary(&root.join(name), host).unwrap();
            assert!(validate_binary(&root.join(name), TargetHost::new(O::MacOS, other)).is_err());
            assert_eq!(validate_binary(&fat, host).unwrap().sha256, expected);
            // A real platform loader command refers to a private library via LC_RPATH.
            let temp = yezi_net::test_support::private_tempdir();
            let sample = temp.path().join("bin");
            let root_sub = name.strip_prefix("tool-").unwrap();
            std::fs::copy(root.join(format!("private-{root_sub}")), &sample).unwrap();
            assert!(validate_binary(&sample, host).is_err());
            assert!(super::super::validate_bundled_binary(&sample, temp.path(), host).is_err());
            let relative = format!("lib-{root_sub}/libz048.dylib");
            let lib = temp.path().join(&relative);
            std::fs::create_dir_all(lib.parent().unwrap()).unwrap();
            let wrong = if root_sub == "arm64" {
                "x86_64"
            } else {
                "arm64"
            };
            std::fs::copy(root.join(format!("lib-{wrong}/libz048.dylib")), &lib).unwrap();
            assert!(super::super::validate_bundled_binary(&sample, temp.path(), host).is_err());
            std::fs::copy(root.join(relative), lib).unwrap();
            super::super::validate_bundled_binary(&sample, temp.path(), host).unwrap();
        }
    }
}
