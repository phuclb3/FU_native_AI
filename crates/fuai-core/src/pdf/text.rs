//! Bộ thông dịch luồng nội dung PDF: giải mã phông, xác định vị trí từng ký tự (glyph),
//! gom thành dòng chữ. Là nền tảng cho Sửa chữ, Tìm & thay, Xóa thông tin (redact) và OCR.

use anyhow::Result;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Encoding, Object, ObjectId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub type Matrix = [f32; 6];
pub const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// m1 × m2 (áp m1 trước rồi m2)
pub fn mul(m1: &Matrix, m2: &Matrix) -> Matrix {
    [
        m1[0] * m2[0] + m1[1] * m2[2],
        m1[0] * m2[1] + m1[1] * m2[3],
        m1[2] * m2[0] + m1[3] * m2[2],
        m1[2] * m2[1] + m1[3] * m2[3],
        m1[4] * m2[0] + m1[5] * m2[2] + m2[4],
        m1[4] * m2[1] + m1[5] * m2[3] + m2[5],
    ]
}

pub fn apply(m: &Matrix, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

pub fn invert(m: &Matrix) -> Option<Matrix> {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-9 {
        return None;
    }
    let a = m[3] / det;
    let b = -m[1] / det;
    let c = -m[2] / det;
    let d = m[0] / det;
    Some([a, b, c, d, -(m[4] * a + m[5] * c), -(m[4] * b + m[5] * d)])
}

pub fn num(o: &Object) -> f32 {
    match o {
        Object::Integer(i) => *i as f32,
        Object::Real(r) => *r,
        _ => 0.0,
    }
}

/// Hình chữ nhật [x0, y0, x1, y1] trong hệ tọa độ trang (user space).
pub type Rect = [f32; 4];

pub fn rect_of_points(pts: &[(f32, f32)]) -> Rect {
    let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for (x, y) in pts {
        r[0] = r[0].min(*x);
        r[1] = r[1].min(*y);
        r[2] = r[2].max(*x);
        r[3] = r[3].max(*y);
    }
    r
}

pub fn intersects(a: &Rect, b: &Rect) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

pub fn union(a: &Rect, b: &Rect) -> Rect {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

// ------------------------------------------------------------------ phông

/// Phông của tài liệu PDF, đủ để giải mã chữ và tính độ rộng.
#[derive(Debug, Clone, Default)]
pub struct PdfFont {
    pub two_byte: bool,
    pub to_unicode: HashMap<u32, String>,
    pub widths: HashMap<u32, f32>,
    pub default_width: f32,
    pub base_font: String,
    pub bold: bool,
    pub italic: bool,
    /// ký tự → mã (để viết lại bằng chính phông gốc nếu đủ ký tự)
    pub reverse: HashMap<char, u32>,
}

fn glyph_name_to_char(name: &str) -> Option<char> {
    if name.chars().count() == 1 {
        return name.chars().next();
    }
    if let Some(h) = name.strip_prefix("uni") {
        if h.len() >= 4 {
            return u32::from_str_radix(&h[..4], 16).ok().and_then(char::from_u32);
        }
    }
    if let Some(h) = name.strip_prefix('u') {
        if (4..=6).contains(&h.len()) {
            if let Ok(v) = u32::from_str_radix(h, 16) {
                return char::from_u32(v);
            }
        }
    }
    let c = match name {
        "space" => ' ',
        "exclam" => '!',
        "quotedbl" => '"',
        "numbersign" => '#',
        "dollar" => '$',
        "percent" => '%',
        "ampersand" => '&',
        "quotesingle" | "quoteright" => '\'',
        "parenleft" => '(',
        "parenright" => ')',
        "asterisk" => '*',
        "plus" => '+',
        "comma" => ',',
        "hyphen" | "minus" => '-',
        "period" => '.',
        "slash" => '/',
        "zero" => '0',
        "one" => '1',
        "two" => '2',
        "three" => '3',
        "four" => '4',
        "five" => '5',
        "six" => '6',
        "seven" => '7',
        "eight" => '8',
        "nine" => '9',
        "colon" => ':',
        "semicolon" => ';',
        "less" => '<',
        "equal" => '=',
        "greater" => '>',
        "question" => '?',
        "at" => '@',
        "bracketleft" => '[',
        "backslash" => '\\',
        "bracketright" => ']',
        "underscore" => '_',
        "quoteleft" => '‘',
        "quotedblleft" => '“',
        "quotedblright" => '”',
        "endash" => '–',
        "emdash" => '—',
        "bullet" => '•',
        "Dcroat" => 'Đ',
        "dcroat" => 'đ',
        _ => return None,
    };
    Some(c)
}

/// Phân tích CMap ToUnicode (bfchar, bfrange).
pub fn parse_tounicode(data: &[u8]) -> HashMap<u32, String> {
    let s = String::from_utf8_lossy(data);
    let mut map = HashMap::new();
    let hex_to_u32 = |h: &str| u32::from_str_radix(h, 16).ok();
    let hex_to_string = |h: &str| -> String {
        let units: Vec<u16> = (0..h.len() / 4)
            .filter_map(|i| u16::from_str_radix(&h[i * 4..i * 4 + 4], 16).ok())
            .collect();
        String::from_utf16_lossy(&units)
    };
    // tách token
    let mut toks: Vec<String> = vec![];
    let mut cur = String::new();
    let mut in_hex = false;
    for ch in s.chars() {
        match ch {
            '<' if !in_hex => {
                if !cur.is_empty() {
                    toks.push(std::mem::take(&mut cur));
                }
                in_hex = true;
                cur.push('<');
            }
            '>' if in_hex => {
                cur.push('>');
                toks.push(std::mem::take(&mut cur));
                in_hex = false;
            }
            '[' | ']' if !in_hex => {
                if !cur.is_empty() {
                    toks.push(std::mem::take(&mut cur));
                }
                toks.push(ch.to_string());
            }
            c if c.is_whitespace() && !in_hex => {
                if !cur.is_empty() {
                    toks.push(std::mem::take(&mut cur));
                }
            }
            c => {
                if !(in_hex && c.is_whitespace()) {
                    cur.push(c)
                }
            }
        }
    }
    if !cur.is_empty() {
        toks.push(cur);
    }
    let hex = |t: &str| -> Option<String> { t.strip_prefix('<').and_then(|x| x.strip_suffix('>')).map(String::from) };
    let mut i = 0;
    while i < toks.len() {
        match toks[i].as_str() {
            "beginbfchar" => {
                i += 1;
                while i + 1 < toks.len() && toks[i] != "endbfchar" {
                    if let (Some(a), Some(b)) = (hex(&toks[i]), hex(&toks[i + 1])) {
                        if let Some(code) = hex_to_u32(&a) {
                            map.insert(code, hex_to_string(&b));
                        }
                    }
                    i += 2;
                }
            }
            "beginbfrange" => {
                i += 1;
                while i + 2 < toks.len() && toks[i] != "endbfrange" {
                    let (Some(a), Some(b)) = (
                        hex(&toks[i]).and_then(|x| hex_to_u32(&x)),
                        hex(&toks[i + 1]).and_then(|x| hex_to_u32(&x)),
                    ) else {
                        i += 1;
                        continue;
                    };
                    if toks[i + 2] == "[" {
                        let mut j = i + 3;
                        let mut code = a;
                        while j < toks.len() && toks[j] != "]" {
                            if let Some(h) = hex(&toks[j]) {
                                map.insert(code, hex_to_string(&h));
                            }
                            code += 1;
                            j += 1;
                        }
                        i = j + 1;
                    } else if let Some(h) = hex(&toks[i + 2]) {
                        let base: Vec<u16> = (0..h.len() / 4)
                            .filter_map(|k| u16::from_str_radix(&h[k * 4..k * 4 + 4], 16).ok())
                            .collect();
                        for (k, code) in (a..=b.min(a + 65535)).enumerate() {
                            let mut u = base.clone();
                            if let Some(last) = u.last_mut() {
                                *last = last.wrapping_add(k as u16);
                            }
                            map.insert(code, String::from_utf16_lossy(&u));
                        }
                        i += 3;
                    } else {
                        i += 3;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    map
}

fn deref<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    match o {
        Object::Reference(r) => doc.get_object(*r).unwrap_or(o),
        _ => o,
    }
}

fn dict_of<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    deref(doc, o).as_dict().ok()
}

impl PdfFont {
    pub fn load(doc: &Document, f: &Dictionary) -> PdfFont {
        let mut font = PdfFont {
            default_width: 500.0,
            ..Default::default()
        };
        font.base_font = f
            .get(b"BaseFont")
            .ok()
            .and_then(|o| o.as_name().ok())
            .map(|n| String::from_utf8_lossy(n).to_string())
            .unwrap_or_default();
        let bl = font.base_font.to_lowercase();
        font.bold = bl.contains("bold") || bl.contains("black") || bl.contains("heavy") || bl.contains(",bd");
        font.italic = bl.contains("italic") || bl.contains("oblique");
        let subtype = f.get(b"Subtype").ok().and_then(|o| o.as_name().ok()).unwrap_or(b"");
        font.two_byte = subtype == b"Type0";
        if let Some(tu) = f.get(b"ToUnicode").ok().map(|o| deref(doc, o)).and_then(|o| o.as_stream().ok()) {
            let data = tu.decompressed_content().unwrap_or_else(|_| tu.content.clone());
            font.to_unicode = parse_tounicode(&data);
        }
        if font.two_byte {
            if let Some(desc) = f
                .get(b"DescendantFonts")
                .ok()
                .map(|o| deref(doc, o))
                .and_then(|o| o.as_array().ok())
                .and_then(|a| a.first())
                .and_then(|o| dict_of(doc, o))
            {
                font.default_width = desc.get(b"DW").map(num).unwrap_or(1000.0);
                if let Some(w) = desc.get(b"W").ok().map(|o| deref(doc, o)).and_then(|o| o.as_array().ok()) {
                    let mut i = 0;
                    while i < w.len() {
                        let first = num(deref(doc, &w[i])) as u32;
                        match w.get(i + 1).map(|o| deref(doc, o)) {
                            Some(Object::Array(ws)) => {
                                for (k, x) in ws.iter().enumerate() {
                                    font.widths.insert(first + k as u32, num(deref(doc, x)));
                                }
                                i += 2;
                            }
                            Some(o) => {
                                let last = num(o) as u32;
                                let wv = w.get(i + 2).map(|x| num(deref(doc, x))).unwrap_or(1000.0);
                                for c in first..=last.min(first + 65535) {
                                    font.widths.insert(c, wv);
                                }
                                i += 3;
                            }
                            None => break,
                        }
                    }
                }
            }
        } else {
            let first = f.get(b"FirstChar").map(num).unwrap_or(0.0) as u32;
            if let Some(ws) = f.get(b"Widths").ok().map(|o| deref(doc, o)).and_then(|o| o.as_array().ok()) {
                for (k, x) in ws.iter().enumerate() {
                    font.widths.insert(first + k as u32, num(deref(doc, x)));
                }
            }
            let (avg, sp) = if bl.contains("courier") {
                (600.0, 600.0)
            } else if bl.contains("helvetica") || bl.contains("arial") {
                (556.0, 278.0)
            } else {
                (500.0, 250.0)
            };
            font.default_width = avg;
            if font.widths.is_empty() {
                font.widths.insert(32, sp);
            }
            // bảng mã 1 byte khi không có ToUnicode
            if font.to_unicode.is_empty() || font.to_unicode.len() < 10 {
                let mut base: Vec<Option<String>> = vec![None; 256];
                if let Ok(Encoding::OneByteEncoding(_)) = f.get_font_encoding(doc) {
                    if let Ok(enc) = f.get_font_encoding(doc) {
                        for c in 0..256u32 {
                            if let Ok(s) = enc.bytes_to_string(&[c as u8]) {
                                if !s.is_empty() && s != "\u{fffd}" {
                                    base[c as usize] = Some(s);
                                }
                            }
                        }
                    }
                } else {
                    for c in 32..127u32 {
                        base[c as usize] = Some((c as u8 as char).to_string());
                    }
                }
                // Differences
                if let Some(ed) = f.get(b"Encoding").ok().and_then(|o| dict_of(doc, o)) {
                    if let Some(diff) = ed.get(b"Differences").ok().map(|o| deref(doc, o)).and_then(|o| o.as_array().ok()) {
                        let mut code = 0u32;
                        for d in diff {
                            match d {
                                Object::Integer(i) => code = *i as u32,
                                Object::Name(n) => {
                                    if let Some(ch) = glyph_name_to_char(&String::from_utf8_lossy(n)) {
                                        if (code as usize) < 256 {
                                            base[code as usize] = Some(ch.to_string());
                                        }
                                    }
                                    code += 1;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                for (c, s) in base.into_iter().enumerate() {
                    if let Some(s) = s {
                        font.to_unicode.entry(c as u32).or_insert(s);
                    }
                }
            }
        }
        for (code, s) in &font.to_unicode {
            let mut it = s.chars();
            if let (Some(c), None) = (it.next(), it.next()) {
                font.reverse.entry(c).or_insert(*code);
            }
        }
        font
    }

    /// Tách chuỗi byte thành các mã ký tự.
    pub fn codes(&self, bytes: &[u8]) -> Vec<u32> {
        if self.two_byte {
            bytes
                .chunks(2)
                .map(|c| {
                    if c.len() == 2 {
                        (c[0] as u32) << 8 | c[1] as u32
                    } else {
                        c[0] as u32
                    }
                })
                .collect()
        } else {
            bytes.iter().map(|b| *b as u32).collect()
        }
    }

    pub fn code_bytes(&self, code: u32) -> Vec<u8> {
        if self.two_byte {
            vec![(code >> 8) as u8, code as u8]
        } else {
            vec![code as u8]
        }
    }

    pub fn unicode(&self, code: u32) -> String {
        self.to_unicode.get(&code).cloned().unwrap_or_else(|| {
            if self.two_byte {
                "\u{fffd}".into()
            } else {
                (code as u8 as char).to_string()
            }
        })
    }

    pub fn width(&self, code: u32) -> f32 {
        self.widths.get(&code).copied().unwrap_or(self.default_width)
    }

    /// Mã hóa lại chuỗi bằng chính phông này (None nếu thiếu ký tự).
    pub fn encode(&self, text: &str) -> Option<Vec<u8>> {
        let mut out = vec![];
        for c in text.chars() {
            let code = self.reverse.get(&c)?;
            out.extend(self.code_bytes(*code));
        }
        Some(out)
    }
}

// ------------------------------------------------------------------ thông dịch nội dung

/// Một ký tự đã định vị.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Glyph {
    /// chỉ số toán tử trong luồng nội dung
    pub op: usize,
    /// vị trí phần tử trong mảng TJ (0 cho Tj)
    pub elem: usize,
    /// vị trí mã ký tự trong chuỗi
    pub idx: usize,
    pub code: u32,
    pub text: String,
    pub bbox: Rect,
    /// điểm gốc (đường chân chữ) trong user space
    pub origin: (f32, f32),
    /// độ dịch chuyển theo đơn vị TJ (nghìn em) để thay thế giữ nguyên vị trí
    pub tj_adv: f32,
    pub font: String,
    pub size: f32,
    /// cỡ chữ hiệu dụng sau biến đổi (pt)
    pub eff_size: f32,
    /// góc của đường chân chữ (radian)
    pub angle: f32,
    pub color: [f32; 3],
    pub render_mode: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImagePlacement {
    pub op: usize,
    pub name: String,
    pub id: Option<ObjectId>,
    pub ctm: Matrix,
    pub bbox: Rect,
    pub is_form: bool,
}

#[derive(Default, Clone)]
struct GState {
    ctm: Matrix,
    fill: [f32; 3],
    tc: f32,
    tw: f32,
    th: f32,
    tl: f32,
    ts: f32,
    tr: i64,
    font: String,
    size: f32,
}

pub struct PageScan {
    pub ops: Vec<Operation>,
    pub glyphs: Vec<Glyph>,
    pub images: Vec<ImagePlacement>,
    pub fonts: HashMap<String, PdfFont>,
}

pub fn page_resources(doc: &Document, pid: ObjectId) -> Dictionary {
    let mut cur = doc.get_dictionary(pid).ok();
    for _ in 0..32 {
        let Some(d) = cur else { break };
        if let Ok(r) = d.get(b"Resources") {
            if let Some(rd) = dict_of(doc, r) {
                return rd.clone();
            }
        }
        cur = d
            .get(b"Parent")
            .ok()
            .and_then(|p| p.as_reference().ok())
            .and_then(|p| doc.get_dictionary(p).ok());
    }
    Dictionary::new()
}

pub fn load_fonts(doc: &Document, res: &Dictionary) -> HashMap<String, PdfFont> {
    let mut m = HashMap::new();
    if let Some(fd) = res.get(b"Font").ok().and_then(|o| dict_of(doc, o)) {
        for (k, v) in fd.iter() {
            if let Some(f) = dict_of(doc, v) {
                m.insert(String::from_utf8_lossy(k).to_string(), PdfFont::load(doc, f));
            }
        }
    }
    m
}

fn color_from(ops: &[Object]) -> Option<[f32; 3]> {
    let v: Vec<f32> = ops.iter().map(num).collect();
    match v.len() {
        1 => Some([v[0]; 3]),
        3 => Some([v[0], v[1], v[2]]),
        4 => Some([
            (1.0 - v[0]) * (1.0 - v[3]),
            (1.0 - v[1]) * (1.0 - v[3]),
            (1.0 - v[2]) * (1.0 - v[3]),
        ]),
        _ => None,
    }
}

/// Thông dịch luồng nội dung với ma trận ban đầu `base`.
pub fn scan_content(doc: &Document, bytes: &[u8], res: &Dictionary, base: Matrix) -> Result<PageScan> {
    let content = Content::decode(bytes).map_err(|e| anyhow::anyhow!("Không đọc được nội dung trang: {e}"))?;
    let fonts = load_fonts(doc, res);
    let xobjects: HashMap<String, (Option<ObjectId>, bool)> = res
        .get(b"XObject")
        .ok()
        .and_then(|o| dict_of(doc, o))
        .map(|xd| {
            xd.iter()
                .map(|(k, v)| {
                    let id = v.as_reference().ok();
                    let is_form = deref(doc, v)
                        .as_stream()
                        .ok()
                        .and_then(|s| s.dict.get(b"Subtype").ok())
                        .and_then(|o| o.as_name().ok())
                        .map(|n| n == b"Form")
                        .unwrap_or(false);
                    (String::from_utf8_lossy(k).to_string(), (id, is_form))
                })
                .collect()
        })
        .unwrap_or_default();

    let mut st = GState {
        ctm: base,
        th: 1.0,
        ..Default::default()
    };
    let mut stack: Vec<GState> = vec![];
    let mut tm = IDENTITY;
    let mut tlm = IDENTITY;
    let mut glyphs = vec![];
    let mut images = vec![];

    for (oi, op) in content.operations.iter().enumerate() {
        let o = &op.operands;
        match op.operator.as_str() {
            "q" => stack.push(st.clone()),
            "Q" => {
                if let Some(s) = stack.pop() {
                    st = s;
                }
            }
            "cm" if o.len() == 6 => {
                let m = [num(&o[0]), num(&o[1]), num(&o[2]), num(&o[3]), num(&o[4]), num(&o[5])];
                st.ctm = mul(&m, &st.ctm);
            }
            "rg" | "g" | "k" | "sc" | "scn" => {
                if let Some(c) = color_from(o) {
                    st.fill = c;
                }
            }
            "BT" => {
                tm = IDENTITY;
                tlm = IDENTITY;
            }
            "Tf" if o.len() == 2 => {
                st.font = o[0].as_name().map(|n| String::from_utf8_lossy(n).to_string()).unwrap_or_default();
                st.size = num(&o[1]);
            }
            "Tc" if !o.is_empty() => st.tc = num(&o[0]),
            "Tw" if !o.is_empty() => st.tw = num(&o[0]),
            "Tz" if !o.is_empty() => st.th = num(&o[0]) / 100.0,
            "TL" if !o.is_empty() => st.tl = num(&o[0]),
            "Ts" if !o.is_empty() => st.ts = num(&o[0]),
            "Tr" if !o.is_empty() => st.tr = o[0].as_i64().unwrap_or(0),
            "Td" | "TD" if o.len() == 2 => {
                let (tx, ty) = (num(&o[0]), num(&o[1]));
                if op.operator == "TD" {
                    st.tl = -ty;
                }
                tlm = mul(&[1.0, 0.0, 0.0, 1.0, tx, ty], &tlm);
                tm = tlm;
            }
            "Tm" if o.len() == 6 => {
                tlm = [num(&o[0]), num(&o[1]), num(&o[2]), num(&o[3]), num(&o[4]), num(&o[5])];
                tm = tlm;
            }
            "T*" => {
                tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -st.tl], &tlm);
                tm = tlm;
            }
            "Tj" | "TJ" | "'" | "\"" => {
                if op.operator == "'" || op.operator == "\"" {
                    if op.operator == "\"" && o.len() == 3 {
                        st.tw = num(&o[0]);
                        st.tc = num(&o[1]);
                    }
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -st.tl], &tlm);
                    tm = tlm;
                }
                let Some(font) = fonts.get(&st.font) else { continue };
                let elems: Vec<Object> = match op.operator.as_str() {
                    "TJ" => o.first().and_then(|a| a.as_array().ok()).cloned().unwrap_or_default(),
                    "\"" => o.get(2).cloned().into_iter().collect(),
                    _ => o.first().cloned().into_iter().collect(),
                };
                for (ei, el) in elems.iter().enumerate() {
                    match el {
                        Object::String(bytes, _) => {
                            for (ci, code) in font.codes(bytes).into_iter().enumerate() {
                                let w0 = font.width(code) / 1000.0;
                                let is_space = !font.two_byte && code == 32;
                                let adv = (w0 * st.size + st.tc + if is_space { st.tw } else { 0.0 }) * st.th;
                                let trm = mul(&mul(&[st.size * st.th, 0.0, 0.0, st.size, 0.0, st.ts], &tm), &st.ctm);
                                let gw = w0;
                                let pts = [
                                    apply(&trm, 0.0, -0.22),
                                    apply(&trm, gw, -0.22),
                                    apply(&trm, gw, 0.82),
                                    apply(&trm, 0.0, 0.82),
                                ];
                                let origin = apply(&trm, 0.0, 0.0);
                                let (ux, uy) = (trm[0], trm[1]);
                                let (vx, vy) = (trm[2], trm[3]);
                                let eff = (vx * vx + vy * vy).sqrt();
                                glyphs.push(Glyph {
                                    op: oi,
                                    elem: ei,
                                    idx: ci,
                                    code,
                                    text: font.unicode(code),
                                    bbox: rect_of_points(&pts),
                                    origin,
                                    tj_adv: if st.size.abs() > 1e-6 && st.th.abs() > 1e-6 {
                                        adv / (st.size * st.th) * 1000.0
                                    } else {
                                        0.0
                                    },
                                    font: st.font.clone(),
                                    size: st.size,
                                    eff_size: eff,
                                    angle: uy.atan2(ux),
                                    color: st.fill,
                                    render_mode: st.tr,
                                });
                                tm = mul(&[1.0, 0.0, 0.0, 1.0, adv, 0.0], &tm);
                            }
                        }
                        other => {
                            let n = num(other);
                            let tx = -n / 1000.0 * st.size * st.th;
                            tm = mul(&[1.0, 0.0, 0.0, 1.0, tx, 0.0], &tm);
                        }
                    }
                }
            }
            "Do" if !o.is_empty() => {
                let name = o[0].as_name().map(|n| String::from_utf8_lossy(n).to_string()).unwrap_or_default();
                let (id, is_form) = xobjects.get(&name).cloned().unwrap_or((None, false));
                let mut bbox_m = st.ctm;
                if is_form {
                    if let Some(s) = id.and_then(|i| doc.get_object(i).ok()).and_then(|o| o.as_stream().ok()) {
                        if let Ok(m) = s.dict.get(b"Matrix").and_then(|o| o.as_array()) {
                            if m.len() == 6 {
                                let fm = [num(&m[0]), num(&m[1]), num(&m[2]), num(&m[3]), num(&m[4]), num(&m[5])];
                                bbox_m = mul(&fm, &st.ctm);
                            }
                        }
                        let bb = s
                            .dict
                            .get(b"BBox")
                            .and_then(|o| o.as_array())
                            .map(|a| a.iter().map(num).collect::<Vec<_>>())
                            .unwrap_or(vec![0.0, 0.0, 1.0, 1.0]);
                        if bb.len() == 4 {
                            let pts = [
                                apply(&bbox_m, bb[0], bb[1]),
                                apply(&bbox_m, bb[2], bb[1]),
                                apply(&bbox_m, bb[2], bb[3]),
                                apply(&bbox_m, bb[0], bb[3]),
                            ];
                            images.push(ImagePlacement {
                                op: oi,
                                name,
                                id,
                                ctm: bbox_m,
                                bbox: rect_of_points(&pts),
                                is_form: true,
                            });
                        }
                        continue;
                    }
                }
                let pts = [
                    apply(&st.ctm, 0.0, 0.0),
                    apply(&st.ctm, 1.0, 0.0),
                    apply(&st.ctm, 1.0, 1.0),
                    apply(&st.ctm, 0.0, 1.0),
                ];
                images.push(ImagePlacement {
                    op: oi,
                    name,
                    id,
                    ctm: st.ctm,
                    bbox: rect_of_points(&pts),
                    is_form,
                });
            }
            _ => {}
        }
    }
    Ok(PageScan {
        ops: content.operations,
        glyphs,
        images,
        fonts,
    })
}

pub fn scan_page(doc: &Document, pid: ObjectId) -> Result<PageScan> {
    let bytes = doc.get_page_content(pid).unwrap_or_default();
    let res = page_resources(doc, pid);
    scan_content(doc, &bytes, &res, IDENTITY)
}

// ------------------------------------------------------------------ dòng chữ

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextLine {
    pub text: String,
    pub bbox: Rect,
    pub origin: (f32, f32),
    pub size: f32,
    pub angle: f32,
    pub color: [f32; 3],
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    /// chỉ số các glyph thuộc dòng (trong PageScan.glyphs)
    pub glyphs: Vec<usize>,
    /// chỉ số ký tự trong `text` → glyph (None cho khoảng trắng chèn thêm)
    pub char_map: Vec<Option<usize>>,
}

/// Gom glyph thành dòng (cùng đường chân chữ, liền nhau).
pub fn group_lines(scan: &PageScan) -> Vec<TextLine> {
    group(scan, false)
}

/// Như `group_lines` nhưng tách thêm khi đổi phông (mỗi đoạn cùng một kiểu chữ).
pub fn group_segments(scan: &PageScan) -> Vec<TextLine> {
    group(scan, true)
}

fn group(scan: &PageScan, by_font: bool) -> Vec<TextLine> {
    let mut lines: Vec<TextLine> = vec![];
    for (gi, g) in scan.glyphs.iter().enumerate() {
        if g.render_mode == 3 && g.text.trim().is_empty() {
            continue;
        }
        let size = g.eff_size.max(1.0);
        let join = lines.last().and_then(|l| {
            let last = &scan.glyphs[*l.glyphs.last()?];
            let (c, s) = (l.angle.cos(), l.angle.sin());
            // tọa độ trong hệ của dòng
            let dx = (g.origin.0 - last.origin.0) * c + (g.origin.1 - last.origin.1) * s;
            let dy = -(g.origin.0 - last.origin.0) * s + (g.origin.1 - last.origin.1) * c;
            let last_w = if c.abs() >= s.abs() {
                last.bbox[2] - last.bbox[0]
            } else {
                last.bbox[3] - last.bbox[1]
            };
            let gap = dx - last_w;
            if by_font && last.font != g.font {
                return None;
            }
            let same = (g.angle - l.angle).abs() < 0.02 && dy.abs() < size * 0.35 && dx > -size * 0.3 && gap < size * 1.6;
            same.then_some(gap)
        });
        match join {
            Some(gap) => {
                let l = lines.last_mut().unwrap();
                if gap > size * 0.18 && !l.text.ends_with(' ') && !g.text.starts_with(' ') {
                    l.text.push(' ');
                    l.char_map.push(None);
                }
                for _ in g.text.chars() {
                    l.char_map.push(Some(gi));
                }
                l.text.push_str(&g.text);
                l.bbox = union(&l.bbox, &g.bbox);
                l.glyphs.push(gi);
            }
            None => {
                let f = scan.fonts.get(&g.font);
                lines.push(TextLine {
                    text: g.text.clone(),
                    bbox: g.bbox,
                    origin: g.origin,
                    size: g.eff_size,
                    angle: g.angle,
                    color: g.color,
                    font: f.map(|f| f.base_font.clone()).unwrap_or_default(),
                    bold: f.map(|f| f.bold).unwrap_or(false),
                    italic: f.map(|f| f.italic).unwrap_or(false),
                    glyphs: vec![gi],
                    char_map: g.text.chars().map(|_| Some(gi)).collect(),
                });
            }
        }
    }
    lines.retain(|l| !l.text.trim().is_empty());
    lines
}

/// Các dòng chữ của một trang (dùng cho giao diện sửa chữ).
pub fn page_lines(doc: &Document, page: u32) -> Result<Vec<TextLine>> {
    let pages = doc.get_pages();
    let pid = *pages.get(&page).ok_or_else(|| anyhow::anyhow!("Không có trang {page}"))?;
    Ok(group_lines(&scan_page(doc, pid)?))
}
