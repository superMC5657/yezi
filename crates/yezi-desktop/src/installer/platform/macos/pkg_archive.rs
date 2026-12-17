//! Read only the metadata for one flat component PKG. Never unpack a Payload
//! or execute installer scripts merely to decide what product to observe.
use std::io::{Read, Seek, SeekFrom};
const TOC_LIMIT: usize = 1024 * 1024;
const INFO_LIMIT: usize = 512 * 1024;
fn read_n(r: impl Read, n: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    r.take(n.checked_add(1)? as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() == n).then_some(bytes)
}
fn number(n: roxmltree::Node<'_, '_>, key: &str) -> Option<u64> {
    n.children()
        .find(|x| x.has_tag_name(key))?
        .text()?
        .parse()
        .ok()
}
pub(super) fn component(mut file: impl Read + Seek) -> Option<(String, String)> {
    let size = file.seek(SeekFrom::End(0)).ok()?;
    file.rewind().ok()?;
    let mut hdr = [0; 28];
    file.read_exact(&mut hdr).ok()?;
    if &hdr[..4] != b"xar!" || hdr[6..8] != [0, 1] {
        return None;
    }
    let h = u16::from_be_bytes(hdr[4..6].try_into().ok()?) as u64;
    let c = u64::from_be_bytes(hdr[8..16].try_into().ok()?);
    let n = usize::try_from(u64::from_be_bytes(hdr[16..24].try_into().ok()?)).ok()?;
    let heap = h.checked_add(c)?;
    if h < 28 || heap > size || c > TOC_LIMIT as u64 || n > TOC_LIMIT {
        return None;
    }
    file.seek(SeekFrom::Start(h)).ok()?;
    let toc = read_n(flate2::read::ZlibDecoder::new((&mut file).take(c)), n)?;
    let toc = roxmltree::Document::parse(std::str::from_utf8(&toc).ok()?).ok()?;
    let root = toc.root_element();
    let top = child(root, "toc")?;
    if !root.has_tag_name("xar") {
        return None;
    }
    let mut infos = top.descendants().filter(|f| named_file(*f, "PackageInfo"));
    let info = infos.next()?;
    if infos.next().is_some() {
        return None;
    }
    let bytes = metadata(&mut file, info, heap, size)?;
    let doc = roxmltree::Document::parse(std::str::from_utf8(&bytes).ok()?).ok()?;
    let node = doc.root_element();
    if !node.has_tag_name("pkg-info") {
        return None;
    }
    let id = node.attribute("identifier")?;
    let version = node.attribute("version")?;
    if !super::pkg::pkg_id(id)
        || version.len() > 255
        || version.is_empty()
        || version.chars().any(char::is_control)
    {
        return None;
    }
    let mut distributions = top.children().filter(|f| named_file(*f, "Distribution"));
    let dist = distributions.next();
    if distributions.next().is_some() {
        return None;
    }
    let parent = info.parent_element()?;
    if let Some(dist) = dist {
        // Only one embedded component is identified. Never infer the receipt
        // from a distribution reference ID alone or evaluate Installer JS.
        if parent.parent_element()? != top
            || !parent.has_tag_name("file")
            || child(parent, "type")?.text()? != "directory"
        {
            return None;
        }
        let package = child(parent, "name")?.text()?;
        if !package.ends_with(".pkg")
            || !package
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return None;
        }
        let xml = metadata(&mut file, dist, heap, size)?;
        let definition = roxmltree::Document::parse(std::str::from_utf8(&xml).ok()?).ok()?;
        let outer = definition.root_element();
        if !outer.has_tag_name("installer-gui-script") {
            return None;
        }
        let mut found = false;
        for r in outer.descendants().filter(|e| e.has_tag_name("pkg-ref")) {
            if r.attribute("id")? != id || r.attribute("version").is_some_and(|v| v != version) {
                return None;
            }
            for text in r
                .children()
                .filter(|c| c.is_text())
                .filter_map(|c| c.text())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if found || text.strip_prefix('#').unwrap_or(text) != package {
                    return None;
                }
                found = true;
            }
        }
        if !found {
            return None;
        }
    } else if parent != top {
        return None;
    }
    Some((id.into(), version.into()))
}

fn child<'a, 'b>(n: roxmltree::Node<'a, 'b>, tag: &str) -> Option<roxmltree::Node<'a, 'b>> {
    let mut items = n.children().filter(|x| x.has_tag_name(tag));
    let first = items.next()?;
    items.next().is_none().then_some(first)
}
fn named_file(n: roxmltree::Node<'_, '_>, name: &str) -> bool {
    n.has_tag_name("file") && child(n, "name").and_then(|v| v.text()) == Some(name)
}
fn metadata(
    file: &mut (impl Read + Seek),
    info: roxmltree::Node<'_, '_>,
    heap: u64,
    size: u64,
) -> Option<Vec<u8>> {
    if child(info, "type")?.text()? != "file" {
        return None;
    }
    let data = info.children().find(|n| n.has_tag_name("data"))?;
    let start = heap.checked_add(number(data, "offset")?)?;
    let length = number(data, "length")?;
    let n = usize::try_from(number(data, "size")?).ok()?;
    if n > INFO_LIMIT || length > INFO_LIMIT as u64 || start.checked_add(length)? > size {
        return None;
    }
    file.seek(SeekFrom::Start(start)).ok()?;
    let stored = (&mut file).take(length);
    match data
        .children()
        .find(|n| n.has_tag_name("encoding"))
        .and_then(|n| n.attribute("style"))
    {
        None | Some("application/octet-stream") => read_n(stored, n),
        Some("application/x-gzip") => read_n(flate2::read::ZlibDecoder::new(stored), n),
        _ => None,
    }
}

#[test]
fn ordinary_component_pkg_toc_identifies_the_archive_without_extraction() {
    use std::io::{Cursor, Write};
    let info = br#"<pkg-info identifier="org.example.fixture" version="2.0"/>"#;
    let toc=format!("<xar><toc><file><name>PackageInfo</name><type>file</type><data><offset>0</offset><length>{0}</length><size>{0}</size></data></file></toc></xar>",info.len());
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(toc.as_bytes()).unwrap();
    let z = z.finish().unwrap();
    let mut archive = b"xar!\0\x1c\0\x01".to_vec();
    archive.extend_from_slice(&(z.len() as u64).to_be_bytes());
    archive.extend_from_slice(&(toc.len() as u64).to_be_bytes());
    archive.extend_from_slice(&0u32.to_be_bytes());
    archive.extend(z);
    archive.extend_from_slice(info);
    assert_eq!(
        component(Cursor::new(&archive)),
        Some(("org.example.fixture".into(), "2.0".into()))
    );
    assert!(component(Cursor::new(&archive[..archive.len() - 1])).is_none());
}

#[test]
fn embedded_product_component_requires_agreement_between_distribution_and_package_info() {
    use std::io::{Cursor, Write};
    let id = "org.example.media";
    let info = format!(r#"<pkg-info identifier="{id}" version="2.0"/>"#);
    for (name, version, extra, accepted) in [
        ("#Media.pkg", "2.0", "", true),
        ("Media.pkg", "2.0", "", true),
        ("Other.pkg", "2.0", "", false),
        ("Media.pkg", "1.0", "", false),
        (
            "Media.pkg",
            "2.0",
            r#"<pkg-ref id="org.example.extra"/>"#,
            false,
        ),
    ] {
        let dist = format!(
            r#"<installer-gui-script><choice id="default"><pkg-ref id="{id}"/></choice><pkg-ref id="{id}" version="{version}">{name}</pkg-ref>{extra}</installer-gui-script>"#
        );
        let member = |n, off, size| {
            format!("<file><name>{n}</name><type>file</type><data><offset>{off}</offset><length>{size}</length><size>{size}</size></data></file>")
        };
        let toc = format!(
            "<xar><toc>{}<file><name>Media.pkg</name><type>directory</type>{}</file></toc></xar>",
            member("Distribution", 0, dist.len()),
            member("PackageInfo", dist.len(), info.len())
        );
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(toc.as_bytes()).unwrap();
        let z = z.finish().unwrap();
        let mut archive = b"xar!\0\x1c\0\x01".to_vec();
        archive.extend_from_slice(&(z.len() as u64).to_be_bytes());
        archive.extend_from_slice(&(toc.len() as u64).to_be_bytes());
        archive.extend_from_slice(&0u32.to_be_bytes());
        archive.extend(z);
        archive.extend_from_slice(dist.as_bytes());
        archive.extend_from_slice(info.as_bytes());
        assert_eq!(
            component(Cursor::new(archive)),
            accepted.then(|| (id.into(), "2.0".into()))
        );
    }
}
