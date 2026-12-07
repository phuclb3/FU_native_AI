//! Nhúng phông TrueType (Unicode, có tiếng Việt) vào PDF dạng Type0/Identity-H.

use anyhow::{anyhow, Result};
use lopdf::{dictionary, Document, Object, ObjectId, Stream, StringFormat};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

/// Danh sách phông hệ thống ưu tiên (có đủ dấu tiếng Việt).
pub fn system_font_candidates(bold: bool) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = vec![];
    if cfg!(windows) {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        let f = |n: &str| PathBuf::from(format!(r"{windir}\Fonts\{n}"));
        if bold {
            v.extend([f("timesbd.ttf"), f("arialbd.ttf")]);
        }
        v.extend([f("times.ttf"), f("arial.ttf"), f("tahoma.ttf"), f("segoeui.ttf")]);
    } else if cfg!(target_os = "macos") {
        if bold {
            v.extend([
                "/System/Library/Fonts/Supplemental/Times New Roman Bold.ttf".into(),
                "/Library/Fonts/Times New Roman Bold.ttf".into(),
                "/System/Library/Fonts/Supplemental/Arial Bold.ttf".into(),
            ]);
        }
        v.extend([
            PathBuf::from("/System/Library/Fonts/Supplemental/Times New Roman.ttf"),
            "/Library/Fonts/Times New Roman.ttf".into(),
            "/System/Library/Fonts/Supplemental/Arial.ttf".into(),
            "/Library/Fonts/Arial.ttf".into(),
            "/System/Library/Fonts/Supplemental/Tahoma.ttf".into(),
        ]);
    } else {
        if bold {
            v.extend([
                "/usr/share/fonts/truetype/liberation/LiberationSerif-Bold.ttf".into(),
                "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf".into(),
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".into(),
            ]);
        }
        v.extend([
            PathBuf::from("/usr/share/fonts/truetype/msttcorefonts/Times_New_Roman.ttf"),
            "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf".into(),
            "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf".into(),
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(),
            "/usr/share/fonts/TTF/DejaVuSans.ttf".into(),
        ]);
    }
    v
}

/// Phông theo kiểu: đậm/nghiêng, có chân (Times) hoặc không chân (Arial).
pub fn styled_candidates(bold: bool, italic: bool, sans: bool) -> Vec<PathBuf> {
    let suffix_win = match (bold, italic) {
        (false, false) => "",
        (true, false) => "bd",
        (false, true) => "i",
        (true, true) => "bi",
    };
    let suffix_mac = match (bold, italic) {
        (false, false) => "",
        (true, false) => " Bold",
        (false, true) => " Italic",
        (true, true) => " Bold Italic",
    };
    let suffix_lib = match (bold, italic) {
        (false, false) => "Regular",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (true, true) => "BoldItalic",
    };
    let mut v: Vec<PathBuf> = vec![];
    if cfg!(windows) {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        let base = if sans { "arial" } else { "times" };
        v.push(PathBuf::from(format!(r"{windir}\Fonts\{base}{suffix_win}.ttf")));
    } else if cfg!(target_os = "macos") {
        let fam = if sans { "Arial" } else { "Times New Roman" };
        v.push(PathBuf::from(format!("/System/Library/Fonts/Supplemental/{fam}{suffix_mac}.ttf")));
        v.push(PathBuf::from(format!("/Library/Fonts/{fam}{suffix_mac}.ttf")));
    } else {
        let fam = if sans { "LiberationSans" } else { "LiberationSerif" };
        v.push(PathBuf::from(format!(
            "/usr/share/fonts/truetype/liberation/{fam}-{suffix_lib}.ttf"
        )));
        let dj = if sans { "DejaVuSans" } else { "DejaVuSerif" };
        let djs = match (bold, italic) {
            (false, false) => "".to_string(),
            (true, false) => "-Bold".into(),
            (false, true) => {
                if sans {
                    "-Oblique".into()
                } else {
                    "-Italic".into()
                }
            }
            (true, true) => {
                if sans {
                    "-BoldOblique".into()
                } else {
                    "-BoldItalic".into()
                }
            }
        };
        v.push(PathBuf::from(format!("/usr/share/fonts/truetype/dejavu/{dj}{djs}.ttf")));
    }
    v.extend(system_font_candidates(bold));
    v
}

pub fn load_styled_font(bold: bool, italic: bool, sans: bool) -> Result<(PathBuf, Vec<u8>)> {
    for p in styled_candidates(bold, italic, sans) {
        if let Ok(b) = std::fs::read(&p) {
            if ttf_parser::Face::parse(&b, 0).is_ok() {
                return Ok((p, b));
            }
        }
    }
    load_system_font(bold)
}

pub fn load_system_font(bold: bool) -> Result<(PathBuf, Vec<u8>)> {
    for p in system_font_candidates(bold) {
        if let Ok(b) = std::fs::read(&p) {
            if ttf_parser::Face::parse(&b, 0).is_ok() {
                return Ok((p, b));
            }
        }
    }
    Err(anyhow!(
        "Không tìm thấy phông chữ TrueType hỗ trợ tiếng Việt trên máy (Times New Roman/Arial/DejaVu)."
    ))
}

/// Phông đã nạp để đo và mã hóa chữ.
pub struct UniFont {
    data: Vec<u8>,
    pub name: String,
    upem: f32,
    cmap: BTreeMap<char, (u16, u16)>, // char -> (gid, advance)
    ascent: i16,
    descent: i16,
    cap: i16,
    bbox: [i16; 4],
}

impl UniFont {
    pub fn from_bytes(data: Vec<u8>) -> Result<Self> {
        let face = ttf_parser::Face::parse(&data, 0).map_err(|e| anyhow!("Phông lỗi: {e}"))?;
        let name = face
            .names()
            .into_iter()
            .find(|n| n.name_id == ttf_parser::name_id::POST_SCRIPT_NAME)
            .and_then(|n| n.to_string())
            .unwrap_or_else(|| "FUNativeAIFont".into())
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect::<String>();
        let upem = face.units_per_em() as f32;
        let bb = face.global_bounding_box();
        let ascent = face.ascender();
        let descent = face.descender();
        let cap = face.capital_height().unwrap_or(ascent);
        let mut cmap = BTreeMap::new();
        if let Some(sub) = face.tables().cmap {
            for st in sub.subtables {
                if !st.is_unicode() {
                    continue;
                }
                st.codepoints(|cp| {
                    if let Some(c) = char::from_u32(cp) {
                        if let Some(g) = st.glyph_index(cp) {
                            let adv = face.glyph_hor_advance(g).unwrap_or(0);
                            cmap.entry(c).or_insert((g.0, adv));
                        }
                    }
                });
            }
        }
        Ok(UniFont {
            name,
            upem,
            cmap,
            ascent,
            descent,
            cap,
            bbox: [bb.x_min, bb.y_min, bb.x_max, bb.y_max],
            data,
        })
    }

    pub fn system(bold: bool) -> Result<Self> {
        let (_, d) = load_system_font(bold)?;
        Self::from_bytes(d)
    }

    pub fn styled(bold: bool, italic: bool, sans: bool) -> Result<Self> {
        let (_, d) = load_styled_font(bold, italic, sans)?;
        Self::from_bytes(d)
    }

    pub fn has_char(&self, c: char) -> bool {
        self.cmap.contains_key(&c)
    }

    fn glyph(&self, c: char) -> (u16, u16) {
        self.cmap
            .get(&c)
            .copied()
            .or_else(|| self.cmap.get(&'?').copied())
            .unwrap_or((0, (self.upem / 2.0) as u16))
    }

    /// Độ rộng chuỗi (đơn vị pt) ở cỡ `size`.
    pub fn width(&self, text: &str, size: f32) -> f32 {
        text.chars().map(|c| self.glyph(c).1 as f32).sum::<f32>() * size / self.upem
    }

    /// Thêm phông (đã cắt gọn chỉ còn các ký tự `used`) vào tài liệu.
    pub fn embed(&self, doc: &mut Document, used: &str) -> Result<EmbeddedFont> {
        let s = |v: i16| (v as f32 * 1000.0 / self.upem) as i64;
        let mut chars: Vec<char> = used.chars().filter(|c| !c.is_control()).collect();
        chars.push('?');
        chars.sort();
        chars.dedup();
        let mut remapper = subsetter::GlyphRemapper::new();
        let mut map: HashMap<char, (u16, u16)> = HashMap::new();
        for c in &chars {
            let (g, a) = self.glyph(*c);
            let ng = remapper.remap(g);
            map.insert(*c, (ng, a));
        }
        let (font_data, subset_ok) = match subsetter::subset(&self.data, 0, &remapper) {
            Ok(d) => (d, true),
            Err(_) => (self.data.clone(), false),
        };
        if !subset_ok {
            // không cắt gọn được → dùng gid gốc
            for c in &chars {
                let (g, a) = self.glyph(*c);
                map.insert(*c, (g, a));
            }
        }
        let tag: String = {
            let mut h: u32 = 2166136261;
            for c in &chars {
                h = (h ^ *c as u32).wrapping_mul(16777619);
            }
            (0..6).map(|i| (b'A' + ((h >> (i * 5)) % 26) as u8) as char).collect()
        };
        let name = format!("{tag}+{}", self.name);
        let mut file = Stream::new(dictionary! { "Length1" => font_data.len() as i64 }, font_data);
        let _ = file.compress();
        let file_id = doc.add_object(file);
        let desc_id = doc.add_object(dictionary! {
            "Type" => "FontDescriptor",
            "FontName" => Object::Name(name.clone().into_bytes()),
            "Flags" => 32,
            "FontBBox" => vec![s(self.bbox[0]).into(), s(self.bbox[1]).into(), s(self.bbox[2]).into(), s(self.bbox[3]).into()],
            "ItalicAngle" => 0,
            "Ascent" => s(self.ascent),
            "Descent" => s(self.descent),
            "CapHeight" => s(self.cap),
            "StemV" => 80,
            "FontFile2" => file_id,
        });
        let mut glyphs: BTreeMap<u16, (u16, char)> = BTreeMap::new();
        for (c, (g, a)) in &map {
            glyphs.entry(*g).or_insert((*a, *c));
        }
        let mut w: Vec<Object> = vec![];
        for (g, (a, _)) in &glyphs {
            w.push((*g as i64).into());
            w.push(Object::Array(vec![((*a as f32 * 1000.0 / self.upem).round() as i64).into()]));
        }
        let cid_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "CIDFontType2",
            "BaseFont" => Object::Name(name.clone().into_bytes()),
            "CIDSystemInfo" => dictionary! {
                "Registry" => Object::string_literal("Adobe"),
                "Ordering" => Object::string_literal("Identity"),
                "Supplement" => 0,
            },
            "FontDescriptor" => desc_id,
            "DW" => 1000,
            "W" => w,
            "CIDToGIDMap" => "Identity",
        });
        let mut cmap = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let entries: Vec<(u16, char)> = glyphs.iter().map(|(g, (_, c))| (*g, *c)).collect();
        for chunk in entries.chunks(100) {
            cmap.push_str(&format!("{} beginbfchar\n", chunk.len()));
            for (g, c) in chunk {
                let mut u = [0u16; 2];
                let enc = c.encode_utf16(&mut u);
                let hex: String = enc.iter().map(|x| format!("{x:04X}")).collect();
                cmap.push_str(&format!("<{g:04X}> <{hex}>\n"));
            }
            cmap.push_str("endbfchar\n");
        }
        cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        let mut tu = Stream::new(dictionary! {}, cmap.into_bytes());
        let _ = tu.compress();
        let tu_id = doc.add_object(tu);
        let id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type0",
            "BaseFont" => Object::Name(name.into_bytes()),
            "Encoding" => "Identity-H",
            "DescendantFonts" => vec![Object::Reference(cid_id)],
            "ToUnicode" => tu_id,
        });
        Ok(EmbeddedFont { id, map, upem: self.upem })
    }
}

/// Phông đã nhúng vào một tài liệu cụ thể.
pub struct EmbeddedFont {
    pub id: ObjectId,
    map: HashMap<char, (u16, u16)>,
    upem: f32,
}

impl EmbeddedFont {
    pub fn encode_bytes(&self, text: &str) -> Vec<u8> {
        let mut b = Vec::with_capacity(text.len() * 2);
        for c in text.chars() {
            let g = self.map.get(&c).or_else(|| self.map.get(&'?')).map(|x| x.0).unwrap_or(0);
            b.extend_from_slice(&g.to_be_bytes());
        }
        b
    }
    pub fn encode(&self, text: &str) -> Object {
        Object::String(self.encode_bytes(text), StringFormat::Hexadecimal)
    }
    pub fn hex(&self, text: &str) -> String {
        self.encode_bytes(text).iter().map(|x| format!("{x:02X}")).collect()
    }
    pub fn width(&self, text: &str, size: f32) -> f32 {
        text.chars()
            .map(|c| self.map.get(&c).map(|x| x.1 as f32).unwrap_or(self.upem / 2.0))
            .sum::<f32>()
            * size
            / self.upem
    }
}
