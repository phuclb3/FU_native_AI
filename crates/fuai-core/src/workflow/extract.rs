//! Lấy chữ từ tệp và trích thông tin văn bản hành chính (số ký hiệu, ngày, cơ quan, trích yếu…).

use crate::nd30::classify::classify;
use crate::nd30::walk::ParaInfo;
use crate::nd30::Role;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::BTreeMap;
use std::path::Path;

/// Các dòng/đoạn chữ của tệp (docx: đoạn văn; pdf: dòng chữ).
pub fn lines_of(path: &Path) -> Vec<String> {
    let e = path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    match e.as_str() {
        "docx" => crate::docx::DocxPackage::open(path)
            .ok()
            .and_then(|mut p| crate::nd30::analyze(&mut p).ok())
            .map(|(paras, _)| paras.iter().map(|p| p.trimmed()).collect())
            .unwrap_or_default(),
        "pdf" => {
            let Ok(doc) = crate::pdf::open(path, None) else { return vec![] };
            let n = doc.get_pages().len() as u32;
            let mut out = vec![];
            for p in 1..=n.min(50) {
                if let Ok(ls) = crate::pdf::text::page_lines(&doc, p) {
                    out.extend(ls.into_iter().map(|l| l.text.trim().to_string()));
                }
            }
            out
        }
        "txt" | "csv" | "md" => std::fs::read_to_string(path)
            .map(|s| s.lines().map(String::from).collect())
            .unwrap_or_default(),
        _ => vec![],
    }
}

pub fn text_of(path: &Path) -> String {
    lines_of(path).join("\n")
}

static RE_SO: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\bSố\s*[:.]?\s*([0-9][0-9A-Za-zĐđ/.\-_]*)").unwrap());
static RE_DATE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(?:([\p{L} .]+),\s*)?ngày\s+(\d{1,2})\s+tháng\s+(\d{1,2})\s+năm\s+(\d{4})").unwrap());

fn put(m: &mut BTreeMap<String, String>, k: &str, v: String) {
    let v = v.trim().to_string();
    if !v.is_empty() && !m.contains_key(k) {
        m.insert(k.to_string(), v);
    }
}

/// Trích thông tin văn bản bằng luật (không cần AI).
pub fn extract_info(lines: &[String]) -> BTreeMap<String, String> {
    let paras: Vec<ParaInfo> = lines
        .iter()
        .enumerate()
        .map(|(i, t)| ParaInfo {
            index: i,
            text: t.clone(),
            table: None,
            has_drawing: false,
            has_numbering: false,
            style_id: None,
        })
        .collect();
    let roles = classify(&paras);
    let mut m = BTreeMap::new();
    let first = |r: Role| -> Option<String> { roles.iter().position(|x| *x == r).map(|i| lines[i].clone()) };
    let all = |r: Role| -> Vec<String> {
        roles
            .iter()
            .enumerate()
            .filter(|(_, x)| **x == r)
            .map(|(i, _)| lines[i].clone())
            .collect()
    };

    for l in lines.iter().take(40) {
        if let Some(c) = RE_SO.captures(l) {
            put(&mut m, "so_ky_hieu", c[1].trim_end_matches(['.', ',']).to_string());
            break;
        }
    }
    for l in lines.iter().take(40) {
        if let Some(c) = RE_DATE.captures(l) {
            let d: u32 = c[2].parse().unwrap_or(0);
            let mo: u32 = c[3].parse().unwrap_or(0);
            put(&mut m, "ngay_van_ban", format!("{d:02}/{mo:02}/{}", &c[4]));
            if let Some(place) = c.get(1) {
                let p = place.as_str().trim();
                if p.split_whitespace().count() <= 5 {
                    put(&mut m, "dia_danh", p.to_string());
                }
            }
            break;
        }
    }
    let co_quan = all(Role::CoQuanBanHanh);
    put(&mut m, "co_quan", co_quan.join(" "));
    put(&mut m, "co_quan_chu_quan", all(Role::CoQuanChuQuan).join(" "));
    if let Some(t) = first(Role::TenLoai) {
        let mut s = t.to_lowercase();
        if let Some(c) = s.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        // viết hoa chữ cái đầu (giữ dấu tiếng Việt)
        let mut ch = t.to_lowercase().chars().collect::<Vec<_>>();
        if let Some(f) = ch.first_mut() {
            *f = f.to_uppercase().next().unwrap_or(*f);
        }
        put(&mut m, "loai", ch.into_iter().collect());
        let _ = s;
    } else if roles.contains(&Role::TrichYeuCongVan) || roles.contains(&Role::KinhGui) {
        put(&mut m, "loai", "Công văn".into());
    }
    let ty = all(Role::TrichYeu);
    let tycv = all(Role::TrichYeuCongVan);
    put(
        &mut m,
        "trich_yeu",
        if !ty.is_empty() {
            ty.join(" ")
        } else {
            tycv.join(" ").trim_start_matches("V/v").trim().to_string()
        },
    );
    put(&mut m, "nguoi_ky", all(Role::HoTen).last().cloned().unwrap_or_default());
    put(&mut m, "chuc_vu", all(Role::QuyenHanChucVu).join(" "));
    let nn = all(Role::NoiNhanMuc)
        .iter()
        .map(|s| s.trim_start_matches(['-', '+', ' ']).trim_end_matches([';', '.']).to_string())
        .collect::<Vec<_>>();
    put(&mut m, "noi_nhan", nn.join("; "));
    put(
        &mut m,
        "kinh_gui",
        first(Role::KinhGui)
            .map(|s| s.trim_start_matches("Kính gửi").trim_start_matches(':').trim().to_string())
            .unwrap_or_default(),
    );
    m
}

fn fold_char(c: char) -> char {
    const BASE: &str = "aáàảãạăắằẳẵặâấầẩẫậeéèẻẽẹêếềểễệiíìỉĩịoóòỏõọôốồổỗộơớờởỡợuúùủũụưứừửữựyýỳỷỹỵdđ";
    const TO: &str = "aaaaaaaaaaaaaaaaaaeeeeeeeeeeeeiiiiiioooooooooooooooooouuuuuuuuuuuuyyyyyydd";
    let lc = c.to_lowercase().next().unwrap_or(c);
    BASE.chars().position(|x| x == lc).and_then(|i| TO.chars().nth(i)).unwrap_or(lc)
}

/// Chữ thường, bỏ dấu, giữ nguyên số ký tự (VD "Gộp File" › "gop file").
pub fn fold(s: &str) -> String {
    s.chars().map(fold_char).collect()
}

/// Chuẩn hóa tên trường (VD "Số ký hiệu" › "so_ky_hieu").
pub fn slug(s: &str) -> String {
    let map = fold_char;
    let mut out = String::new();
    for c in s.trim().chars() {
        let c = map(c);
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_from_lines() {
        let lines: Vec<String> = [
            "UBND THÀNH PHỐ CẦN THƠ",
            "SỞ GIÁO DỤC VÀ ĐÀO TẠO",
            "Số: 125/QĐ-SGDĐT",
            "CỘNG HÒA XÃ HỘI CHỦ NGHĨA VIỆT NAM",
            "Độc lập - Tự do - Hạnh phúc",
            "Cần Thơ, ngày 5 tháng 1 năm 2026",
            "QUYẾT ĐỊNH",
            "Về việc thành lập Tổ công tác",
            "Điều 1. Thành lập tổ.",
            "Nơi nhận:",
            "- Như Điều 3;",
            "- Lưu: VT.",
            "GIÁM ĐỐC",
            "Nguyễn Văn An",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let m = extract_info(&lines);
        assert_eq!(m["so_ky_hieu"], "125/QĐ-SGDĐT");
        assert_eq!(m["ngay_van_ban"], "05/01/2026");
        assert_eq!(m["dia_danh"], "Cần Thơ");
        assert_eq!(m["loai"], "Quyết định");
        assert_eq!(m["co_quan"], "SỞ GIÁO DỤC VÀ ĐÀO TẠO");
        assert_eq!(m["nguoi_ky"], "Nguyễn Văn An");
        assert!(m["trich_yeu"].contains("Tổ công tác"));
        assert_eq!(slug("Số ký hiệu"), "so_ky_hieu");
    }
}
