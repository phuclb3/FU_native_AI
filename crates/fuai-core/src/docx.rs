//! Đọc/ghi gói .docx (OOXML): giữ nguyên mọi phần, chỉ sửa các phần XML cần thiết.

use crate::xml::{Element, XmlDoc};
use anyhow::{anyhow, Context, Result};
use std::io::{Cursor, Read, Write};
use std::path::Path;

pub const NS_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const REL_HEADER: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header";
pub const CT_HEADER: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml";

pub struct DocxPackage {
    parts: Vec<(String, Vec<u8>)>,
    pub document: XmlDoc,
    pub styles: Option<XmlDoc>,
}

impl DocxPackage {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let bytes = std::fs::read(path.as_ref()).with_context(|| format!("Không đọc được tệp {}", path.as_ref().display()))?;
        Self::from_bytes(&bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
            .context("Tệp không phải .docx hợp lệ (không mở được gói ZIP). Tệp .doc cũ cần lưu lại thành .docx")?;
        let mut parts = Vec::new();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i)?;
            if f.is_dir() {
                continue;
            }
            let mut buf = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut buf)?;
            parts.push((f.name().to_string(), buf));
        }
        let doc_bytes = parts
            .iter()
            .find(|(n, _)| n == "word/document.xml")
            .map(|(_, b)| b.clone())
            .ok_or_else(|| anyhow!("Thiếu word/document.xml — không phải tài liệu Word"))?;
        let document = XmlDoc::parse(&String::from_utf8_lossy(&doc_bytes))?;
        let styles = parts
            .iter()
            .find(|(n, _)| n == "word/styles.xml")
            .map(|(_, b)| XmlDoc::parse(&String::from_utf8_lossy(b)))
            .transpose()?;
        Ok(DocxPackage { parts, document, styles })
    }

    pub fn part(&self, name: &str) -> Option<&[u8]> {
        self.parts.iter().find(|(n, _)| n == name).map(|(_, b)| b.as_slice())
    }

    pub fn set_part(&mut self, name: &str, data: Vec<u8>) {
        if let Some(p) = self.parts.iter_mut().find(|(n, _)| n == name) {
            p.1 = data;
        } else {
            self.parts.push((name.to_string(), data));
        }
    }

    pub fn xml_part(&self, name: &str) -> Result<Option<XmlDoc>> {
        self.part(name).map(|b| XmlDoc::parse(&String::from_utf8_lossy(b))).transpose()
    }

    pub fn body(&self) -> Result<&Element> {
        self.document.root.child("w:body").ok_or_else(|| anyhow!("Thiếu w:body"))
    }

    pub fn body_mut(&mut self) -> Result<&mut Element> {
        self.document.root.child_mut("w:body").ok_or_else(|| anyhow!("Thiếu w:body"))
    }

    /// Thêm quan hệ (relationship) cho document.xml, trả về Id.
    pub fn add_document_rel(&mut self, rel_type: &str, target: &str) -> Result<String> {
        let name = "word/_rels/document.xml.rels";
        let mut rels = self.xml_part(name)?.unwrap_or_else(|| XmlDoc {
            prolog: String::new(),
            root: Element::new("Relationships").with_attr("xmlns", "http://schemas.openxmlformats.org/package/2006/relationships"),
        });
        // Đã tồn tại?
        for r in rels.root.elements() {
            if r.attr("Target").as_deref() == Some(target) {
                return Ok(r.attr("Id").unwrap_or_default());
            }
        }
        let mut n = 1000;
        let ids: Vec<String> = rels.root.elements().filter_map(|e| e.attr("Id")).collect();
        let id = loop {
            let cand = format!("rIdVb{n}");
            if !ids.contains(&cand) {
                break cand;
            }
            n += 1;
        };
        rels.root.children.push(crate::xml::Node::Element(
            Element::new("Relationship")
                .with_attr("Id", &id)
                .with_attr("Type", rel_type)
                .with_attr("Target", target),
        ));
        self.set_part(name, rels.to_string().into_bytes());
        Ok(id)
    }

    pub fn add_content_override(&mut self, part_name: &str, content_type: &str) -> Result<()> {
        let name = "[Content_Types].xml";
        let mut ct = self.xml_part(name)?.ok_or_else(|| anyhow!("Thiếu [Content_Types].xml"))?;
        let exists = ct
            .root
            .elements()
            .any(|e| e.name == "Override" && e.attr("PartName").as_deref() == Some(part_name));
        if !exists {
            ct.root.children.push(crate::xml::Node::Element(
                Element::new("Override")
                    .with_attr("PartName", part_name)
                    .with_attr("ContentType", content_type),
            ));
            self.set_part(name, ct.to_string().into_bytes());
        }
        Ok(())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            // [Content_Types].xml nên đứng đầu.
            let mut order: Vec<&(String, Vec<u8>)> = self.parts.iter().collect();
            order.sort_by_key(|(n, _)| if n == "[Content_Types].xml" { 0 } else { 1 });
            for (name, data) in order {
                zw.start_file(name.as_str(), opts)?;
                if name == "word/document.xml" {
                    zw.write_all(self.document.to_string().as_bytes())?;
                } else if name == "word/styles.xml" && self.styles.is_some() {
                    zw.write_all(self.styles.as_ref().unwrap().to_string().as_bytes())?;
                } else {
                    zw.write_all(data)?;
                }
            }
            zw.finish()?;
        }
        Ok(buf.into_inner())
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let bytes = self.to_bytes()?;
        std::fs::write(path.as_ref(), bytes).with_context(|| format!("Không ghi được {}", path.as_ref().display()))
    }
}

/// Text hiển thị của một đoạn w:p (bỏ qua text bị xóa trong track changes).
pub fn paragraph_text(p: &Element) -> String {
    let mut s = String::new();
    fn walk(e: &Element, s: &mut String) {
        for c in e.elements() {
            match c.name.as_str() {
                "w:t" => s.push_str(&c.text()),
                "w:tab" => s.push('\t'),
                "w:br" | "w:cr" => s.push('\n'),
                "w:del" | "w:delText" | "w:instrText" | "w:pPr" | "w:rPr" => {}
                _ => walk(c, s),
            }
        }
    }
    walk(p, &mut s);
    s
}

/// Tạo tệp .docx mới từ danh sách đoạn văn (dùng cho OCR → Word). Mỗi phần tử là một đoạn.
pub fn create_simple_docx(paragraphs: &[String], path: &Path) -> Result<()> {
    use crate::xml::escape_text;
    let mut body = String::new();
    for p in paragraphs {
        body.push_str("<w:p>");
        for (i, line) in p.split('\n').enumerate() {
            if i > 0 {
                body.push_str("<w:r><w:br/></w:r>");
            }
            body.push_str(&format!("<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>", escape_text(line)));
        }
        body.push_str("</w:p>");
    }
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<w:document xmlns:w=\"{NS_W}\" xmlns:r=\"{NS_R}\"><w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1134\" w:right=\"850\" w:bottom=\"1134\" w:left=\"1701\" w:header=\"567\" w:footer=\"567\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<w:styles xmlns:w=\"{NS_W}\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Times New Roman\" w:hAnsi=\"Times New Roman\" w:cs=\"Times New Roman\" w:eastAsia=\"Times New Roman\"/><w:sz w:val=\"28\"/><w:szCs w:val=\"28\"/><w:lang w:val=\"vi-VN\"/></w:rPr></w:rPrDefault><w:pPrDefault/></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style></w:styles>"
    );
    let ct = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/></Types>";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>";
    let doc_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>";
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in [
            ("[Content_Types].xml", ct.to_string()),
            ("_rels/.rels", rels.to_string()),
            ("word/document.xml", document),
            ("word/styles.xml", styles),
            ("word/_rels/document.xml.rels", doc_rels.to_string()),
        ] {
            zw.start_file(name, o)?;
            zw.write_all(data.as_bytes())?;
        }
        zw.finish()?;
    }
    std::fs::write(path, buf.into_inner())?;
    Ok(())
}
