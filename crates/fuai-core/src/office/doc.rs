//! Trình soạn thảo văn bản: mô hình tài liệu đơn giản + đọc/ghi .docx.
//!
//! Giữ các định dạng thông dụng: đậm/nghiêng/gạch chân/gạch ngang, cỡ chữ, phông, màu chữ, tô nền,
//! kiểu đoạn (tiêu đề), căn lề, thụt dòng, giãn dòng, khoảng cách đoạn, danh sách, bảng, ảnh, ngắt trang.

use super::pkg::{esc, hex, image_ext, image_size, parse_hex, write_zip, Package, XML_HEAD};
use crate::xml::Element;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const FONTS: [&str; 8] = [
    "Times New Roman",
    "Arial",
    "Calibri",
    "Cambria",
    "Tahoma",
    "Verdana",
    "Segoe UI",
    "Courier New",
];

/// Định dạng ký tự (lưu cho từng ký tự để sửa chữ dễ dàng).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RunFmt {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// cỡ chữ (pt); None = theo kiểu đoạn
    pub size: Option<f32>,
    /// chỉ số trong FONTS; None = phông mặc định
    pub font: Option<u8>,
    pub color: Option<[u8; 3]>,
    pub highlight: Option<[u8; 3]>,
    pub superscript: bool,
    pub subscript: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ParaStyle {
    #[default]
    Normal,
    Title,
    H1,
    H2,
    H3,
}

impl ParaStyle {
    pub const ALL: [ParaStyle; 5] = [ParaStyle::Normal, ParaStyle::Title, ParaStyle::H1, ParaStyle::H2, ParaStyle::H3];
    pub fn label(self) -> &'static str {
        match self {
            ParaStyle::Normal => "Văn bản",
            ParaStyle::Title => "Tiêu đề lớn",
            ParaStyle::H1 => "Đề mục 1",
            ParaStyle::H2 => "Đề mục 2",
            ParaStyle::H3 => "Đề mục 3",
        }
    }
    /// (cỡ chữ so với mặc định, đậm)
    pub fn base(self, default_size: f32) -> (f32, bool) {
        match self {
            ParaStyle::Normal => (default_size, false),
            ParaStyle::Title => (default_size + 6.0, true),
            ParaStyle::H1 => (default_size + 2.0, true),
            ParaStyle::H2 => (default_size + 1.0, true),
            ParaStyle::H3 => (default_size, true),
        }
    }
    fn id(self) -> &'static str {
        match self {
            ParaStyle::Normal => "Normal",
            ParaStyle::Title => "Title",
            ParaStyle::H1 => "Heading1",
            ParaStyle::H2 => "Heading2",
            ParaStyle::H3 => "Heading3",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ListKind {
    #[default]
    None,
    Bullet,
    Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Para {
    pub text: String,
    /// một phần tử cho mỗi ký tự của `text`
    pub fmts: Vec<RunFmt>,
    pub style: ParaStyle,
    pub align: Align,
    pub list: ListKind,
    /// thụt đầu dòng (cm)
    pub first_line_cm: f32,
    /// lề trái đoạn (cm)
    pub indent_cm: f32,
    /// giãn dòng (1.0 = đơn)
    pub line_spacing: f32,
    pub space_before: f32,
    pub space_after: f32,
}

impl Default for Para {
    fn default() -> Self {
        Para {
            text: String::new(),
            fmts: vec![],
            style: ParaStyle::Normal,
            align: Align::Left,
            list: ListKind::None,
            first_line_cm: 0.0,
            indent_cm: 0.0,
            line_spacing: 1.15,
            space_before: 0.0,
            space_after: 6.0,
        }
    }
}

impl Para {
    pub fn new(text: &str) -> Self {
        let mut p = Para::default();
        p.set_text(text, RunFmt::default());
        p
    }
    pub fn with_style(mut self, s: ParaStyle) -> Self {
        self.style = s;
        if s == ParaStyle::Title {
            self.align = Align::Center;
        }
        self
    }
    pub fn set_text(&mut self, t: &str, f: RunFmt) {
        self.text = t.to_string();
        self.fmts = vec![f; t.chars().count()];
    }
    pub fn len(&self) -> usize {
        self.fmts.len()
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    /// Đồng bộ sau khi người dùng gõ: tìm phần thay đổi giữa chữ cũ và mới.
    pub fn sync_edit(&mut self, new_text: &str) {
        if new_text == self.text {
            return;
        }
        let old: Vec<char> = self.text.chars().collect();
        let new: Vec<char> = new_text.chars().collect();
        if self.fmts.len() != old.len() {
            self.fmts.resize(old.len(), RunFmt::default());
        }
        let pre = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let max_suf = old.len().min(new.len()) - pre;
        let suf = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(max_suf)
            .take_while(|(a, b)| a == b)
            .count();
        // chữ chèn vào lấy định dạng của ký tự đứng trước (hoặc sau nếu ở đầu)
        let inherit = if pre > 0 {
            self.fmts[pre - 1]
        } else {
            self.fmts.get(pre).copied().unwrap_or_default()
        };
        let inserted = new.len() - pre - suf;
        self.fmts.splice(pre..old.len() - suf, std::iter::repeat_n(inherit, inserted));
        self.text = new_text.to_string();
    }
    /// Áp dụng thay đổi định dạng cho khoảng ký tự [a, b).
    pub fn apply(&mut self, a: usize, b: usize, f: impl Fn(&mut RunFmt)) {
        let n = self.fmts.len();
        for x in &mut self.fmts[a.min(n)..b.min(n)] {
            f(x);
        }
    }
    pub fn apply_all(&mut self, f: impl Fn(&mut RunFmt)) {
        let n = self.fmts.len();
        self.apply(0, n, f);
    }
    /// Các đoạn liền nhau cùng định dạng: (chuỗi, định dạng).
    pub fn runs(&self) -> Vec<(String, RunFmt)> {
        let mut out: Vec<(String, RunFmt)> = vec![];
        for (c, f) in self.text.chars().zip(self.fmts.iter().chain(std::iter::repeat(&RunFmt::default()))) {
            match out.last_mut() {
                Some((s, lf)) if lf == f => s.push(c),
                _ => out.push((c.to_string(), *f)),
            }
        }
        out
    }
    /// Tách đoạn tại vị trí ký tự (Enter).
    pub fn split_at(&mut self, at: usize) -> Para {
        let chars: Vec<char> = self.text.chars().collect();
        let at = at.min(chars.len());
        let mut rest = self.clone();
        rest.text = chars[at..].iter().collect();
        rest.fmts = self.fmts.split_off(at.min(self.fmts.len()));
        self.text = chars[..at].iter().collect();
        if rest.style == ParaStyle::Title || matches!(rest.style, ParaStyle::H1 | ParaStyle::H2 | ParaStyle::H3) {
            rest.style = ParaStyle::Normal;
            rest.align = Align::Left;
        }
        rest
    }
    pub fn append(&mut self, other: Para) {
        self.text.push_str(&other.text);
        self.fmts.extend(other.fmts);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Table {
    pub rows: Vec<Vec<String>>,
    /// hàng đầu là tiêu đề (in đậm)
    pub header: bool,
    /// độ rộng tương đối từng cột
    pub widths: Vec<f32>,
}

impl Table {
    pub fn new(r: usize, c: usize) -> Self {
        Table {
            rows: vec![vec![String::new(); c.max(1)]; r.max(1)],
            header: true,
            widths: vec![1.0; c.max(1)],
        }
    }
    pub fn cols(&self) -> usize {
        self.rows.iter().map(|r| r.len()).max().unwrap_or(0)
    }
    pub fn normalize(&mut self) {
        let c = self.cols().max(1);
        for r in self.rows.iter_mut() {
            r.resize(c, String::new());
        }
        self.widths.resize(c, 1.0);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Image {
    pub bytes: Vec<u8>,
    pub width_cm: f32,
    pub height_cm: f32,
    pub align: Align,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Block {
    Para(Para),
    Table(Table),
    Image(Image),
    PageBreak,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageSetup {
    pub width_cm: f32,
    pub height_cm: f32,
    pub top_cm: f32,
    pub bottom_cm: f32,
    pub left_cm: f32,
    pub right_cm: f32,
}

impl Default for PageSetup {
    fn default() -> Self {
        // A4, lề theo NĐ30
        PageSetup {
            width_cm: 21.0,
            height_cm: 29.7,
            top_cm: 2.0,
            bottom_cm: 2.0,
            left_cm: 3.0,
            right_cm: 2.0,
        }
    }
}

impl PageSetup {
    pub fn landscape(&self) -> bool {
        self.width_cm > self.height_cm
    }
    pub fn rotate(&mut self) {
        std::mem::swap(&mut self.width_cm, &mut self.height_cm);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub blocks: Vec<Block>,
    pub page: PageSetup,
    pub font: String,
    pub size: f32,
}

impl Default for Document {
    fn default() -> Self {
        Document {
            blocks: vec![Block::Para(Para::default())],
            page: PageSetup::default(),
            font: "Times New Roman".into(),
            size: 14.0,
        }
    }
}

const CM: f32 = 567.0; // twips / cm

impl Document {
    pub fn plain_text(&self) -> String {
        let mut s = String::new();
        for b in &self.blocks {
            match b {
                Block::Para(p) => {
                    s.push_str(&p.text);
                    s.push('\n');
                }
                Block::Table(t) => {
                    for r in &t.rows {
                        s.push_str(&r.join("\t"));
                        s.push('\n');
                    }
                }
                _ => {}
            }
        }
        s
    }

    pub fn word_count(&self) -> usize {
        self.plain_text().split_whitespace().count()
    }

    // -------------------------------------------------------------- đọc .docx

    pub fn open(path: &Path) -> Result<Self> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "txt" || ext == "md" {
            let s = std::fs::read_to_string(path)?;
            let mut d = Document {
                blocks: vec![],
                ..Default::default()
            };
            for l in s.lines() {
                d.blocks.push(Block::Para(Para::new(l)));
            }
            if d.blocks.is_empty() {
                d.blocks.push(Block::Para(Para::default()));
            }
            return Ok(d);
        }
        let path = if matches!(ext.as_str(), "doc" | "rtf" | "odt") {
            crate::convert::ensure_docx(path)?
        } else {
            path.to_path_buf()
        };
        Self::from_bytes(&std::fs::read(&path)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let pkg = Package::from_bytes(bytes)?;
        let doc = pkg.xml("word/document.xml").ok_or_else(|| anyhow!("Không phải tài liệu Word"))?;
        let body = doc.root.child("w:body").ok_or_else(|| anyhow!("Tài liệu rỗng"))?;
        let rels = pkg.rels("word/document.xml");
        let mut d = Document {
            blocks: vec![],
            ..Default::default()
        };
        // phông, cỡ mặc định + bảng kiểu
        let mut style_names: Vec<(String, String, Option<f32>, bool)> = vec![];
        if let Some(st) = pkg.xml("word/styles.xml") {
            if let Some(rpr) = st
                .root
                .child("w:docDefaults")
                .and_then(|x| x.child("w:rPrDefault"))
                .and_then(|x| x.child("w:rPr"))
            {
                if let Some(sz) = rpr.child("w:sz").and_then(|s| s.attr("w:val")).and_then(|v| v.parse::<f32>().ok()) {
                    d.size = sz / 2.0;
                }
                if let Some(f) = rpr.child("w:rFonts").and_then(|f| f.attr("w:ascii")) {
                    d.font = f;
                }
            }
            for s in st.root.elements().filter(|e| e.name == "w:style") {
                let id = s.attr("w:styleId").unwrap_or_default();
                let name = s.child("w:name").and_then(|n| n.attr("w:val")).unwrap_or_default().to_lowercase();
                let sz = s
                    .child("w:rPr")
                    .and_then(|r| r.child("w:sz"))
                    .and_then(|x| x.attr("w:val"))
                    .and_then(|v| v.parse::<f32>().ok())
                    .map(|v| v / 2.0);
                let b = s.child("w:rPr").map(|r| on(r, "w:b")).unwrap_or(false);
                if s.attr("w:default").as_deref() == Some("1") && s.attr("w:type").as_deref() == Some("paragraph") {
                    if let Some(z) = sz {
                        d.size = z;
                    }
                }
                style_names.push((id, name, sz, b));
            }
        }
        let style_of = |id: &str| -> ParaStyle {
            let name = style_names
                .iter()
                .find(|s| s.0 == id)
                .map(|s| s.1.clone())
                .unwrap_or_else(|| id.to_lowercase());
            let n = name.replace(' ', "");
            if n == "title" || n.contains("tiêuđề") && !n.contains("1") {
                ParaStyle::Title
            } else if n.contains("heading1") || n.ends_with("1") && n.contains("heading") {
                ParaStyle::H1
            } else if n.contains("heading2") {
                ParaStyle::H2
            } else if n.contains("heading3") || n.contains("heading4") {
                ParaStyle::H3
            } else {
                ParaStyle::Normal
            }
        };
        let numbering = pkg.xml("word/numbering.xml");
        let is_bullet = |num_id: &str| -> bool {
            let Some(n) = &numbering else { return true };
            let abs = n
                .root
                .elements()
                .find(|e| e.name == "w:num" && e.attr("w:numId").as_deref() == Some(num_id))
                .and_then(|e| e.child("w:abstractNumId"))
                .and_then(|a| a.attr("w:val"));
            let Some(abs) = abs else { return true };
            n.root
                .elements()
                .find(|e| e.name == "w:abstractNum" && e.attr("w:abstractNumId").as_deref() == Some(abs.as_str()))
                .and_then(|a| a.elements().find(|l| l.name == "w:lvl"))
                .and_then(|l| l.child("w:numFmt"))
                .and_then(|f| f.attr("w:val"))
                .map(|v| v == "bullet")
                .unwrap_or(true)
        };
        let ctx = ReadCtx {
            pkg: &pkg,
            rels: &rels,
            style_of: &style_of,
            is_bullet: &is_bullet,
        };
        for e in body.elements() {
            match e.name.as_str() {
                "w:p" => read_para(&ctx, e, &mut d.blocks),
                "w:tbl" => d.blocks.push(Block::Table(read_table(e))),
                "w:sdt" => {
                    if let Some(c) = e.child("w:sdtContent") {
                        for x in c.elements() {
                            match x.name.as_str() {
                                "w:p" => read_para(&ctx, x, &mut d.blocks),
                                "w:tbl" => d.blocks.push(Block::Table(read_table(x))),
                                _ => {}
                            }
                        }
                    }
                }
                "w:sectPr" => {
                    if let Some(sz) = e.child("w:pgSz") {
                        let w = sz.attr("w:w").and_then(|v| v.parse::<f32>().ok()).unwrap_or(11906.0);
                        let h = sz.attr("w:h").and_then(|v| v.parse::<f32>().ok()).unwrap_or(16838.0);
                        d.page.width_cm = w / CM;
                        d.page.height_cm = h / CM;
                    }
                    if let Some(m) = e.child("w:pgMar") {
                        let g = |k: &str, def: f32| m.attr(k).and_then(|v| v.parse::<f32>().ok()).map(|v| v / CM).unwrap_or(def);
                        d.page.top_cm = g("w:top", 2.0);
                        d.page.bottom_cm = g("w:bottom", 2.0);
                        d.page.left_cm = g("w:left", 3.0);
                        d.page.right_cm = g("w:right", 2.0);
                    }
                }
                _ => {}
            }
        }
        if d.blocks.is_empty() {
            d.blocks.push(Block::Para(Para::default()));
        }
        // chuẩn hóa cỡ chữ trùng cỡ mặc định của kiểu → None
        let base = d.size;
        for b in d.blocks.iter_mut() {
            if let Block::Para(p) = b {
                let (s, _) = p.style.base(base);
                for f in p.fmts.iter_mut() {
                    if f.size.map(|z| (z - s).abs() < 0.01).unwrap_or(false) {
                        f.size = None;
                    }
                }
            }
        }
        Ok(d)
    }

    // -------------------------------------------------------------- ghi .docx

    pub fn save(&self, path: &Path) -> Result<()> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "txt" {
            std::fs::write(path, self.plain_text())?;
            return Ok(());
        }
        if ext == "pdf" {
            let tmp = std::env::temp_dir().join(format!("fuai-doc-{}.docx", std::process::id()));
            self.save(&tmp)?;
            crate::convert::docx_to_pdf(&tmp, path)?;
            let _ = std::fs::remove_file(&tmp);
            return Ok(());
        }
        write_zip(path, &self.to_entries())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let tmp = std::env::temp_dir().join(format!("fuai-doc-b-{}-{}.docx", std::process::id(), crate::workflow::new_id()));
        write_zip(&tmp, &self.to_entries())?;
        let b = std::fs::read(&tmp)?;
        let _ = std::fs::remove_file(&tmp);
        Ok(b)
    }

    fn to_entries(&self) -> Vec<(String, Vec<u8>)> {
        let mut body = String::new();
        let mut media: Vec<(String, Vec<u8>)> = vec![];
        let mut rels = String::from(
            "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>\
<Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings\" Target=\"settings.xml\"/>",
        );
        let text_w = (self.page.width_cm - self.page.left_cm - self.page.right_cm).max(2.0);
        let mut img_id = 0;
        for b in &self.blocks {
            match b {
                Block::Para(p) => body.push_str(&para_xml(p, self.size, false)),
                Block::PageBreak => body.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>"),
                Block::Table(t) => body.push_str(&table_xml(t, text_w)),
                Block::Image(im) => {
                    img_id += 1;
                    let ext = image_ext(&im.bytes);
                    let name = format!("image{img_id}.{ext}");
                    let rid = format!("rIdImg{img_id}");
                    rels.push_str(&format!(
                        "<Relationship Id=\"{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/{name}\"/>"
                    ));
                    media.push((format!("word/media/{name}"), im.bytes.clone()));
                    let cx = (im.width_cm * 360000.0) as i64;
                    let cy = (im.height_cm * 360000.0) as i64;
                    body.push_str(&format!(
                        "<w:p><w:pPr><w:jc w:val=\"{}\"/></w:pPr><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{img_id}\" name=\"Ảnh {img_id}\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{img_id}\" name=\"{name}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>",
                        jc(im.align)
                    ));
                }
            }
        }
        let pg = &self.page;
        let t = |cm: f32| (cm * CM).round() as i64;
        body.push_str(&format!(
            "<w:sectPr><w:pgSz w:w=\"{}\" w:h=\"{}\"{}/><w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"567\" w:footer=\"567\" w:gutter=\"0\"/></w:sectPr>",
            t(pg.width_cm),
            t(pg.height_cm),
            if pg.landscape() { " w:orient=\"landscape\"" } else { "" },
            t(pg.top_cm),
            t(pg.right_cm),
            t(pg.bottom_cm),
            t(pg.left_cm)
        ));
        let document = format!(
            "{XML_HEAD}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><w:body>{body}</w:body></w:document>"
        );
        let sz2 = (self.size * 2.0).round() as i64;
        let font = esc(&self.font);
        let heading = |id: &str, name: &str, lvl: Option<u8>, size: f32, center: bool| {
            format!(
                "<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before=\"240\" w:after=\"120\"/>{}{}</w:pPr><w:rPr><w:b/><w:bCs/><w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/></w:rPr></w:style>",
                if center { "<w:jc w:val=\"center\"/>" } else { "" },
                lvl.map(|l| format!("<w:outlineLvl w:val=\"{l}\"/>")).unwrap_or_default(),
                (size * 2.0).round() as i64,
                (size * 2.0).round() as i64
            )
        };
        let styles = format!(
            "{XML_HEAD}<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\" w:cs=\"{font}\" w:eastAsia=\"{font}\"/><w:sz w:val=\"{sz2}\"/><w:szCs w:val=\"{sz2}\"/><w:lang w:val=\"vi-VN\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"120\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>\
<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>{}{}{}{}\
<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:ind w:left=\"720\"/></w:pPr></w:style>\
<w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/><w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style></w:styles>",
            heading("Title", "Title", None, self.size + 6.0, true),
            heading("Heading1", "heading 1", Some(0), self.size + 2.0, false),
            heading("Heading2", "heading 2", Some(1), self.size + 1.0, false),
            heading("Heading3", "heading 3", Some(2), self.size, false),
        );
        let numbering = format!(
            "{XML_HEAD}<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"singleLevel\"/><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"•\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>\
<w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"singleLevel\"/><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>\
<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num><w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/></w:num></w:numbering>"
        );
        let settings = format!("{XML_HEAD}<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:defaultTabStop w:val=\"720\"/><w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat></w:settings>");
        let ct = format!(
            "{XML_HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/><Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/><Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/></Types>"
        );
        let mut entries = vec![
            ("[Content_Types].xml".to_string(), ct.into_bytes()),
            ("_rels/.rels".into(), root_rels("word/document.xml").into_bytes()),
            ("word/document.xml".into(), document.into_bytes()),
            ("word/styles.xml".into(), styles.into_bytes()),
            ("word/numbering.xml".into(), numbering.into_bytes()),
            ("word/settings.xml".into(), settings.into_bytes()),
            (
                "word/_rels/document.xml.rels".into(),
                format!("{XML_HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}</Relationships>").into_bytes(),
            ),
            ("docProps/core.xml".into(), core_props().into_bytes()),
            ("docProps/app.xml".into(), app_props().into_bytes()),
        ];
        entries.extend(media);
        entries
    }
}

pub fn root_rels(main: &str) -> String {
    let ty = if main.starts_with("word") {
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument"
    } else {
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument"
    };
    format!(
        "{XML_HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{ty}\" Target=\"{main}\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/><Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/></Relationships>"
    )
}

pub fn core_props() -> String {
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    format!(
        "{XML_HEAD}<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:creator>FU Native AI</dc:creator><dcterms:created xsi:type=\"dcterms:W3CDTF\">{now}</dcterms:created><dcterms:modified xsi:type=\"dcterms:W3CDTF\">{now}</dcterms:modified></cp:coreProperties>"
    )
}

pub fn app_props() -> String {
    format!("{XML_HEAD}<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>FU Native AI</Application></Properties>")
}

fn jc(a: Align) -> &'static str {
    match a {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
        Align::Justify => "both",
    }
}

fn run_xml(text: &str, f: &RunFmt, force_bold: bool) -> String {
    let mut rpr = String::new();
    if let Some(i) = f.font {
        let n = esc(FONTS[(i as usize).min(FONTS.len() - 1)]);
        rpr.push_str(&format!(
            "<w:rFonts w:ascii=\"{n}\" w:hAnsi=\"{n}\" w:cs=\"{n}\" w:eastAsia=\"{n}\"/>"
        ));
    }
    if f.bold || force_bold {
        rpr.push_str("<w:b/><w:bCs/>");
    }
    if f.italic {
        rpr.push_str("<w:i/><w:iCs/>");
    }
    if f.strike {
        rpr.push_str("<w:strike/>");
    }
    if let Some(c) = f.color {
        rpr.push_str(&format!("<w:color w:val=\"{}\"/>", hex(c)));
    }
    if let Some(s) = f.size {
        let v = (s * 2.0).round() as i64;
        rpr.push_str(&format!("<w:sz w:val=\"{v}\"/><w:szCs w:val=\"{v}\"/>"));
    }
    if let Some(h) = f.highlight {
        rpr.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(h)));
    }
    if f.underline {
        rpr.push_str("<w:u w:val=\"single\"/>");
    }
    if f.superscript {
        rpr.push_str("<w:vertAlign w:val=\"superscript\"/>");
    } else if f.subscript {
        rpr.push_str("<w:vertAlign w:val=\"subscript\"/>");
    }
    let rpr = if rpr.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{rpr}</w:rPr>")
    };
    let mut out = String::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push_str(&format!("<w:r>{rpr}<w:br/></w:r>"));
        }
        for (j, part) in line.split('\t').enumerate() {
            if j > 0 {
                out.push_str(&format!("<w:r>{rpr}<w:tab/></w:r>"));
            }
            if !part.is_empty() {
                out.push_str(&format!("<w:r>{rpr}<w:t xml:space=\"preserve\">{}</w:t></w:r>", esc(part)));
            }
        }
    }
    out
}

pub fn para_xml(p: &Para, _default: f32, force_bold: bool) -> String {
    let mut ppr = String::new();
    if p.style != ParaStyle::Normal {
        ppr.push_str(&format!("<w:pStyle w:val=\"{}\"/>", p.style.id()));
    } else if p.list != ListKind::None {
        ppr.push_str("<w:pStyle w:val=\"ListParagraph\"/>");
    }
    if p.list != ListKind::None {
        ppr.push_str(&format!(
            "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{}\"/></w:numPr>",
            if p.list == ListKind::Bullet { 1 } else { 2 }
        ));
    }
    let line = (p.line_spacing * 240.0).round() as i64;
    ppr.push_str(&format!(
        "<w:spacing w:before=\"{}\" w:after=\"{}\" w:line=\"{line}\" w:lineRule=\"auto\"/>",
        (p.space_before * 20.0).round() as i64,
        (p.space_after * 20.0).round() as i64
    ));
    if p.list == ListKind::None && (p.first_line_cm.abs() > 0.01 || p.indent_cm > 0.01) {
        let fl = (p.first_line_cm * CM).round() as i64;
        let l = (p.indent_cm * CM).round() as i64;
        if fl >= 0 {
            ppr.push_str(&format!("<w:ind w:left=\"{l}\" w:firstLine=\"{fl}\"/>"));
        } else {
            ppr.push_str(&format!("<w:ind w:left=\"{l}\" w:hanging=\"{}\"/>", -fl));
        }
    } else if p.list != ListKind::None && p.indent_cm > 0.01 {
        ppr.push_str(&format!(
            "<w:ind w:left=\"{}\" w:hanging=\"360\"/>",
            720 + (p.indent_cm * CM).round() as i64
        ));
    }
    if p.align != Align::Left {
        ppr.push_str(&format!("<w:jc w:val=\"{}\"/>", jc(p.align)));
    }
    let mut runs = String::new();
    for (t, f) in p.runs() {
        runs.push_str(&run_xml(&t, &f, force_bold));
    }
    format!("<w:p><w:pPr>{ppr}</w:pPr>{runs}</w:p>")
}

fn table_xml(t: &Table, text_w_cm: f32) -> String {
    let cols = t.cols().max(1);
    let total: f32 = t.widths.iter().take(cols).sum::<f32>().max(0.01);
    let widths: Vec<i64> = (0..cols)
        .map(|i| (t.widths.get(i).copied().unwrap_or(1.0) / total * text_w_cm * CM) as i64)
        .collect();
    let mut s = String::from("<w:tbl><w:tblPr><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblBorders>");
    for b in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        s.push_str(&format!("<w:{b} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"000000\"/>"));
    }
    s.push_str("</w:tblBorders><w:tblLayout w:type=\"fixed\"/></w:tblPr><w:tblGrid>");
    for w in &widths {
        s.push_str(&format!("<w:gridCol w:w=\"{w}\"/>"));
    }
    s.push_str("</w:tblGrid>");
    for (ri, r) in t.rows.iter().enumerate() {
        s.push_str("<w:tr>");
        if ri == 0 && t.header {
            s.push_str("<w:trPr><w:tblHeader/></w:trPr>");
        }
        for (ci, w) in widths.iter().enumerate() {
            let text = r.get(ci).cloned().unwrap_or_default();
            let mut p = Para::new(&text);
            p.space_after = 0.0;
            p.line_spacing = 1.0;
            if ri == 0 && t.header {
                p.align = Align::Center;
            }
            s.push_str(&format!(
                "<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/>{}</w:tcPr>{}</w:tc>",
                if ri == 0 && t.header {
                    "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"E8EEF7\"/>"
                } else {
                    ""
                },
                para_xml(&p, 0.0, ri == 0 && t.header)
            ));
        }
        s.push_str("</w:tr>");
    }
    s.push_str("</w:tbl><w:p><w:pPr><w:spacing w:after=\"0\"/></w:pPr></w:p>");
    s
}

// ------------------------------------------------------------------ đọc chi tiết

struct ReadCtx<'a> {
    pkg: &'a Package,
    rels: &'a [(String, String, String)],
    style_of: &'a dyn Fn(&str) -> ParaStyle,
    is_bullet: &'a dyn Fn(&str) -> bool,
}

fn on(rpr: &Element, tag: &str) -> bool {
    match rpr.child(tag) {
        Some(e) => !matches!(e.attr("w:val").as_deref(), Some("0") | Some("false") | Some("none")),
        None => false,
    }
}

fn read_rpr(rpr: Option<&Element>, base: RunFmt) -> RunFmt {
    let mut f = base;
    let Some(r) = rpr else { return f };
    if r.child("w:b").is_some() {
        f.bold = on(r, "w:b");
    }
    if r.child("w:i").is_some() {
        f.italic = on(r, "w:i");
    }
    if r.child("w:u").is_some() {
        f.underline = on(r, "w:u");
    }
    if r.child("w:strike").is_some() {
        f.strike = on(r, "w:strike");
    }
    if let Some(v) = r.child("w:sz").and_then(|s| s.attr("w:val")).and_then(|v| v.parse::<f32>().ok()) {
        f.size = Some(v / 2.0);
    }
    if let Some(c) = r.child("w:color").and_then(|c| c.attr("w:val")).and_then(|v| parse_hex(&v)) {
        f.color = if c == [0, 0, 0] { None } else { Some(c) };
    }
    if let Some(h) = r.child("w:highlight").and_then(|c| c.attr("w:val")) {
        f.highlight = match h.as_str() {
            "yellow" => Some([255, 255, 0]),
            "green" => Some([0, 255, 0]),
            "cyan" => Some([0, 255, 255]),
            "magenta" => Some([255, 0, 255]),
            "red" => Some([255, 0, 0]),
            "lightGray" => Some([211, 211, 211]),
            _ => None,
        };
    }
    if let Some(s) = r.child("w:shd").and_then(|c| c.attr("w:fill")).and_then(|v| parse_hex(&v)) {
        if s != [255, 255, 255] {
            f.highlight = Some(s);
        }
    }
    if let Some(name) = r.child("w:rFonts").and_then(|x| x.attr("w:ascii").or_else(|| x.attr("w:hAnsi"))) {
        f.font = FONTS.iter().position(|n| n.eq_ignore_ascii_case(&name)).map(|i| i as u8);
    }
    match r.child("w:vertAlign").and_then(|v| v.attr("w:val")).as_deref() {
        Some("superscript") => f.superscript = true,
        Some("subscript") => f.subscript = true,
        _ => {}
    }
    f
}

fn read_para(cx: &ReadCtx, p: &Element, out: &mut Vec<Block>) {
    let mut para = Para {
        line_spacing: 1.15,
        space_after: 6.0,
        ..Default::default()
    };
    let ppr = p.child("w:pPr");
    let base = RunFmt::default();
    if let Some(ppr) = ppr {
        if let Some(s) = ppr.child("w:pStyle").and_then(|s| s.attr("w:val")) {
            para.style = (cx.style_of)(&s);
        }
        match ppr.child("w:jc").and_then(|j| j.attr("w:val")).as_deref() {
            Some("center") => para.align = Align::Center,
            Some("right") | Some("end") => para.align = Align::Right,
            Some("both") | Some("distribute") => para.align = Align::Justify,
            _ => {}
        }
        if let Some(n) = ppr.child("w:numPr").and_then(|n| n.child("w:numId")).and_then(|i| i.attr("w:val")) {
            if n != "0" {
                para.list = if (cx.is_bullet)(&n) { ListKind::Bullet } else { ListKind::Number };
            }
        }
        if let Some(ind) = ppr.child("w:ind") {
            let g = |k: &str| ind.attr(k).and_then(|v| v.parse::<f32>().ok());
            if let Some(fl) = g("w:firstLine") {
                para.first_line_cm = fl / CM;
            }
            if let Some(h) = g("w:hanging") {
                para.first_line_cm = -h / CM;
            }
            if let Some(l) = g("w:left").or_else(|| g("w:start")) {
                para.indent_cm = if para.list != ListKind::None {
                    ((l - 720.0) / CM).max(0.0)
                } else {
                    l / CM
                };
            }
        }
        if let Some(sp) = ppr.child("w:spacing") {
            let g = |k: &str| sp.attr(k).and_then(|v| v.parse::<f32>().ok());
            if let Some(b) = g("w:before") {
                para.space_before = b / 20.0;
            }
            if let Some(a) = g("w:after") {
                para.space_after = a / 20.0;
            }
            if let Some(l) = g("w:line") {
                let rule = sp.attr("w:lineRule").unwrap_or_else(|| "auto".into());
                if rule == "auto" {
                    para.line_spacing = (l / 240.0).clamp(0.5, 4.0);
                }
            }
        }
        if ppr.child("w:pageBreakBefore").is_some() {
            out.push(Block::PageBreak);
        }
        // rPr trong pPr chỉ là định dạng dấu đoạn — không áp vào chữ
    }
    let mut images = vec![];
    let mut page_break_after = false;
    fn walk(cx: &ReadCtx, e: &Element, para: &mut Para, base: RunFmt, images: &mut Vec<Image>, pb: &mut bool, align: Align) {
        for c in e.elements() {
            match c.name.as_str() {
                "w:r" => {
                    let f = read_rpr(c.child("w:rPr"), base);
                    let caps = c.child("w:rPr").map(|r| on(r, "w:caps") || on(r, "w:smallCaps")).unwrap_or(false);
                    for x in c.elements() {
                        match x.name.as_str() {
                            "w:t" => {
                                let t = if caps { x.text().to_uppercase() } else { x.text() };
                                para.text.push_str(&t);
                                para.fmts.extend(std::iter::repeat_n(f, t.chars().count()));
                            }
                            "w:tab" | "w:ptab" => {
                                para.text.push('\t');
                                para.fmts.push(f);
                            }
                            "w:br" | "w:cr" => {
                                if x.attr("w:type").as_deref() == Some("page") {
                                    *pb = true;
                                } else {
                                    para.text.push('\n');
                                    para.fmts.push(f);
                                }
                            }
                            "w:noBreakHyphen" => {
                                para.text.push('-');
                                para.fmts.push(f);
                            }
                            "w:sym" => {
                                para.text.push('•');
                                para.fmts.push(f);
                            }
                            "w:drawing" | "w:pict" | "mc:AlternateContent" => {
                                if let Some(im) = read_image(cx, x, align) {
                                    images.push(im);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "w:hyperlink" | "w:smartTag" | "w:ins" | "w:fldSimple" | "w:customXml" | "w:sdt" | "w:sdtContent" => {
                    walk(cx, c, para, base, images, pb, align)
                }
                _ => {}
            }
        }
    }
    let align = para.align;
    walk(cx, p, &mut para, base, &mut images, &mut page_break_after, align);
    // bỏ ký tự xuống dòng thừa ở cuối đoạn
    while para.text.ends_with('\n') {
        para.text.pop();
        para.fmts.pop();
    }
    let only_image = para.text.trim().is_empty() && !images.is_empty();
    if !only_image {
        out.push(Block::Para(para));
    }
    for im in images {
        out.push(Block::Image(im));
    }
    if page_break_after {
        out.push(Block::PageBreak);
    }
}

fn read_image(cx: &ReadCtx, e: &Element, align: Align) -> Option<Image> {
    let mut blips = vec![];
    e.find_all("a:blip", &mut blips);
    let rid = blips.first()?.attr("r:embed")?;
    let target = cx.rels.iter().find(|r| r.0 == rid)?.2.clone();
    let bytes = cx.pkg.get(&target)?.to_vec();
    let mut ext = vec![];
    e.find_all("wp:extent", &mut ext);
    let (w, h) = ext
        .first()
        .and_then(|x| {
            Some((
                x.attr("cx")?.parse::<f32>().ok()? / 360000.0,
                x.attr("cy")?.parse::<f32>().ok()? / 360000.0,
            ))
        })
        .unwrap_or_else(|| {
            let (pw, ph) = image_size(&bytes).unwrap_or((400, 300));
            (10.0, 10.0 * ph as f32 / pw.max(1) as f32)
        });
    Some(Image {
        bytes,
        width_cm: w,
        height_cm: h,
        align,
    })
}

fn read_table(t: &Element) -> Table {
    let mut rows = vec![];
    for tr in t.elements().filter(|e| e.name == "w:tr") {
        let mut row = vec![];
        for tc in tr.elements().filter(|e| e.name == "w:tc") {
            let mut texts = vec![];
            for p in tc.elements().filter(|e| e.name == "w:p") {
                texts.push(crate::docx::paragraph_text(p));
            }
            let span = tc
                .child("w:tcPr")
                .and_then(|p| p.child("w:gridSpan"))
                .and_then(|g| g.attr("w:val"))
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1);
            row.push(texts.join("\n"));
            for _ in 1..span {
                row.push(String::new());
            }
        }
        rows.push(row);
    }
    let mut widths: Vec<f32> = t
        .child("w:tblGrid")
        .map(|g| {
            g.elements()
                .filter(|e| e.name == "w:gridCol")
                .filter_map(|c| c.attr("w:w").and_then(|v| v.parse().ok()))
                .collect()
        })
        .unwrap_or_default();
    if widths.iter().all(|w| *w <= 0.0) {
        widths.clear();
    }
    let mut tb = Table {
        rows,
        header: false,
        widths,
    };
    if tb.rows.is_empty() {
        tb.rows.push(vec![String::new()]);
    }
    tb.normalize();
    tb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_keeps_formatting() {
        let mut p = Para::new("Xin chào");
        p.apply(0, 3, |f| f.bold = true);
        p.sync_edit("Xin chào bạn");
        assert_eq!(p.len(), "Xin chào bạn".chars().count());
        assert!(p.fmts[0].bold && !p.fmts[5].bold);
        p.sync_edit("XYin chào bạn");
        assert!(p.fmts[1].bold, "chữ chèn giữa vùng đậm cũng đậm");
        let r = p.split_at(4);
        assert_eq!(p.text, "XYin");
        assert_eq!(r.text, " chào bạn");
    }

    #[test]
    fn docx_roundtrip() {
        let mut d = Document {
            blocks: vec![],
            ..Default::default()
        };
        d.blocks
            .push(Block::Para(Para::new("BÁO CÁO TỔNG KẾT").with_style(ParaStyle::Title)));
        let mut p = Para::new("Nội dung có chữ đậm và nghiêng.");
        p.apply(13, 20, |f| f.bold = true);
        p.apply(24, 31, |f| {
            f.italic = true;
            f.color = Some([200, 0, 0]);
        });
        p.align = Align::Justify;
        p.first_line_cm = 1.0;
        d.blocks.push(Block::Para(p.clone()));
        let mut l = Para::new("Mục một");
        l.list = ListKind::Bullet;
        d.blocks.push(Block::Para(l));
        let mut t = Table::new(2, 3);
        t.rows[0] = vec!["STT".into(), "Họ tên".into(), "Điểm".into()];
        t.rows[1] = vec!["1".into(), "An".into(), "9".into()];
        d.blocks.push(Block::Table(t));
        d.blocks.push(Block::PageBreak);
        d.blocks.push(Block::Para(Para::new("Trang 2")));
        let b = d.to_bytes().unwrap();
        let d2 = Document::from_bytes(&b).unwrap();
        let paras: Vec<&Para> = d2
            .blocks
            .iter()
            .filter_map(|b| if let Block::Para(p) = b { Some(p) } else { None })
            .collect();
        assert_eq!(paras[0].style, ParaStyle::Title);
        assert_eq!(paras[1].text, p.text);
        assert!(paras[1].fmts[14].bold && !paras[1].fmts[2].bold);
        assert!(paras[1].fmts[25].italic && paras[1].fmts[25].color == Some([200, 0, 0]));
        assert_eq!(paras[1].align, Align::Justify);
        assert!((paras[1].first_line_cm - 1.0).abs() < 0.01);
        assert_eq!(paras[2].list, ListKind::Bullet);
        assert!(d2.blocks.iter().any(|b| matches!(b, Block::Table(t) if t.rows[1][1] == "An")));
        assert!(d2.blocks.iter().any(|b| matches!(b, Block::PageBreak)));
    }
}
