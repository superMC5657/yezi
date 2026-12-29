use super::*;
use std::io::{Cursor, Read};
use zip::ZipArchive;
pub type Data = Map<String, Value>;

pub fn regular(path: &Path) -> Result<fs::Metadata> {
    let meta = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(Error::Identity);
        }
    }
    if meta.is_symlink() {
        return Err(Error::Identity);
    }
    Ok(meta)
}
fn read_limit(reader: impl Read, cap: usize) -> Result<Vec<u8>> {
    let mut data = vec![];
    reader.take(cap as u64 + 1).read_to_end(&mut data)?;
    if data.len() > cap {
        return Err(Error::Limit);
    }
    Ok(data)
}
pub fn read(path: &Path, cap: usize) -> Result<Vec<u8>> {
    if !regular(path)?.is_file() {
        return Err(Error::InvalidPackage);
    }
    read_limit(fs::File::open(path)?, cap)
}
fn allowed(name: &str) -> bool {
    matches!(
        name,
        "plugin.json" | "index.js" | "README.md" | "LICENSE" | "LICENSE.md" | "NOTICE"
    )
}

#[cfg(debug_assertions)]
fn directory(path: &Path, p: &Policy) -> Result<Vec<u8>> {
    use std::io::Write;
    if !regular(path)?.is_dir() {
        return Err(Error::Identity);
    }
    let mut files = Map::new();
    let mut remaining = p.unpacked_bytes;
    for file in fs::read_dir(path)? {
        let file = file?;
        let name = file
            .file_name()
            .into_string()
            .map_err(|_| Error::InvalidPackage)?;
        if files.len() >= p.entries || !allowed(&name) {
            return Err(Error::InvalidPackage);
        }
        let bytes = read(&file.path(), remaining)?;
        remaining -= bytes.len();
        files.insert(name, bytes);
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, bytes) in files {
        zip.start_file(
            name,
            zip::write::SimpleFileOptions::default().last_modified_time(
                zip::DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0).expect("zip epoch"),
            ),
        )?;
        zip.write_all(&bytes)?;
    }
    Ok(zip.finish()?.into_inner())
}
pub fn bytes(path: &Path, source: &Source, p: &Policy) -> Result<Vec<u8>> {
    if *source == Source::Development {
        #[cfg(debug_assertions)]
        return directory(path, p);
        #[cfg(not(debug_assertions))]
        return Err(Error::Denied);
    }
    read(path, p.zip_bytes)
}

// zip's name index collapses repeated names. Check the original record count too.
// The single-file SDK format has no archive comment or ZIP64 extension.
pub fn archive(bytes: &[u8], max: usize) -> Result<ZipArchive<Cursor<&[u8]>>> {
    let footer = bytes
        .get(bytes.len().saturating_sub(22)..)
        .ok_or(Error::InvalidPackage)?;
    if footer.len() != 22 || !footer.starts_with(b"PK\x05\x06\0\0\0\0") || footer[20..] != [0, 0] {
        return Err(Error::InvalidPackage);
    }
    let count = u16::from_le_bytes([footer[10], footer[11]]) as usize;
    if count > max {
        return Err(Error::Limit);
    }
    let archive = ZipArchive::new(Cursor::new(bytes))?;
    if archive.len() != count || archive.offset() != 0 {
        return Err(Error::InvalidPackage);
    }
    Ok(archive)
}
pub(crate) fn newer(candidate: &str, installed: &str) -> bool {
    let parse = semver::Version::parse;
    matches!((parse(candidate),parse(installed)),(Ok(a),Ok(b)) if a.cmp_precedence(&b).is_gt())
}

pub(crate) fn same_release(a: &str, b: &str) -> bool {
    // Both inputs are validated SemVer. Build metadata does not create a new release.
    a.split('+').next() == b.split('+').next()
}

pub fn reserved(id: &str, api: u32) -> bool {
    // Existing v1 clients only reserved yezi.*. The pinned index protects exact official IDs.
    id.starts_with("yezi.") || (api >= 2 && id.starts_with("dev.yezi."))
}

pub fn raw_manifest(bytes: &[u8], p: &Policy) -> Result<Value> {
    let mut zip = archive(bytes, p.entries)?;
    let raw = read_limit(zip.by_name("plugin.json")?, p.manifest_bytes)?;
    serde_json::from_slice(&raw).map_err(|_| Error::InvalidPackage)
}

pub fn inspect(bytes: &[u8], source: Source, p: &Policy) -> Result<Package> {
    if bytes.len() > p.zip_bytes {
        return Err(Error::Limit);
    }
    let mut zip = archive(bytes, p.entries)?;
    let mut total = 0;
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i)?;
        if !f.is_file()
            || !allowed(f.name())
            || f.name_raw() != f.name().as_bytes()
            || f.unix_mode()
                .is_some_and(|m| !matches!(m & 0o170000, 0 | 0o100000))
        {
            return Err(Error::InvalidPackage);
        }
        total += f.size().min(p.unpacked_bytes as u64 + 1);
        if total > p.unpacked_bytes as u64 {
            return Err(Error::Limit);
        }
    }
    zip.by_name("index.js")?;
    zip.by_name("README.md")?;
    if !zip
        .file_names()
        .any(|s| s == "LICENSE" || s == "LICENSE.md")
    {
        return Err(Error::InvalidPackage);
    }
    let manifest = Manifest::parse(&read_limit(zip.by_name("plugin.json")?, p.manifest_bytes)?)?;
    if reserved(&manifest.id, manifest.api) && !matches!(source, Source::Bundled | Source::Market) {
        return Err(Error::Identity);
    }
    Ok(Package {
        manifest,
        source,
        digest: digest(bytes),
    })
}
pub fn script(bytes: &[u8], pkg: &Package, p: &Policy) -> Result<String> {
    if digest(bytes) != pkg.digest
        || inspect(bytes, pkg.source.clone(), p)?.manifest != pkg.manifest
    {
        return Err(Error::Integrity);
    }
    let mut zip = archive(bytes, p.entries)?;
    let data = read_limit(zip.by_name("index.js")?, p.unpacked_bytes)?;
    let js = String::from_utf8(data).map_err(|_| Error::InvalidPackage)?;
    validate_module(&js)?;
    Ok(js)
}

// Inspect syntax only. String literals, comments and regexes may contain import examples.
fn validate_module(js: &str) -> Result<()> {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_javascript::LANGUAGE.into())
        .map_err(|_| Error::InvalidPackage)?;
    let tree = parser.parse(js, None).ok_or(Error::InvalidPackage)?;
    if tree.root_node().has_error() || js.contains('\0') {
        return Err(Error::InvalidPackage);
    }
    let mut cursor = tree.walk();
    let mut default_export = false;
    loop {
        let node = cursor.node();
        match node.kind() {
            "import_statement" | "import" => return Err(Error::InvalidPackage),
            "export_statement" if node.child_by_field_name("source").is_some() => {
                return Err(Error::InvalidPackage)
            }
            "default"
                if node
                    .parent()
                    .is_some_and(|p| p.kind() == "export_statement") =>
            {
                default_export = true
            }
            "export_specifier" => {
                default_export |= node
                    .child_by_field_name("alias")
                    .is_some_and(|a| &js[a.byte_range()] == "default");
            }
            "identifier" | "property_identifier"
                if matches!(&js[node.byte_range()], "require" | "__require" | "dlopen") =>
            {
                return Err(Error::InvalidPackage)
            }
            _ => {}
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return default_export.then_some(()).ok_or(Error::InvalidPackage);
            }
        }
    }
}
pub fn identity(pkg: &Package) -> String {
    if pkg.source == Source::Development {
        format!("dev:{}", pkg.manifest.id)
    } else {
        pkg.manifest.id.clone()
    }
}
pub fn same(a: &Package, b: &Package) -> bool {
    a.source == b.source
        && a.manifest.id == b.manifest.id
        && a.manifest.publisher == b.manifest.publisher
}
pub fn path(root: &Path, pkg: &Package) -> PathBuf {
    root.join(if pkg.source == Source::Development {
        "dev"
    } else {
        "installed"
    })
    .join(digest(&encode(&(
        &pkg.source,
        &pkg.manifest.id,
        &pkg.manifest.publisher,
    ))))
}
pub fn purge_paths(root: &Path, package: &Package) -> Vec<PathBuf> {
    let mut paths = vec![path(root, package)];
    // Only the two official origins can alternate while retaining rollback bytes.
    if reserved(&package.manifest.id, API)
        && matches!(package.source, Source::Market | Source::Bundled)
    {
        let mut alternate = package.clone();
        alternate.source = if package.source == Source::Bundled {
            Source::Market
        } else {
            Source::Bundled
        };
        paths.push(path(root, &alternate));
    }
    paths
}

pub fn version(root: &Path, pkg: &Package) -> PathBuf {
    path(root, pkg).join(format!("{}.zip", digest(pkg.digest.as_bytes())))
}
pub fn load(root: &Path, pkg: &Package, p: &Policy) -> Result<String> {
    script(&read(&version(root, pkg), p.zip_bytes)?, pkg, p)
}
pub fn storage(root: &Path, pkg: &Package, p: &Policy) -> Result<Data> {
    let file = path(root, pkg).join("data.json");
    if !file.try_exists()? {
        return Ok(Data::new());
    }
    serde_json::from_slice(&read(&file, p.storage_bytes)?).map_err(|_| Error::Storage)
}
// Catch accidental SDK misuse, including nested preferences. A trusted script
// can still write files directly, so this check cannot enforce an OS boundary.
pub fn private_value(value: &Value, forbidden: &[&str]) -> bool {
    match value {
        Value::String(text) => forbidden
            .iter()
            .any(|s| !s.is_empty() && (text == s || s.len() >= 16 && text.contains(s))),
        Value::Array(items) => items.iter().any(|v| private_value(v, forbidden)),
        Value::Object(map) => map
            .iter()
            .any(|(k, v)| credential_key(k) || private_value(v, forbidden)),
        _ => false,
    }
}
fn credential_key(k: &str) -> bool {
    matches!(
        k.to_ascii_lowercase().replace(['-', '_'], "").as_str(),
        "password" | "token" | "secret" | "apikey" | "accesstoken" | "authorization" | "credential"
    )
}
pub fn save(root: &Path, pkg: &Package, p: &Policy, data: &Data) -> Result<()> {
    let bytes = encode(data);
    if bytes.len() > p.storage_bytes
        || data
            .iter()
            .any(|(k, v)| !key(k) || credential_key(k) || encode(v).len() > p.value_bytes)
    {
        return Err(Error::Storage);
    }
    atomic(&path(root, pkg).join("data.json"), &bytes)
}
