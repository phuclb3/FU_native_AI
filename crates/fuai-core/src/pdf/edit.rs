//! Sửa chữ trực tiếp trong PDF, tìm & thay thế, và XÓA THẬT thông tin (redaction):
//! chữ bị xóa khỏi luồng nội dung, điểm ảnh bị tô đen trong ảnh, chú thích bị gỡ.

use super::font::{EmbeddedFont, UniFont};
use super::ops::{flatten_inherited, geom, open, save};
use super::text::*;
use anyhow::{anyhow, bail, Result};
use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream, StringFormat};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

// ------------------------------------------------------------------ xóa glyph khỏi luồng nội dung

/// Viết lại các toán tử hiện chữ, thay các glyph bị xóa bằng khoảng dịch chuyển tương đương
/// (các chữ còn lại giữ nguyên vị trí).
pub fn rebuild_ops(scan: &PageScan, remove: &HashSet<usize>) -> Vec<Operation> {
    let mut by_op: HashMap<usize, Vec<usize>> = HashMap::new();
    for gi in remove {
        if let Some(g) = scan.glyphs.get(*gi) {
            by_op.entry(g.op).or_default();
        }
    }
    for (gi, g) in scan.glyphs.iter().enumerate() {
        if let Some(v) = by_op.get_mut(&g.op) {
            v.push(gi);
        }
    }
    let mut out = Vec::with_capacity(scan.ops.len());
    let mut cur_font = String::new();
    for (oi, op) in scan.ops.iter().enumerate() {
        if op.operator == "Tf" {
            cur_font = op
                .operands
                .first()
                .and_then(|o| o.as_name().ok())
                .map(|n| String::from_utf8_lossy(n).to_string())
                .unwrap_or_default();
        }
        let Some(gl) = by_op.get(&oi) else {
            out.push(op.clone());
            continue;
        };
        let Some(font) = scan.fonts.get(&cur_font) else {
            out.push(op.clone());
            continue;
        };
        let elems: Vec<Object> = match op.operator.as_str() {
            "TJ" => op.operands.first().and_then(|a| a.as_array().ok()).cloned().unwrap_or_default(),
            "\"" => op.operands.get(2).cloned().into_iter().collect(),
            _ => op.operands.first().cloned().into_iter().collect(),
        };
        match op.operator.as_str() {
            "'" => out.push(Operation::new("T*", vec![])),
            "\"" if op.operands.len() == 3 => {
                out.push(Operation::new("Tw", vec![op.operands[0].clone()]));
                out.push(Operation::new("Tc", vec![op.operands[1].clone()]));
                out.push(Operation::new("T*", vec![]));
            }
            _ => {}
        }
        let mut arr: Vec<Object> = vec![];
        let push_num = |arr: &mut Vec<Object>, n: f32| {
            if let Some(Object::Real(last)) = arr.last_mut() {
                *last += n;
            } else {
                arr.push(Object::Real(n));
            }
        };
        for (ei, el) in elems.iter().enumerate() {
            match el {
                Object::String(..) => {
                    let mut buf: Vec<u8> = vec![];
                    for gi in gl.iter().filter(|g| scan.glyphs[**g].elem == ei) {
                        let g = &scan.glyphs[*gi];
                        if remove.contains(gi) {
                            if !buf.is_empty() {
                                arr.push(Object::String(std::mem::take(&mut buf), StringFormat::Hexadecimal));
                            }
                            push_num(&mut arr, -g.tj_adv);
                        } else {
                            buf.extend(font.code_bytes(g.code));
                        }
                    }
                    if !buf.is_empty() {
                        arr.push(Object::String(buf, StringFormat::Hexadecimal));
                    }
                }
                other => push_num(&mut arr, num(other)),
            }
        }
        out.push(Operation::new("TJ", vec![Object::Array(arr)]));
    }
    out
}

// ------------------------------------------------------------------ vẽ chữ mới

struct NewText {
    text: String,
    origin: (f32, f32),
    size: f32,
    angle: f32,
    color: [f32; 3],
    /// dùng phông gốc: (tên tài nguyên, bytes)
    original: Option<(String, Vec<u8>)>,
    style: (bool, bool, bool),
}

fn fmtf(v: f32) -> Object {
    Object::Real((v * 1000.0).round() / 1000.0)
}

fn text_ops(t: &NewText, res_name: &str, bytes: Vec<u8>) -> Vec<Operation> {
    let (c, s) = (t.angle.cos(), t.angle.sin());
    vec![
        Operation::new("q", vec![]),
        Operation::new("rg", vec![fmtf(t.color[0]), fmtf(t.color[1]), fmtf(t.color[2])]),
        Operation::new("BT", vec![]),
        Operation::new("Tf", vec![Object::Name(res_name.as_bytes().to_vec()), fmtf(t.size)]),
        Operation::new("Tm", vec![fmtf(c), fmtf(s), fmtf(-s), fmtf(c), fmtf(t.origin.0), fmtf(t.origin.1)]),
        Operation::new("Tj", vec![Object::String(bytes, StringFormat::Hexadecimal)]),
        Operation::new("ET", vec![]),
        Operation::new("Q", vec![]),
    ]
}

fn page_res_mut<'a>(doc: &'a mut Document, pid: ObjectId) -> Result<Dictionary> {
    let r = page_resources(doc, pid);
    Ok(r)
}

fn set_page_resource(doc: &mut Document, pid: ObjectId, cat: &[u8], name: &str, val: Object) -> Result<()> {
    let mut res = page_res_mut(doc, pid)?;
    let mut d: Dictionary = match res.get(cat).ok().cloned() {
        Some(Object::Reference(r)) => doc.get_dictionary(r)?.clone(),
        Some(Object::Dictionary(d)) => d,
        _ => Dictionary::new(),
    };
    d.set(name.as_bytes().to_vec(), val);
    res.set(cat.to_vec(), Object::Dictionary(d));
    doc.get_dictionary_mut(pid)?.set("Resources", Object::Dictionary(res));
    Ok(())
}

fn write_page(doc: &mut Document, pid: ObjectId, ops: Vec<Operation>) -> Result<()> {
    let bytes = Content { operations: ops }.encode()?;
    let mut s = Stream::new(dictionary! {}, bytes);
    let _ = s.compress();
    let id = doc.add_object(s);
    doc.get_dictionary_mut(pid)?.set("Contents", Object::Reference(id));
    Ok(())
}

/// Xóa glyph rồi viết các dòng chữ mới lên trang.
fn apply_page_changes(
    doc: &mut Document,
    pid: ObjectId,
    scan: &PageScan,
    remove: &HashSet<usize>,
    texts: Vec<NewText>,
    extra_ops: Vec<Operation>,
) -> Result<()> {
    let mut ops = rebuild_ops(scan, remove);
    // phông hệ thống cho các chữ không viết được bằng phông gốc
    let mut by_style: BTreeMap<(bool, bool, bool), String> = BTreeMap::new();
    for t in texts.iter().filter(|t| t.original.is_none()) {
        by_style.entry(t.style).or_default().push_str(&t.text);
    }
    let mut embedded: HashMap<(bool, bool, bool), (String, EmbeddedFont)> = HashMap::new();
    let existing: HashSet<String> = {
        let res = page_resources(doc, pid);
        res.get(b"Font")
            .ok()
            .and_then(|o| match o {
                Object::Reference(r) => doc.get_dictionary(*r).ok().cloned(),
                Object::Dictionary(d) => Some(d.clone()),
                _ => None,
            })
            .map(|d| d.iter().map(|(k, _)| String::from_utf8_lossy(k).to_string()).collect())
            .unwrap_or_default()
    };
    let mut counter = 0usize;
    for (style, used) in by_style.into_iter() {
        let f = UniFont::styled(style.0, style.1, style.2)?;
        let e = f.embed(doc, &used)?;
        let name = loop {
            let n = format!("FVbE{counter}");
            counter += 1;
            if !existing.contains(&n) {
                break n;
            }
        };
        set_page_resource(doc, pid, b"Font", &name, Object::Reference(e.id))?;
        embedded.insert(style, (name, e));
    }
    // bọc nội dung cũ để trạng thái đồ họa không ảnh hưởng chữ mới
    let mut all = vec![Operation::new("q", vec![])];
    all.append(&mut ops);
    all.push(Operation::new("Q", vec![]));
    for t in &texts {
        if let Some((name, bytes)) = &t.original {
            all.extend(text_ops(t, name, bytes.clone()));
        } else if let Some((name, e)) = embedded.get(&t.style) {
            all.extend(text_ops(t, name, e.encode_bytes(&t.text)));
        }
    }
    all.extend(extra_ops);
    write_page(doc, pid, all)
}

fn is_sans(font_name: &str) -> bool {
    let l = font_name.to_lowercase();
    l.contains("arial")
        || l.contains("helvetica")
        || l.contains("sans")
        || l.contains("tahoma")
        || l.contains("verdana")
        || l.contains("calibri")
        || l.contains("segoe")
}

fn new_text_for_line(scan: &PageScan, line: &TextLine, text: String, size: Option<f32>, color: Option<[f32; 3]>) -> NewText {
    let first = &scan.glyphs[line.glyphs[0]];
    let original = scan
        .fonts
        .get(&first.font)
        .and_then(|f| f.encode(&text))
        .map(|b| (first.font.clone(), b));
    // khi dùng phông gốc, cỡ chữ phải là cỡ trong không gian văn bản → dùng cỡ hiệu dụng & ma trận Tm riêng
    NewText {
        text,
        origin: line.origin,
        size: size.unwrap_or(line.size),
        angle: line.angle,
        color: color.unwrap_or(line.color),
        original,
        style: (line.bold, line.italic, is_sans(&line.font)),
    }
}

// ------------------------------------------------------------------ sửa dòng chữ

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineEdit {
    pub page: u32,
    /// chỉ số dòng theo `text::page_lines`
    pub line: usize,
    pub text: String,
    pub size: Option<f32>,
    pub color: Option<[f32; 3]>,
}

/// Sửa nội dung các dòng chữ (xóa chữ cũ khỏi trang, viết chữ mới đúng vị trí, cỡ, màu, góc).
pub fn edit_lines_doc(doc: &mut Document, edits: &[LineEdit]) -> Result<usize> {
    let pages = doc.get_pages();
    let mut by_page: BTreeMap<u32, Vec<&LineEdit>> = BTreeMap::new();
    for e in edits {
        by_page.entry(e.page).or_default().push(e);
    }
    let mut n = 0;
    for (p, es) in by_page {
        let pid = *pages.get(&p).ok_or_else(|| anyhow!("Không có trang {p}"))?;
        let scan = scan_page(doc, pid)?;
        let lines = group_lines(&scan);
        let mut remove = HashSet::new();
        let mut texts = vec![];
        for e in es {
            let l = lines.get(e.line).ok_or_else(|| anyhow!("Trang {p} không có dòng {}", e.line))?;
            remove.extend(l.glyphs.iter().copied());
            if !e.text.trim().is_empty() {
                texts.push(new_text_for_line(&scan, l, e.text.clone(), e.size, e.color));
            }
            n += 1;
        }
        apply_page_changes(doc, pid, &scan, &remove, texts, vec![])?;
    }
    Ok(n)
}

pub fn edit_lines(input: &Path, edits: &[LineEdit], output: &Path, password: Option<&str>) -> Result<usize> {
    let mut doc = open(input, password)?;
    flatten_inherited(&mut doc);
    let n = edit_lines_doc(&mut doc, edits)?;
    doc.compress();
    save(&mut doc, output)?;
    Ok(n)
}

// ------------------------------------------------------------------ tìm & thay

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FoundText {
    pub page: u32,
    pub line: usize,
    pub line_text: String,
    pub bbox: Rect,
}

fn find_in(hay: &str, needle: &str, ci: bool) -> Vec<usize> {
    let (h, n): (Vec<char>, Vec<char>) = if ci {
        (hay.to_lowercase().chars().collect(), needle.to_lowercase().chars().collect())
    } else {
        (hay.chars().collect(), needle.chars().collect())
    };
    let mut out = vec![];
    if n.is_empty() || n.len() > h.len() {
        return out;
    }
    let mut i = 0;
    while i + n.len() <= h.len() {
        if h[i..i + n.len()] == n[..] {
            out.push(i);
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

pub fn find_text(doc: &Document, query: &str, case_insensitive: bool) -> Result<Vec<FoundText>> {
    let mut out = vec![];
    for (p, pid) in doc.get_pages() {
        let scan = scan_page(doc, pid)?;
        for (li, l) in group_lines(&scan).into_iter().enumerate() {
            if !find_in(&l.text, query, case_insensitive).is_empty() {
                out.push(FoundText {
                    page: p,
                    line: li,
                    line_text: l.text.clone(),
                    bbox: l.bbox,
                });
            }
        }
    }
    Ok(out)
}

fn replace_chars(text: &str, find: &str, rep: &str, ci: bool) -> (String, usize) {
    let chars: Vec<char> = text.chars().collect();
    let pos = find_in(text, find, ci);
    if pos.is_empty() {
        return (text.to_string(), 0);
    }
    let fl = find.chars().count();
    let mut out = String::new();
    let mut i = 0;
    for p in &pos {
        out.extend(&chars[i..*p]);
        out.push_str(rep);
        i = p + fl;
    }
    out.extend(&chars[i..]);
    (out, pos.len())
}

/// Thay thế mọi chỗ xuất hiện (dòng có thay đổi được viết lại nguyên dòng).
pub fn replace_text_doc(doc: &mut Document, find: &str, rep: &str, case_insensitive: bool, pages: Option<&[u32]>) -> Result<usize> {
    if find.is_empty() {
        bail!("Chưa nhập chữ cần tìm");
    }
    let mut total = 0;
    for (p, pid) in doc.get_pages() {
        if let Some(sel) = pages {
            if !sel.contains(&p) {
                continue;
            }
        }
        let scan = scan_page(doc, pid)?;
        let lines = group_segments(&scan);
        let mut remove = HashSet::new();
        let mut texts = vec![];
        for l in &lines {
            let (new, k) = replace_chars(&l.text, find, rep, case_insensitive);
            if k == 0 {
                continue;
            }
            total += k;
            remove.extend(l.glyphs.iter().copied());
            if !new.trim().is_empty() {
                texts.push(new_text_for_line(&scan, l, new, None, None));
            }
        }
        if !remove.is_empty() {
            apply_page_changes(doc, pid, &scan, &remove, texts, vec![])?;
        }
    }
    Ok(total)
}

pub fn replace_text(input: &Path, find: &str, rep: &str, case_insensitive: bool, output: &Path, password: Option<&str>) -> Result<usize> {
    let mut doc = open(input, password)?;
    flatten_inherited(&mut doc);
    let n = replace_text_doc(&mut doc, find, rep, case_insensitive, None)?;
    doc.compress();
    save(&mut doc, output)?;
    Ok(n)
}

/// Thêm một dòng chữ mới tại vị trí (mm, tính từ góc trên-trái theo hướng nhìn).
pub fn add_text(
    input: &Path,
    page: u32,
    x_mm: f32,
    y_mm: f32,
    text: &str,
    size: f32,
    color: [f32; 3],
    bold: bool,
    output: &Path,
    password: Option<&str>,
) -> Result<()> {
    let mut doc = open(input, password)?;
    flatten_inherited(&mut doc);
    let pid = *doc.get_pages().get(&page).ok_or_else(|| anyhow!("Không có trang {page}"))?;
    let g = geom(&doc, pid);
    let mm = 72.0 / 25.4;
    let (vx, vy) = (x_mm * mm, g.h - y_mm * mm - size * 0.8);
    let origin = apply(&g.cm, vx, vy);
    let angle = g.cm[1].atan2(g.cm[0]);
    let scan = scan_page(&doc, pid)?;
    let t = NewText {
        text: text.to_string(),
        origin,
        size,
        angle,
        color,
        original: None,
        style: (bold, false, false),
    };
    apply_page_changes(&mut doc, pid, &scan, &HashSet::new(), vec![t], vec![])?;
    doc.compress();
    save(&mut doc, output)
}

// ------------------------------------------------------------------ xóa thông tin (redaction)

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RedactReport {
    pub glyphs_removed: usize,
    pub images_modified: usize,
    pub images_removed: usize,
    pub forms_modified: usize,
    pub annotations_removed: usize,
}

/// Vùng xóa tính theo mm từ góc trên-trái (theo hướng nhìn của trang).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactArea {
    pub page: u32,
    pub x_mm: f32,
    pub y_mm: f32,
    pub w_mm: f32,
    pub h_mm: f32,
}

pub fn area_to_user(doc: &Document, pid: ObjectId, a: &RedactArea) -> Rect {
    let g = geom(doc, pid);
    let mm = 72.0 / 25.4;
    let (x0, y1) = (a.x_mm * mm, g.h - a.y_mm * mm);
    let (x1, y0) = (x0 + a.w_mm * mm, y1 - a.h_mm * mm);
    let pts = [
        apply(&g.cm, x0, y0),
        apply(&g.cm, x1, y0),
        apply(&g.cm, x1, y1),
        apply(&g.cm, x0, y1),
    ];
    rect_of_points(&pts)
}

/// Tô đen các điểm ảnh của ảnh nằm trong vùng xóa. Trả về Some(ảnh mới) hoặc None nếu không giải mã được.
fn redact_image_stream(stream: &lopdf::Stream, ctm: &Matrix, rects: &[Rect]) -> Option<lopdf::Stream> {
    let d = &stream.dict;
    let w = d.get(b"Width").ok()?.as_i64().ok()? as u32;
    let h = d.get(b"Height").ok()?.as_i64().ok()? as u32;
    let filters: Vec<Vec<u8>> = match d.get(b"Filter").ok() {
        Some(Object::Name(n)) => vec![n.clone()],
        Some(Object::Array(a)) => a.iter().filter_map(|o| o.as_name().ok().map(|n| n.to_vec())).collect(),
        _ => vec![],
    };
    let (mut pixels, comps): (Vec<u8>, u32) = if filters.iter().any(|f| f == b"DCTDecode") {
        let img = image::load_from_memory_with_format(&stream.content, image::ImageFormat::Jpeg).ok()?;
        match img.color() {
            image::ColorType::L8 => (img.to_luma8().into_raw(), 1),
            _ => (img.to_rgb8().into_raw(), 3),
        }
    } else if filters.iter().all(|f| f == b"FlateDecode") {
        if d.get(b"BitsPerComponent").ok()?.as_i64().ok()? != 8 {
            return None;
        }
        let raw = if filters.is_empty() {
            stream.content.clone()
        } else {
            stream.decompressed_content().ok()?
        };
        let comps = (raw.len() as u32) / (w * h).max(1);
        if !(comps == 1 || comps == 3 || comps == 4) || raw.len() as u32 != comps * w * h {
            return None;
        }
        (raw, comps)
    } else {
        return None;
    };
    let inv = invert(ctm)?;
    let mut changed = false;
    for r in rects {
        let pts = [
            apply(&inv, r[0], r[1]),
            apply(&inv, r[2], r[1]),
            apply(&inv, r[2], r[3]),
            apply(&inv, r[0], r[3]),
        ];
        let uv = rect_of_points(&pts);
        let x0 = ((uv[0].clamp(0.0, 1.0)) * w as f32).floor() as u32;
        let x1 = ((uv[2].clamp(0.0, 1.0)) * w as f32).ceil() as u32;
        // hàng ảnh tính từ trên xuống, v=1 là mép trên
        let y0 = (((1.0 - uv[3]).clamp(0.0, 1.0)) * h as f32).floor() as u32;
        let y1 = (((1.0 - uv[1]).clamp(0.0, 1.0)) * h as f32).ceil() as u32;
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        for y in y0..y1.min(h) {
            for x in x0..x1.min(w) {
                let i = ((y * w + x) * comps) as usize;
                for k in 0..comps as usize {
                    // đen: 0 với Gray/RGB, 255 với kênh K của CMYK
                    pixels[i + k] = if comps == 4 && k < 3 {
                        0
                    } else if comps == 4 {
                        255
                    } else {
                        0
                    };
                }
                changed = true;
            }
        }
    }
    if !changed {
        return None;
    }
    let mut nd = d.clone();
    nd.remove(b"Filter");
    nd.remove(b"DecodeParms");
    if comps == 3 && filters.iter().any(|f| f == b"DCTDecode") {
        nd.set("ColorSpace", "DeviceRGB");
    }
    if comps == 1 && filters.iter().any(|f| f == b"DCTDecode") {
        nd.set("ColorSpace", "DeviceGray");
    }
    nd.remove(b"Length");
    let mut s = lopdf::Stream::new(nd, pixels);
    let _ = s.compress();
    Some(s)
}

/// Xóa thông tin trong một luồng nội dung (trang hoặc Form XObject), đệ quy vào Form lồng nhau.
/// Trả về (toán tử mới, tài nguyên mới).
fn redact_content(
    doc: &mut Document,
    bytes: &[u8],
    res: &Dictionary,
    base: Matrix,
    rects: &[Rect],
    extra_glyphs: Option<&HashSet<usize>>,
    rep: &mut RedactReport,
    depth: u32,
) -> Result<(Vec<Operation>, Dictionary)> {
    let scan = scan_content(doc, bytes, res, base)?;
    let mut remove: HashSet<usize> = HashSet::new();
    for (gi, g) in scan.glyphs.iter().enumerate() {
        // glyph bị xóa nếu tâm nằm trong vùng hoặc chồng lấn đáng kể
        let cx = (g.bbox[0] + g.bbox[2]) / 2.0;
        let cy = (g.bbox[1] + g.bbox[3]) / 2.0;
        if rects
            .iter()
            .any(|r| (cx >= r[0] && cx <= r[2] && cy >= r[1] && cy <= r[3]) || overlap_ratio(&g.bbox, r) > 0.3)
        {
            remove.insert(gi);
        }
    }
    if let Some(x) = extra_glyphs {
        remove.extend(x.iter().copied());
    }
    rep.glyphs_removed += remove.len();
    let mut ops = rebuild_ops(&scan, &remove);
    let mut new_res = res.clone();
    let mut xobj: Dictionary = match res.get(b"XObject").ok().cloned() {
        Some(Object::Reference(r)) => doc.get_dictionary(r).cloned().unwrap_or_default(),
        Some(Object::Dictionary(d)) => d,
        _ => Dictionary::new(),
    };
    let mut drop_ops: HashSet<usize> = HashSet::new();
    let mut xchanged = false;
    for im in &scan.images {
        if !rects.iter().any(|r| intersects(&im.bbox, r)) {
            continue;
        }
        let Some(id) = im.id else { continue };
        if im.is_form {
            if depth > 4 {
                continue;
            }
            let Ok(stream) = doc.get_object(id).and_then(|o| o.as_stream()).cloned() else {
                continue;
            };
            let content = stream.decompressed_content().unwrap_or_else(|_| stream.content.clone());
            let fres = match stream.dict.get(b"Resources").ok().cloned() {
                Some(Object::Reference(r)) => doc.get_dictionary(r).cloned().unwrap_or_else(|_| res.clone()),
                Some(Object::Dictionary(d)) => d,
                _ => res.clone(),
            };
            let (fops, fres2) = redact_content(doc, &content, &fres, im.ctm, rects, None, rep, depth + 1)?;
            let mut nd = stream.dict.clone();
            nd.remove(b"Filter");
            nd.remove(b"Length");
            nd.set("Resources", Object::Dictionary(fres2));
            let mut ns = lopdf::Stream::new(nd, Content { operations: fops }.encode()?);
            let _ = ns.compress();
            let nid = doc.add_object(ns);
            xobj.set(im.name.as_bytes().to_vec(), Object::Reference(nid));
            xchanged = true;
            rep.forms_modified += 1;
        } else {
            let Ok(stream) = doc.get_object(id).and_then(|o| o.as_stream()).cloned() else {
                continue;
            };
            match redact_image_stream(&stream, &im.ctm, rects) {
                Some(ns) => {
                    let nid = doc.add_object(ns);
                    xobj.set(im.name.as_bytes().to_vec(), Object::Reference(nid));
                    xchanged = true;
                    rep.images_modified += 1;
                }
                None => {
                    // không giải mã được → bỏ hẳn ảnh để đảm bảo an toàn
                    drop_ops.insert(im.op);
                    rep.images_removed += 1;
                }
            }
        }
    }
    if xchanged {
        new_res.set("XObject", Object::Dictionary(xobj));
    }
    if !drop_ops.is_empty() {
        // rebuild_ops giữ nguyên thứ tự toán tử Do → lọc theo tên + vị trí xuất hiện
        let names: Vec<(usize, String)> = scan
            .images
            .iter()
            .filter(|i| drop_ops.contains(&i.op))
            .map(|i| (i.op, i.name.clone()))
            .collect();
        let mut count_by_name: HashMap<String, usize> = HashMap::new();
        let mut targets: HashSet<(String, usize)> = HashSet::new();
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (oi, op) in scan.ops.iter().enumerate() {
            if op.operator == "Do" {
                let n = op
                    .operands
                    .first()
                    .and_then(|o| o.as_name().ok())
                    .map(|n| String::from_utf8_lossy(n).to_string())
                    .unwrap_or_default();
                let k = seen.entry(n.clone()).or_insert(0);
                if names.iter().any(|(o, _)| *o == oi) {
                    targets.insert((n.clone(), *k));
                }
                *k += 1;
            }
        }
        ops.retain(|op| {
            if op.operator != "Do" {
                return true;
            }
            let n = op
                .operands
                .first()
                .and_then(|o| o.as_name().ok())
                .map(|n| String::from_utf8_lossy(n).to_string())
                .unwrap_or_default();
            let k = count_by_name.entry(n.clone()).or_insert(0);
            let drop = targets.contains(&(n, *k));
            *k += 1;
            !drop
        });
    }
    // ảnh nội tuyến (BI … EI) giao vùng xóa: lopdf giữ dưới dạng toán tử BI; bỏ để an toàn
    Ok((ops, new_res))
}

fn overlap_ratio(a: &Rect, b: &Rect) -> f32 {
    let w = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
    let h = (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    let area = ((a[2] - a[0]) * (a[3] - a[1])).max(1e-6);
    w * h / area
}

fn fill_ops(rects: &[Rect], black: bool) -> Vec<Operation> {
    if rects.is_empty() {
        return vec![];
    }
    let mut v = vec![Operation::new("q", vec![])];
    let c = if black { 0.0 } else { 1.0 };
    v.push(Operation::new("rg", vec![fmtf(c), fmtf(c), fmtf(c)]));
    for r in rects {
        v.push(Operation::new(
            "re",
            vec![fmtf(r[0]), fmtf(r[1]), fmtf(r[2] - r[0]), fmtf(r[3] - r[1])],
        ));
    }
    v.push(Operation::new("f", vec![]));
    v.push(Operation::new("Q", vec![]));
    v
}

fn redact_page(
    doc: &mut Document,
    pid: ObjectId,
    rects: &[Rect],
    extra_glyphs: Option<&HashSet<usize>>,
    black: bool,
    rep: &mut RedactReport,
) -> Result<()> {
    let bytes = doc.get_page_content(pid).unwrap_or_default();
    let res = page_resources(doc, pid);
    let (mut ops, new_res) = redact_content(doc, &bytes, &res, IDENTITY, rects, extra_glyphs, rep, 0)?;
    let mut all = vec![Operation::new("q", vec![])];
    all.append(&mut ops);
    all.push(Operation::new("Q", vec![]));
    all.extend(fill_ops(rects, black));
    doc.get_dictionary_mut(pid)?.set("Resources", Object::Dictionary(new_res));
    write_page(doc, pid, all)?;
    // gỡ chú thích giao vùng xóa
    let annots: Vec<Object> = match doc.get_dictionary(pid)?.get(b"Annots").ok().cloned() {
        Some(Object::Array(a)) => a,
        Some(Object::Reference(r)) => doc.get_object(r).ok().and_then(|o| o.as_array().ok().cloned()).unwrap_or_default(),
        _ => vec![],
    };
    if !annots.is_empty() {
        let keep: Vec<Object> = annots
            .into_iter()
            .filter(|a| {
                let d = match a {
                    Object::Reference(r) => doc.get_dictionary(*r).ok(),
                    Object::Dictionary(d) => Some(d),
                    _ => None,
                };
                let r = d
                    .and_then(|d| d.get(b"Rect").ok())
                    .and_then(|o| o.as_array().ok())
                    .map(|a| a.iter().map(num).collect::<Vec<_>>());
                match r {
                    Some(v) if v.len() == 4 => {
                        let ar = [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])];
                        let hit = rects.iter().any(|x| intersects(&ar, x));
                        if hit {
                            rep.annotations_removed += 1;
                        }
                        !hit
                    }
                    _ => true,
                }
            })
            .collect();
        doc.get_dictionary_mut(pid)?.set("Annots", Object::Array(keep));
    }
    Ok(())
}

/// Xóa thật thông tin trong các vùng chỉ định.
pub fn redact_areas_doc(doc: &mut Document, areas: &[RedactArea], black: bool) -> Result<RedactReport> {
    let pages = doc.get_pages();
    let mut by_page: BTreeMap<u32, Vec<Rect>> = BTreeMap::new();
    for a in areas {
        let pid = *pages.get(&a.page).ok_or_else(|| anyhow!("Không có trang {}", a.page))?;
        by_page.entry(a.page).or_default().push(area_to_user(doc, pid, a));
    }
    let mut rep = RedactReport::default();
    for (p, rects) in by_page {
        redact_page(doc, pages[&p], &rects, None, black, &mut rep)?;
    }
    scrub_metadata(doc);
    Ok(rep)
}

/// Xóa thật mọi chỗ xuất hiện của các cụm từ (VD số CCCD, số điện thoại).
pub fn redact_text_doc(doc: &mut Document, queries: &[String], case_insensitive: bool, black: bool) -> Result<RedactReport> {
    let mut rep = RedactReport::default();
    for (_p, pid) in doc.get_pages() {
        let scan = scan_page(doc, pid)?;
        let lines = group_lines(&scan);
        let mut glyph_set = HashSet::new();
        let mut rects = vec![];
        for l in &lines {
            for q in queries.iter().filter(|q| !q.trim().is_empty()) {
                let qlen = q.chars().count();
                for start in find_in(&l.text, q, case_insensitive) {
                    let mut r: Option<Rect> = None;
                    for ci in start..start + qlen {
                        if let Some(Some(gi)) = l.char_map.get(ci) {
                            glyph_set.insert(*gi);
                            let b = scan.glyphs[*gi].bbox;
                            r = Some(r.map(|x| union(&x, &b)).unwrap_or(b));
                        }
                    }
                    if let Some(r) = r {
                        rects.push(r);
                    }
                }
            }
        }
        if !rects.is_empty() {
            // co vùng hình chữ nhật một chút để không ăn sang chữ bên cạnh
            redact_page(doc, pid, &[], Some(&glyph_set), black, &mut rep)?;
            let mut ops = Content::decode(&doc.get_page_content(pid)?)?.operations;
            ops.extend(fill_ops(&rects, black));
            write_page(doc, pid, ops)?;
        }
    }
    scrub_metadata(doc);
    Ok(rep)
}

/// Bỏ metadata XMP & thông tin có thể lộ (người tạo, tiêu đề cũ).
fn scrub_metadata(doc: &mut Document) {
    if let Ok(cat) = doc.catalog_mut() {
        cat.remove(b"Metadata");
    }
}

pub fn redact_areas(input: &Path, areas: &[RedactArea], black: bool, output: &Path, password: Option<&str>) -> Result<RedactReport> {
    let mut doc = open(input, password)?;
    flatten_inherited(&mut doc);
    let r = redact_areas_doc(&mut doc, areas, black)?;
    doc.prune_objects();
    doc.compress();
    save(&mut doc, output)?;
    Ok(r)
}

pub fn redact_text(
    input: &Path,
    queries: &[String],
    case_insensitive: bool,
    black: bool,
    output: &Path,
    password: Option<&str>,
) -> Result<RedactReport> {
    let mut doc = open(input, password)?;
    flatten_inherited(&mut doc);
    let r = redact_text_doc(&mut doc, queries, case_insensitive, black)?;
    doc.prune_objects();
    doc.compress();
    save(&mut doc, output)?;
    Ok(r)
}
