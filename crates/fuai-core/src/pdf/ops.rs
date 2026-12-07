//! Các thao tác PDF: gộp, tách, trích, xóa, xoay, sắp xếp, chèn trang trắng, đóng dấu chữ,
//! đánh số trang, chèn ảnh (chữ ký/con dấu), che vùng, ảnh → PDF, nén, metadata, mật khẩu.

use super::font::UniFont;
use anyhow::{anyhow, bail, Context, Result};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream, StringFormat};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- tiện ích chung

/// Mở PDF (tự giải mã nếu có mật khẩu).
pub fn open(path: &Path, password: Option<&str>) -> Result<Document> {
    let mut doc = Document::load(path).with_context(|| format!("Không mở được PDF: {}", path.display()))?;
    if doc.is_encrypted() {
        let pw = password.unwrap_or("");
        doc.decrypt(pw)
            .map_err(|_| anyhow!("PDF có mật khẩu — hãy nhập đúng mật khẩu để mở: {}", path.display()))?;
    }
    Ok(doc)
}

pub fn save(doc: &mut Document, path: &Path) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).ok();
    }
    doc.save(path).with_context(|| format!("Không ghi được {}", path.display()))?;
    Ok(())
}

/// Phân tích chuỗi chọn trang: "1-3,5,8-", "all", "odd", "even", "last", "2-last".
pub fn parse_ranges(spec: &str, total: u32) -> Result<Vec<u32>> {
    let spec = spec.trim().to_lowercase();
    if spec.is_empty() || spec == "all" || spec == "tất cả" {
        return Ok((1..=total).collect());
    }
    if spec == "odd" || spec == "lẻ" {
        return Ok((1..=total).filter(|p| p % 2 == 1).collect());
    }
    if spec == "even" || spec == "chẵn" {
        return Ok((1..=total).filter(|p| p % 2 == 0).collect());
    }
    let num = |s: &str| -> Result<u32> {
        let s = s.trim();
        if s == "last" || s == "cuối" || s == "end" {
            return Ok(total);
        }
        s.parse::<u32>().map_err(|_| anyhow!("Số trang không hợp lệ: \"{s}\""))
    };
    let mut out = vec![];
    for part in spec.split([',', ';', ' ']).filter(|s| !s.trim().is_empty()) {
        if let Some((a, b)) = part.split_once('-') {
            let a = if a.trim().is_empty() { 1 } else { num(a)? };
            let b = if b.trim().is_empty() { total } else { num(b)? };
            if a <= b {
                out.extend(a..=b);
            } else {
                out.extend((b..=a).rev());
            }
        } else {
            out.push(num(part)?);
        }
    }
    for p in &out {
        if *p == 0 || *p > total {
            bail!("Trang {p} nằm ngoài phạm vi 1–{total}");
        }
    }
    Ok(out)
}

fn inherited(doc: &Document, page: ObjectId, key: &[u8]) -> Option<Object> {
    let mut cur = doc.get_dictionary(page).ok()?;
    for _ in 0..32 {
        if let Ok(v) = cur.get(key) {
            return Some(v.clone());
        }
        let parent = cur.get(b"Parent").ok()?.as_reference().ok()?;
        cur = doc.get_dictionary(parent).ok()?;
    }
    None
}

/// Chép các thuộc tính kế thừa (Resources, MediaBox, CropBox, Rotate) xuống từng trang.
pub fn flatten_inherited(doc: &mut Document) {
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    for pid in pages {
        let mut add = vec![];
        for key in [&b"Resources"[..], b"MediaBox", b"CropBox", b"Rotate"] {
            let has = doc.get_dictionary(pid).map(|d| d.has(key)).unwrap_or(true);
            if !has {
                if let Some(v) = inherited(doc, pid, key) {
                    add.push((key.to_vec(), v));
                }
            }
        }
        if let Ok(d) = doc.get_dictionary_mut(pid) {
            if !d.has(b"Resources") && !add.iter().any(|(k, _)| k == b"Resources") {
                d.set("Resources", dictionary! {});
            }
            if !d.has(b"MediaBox") && !add.iter().any(|(k, _)| k == b"MediaBox") {
                d.set("MediaBox", vec![0.into(), 0.into(), 595.into(), 842.into()]);
            }
            for (k, v) in add {
                d.set(k, v);
            }
        }
    }
}

fn num_of(o: &Object) -> f32 {
    match o {
        Object::Integer(i) => *i as f32,
        Object::Real(r) => *r,
        _ => 0.0,
    }
}

/// Hộp hiển thị của trang [x0,y0,x1,y1] (CropBox nếu có, không thì MediaBox).
pub fn page_box(doc: &Document, pid: ObjectId) -> [f32; 4] {
    let get = |k: &[u8]| -> Option<[f32; 4]> {
        let o = inherited(doc, pid, k)?;
        let arr = match &o {
            Object::Reference(r) => doc.get_object(*r).ok()?.as_array().ok()?.clone(),
            Object::Array(a) => a.clone(),
            _ => return None,
        };
        if arr.len() != 4 {
            return None;
        }
        let v: Vec<f32> = arr.iter().map(num_of).collect();
        Some([v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
    };
    get(b"CropBox").or_else(|| get(b"MediaBox")).unwrap_or([0.0, 0.0, 595.0, 842.0])
}

pub fn page_rotation(doc: &Document, pid: ObjectId) -> i64 {
    inherited(doc, pid, b"Rotate")
        .and_then(|o| o.as_i64().ok())
        .unwrap_or(0)
        .rem_euclid(360)
}

// ---------------------------------------------------------------- thông tin

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfInfo {
    pub pages: u32,
    pub version: String,
    pub encrypted: bool,
    pub title: String,
    pub author: String,
    pub subject: String,
    pub keywords: String,
    pub creator: String,
    pub producer: String,
    pub page_sizes_mm: Vec<(f32, f32)>,
    pub file_size: u64,
}

pub fn decode_pdf_string(b: &[u8]) -> String {
    if b.len() >= 2 && b[0] == 0xFE && b[1] == 0xFF {
        let u: Vec<u16> = b[2..]
            .chunks(2)
            .filter(|c| c.len() == 2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u)
    } else if b.len() >= 3 && b[0] == 0xEF && b[1] == 0xBB && b[2] == 0xBF {
        String::from_utf8_lossy(&b[3..]).into()
    } else {
        b.iter().map(|&c| c as char).collect()
    }
}

pub fn encode_pdf_string(s: &str) -> Object {
    if s.is_ascii() {
        return Object::string_literal(s);
    }
    let mut b = vec![0xFE, 0xFF];
    for u in s.encode_utf16() {
        b.extend_from_slice(&u.to_be_bytes());
    }
    Object::String(b, StringFormat::Hexadecimal)
}

fn info_dict(doc: &Document) -> Option<&Dictionary> {
    match doc.trailer.get(b"Info").ok()? {
        Object::Reference(r) => doc.get_dictionary(*r).ok(),
        Object::Dictionary(d) => Some(d),
        _ => None,
    }
}

pub fn info(path: &Path, password: Option<&str>) -> Result<PdfInfo> {
    let raw = Document::load(path).with_context(|| format!("Không mở được {}", path.display()))?;
    let encrypted = raw.is_encrypted();
    let doc = if encrypted { open(path, password)? } else { raw };
    let s = |k: &[u8]| -> String {
        info_dict(&doc)
            .and_then(|d| d.get(k).ok())
            .and_then(|o| o.as_str().ok())
            .map(decode_pdf_string)
            .unwrap_or_default()
    };
    let pages = doc.get_pages();
    let sizes = pages
        .values()
        .map(|&p| {
            let b = page_box(&doc, p);
            let r = page_rotation(&doc, p);
            let (w, h) = ((b[2] - b[0]) * 25.4 / 72.0, (b[3] - b[1]) * 25.4 / 72.0);
            if r == 90 || r == 270 {
                (h, w)
            } else {
                (w, h)
            }
        })
        .collect();
    Ok(PdfInfo {
        pages: pages.len() as u32,
        version: doc.version.clone(),
        encrypted,
        title: s(b"Title"),
        author: s(b"Author"),
        subject: s(b"Subject"),
        keywords: s(b"Keywords"),
        creator: s(b"Creator"),
        producer: s(b"Producer"),
        page_sizes_mm: sizes,
        file_size: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
    })
}

// ---------------------------------------------------------------- lắp ráp trang (lõi của gộp/tách/xóa/xoay…)

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PagePick {
    /// Chỉ số tài liệu nguồn
    pub doc: usize,
    /// Số trang (1-based). Bỏ qua nếu `blank` có giá trị.
    pub page: u32,
    /// Góc xoay thêm (bội số 90)
    pub rotate: i64,
    /// Trang trắng kích thước (pt)
    pub blank: Option<(f32, f32)>,
}

impl PagePick {
    pub fn page(doc: usize, page: u32) -> Self {
        PagePick {
            doc,
            page,
            rotate: 0,
            blank: None,
        }
    }
    pub fn blank_a4() -> Self {
        PagePick {
            doc: 0,
            page: 0,
            rotate: 0,
            blank: Some((595.28, 841.89)),
        }
    }
}

/// Dựng tài liệu mới từ danh sách trang chọn từ nhiều tài liệu.
pub fn assemble(docs: Vec<Document>, picks: &[PagePick]) -> Result<Document> {
    assemble_named(docs, picks, &[])
}

/// Như `assemble`, giữ mục lục (bookmark) và biểu mẫu; khi gộp nhiều tệp, mỗi tệp thành một mục lục cấp 1 mang tên `names[i]`.
pub fn assemble_named(mut docs: Vec<Document>, picks: &[PagePick], names: &[String]) -> Result<Document> {
    use super::structure::*;
    if picks.is_empty() {
        bail!("Không có trang nào được chọn");
    }
    let mut out = Document::with_version("1.7");
    let mut max_id = 1;
    let mut page_maps: Vec<BTreeMap<u32, ObjectId>> = vec![];
    let mut outlines: Vec<Vec<OutlineNode>> = vec![];
    let mut forms: Vec<FormInfo> = vec![];
    for d in docs.iter_mut() {
        flatten_inherited(d);
        d.renumber_objects_with(max_id);
        max_id = d.max_id + 1;
        page_maps.push(d.get_pages());
        outlines.push(collect_outlines(d));
        if let Some(f) = collect_form(d) {
            forms.push(f);
        }
    }
    let used_docs: Vec<usize> = {
        let mut v: Vec<usize> = picks.iter().filter(|p| p.blank.is_none()).map(|p| p.doc).collect();
        v.dedup();
        let mut seen = HashSet::new();
        v.retain(|d| seen.insert(*d));
        v
    };
    out.max_id = max_id;
    for d in docs.into_iter() {
        for (id, obj) in d.objects.into_iter() {
            let t = obj.type_name().unwrap_or(b"").to_vec();
            if t == b"Catalog" || t == b"Pages" || t == b"Outlines" || t == b"Outline" {
                continue;
            }
            out.objects.insert(id, obj);
        }
    }
    let pages_id = out.new_object_id();
    let mut kids: Vec<Object> = vec![];
    let mut used: HashSet<ObjectId> = HashSet::new();
    for pk in picks {
        let pid = if let Some((w, h)) = pk.blank {
            let content = out.add_object(Stream::new(dictionary! {}, vec![]));
            out.add_object(dictionary! {
                "Type" => "Page",
                "MediaBox" => vec![0.into(), 0.into(), Object::Real(w), Object::Real(h)],
                "Resources" => dictionary! {},
                "Contents" => content,
            })
        } else {
            let src = *page_maps
                .get(pk.doc)
                .and_then(|m| m.get(&pk.page))
                .ok_or_else(|| anyhow!("Không có trang {} trong tệp thứ {}", pk.page, pk.doc + 1))?;
            if used.insert(src) {
                src
            } else {
                // trang lặp lại → nhân bản từ điển trang
                let d = out.get_dictionary(src)?.clone();
                out.add_object(d)
            }
        };
        let page = out.get_dictionary_mut(pid)?;
        page.set("Parent", pages_id);
        if pk.rotate != 0 {
            let cur = page.get(b"Rotate").ok().and_then(|o| o.as_i64().ok()).unwrap_or(0);
            page.set("Rotate", (cur + pk.rotate).rem_euclid(360));
        }
        kids.push(Object::Reference(pid));
    }
    let count = kids.len() as i64;
    out.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids.clone(), "Count" => count }),
    );
    // mục lục
    let mut tree: Vec<OutlineNode> = vec![];
    let multi = used_docs.len() > 1;
    for d in &used_docs {
        let nodes = filter_outlines(outlines[*d].clone(), &used);
        if multi {
            let first_page = picks
                .iter()
                .find(|p| p.doc == *d && p.blank.is_none())
                .and_then(|p| page_maps[*d].get(&p.page).copied());
            let title = names.get(*d).cloned().unwrap_or_else(|| format!("Tài liệu {}", d + 1));
            tree.push(OutlineNode {
                title,
                page: first_page,
                children: nodes,
            });
        } else {
            tree.extend(nodes);
        }
    }
    let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => pages_id };
    if let Some(o) = write_outlines(&mut out, &tree) {
        catalog.set("Outlines", o);
        catalog.set("PageMode", "UseOutlines");
    }
    // chỉ giữ các trường biểu mẫu có ô nhập nằm trên trang được giữ lại
    let mut annots_on_pages: HashSet<ObjectId> = HashSet::new();
    for k in &kids {
        if let Ok(pid) = k.as_reference() {
            if let Ok(Object::Array(a)) = out.get_dictionary(pid).and_then(|d| d.get(b"Annots")).cloned() {
                annots_on_pages.extend(a.iter().filter_map(|x| x.as_reference().ok()));
            }
        }
    }
    let forms: Vec<FormInfo> = forms
        .into_iter()
        .map(|mut f| {
            f.fields.retain(|fld| field_visible(&out, fld, &annots_on_pages, 0));
            f
        })
        .filter(|f| !f.fields.is_empty())
        .collect();
    if let Some(af) = write_form(&mut out, forms) {
        catalog.set("AcroForm", af);
    }
    let catalog = out.add_object(catalog);
    out.trailer.set("Root", catalog);
    out.prune_objects();
    out.renumber_objects();
    out.compress();
    Ok(out)
}

fn field_visible(doc: &Document, f: &Object, annots: &HashSet<ObjectId>, depth: u32) -> bool {
    let Ok(id) = f.as_reference() else { return false };
    if annots.contains(&id) {
        return true;
    }
    if depth > 10 {
        return false;
    }
    match doc.get_dictionary(id).and_then(|d| d.get(b"Kids")).cloned() {
        Ok(Object::Array(kids)) => kids.iter().any(|k| field_visible(doc, k, annots, depth + 1)),
        _ => false,
    }
}

// ---------------------------------------------------------------- các thao tác trang

/// Gộp nhiều PDF (mỗi tệp có thể kèm chuỗi chọn trang).
pub fn merge(inputs: &[(PathBuf, Option<String>)], output: &Path) -> Result<u32> {
    let mut docs = vec![];
    let mut picks = vec![];
    let names: Vec<String> = inputs
        .iter()
        .map(|(p, _)| p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default())
        .collect();
    for (i, (p, ranges)) in inputs.iter().enumerate() {
        let d = open(p, None)?;
        let n = d.get_pages().len() as u32;
        for pg in parse_ranges(ranges.as_deref().unwrap_or("all"), n)? {
            picks.push(PagePick::page(i, pg));
        }
        docs.push(d);
    }
    let mut out = assemble_named(docs, &picks, &names)?;
    save(&mut out, output)?;
    Ok(picks.len() as u32)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SplitMode {
    /// Mỗi trang một tệp
    EachPage,
    /// Mỗi N trang một tệp
    Every(u32),
    /// Theo các khoảng, VD ["1-3", "4-10", "11-last"]
    Ranges(Vec<String>),
    /// Tách thành N phần đều nhau
    Parts(u32),
}

pub fn split(input: &Path, mode: &SplitMode, out_dir: &Path, password: Option<&str>) -> Result<Vec<PathBuf>> {
    let doc = open(input, password)?;
    let n = doc.get_pages().len() as u32;
    let groups: Vec<Vec<u32>> = match mode {
        SplitMode::EachPage => (1..=n).map(|p| vec![p]).collect(),
        SplitMode::Every(k) => {
            let k = (*k).max(1);
            (1..=n).collect::<Vec<_>>().chunks(k as usize).map(|c| c.to_vec()).collect()
        }
        SplitMode::Parts(parts) => {
            let parts = (*parts).clamp(1, n.max(1));
            let size = n.div_ceil(parts);
            (1..=n).collect::<Vec<_>>().chunks(size as usize).map(|c| c.to_vec()).collect()
        }
        SplitMode::Ranges(r) => r.iter().map(|s| parse_ranges(s, n)).collect::<Result<_>>()?,
    };
    std::fs::create_dir_all(out_dir)?;
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or("tai-lieu".into());
    let width = groups.len().to_string().len().max(2);
    let mut outs = vec![];
    for (i, g) in groups.iter().enumerate() {
        if g.is_empty() {
            continue;
        }
        let picks: Vec<PagePick> = g.iter().map(|p| PagePick::page(0, *p)).collect();
        let mut d = assemble(vec![doc.clone()], &picks)?;
        let label = if matches!(mode, SplitMode::EachPage) {
            format!("trang_{:0w$}", g[0], w = n.to_string().len())
        } else {
            format!("phan_{:0width$}", i + 1)
        };
        let path = out_dir.join(format!("{stem}_{label}.pdf"));
        save(&mut d, &path)?;
        outs.push(path);
    }
    Ok(outs)
}

/// Tạo tệp mới chỉ gồm các trang chọn (giữ thứ tự trong chuỗi).
pub fn extract(input: &Path, ranges: &str, output: &Path, password: Option<&str>) -> Result<u32> {
    let doc = open(input, password)?;
    let n = doc.get_pages().len() as u32;
    let picks: Vec<PagePick> = parse_ranges(ranges, n)?.into_iter().map(|p| PagePick::page(0, p)).collect();
    let mut d = assemble(vec![doc], &picks)?;
    save(&mut d, output)?;
    Ok(picks.len() as u32)
}

pub fn delete_pages(input: &Path, ranges: &str, output: &Path, password: Option<&str>) -> Result<u32> {
    let doc = open(input, password)?;
    let n = doc.get_pages().len() as u32;
    let del: HashSet<u32> = parse_ranges(ranges, n)?.into_iter().collect();
    let picks: Vec<PagePick> = (1..=n).filter(|p| !del.contains(p)).map(|p| PagePick::page(0, p)).collect();
    if picks.is_empty() {
        bail!("Không thể xóa tất cả các trang");
    }
    let mut d = assemble(vec![doc], &picks)?;
    save(&mut d, output)?;
    Ok(picks.len() as u32)
}

pub fn rotate(input: &Path, ranges: &str, angle: i64, output: &Path, password: Option<&str>) -> Result<()> {
    if angle % 90 != 0 {
        bail!("Góc xoay phải là bội số của 90");
    }
    let doc = open(input, password)?;
    let n = doc.get_pages().len() as u32;
    let sel: HashSet<u32> = parse_ranges(ranges, n)?.into_iter().collect();
    let picks: Vec<PagePick> = (1..=n)
        .map(|p| PagePick {
            doc: 0,
            page: p,
            rotate: if sel.contains(&p) { angle } else { 0 },
            blank: None,
        })
        .collect();
    let mut d = assemble(vec![doc], &picks)?;
    save(&mut d, output)
}

/// Sắp xếp lại: `order` là chuỗi trang theo thứ tự mới, VD "3,1,2,4-last" hoặc "last-1" (đảo ngược).
pub fn reorder(input: &Path, order: &str, output: &Path, password: Option<&str>) -> Result<()> {
    let doc = open(input, password)?;
    let n = doc.get_pages().len() as u32;
    let picks: Vec<PagePick> = parse_ranges(order, n)?.into_iter().map(|p| PagePick::page(0, p)).collect();
    let mut d = assemble(vec![doc], &picks)?;
    save(&mut d, output)
}

/// Chèn trang trắng (cùng khổ trang liền trước) sau các trang chỉ định (0 = đầu tệp).
pub fn insert_blank(input: &Path, after: &[u32], output: &Path, password: Option<&str>) -> Result<()> {
    let doc = open(input, password)?;
    let pages = doc.get_pages();
    let n = pages.len() as u32;
    let size_of = |p: u32| {
        let b = page_box(&doc, pages[&p.clamp(1, n)]);
        (b[2] - b[0], b[3] - b[1])
    };
    let mut picks = vec![];
    if after.contains(&0) {
        picks.push(PagePick {
            blank: Some(size_of(1)),
            ..PagePick::blank_a4()
        });
    }
    for p in 1..=n {
        picks.push(PagePick::page(0, p));
        if after.contains(&p) {
            picks.push(PagePick {
                blank: Some(size_of(p)),
                ..PagePick::blank_a4()
            });
        }
    }
    let mut d = assemble(vec![doc], &picks)?;
    save(&mut d, output)
}

// ---------------------------------------------------------------- lớp phủ (overlay)

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Anchor {
    TopLeft,
    TopCenter,
    TopRight,
    Center,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl Anchor {
    pub const ALL: [Anchor; 7] = [
        Anchor::TopLeft,
        Anchor::TopCenter,
        Anchor::TopRight,
        Anchor::Center,
        Anchor::BottomLeft,
        Anchor::BottomCenter,
        Anchor::BottomRight,
    ];
    pub fn label(&self) -> &'static str {
        match self {
            Anchor::TopLeft => "Trên – trái",
            Anchor::TopCenter => "Trên – giữa",
            Anchor::TopRight => "Trên – phải",
            Anchor::Center => "Chính giữa",
            Anchor::BottomLeft => "Dưới – trái",
            Anchor::BottomCenter => "Dưới – giữa",
            Anchor::BottomRight => "Dưới – phải",
        }
    }
    /// Gốc (góc dưới-trái) của hộp w×h trong trang W×H với lề `m`.
    fn place(&self, pw: f32, ph: f32, w: f32, h: f32, m: f32) -> (f32, f32) {
        let x = match self {
            Anchor::TopLeft | Anchor::BottomLeft => m,
            Anchor::TopCenter | Anchor::Center | Anchor::BottomCenter => (pw - w) / 2.0,
            _ => pw - w - m,
        };
        let y = match self {
            Anchor::TopLeft | Anchor::TopCenter | Anchor::TopRight => ph - h - m,
            Anchor::Center => (ph - h) / 2.0,
            _ => m,
        };
        (x, y)
    }
}

/// Thông tin trang đã chuẩn hóa về hệ tọa độ "nhìn thấy" (đã tính xoay).
pub struct PageGeom {
    pub w: f32,
    pub h: f32,
    /// ma trận cm để vẽ theo tọa độ nhìn thấy
    pub cm: [f32; 6],
}

pub fn geom(doc: &Document, pid: ObjectId) -> PageGeom {
    let b = page_box(doc, pid);
    let (bw, bh) = (b[2] - b[0], b[3] - b[1]);
    let (x0, y0) = (b[0], b[1]);
    match page_rotation(doc, pid) {
        90 => PageGeom {
            w: bh,
            h: bw,
            cm: [0.0, 1.0, -1.0, 0.0, x0 + bw, y0],
        },
        180 => PageGeom {
            w: bw,
            h: bh,
            cm: [-1.0, 0.0, 0.0, -1.0, x0 + bw, y0 + bh],
        },
        270 => PageGeom {
            w: bh,
            h: bw,
            cm: [0.0, -1.0, 1.0, 0.0, x0, y0 + bh],
        },
        _ => PageGeom {
            w: bw,
            h: bh,
            cm: [1.0, 0.0, 0.0, 1.0, x0, y0],
        },
    }
}

fn fmt(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

/// Thêm tài nguyên vào trang (tạo từ điển Resources riêng nếu đang dùng chung).
fn add_resource(doc: &mut Document, pid: ObjectId, category: &[u8], name: &str, value: Object) -> Result<()> {
    let res_obj = doc.get_dictionary(pid)?.get(b"Resources").ok().cloned();
    let mut res: Dictionary = match res_obj {
        Some(Object::Reference(r)) => doc.get_dictionary(r)?.clone(),
        Some(Object::Dictionary(d)) => d,
        _ => Dictionary::new(),
    };
    let mut cat: Dictionary = match res.get(category).ok().cloned() {
        Some(Object::Reference(r)) => doc.get_dictionary(r)?.clone(),
        Some(Object::Dictionary(d)) => d,
        _ => Dictionary::new(),
    };
    cat.set(name.as_bytes().to_vec(), value);
    res.set(category.to_vec(), Object::Dictionary(cat));
    doc.get_dictionary_mut(pid)?.set("Resources", Object::Dictionary(res));
    Ok(())
}

/// Bọc nội dung cũ trong q/Q rồi nối thêm lớp phủ (vẽ đè lên trên) hoặc chèn dưới.
fn add_overlay(doc: &mut Document, pid: ObjectId, ops: String, under: bool) -> Result<()> {
    let existing: Vec<Object> = match doc.get_dictionary(pid)?.get(b"Contents").ok().cloned() {
        Some(Object::Array(a)) => a,
        Some(r @ Object::Reference(_)) => vec![r],
        _ => vec![],
    };
    let pre = doc.add_object(Stream::new(dictionary! {}, b"q\n".to_vec()));
    let mut contents = vec![];
    if under {
        let ov = doc.add_object(Stream::new(dictionary! {}, format!("q\n{ops}\nQ\nq\n").into_bytes()));
        contents.push(Object::Reference(ov));
        contents.extend(existing);
        let post = doc.add_object(Stream::new(dictionary! {}, b"\nQ\n".to_vec()));
        contents.push(Object::Reference(post));
    } else {
        contents.push(Object::Reference(pre));
        contents.extend(existing);
        let post = doc.add_object(Stream::new(dictionary! {}, format!("\nQ\nq\n{ops}\nQ\n").into_bytes()));
        contents.push(Object::Reference(post));
    }
    doc.get_dictionary_mut(pid)?.set("Contents", Object::Array(contents));
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextStamp {
    pub text: String,
    pub size: f32,
    /// RGB 0..1
    pub color: [f32; 3],
    pub opacity: f32,
    /// Góc xoay chữ (độ), 45 = chéo
    pub angle: f32,
    pub anchor: Anchor,
    pub margin: f32,
    pub bold: bool,
    /// Vẽ phía dưới nội dung (kiểu hình mờ)
    pub behind: bool,
    pub pages: String,
}

impl Default for TextStamp {
    fn default() -> Self {
        TextStamp {
            text: "BẢN SAO".into(),
            size: 60.0,
            color: [0.8, 0.1, 0.1],
            opacity: 0.25,
            angle: 45.0,
            anchor: Anchor::Center,
            margin: 36.0,
            bold: true,
            behind: false,
            pages: "all".into(),
        }
    }
}

fn gs_object(opacity: f32) -> Object {
    Object::Dictionary(dictionary! { "Type" => "ExtGState", "ca" => Object::Real(opacity), "CA" => Object::Real(opacity) })
}

/// Đóng dấu chữ / hình mờ (watermark) lên các trang.
pub fn stamp_text(input: &Path, st: &TextStamp, output: &Path, password: Option<&str>) -> Result<u32> {
    let mut doc = open(input, password)?;
    flatten_inherited(&mut doc);
    let font = UniFont::system(st.bold)?;
    let emb = font.embed(&mut doc, &st.text)?;
    let font_id = emb.id;
    let pages = doc.get_pages();
    let sel = parse_ranges(&st.pages, pages.len() as u32)?;
    let lines: Vec<&str> = st.text.lines().collect();
    for p in &sel {
        let pid = pages[p];
        let g = geom(&doc, pid);
        add_resource(&mut doc, pid, b"Font", "FVb1", Object::Reference(font_id))?;
        add_resource(&mut doc, pid, b"ExtGState", "GSVb1", gs_object(st.opacity))?;
        let lh = st.size * 1.2;
        let tw = lines.iter().map(|l| font.width(l, st.size)).fold(0.0, f32::max);
        let th = lh * lines.len() as f32;
        let (bx, by) = st.anchor.place(g.w, g.h, tw, th, st.margin);
        let (cx, cy) = (bx + tw / 2.0, by + th / 2.0);
        let (s, c) = st.angle.to_radians().sin_cos();
        let mut ops = format!(
            "{} cm\n/GSVb1 gs\n{} {} {} rg\nBT\n/FVb1 {} Tf\n",
            g.cm.iter().map(|v| fmt(*v)).collect::<Vec<_>>().join(" "),
            fmt(st.color[0]),
            fmt(st.color[1]),
            fmt(st.color[2]),
            fmt(st.size)
        );
        for (i, l) in lines.iter().enumerate() {
            let lw = font.width(l, st.size);
            // điểm bắt đầu dòng (trong hệ tọa độ quay quanh tâm khối chữ)
            let lx = -lw / 2.0;
            let ly = th / 2.0 - lh * (i as f32 + 1.0) + (lh - st.size) / 2.0 + st.size * 0.2;
            let x = cx + lx * c - ly * s;
            let y = cy + lx * s + ly * c;
            let hex = emb.hex(l);
            ops.push_str(&format!(
                "{} {} {} {} {} {} Tm\n<{hex}> Tj\n",
                fmt(c),
                fmt(s),
                fmt(-s),
                fmt(c),
                fmt(x),
                fmt(y)
            ));
        }
        ops.push_str("ET");
        add_overlay(&mut doc, pid, ops, st.behind)?;
    }
    doc.compress();
    save(&mut doc, output)?;
    Ok(sel.len() as u32)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageNumbering {
    /// Mẫu: {n} = số trang, {total} = tổng số. VD "Trang {n}/{total}" hoặc "{n}"
    pub format: String,
    pub start: u32,
    pub size: f32,
    pub anchor: Anchor,
    pub margin: f32,
    /// Bỏ qua trang đầu (NĐ30: không đánh số trang thứ nhất)
    pub skip_first: bool,
    pub pages: String,
}

impl Default for PageNumbering {
    fn default() -> Self {
        PageNumbering {
            format: "{n}".into(),
            start: 1,
            size: 13.0,
            anchor: Anchor::TopCenter,
            margin: 28.0,
            skip_first: true,
            pages: "all".into(),
        }
    }
}

pub fn number_pages(input: &Path, pn: &PageNumbering, output: &Path, password: Option<&str>) -> Result<u32> {
    let mut doc = open(input, password)?;
    flatten_inherited(&mut doc);
    let font = UniFont::system(false)?;
    let emb = font.embed(&mut doc, &format!("{}0123456789", pn.format))?;
    let font_id = emb.id;
    let pages = doc.get_pages();
    let total = pages.len() as u32;
    let sel = parse_ranges(&pn.pages, total)?;
    let mut count = 0;
    for (k, p) in sel.iter().enumerate() {
        if pn.skip_first && k == 0 {
            continue;
        }
        let pid = pages[p];
        let g = geom(&doc, pid);
        let label = pn
            .format
            .replace("{n}", &(pn.start + k as u32).to_string())
            .replace("{total}", &(pn.start + sel.len() as u32 - 1).to_string());
        let w = font.width(&label, pn.size);
        let (x, y) = pn.anchor.place(g.w, g.h, w, pn.size, pn.margin);
        add_resource(&mut doc, pid, b"Font", "FVbN", Object::Reference(font_id))?;
        let hex = emb.hex(&label);
        let ops = format!(
            "{} cm\n0 0 0 rg\nBT\n/FVbN {} Tf\n{} {} Td\n<{hex}> Tj\nET",
            g.cm.iter().map(|v| fmt(*v)).collect::<Vec<_>>().join(" "),
            fmt(pn.size),
            fmt(x),
            fmt(y + pn.size * 0.2)
        );
        add_overlay(&mut doc, pid, ops, false)?;
        count += 1;
    }
    doc.compress();
    save(&mut doc, output)?;
    Ok(count)
}

// ---------------------------------------------------------------- ảnh

/// Tạo đối tượng ảnh XObject từ tệp PNG/JPG (hỗ trợ nền trong suốt). Trả về (id, rộng px, cao px).
pub fn image_xobject(doc: &mut Document, path: &Path) -> Result<(ObjectId, u32, u32)> {
    let bytes = std::fs::read(path).with_context(|| format!("Không đọc được ảnh {}", path.display()))?;
    let fmt_guess = image::guess_format(&bytes).ok();
    let img = image::load_from_memory(&bytes).with_context(|| format!("Ảnh không hợp lệ: {}", path.display()))?;
    let (w, h) = (img.width(), img.height());
    if fmt_guess == Some(image::ImageFormat::Jpeg) && matches!(img.color(), image::ColorType::Rgb8 | image::ColorType::L8) {
        let cs = if img.color() == image::ColorType::L8 {
            "DeviceGray"
        } else {
            "DeviceRGB"
        };
        let s = Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64,
                "ColorSpace" => cs, "BitsPerComponent" => 8, "Filter" => "DCTDecode",
            },
            bytes,
        );
        return Ok((doc.add_object(s), w, h));
    }
    let rgba = img.to_rgba8();
    let has_alpha = rgba.pixels().any(|p| p.0[3] < 255);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    let mut alpha = Vec::with_capacity((w * h) as usize);
    for p in rgba.pixels() {
        rgb.extend_from_slice(&p.0[..3]);
        alpha.push(p.0[3]);
    }
    let mut dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64,
        "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
    };
    if has_alpha {
        let mut sm = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 },
            alpha,
        );
        let _ = sm.compress();
        let sid = doc.add_object(sm);
        dict.set("SMask", sid);
    }
    let mut s = Stream::new(dict, rgb);
    let _ = s.compress();
    Ok((doc.add_object(s), w, h))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageStamp {
    pub image: PathBuf,
    /// Chiều rộng ảnh trên trang (mm)
    pub width_mm: f32,
    pub anchor: Anchor,
    /// Dịch chuyển thêm (mm), dương = sang phải / lên trên
    pub offset_mm: (f32, f32),
    pub margin_mm: f32,
    pub opacity: f32,
    pub pages: String,
}

/// Chèn ảnh (chữ ký, con dấu, logo) lên các trang.
pub fn stamp_image(input: &Path, st: &ImageStamp, output: &Path, password: Option<&str>) -> Result<u32> {
    let mut doc = open(input, password)?;
    flatten_inherited(&mut doc);
    let (img, iw, ih) = image_xobject(&mut doc, &st.image)?;
    let pages = doc.get_pages();
    let sel = parse_ranges(&st.pages, pages.len() as u32)?;
    let mm = 72.0 / 25.4;
    for p in &sel {
        let pid = pages[p];
        let g = geom(&doc, pid);
        let w = st.width_mm * mm;
        let h = w * ih as f32 / iw as f32;
        let (mut x, mut y) = st.anchor.place(g.w, g.h, w, h, st.margin_mm * mm);
        x += st.offset_mm.0 * mm;
        y += st.offset_mm.1 * mm;
        add_resource(&mut doc, pid, b"XObject", "ImVb1", Object::Reference(img))?;
        add_resource(&mut doc, pid, b"ExtGState", "GSVbI", gs_object(st.opacity))?;
        let ops = format!(
            "{} cm\n/GSVbI gs\n{} 0 0 {} {} {} cm\n/ImVb1 Do",
            g.cm.iter().map(|v| fmt(*v)).collect::<Vec<_>>().join(" "),
            fmt(w),
            fmt(h),
            fmt(x),
            fmt(y)
        );
        add_overlay(&mut doc, pid, ops, false)?;
    }
    doc.compress();
    save(&mut doc, output)?;
    Ok(sel.len() as u32)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WhiteoutBox {
    pub page: u32,
    /// mm tính từ góc trên-trái (theo hướng nhìn)
    pub x_mm: f32,
    pub y_mm: f32,
    pub w_mm: f32,
    pub h_mm: f32,
    /// Màu tô: trắng (che) hoặc đen
    pub black: bool,
}

/// Tô kín các vùng chỉ định. LƯU Ý: chỉ che khi hiển thị/in, dữ liệu gốc bên dưới vẫn còn trong tệp.
pub fn whiteout(input: &Path, boxes: &[WhiteoutBox], output: &Path, password: Option<&str>) -> Result<()> {
    let mut doc = open(input, password)?;
    flatten_inherited(&mut doc);
    let pages = doc.get_pages();
    let mm = 72.0 / 25.4;
    for b in boxes {
        let pid = *pages.get(&b.page).ok_or_else(|| anyhow!("Không có trang {}", b.page))?;
        let g = geom(&doc, pid);
        let y = g.h - (b.y_mm + b.h_mm) * mm;
        let col = if b.black { "0 0 0" } else { "1 1 1" };
        let ops = format!(
            "{} cm\n{col} rg\n{} {} {} {} re f",
            g.cm.iter().map(|v| fmt(*v)).collect::<Vec<_>>().join(" "),
            fmt(b.x_mm * mm),
            fmt(y),
            fmt(b.w_mm * mm),
            fmt(b.h_mm * mm)
        );
        add_overlay(&mut doc, pid, ops, false)?;
    }
    doc.compress();
    save(&mut doc, output)
}

/// Ghép ảnh thành PDF, mỗi ảnh một trang khổ A4 (tự xoay ngang nếu ảnh ngang), lề `margin_mm`.
pub fn images_to_pdf(images: &[PathBuf], output: &Path, margin_mm: f32, fit_page_to_image: bool) -> Result<u32> {
    if images.is_empty() {
        bail!("Chưa chọn ảnh");
    }
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let mut kids = vec![];
    let mm = 72.0 / 25.4;
    for p in images {
        let (img, iw, ih) = image_xobject(&mut doc, p)?;
        let (pw, ph, dw, dh, x, y);
        if fit_page_to_image {
            // 150 dpi → pt
            let (w, h) = (iw as f32 * 72.0 / 150.0, ih as f32 * 72.0 / 150.0);
            pw = w;
            ph = h;
            dw = w;
            dh = h;
            x = 0.0;
            y = 0.0;
        } else {
            let land = iw > ih;
            pw = if land { 841.89 } else { 595.28 };
            ph = if land { 595.28 } else { 841.89 };
            let m = margin_mm * mm;
            let s = ((pw - 2.0 * m) / iw as f32).min((ph - 2.0 * m) / ih as f32);
            dw = iw as f32 * s;
            dh = ih as f32 * s;
            x = (pw - dw) / 2.0;
            y = (ph - dh) / 2.0;
        }
        let content = format!("q\n{} 0 0 {} {} {} cm\n/Im0 Do\nQ", fmt(dw), fmt(dh), fmt(x), fmt(y));
        let mut cs = Stream::new(dictionary! {}, content.into_bytes());
        let _ = cs.compress();
        let cid = doc.add_object(cs);
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), Object::Real(pw), Object::Real(ph)],
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => img } },
            "Contents" => cid,
        });
        kids.push(Object::Reference(page));
    }
    let n = kids.len() as i64;
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => n }),
    );
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    save(&mut doc, output)?;
    Ok(n as u32)
}

// ---------------------------------------------------------------- tối ưu, metadata, bảo mật, text

pub fn compress(input: &Path, output: &Path, password: Option<&str>) -> Result<(u64, u64)> {
    let before = std::fs::metadata(input).map(|m| m.len()).unwrap_or(0);
    let mut doc = open(input, password)?;
    doc.delete_zero_length_streams();
    doc.prune_objects();
    doc.renumber_objects();
    doc.compress();
    save(&mut doc, output)?;
    let after = std::fs::metadata(output).map(|m| m.len()).unwrap_or(0);
    Ok((before, after))
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Metadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
}

pub fn set_metadata(input: &Path, meta: &Metadata, output: &Path, password: Option<&str>) -> Result<()> {
    let mut doc = open(input, password)?;
    let mut info = info_dict(&doc).cloned().unwrap_or_default();
    let mut put = |k: &str, v: &Option<String>| {
        if let Some(v) = v {
            info.set(k, encode_pdf_string(v));
        }
    };
    put("Title", &meta.title);
    put("Author", &meta.author);
    put("Subject", &meta.subject);
    put("Keywords", &meta.keywords);
    info.set("Producer", encode_pdf_string("FU Native AI"));
    let id = doc.add_object(Object::Dictionary(info));
    doc.trailer.set("Info", id);
    save(&mut doc, output)
}

/// Đặt mật khẩu (AES-128). `user_pw` rỗng = ai cũng mở được nhưng bị giới hạn quyền theo `allow_*`.
pub fn encrypt(
    input: &Path,
    output: &Path,
    user_pw: &str,
    owner_pw: &str,
    allow_print: bool,
    allow_copy: bool,
    allow_edit: bool,
) -> Result<()> {
    use lopdf::encryption::crypt_filters::{Aes128CryptFilter, CryptFilter};
    use lopdf::{EncryptionState, EncryptionVersion, Permissions};
    use std::sync::Arc;
    let mut doc = open(input, None)?;
    let owner = if owner_pw.is_empty() { user_pw } else { owner_pw };
    if owner.is_empty() {
        bail!("Cần nhập ít nhất một mật khẩu");
    }
    if doc.trailer.get(b"ID").is_err() {
        let id = format!("{:x}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)).into_bytes();
        let mut idb = id.clone();
        idb.resize(16, b'0');
        doc.trailer.set(
            "ID",
            vec![
                Object::String(idb.clone(), StringFormat::Hexadecimal),
                Object::String(idb, StringFormat::Hexadecimal),
            ],
        );
    }
    let mut perm = Permissions::COPYABLE_FOR_ACCESSIBILITY;
    if allow_print {
        perm |= Permissions::PRINTABLE | Permissions::PRINTABLE_IN_HIGH_QUALITY;
    }
    if allow_copy {
        perm |= Permissions::COPYABLE;
    }
    if allow_edit {
        perm |= Permissions::MODIFIABLE | Permissions::ANNOTABLE | Permissions::FILLABLE | Permissions::ASSEMBLABLE;
    }
    let mut filters: BTreeMap<Vec<u8>, Arc<dyn CryptFilter>> = BTreeMap::new();
    filters.insert(b"StdCF".to_vec(), Arc::new(Aes128CryptFilter));
    let version = EncryptionVersion::V4 {
        document: &doc,
        encrypt_metadata: true,
        crypt_filters: filters,
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: owner,
        user_password: user_pw,
        permissions: perm,
    };
    let state = EncryptionState::try_from(version).map_err(|e| anyhow!("Lỗi mã hóa: {e:?}"))?;
    doc.encrypt(&state).map_err(|e| anyhow!("Lỗi mã hóa: {e:?}"))?;
    save(&mut doc, output)
}

pub fn decrypt(input: &Path, password: &str, output: &Path) -> Result<()> {
    let mut doc = open(input, Some(password))?;
    save(&mut doc, output)
}

pub fn extract_text(input: &Path, ranges: &str, password: Option<&str>) -> Result<String> {
    let doc = open(input, password)?;
    let n = doc.get_pages().len() as u32;
    let pages = parse_ranges(ranges, n)?;
    let mut out = String::new();
    for p in pages {
        out.push_str(&format!("===== Trang {p} =====\n"));
        out.push_str(&doc.extract_text(&[p]).unwrap_or_default());
        out.push('\n');
    }
    Ok(out)
}

/// Bản công khai của `add_overlay` (dùng cho OCR, ký số…)
pub fn add_overlay_pub(doc: &mut Document, pid: ObjectId, ops: String, under: bool) -> Result<()> {
    add_overlay(doc, pid, ops, under)
}

pub fn add_resource_pub(doc: &mut Document, pid: ObjectId, category: &[u8], name: &str, value: Object) -> Result<()> {
    add_resource(doc, pid, category, name, value)
}
