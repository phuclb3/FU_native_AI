//! Đọc/ghi gói ZIP của Office Open XML (docx, xlsx, pptx).

use anyhow::{Context, Result};
use std::io::{Cursor, Read, Write};
use std::path::Path;

pub struct Package {
    pub parts: Vec<(String, Vec<u8>)>,
}

impl Package {
    pub fn open(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("Không đọc được {}", path.display()))?;
        Self::from_bytes(&bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).context("Tệp không đúng định dạng Office (.docx/.xlsx/.pptx)")?;
        let mut parts = vec![];
        for i in 0..zip.len() {
            let mut f = zip.by_index(i)?;
            if f.is_dir() {
                continue;
            }
            let mut b = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut b)?;
            parts.push((f.name().to_string(), b));
        }
        Ok(Package { parts })
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        let n = name.trim_start_matches('/');
        self.parts.iter().find(|(p, _)| p == n).map(|(_, b)| b.as_slice())
    }

    pub fn text(&self, name: &str) -> Option<String> {
        self.get(name).map(|b| String::from_utf8_lossy(b).to_string())
    }

    pub fn xml(&self, name: &str) -> Option<crate::xml::XmlDoc> {
        self.text(name).and_then(|s| crate::xml::XmlDoc::parse(&s).ok())
    }

    /// Quan hệ (rels) của một phần: Id → (Type, Target đã chuẩn hóa thành đường dẫn trong gói).
    pub fn rels(&self, part: &str) -> Vec<(String, String, String)> {
        let (dir, file) = match part.rsplit_once('/') {
            Some((d, f)) => (d.to_string(), f.to_string()),
            None => (String::new(), part.to_string()),
        };
        let rp = if dir.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{dir}/_rels/{file}.rels")
        };
        let Some(x) = self.xml(&rp) else { return vec![] };
        x.root
            .elements()
            .filter(|e| e.name == "Relationship")
            .map(|e| {
                let target = e.attr("Target").unwrap_or_default();
                let full = if e.attr("TargetMode").as_deref() == Some("External") {
                    target.clone()
                } else {
                    resolve(&dir, &target)
                };
                (e.attr("Id").unwrap_or_default(), e.attr("Type").unwrap_or_default(), full)
            })
            .collect()
    }
}

/// Ghép đường dẫn tương đối kiểu "../media/a.png".
pub fn resolve(dir: &str, target: &str) -> String {
    if let Some(t) = target.strip_prefix('/') {
        return t.to_string();
    }
    let mut parts: Vec<&str> = if dir.is_empty() { vec![] } else { dir.split('/').collect() };
    for seg in target.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

pub fn write_zip(path: &Path, entries: &[(String, Vec<u8>)]) -> Result<()> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            zw.start_file(name.as_str(), o)?;
            zw.write_all(data)?;
        }
        zw.finish()?;
    }
    if let Some(p) = path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    std::fs::write(path, buf.into_inner()).with_context(|| format!("Không ghi được {}", path.display()))?;
    Ok(())
}

pub const XML_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n";

pub fn esc(s: &str) -> String {
    crate::xml::escape_text(s)
}

pub fn esc_attr(s: &str) -> String {
    crate::xml::escape_attr(s)
}

pub fn hex(c: [u8; 3]) -> String {
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    let s = if s.len() == 8 { &s[2..] } else { s };
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

pub fn image_ext(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "png"
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        "jpeg"
    } else if bytes.starts_with(b"GIF") {
        "gif"
    } else {
        "png"
    }
}

/// Kích thước điểm ảnh của ảnh (để giữ tỉ lệ).
pub fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}
