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
    let mut matches = toc.descendants().filter(|f| {
        f.has_tag_name("file")
            && f.children()
                .any(|x| x.has_tag_name("name") && x.text() == Some("PackageInfo"))
    });
    let info = matches.next()?;
    if matches.next().is_some() || !info.parent_element()?.has_tag_name("toc") {
        return None;
    }
    if !info
        .children()
        .any(|n| n.has_tag_name("type") && n.text() == Some("file"))
    {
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
    let bytes = match data
        .children()
        .find(|n| n.has_tag_name("encoding"))
        .and_then(|n| n.attribute("style"))
    {
        None | Some("application/octet-stream") => read_n(stored, n)?,
        Some("application/x-gzip") => read_n(flate2::read::ZlibDecoder::new(stored), n)?,
        _ => return None,
    };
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
    Some((id.into(), version.into()))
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
