//! Hiểu yêu cầu định dạng bằng lời (tiếng Việt) KHÔNG cần AI — bộ luật nhanh.
//! Những câu không hiểu sẽ được chuyển cho model AI local (xem `ai::tasks::prompt_to_patch`).

use super::spec::Role;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

/// Từ khóa → vai trò.
pub const ROLE_WORDS: &[(&str, Role)] = &[
    ("quốc hiệu", Role::QuocHieu),
    ("tiêu ngữ", Role::TieuNgu),
    ("cơ quan chủ quản", Role::CoQuanChuQuan),
    ("cơ quan ban hành", Role::CoQuanBanHanh),
    ("tên cơ quan", Role::CoQuanBanHanh),
    ("số ký hiệu", Role::SoKyHieu),
    ("số, ký hiệu", Role::SoKyHieu),
    ("v/v", Role::TrichYeuCongVan),
    ("địa danh", Role::DiaDanhNgayThang),
    ("ngày tháng", Role::DiaDanhNgayThang),
    ("tên loại", Role::TenLoai),
    ("trích yếu", Role::TrichYeu),
    ("thẩm quyền", Role::ThamQuyen),
    ("căn cứ", Role::CanCu),
    ("kính gửi", Role::KinhGui),
    ("chương", Role::Chuong),
    ("phần", Role::Phan),
    ("tiểu mục", Role::TieuMuc),
    ("mục", Role::Muc),
    ("đề mục", Role::DeMuc),
    ("tiêu đề", Role::TieuDe),
    ("điều", Role::Dieu),
    ("khoản", Role::Khoan),
    ("điểm", Role::Diem),
    ("nơi nhận", Role::NoiNhan),
    ("chức vụ", Role::QuyenHanChucVu),
    ("người ký", Role::HoTen),
    ("họ tên", Role::HoTen),
    ("bảng", Role::BangBieu),
    ("nội dung", Role::NoiDung),
    ("thân bài", Role::NoiDung),
];

fn find_role(s: &str) -> Option<Role> {
    let s = s.to_lowercase();
    ROLE_WORDS.iter().find(|(w, _)| s.contains(w)).map(|(_, r)| *r)
}

fn num(s: &str) -> Option<f32> {
    s.replace(',', ".").parse().ok()
}

static RE_SIZE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(cỡ chữ|cỡ|size|font size)\s*(của\s+)?([^0-9,;]*?)\s*(là|=|thành|sang)?\s*(\d+(?:[.,]\d+)?)").unwrap());
static RE_MARGIN: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)lề\s+(trên|dưới|trái|phải)\s*(là|=|thành)?\s*(\d+(?:[.,]\d+)?)\s*(mm|cm)?").unwrap());
static RE_LINE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(giãn dòng|cách dòng|line spacing)\s*(là|=|thành)?\s*(exactly|chính xác|tối thiểu|at least)?\s*(\d+(?:[.,]\d+)?)\s*(pt|lines?|dòng)?").unwrap()
});
static RE_PARA: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(cách đoạn|giãn đoạn|khoảng cách đoạn)\s*(trước|sau)?\s*(là|=|thành)?\s*(\d+(?:[.,]\d+)?)\s*(pt)?").unwrap()
});
static RE_INDENT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(thụt đầu dòng|thụt lề|lùi đầu dòng)\s*(là|=|thành)?\s*(\d+(?:[.,]\d+)?)\s*(cm|mm)?").unwrap());
static RE_FONT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)(phông chữ|phông|font chữ|font)\s*(là|=|thành|sang)?\s*["“]?([A-Za-z][A-Za-z0-9 ]+?)["”]?\s*(?:[,;.]|$)"#).unwrap()
});
static RE_STYLE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)(bỏ\s+|không\s+)?(in đậm|in nghiêng|gạch chân|in hoa|căn giữa|căn trái|căn phải|căn đều)\s+(.+?)\s*(?:[,;.]|$)"#)
        .unwrap()
});
static RE_NUMBERED: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^(điều|khoản|chương|mục|phần|tiểu mục)\s+([0-9]+|[IVXLC]+)\b").unwrap());
static RE_QUOTED: Lazy<Regex> = Lazy::new(|| Regex::new(r#"["“](.+?)["”]"#).unwrap());

pub struct RuleParse {
    pub patch: Value,
    pub understood: Vec<String>,
    /// Câu/vế chưa hiểu (gửi AI)
    pub leftover: Vec<String>,
}

/// Phân tích prompt bằng luật. Mỗi vế (tách bởi dấu chấm phẩy / xuống dòng / "và") được xử lý riêng.
pub fn parse_rules(prompt: &str) -> RuleParse {
    let mut patch = json!({});
    let mut understood = vec![];
    let mut leftover = vec![];
    let mut overrides: Vec<Value> = vec![];
    let clauses: Vec<String> = prompt
        .split(['\n', ';'])
        .flat_map(|s| s.split(" và "))
        .flat_map(|s| s.split(". "))
        .map(|s| s.trim().trim_end_matches('.').to_string())
        .filter(|s| !s.is_empty())
        .collect();

    for c in clauses {
        let low = c.to_lowercase();
        let mut ok = false;

        if let Some(m) = RE_MARGIN.captures(&c) {
            let mut v = num(&m[3]).unwrap_or(0.0);
            if m.get(4).map(|u| u.as_str().eq_ignore_ascii_case("cm")).unwrap_or(false) {
                v *= 10.0;
            }
            let key = match m[1].to_lowercase().as_str() {
                "trên" => "margin_top_mm",
                "dưới" => "margin_bottom_mm",
                "trái" => "margin_left_mm",
                _ => "margin_right_mm",
            };
            patch["page"][key] = json!(v);
            understood.push(format!("Lề {} = {v} mm", &m[1]));
            ok = true;
        } else if let Some(m) = RE_LINE.captures(&c) {
            let v = num(&m[4]).unwrap_or(1.0);
            let mode = m.get(3).map(|x| x.as_str().to_lowercase()).unwrap_or_default();
            let unit = m.get(5).map(|x| x.as_str().to_lowercase()).unwrap_or_default();
            let ls = if mode.contains("tối thiểu") || mode.contains("least") {
                json!({"mode":"at_least","value":v})
            } else if mode.contains("exact") || mode.contains("chính xác") || unit == "pt" || v > 4.0 {
                json!({"mode":"exact","value":v})
            } else {
                json!({"mode":"multiple","value":v})
            };
            if let Some(r) = find_role(&low.replace("giãn dòng", "").replace("cách dòng", "")) {
                patch["roles"][r.key()]["line_spacing"] = ls;
                understood.push(format!("Giãn dòng {} = {v}", r.label()));
            } else {
                patch["line_spacing"] = ls;
                understood.push(format!("Giãn dòng = {v}{}", if unit == "pt" || v > 4.0 { " pt" } else { " lines" }));
            }
            ok = true;
        } else if let Some(m) = RE_PARA.captures(&c) {
            let v = num(&m[4]).unwrap_or(6.0);
            let key = if m.get(2).map(|x| x.as_str() == "trước").unwrap_or(false) {
                "space_before_pt"
            } else {
                "space_after_pt"
            };
            patch[key] = json!(v);
            understood.push(format!(
                "Cách đoạn {} = {v} pt",
                if key == "space_before_pt" { "trước" } else { "sau" }
            ));
            ok = true;
        } else if let Some(m) = RE_INDENT.captures(&c) {
            let mut v = num(&m[3]).unwrap_or(1.27);
            if m.get(4).map(|u| u.as_str() == "mm").unwrap_or(false) {
                v /= 10.0;
            }
            patch["first_line_indent_cm"] = json!(v);
            understood.push(format!("Thụt đầu dòng = {v} cm"));
            ok = true;
        } else if let Some(m) = RE_SIZE.captures(&c) {
            let v = num(&m[5]).unwrap_or(14.0);
            let target = m[3].trim().to_string();
            if low.contains("số trang") {
                patch["page_numbers"]["size"] = json!(v);
                understood.push(format!("Cỡ chữ số trang = {v}"));
            } else if let Some(q) = RE_QUOTED.captures(&c) {
                overrides.push(json!({"contains": q[1].to_string(), "style": {"size": v}}));
                understood.push(format!("Cỡ chữ đoạn chứa \"{}\" = {v}", &q[1]));
            } else {
                match find_role(&target) {
                    Some(r) if r != Role::NoiDung => {
                        patch["roles"][r.key()]["size"] = json!(v);
                        understood.push(format!("Cỡ chữ {} = {v}", r.label()));
                    }
                    _ => {
                        patch["body_size"] = json!(v);
                        understood.push(format!("Cỡ chữ nội dung = {v}"));
                    }
                }
            }
            ok = true;
        } else if let Some(m) = RE_FONT.captures(&c) {
            let f = m[3].trim().to_string();
            patch["font_family"] = json!(f);
            understood.push(format!("Phông chữ = {f}"));
            ok = true;
        } else if low.contains("số trang") {
            if low.contains("không") || low.contains("bỏ") || low.contains("tắt") {
                if low.contains("trang đầu") || low.contains("trang thứ nhất") || low.contains("trang 1") {
                    patch["page_numbers"]["hide_first_page"] = json!(true);
                    understood.push("Ẩn số trang thứ nhất".into());
                } else {
                    patch["page_numbers"]["enabled"] = json!(false);
                    understood.push("Không đánh số trang".into());
                }
            } else {
                patch["page_numbers"]["enabled"] = json!(true);
                if low.contains("cuối") || low.contains("chân") || low.contains("dưới") {
                    patch["page_numbers"]["position"] = json!("footer");
                    understood.push("Số trang ở chân trang".into());
                }
                if low.contains("đầu trang") || low.contains("trên") {
                    patch["page_numbers"]["position"] = json!("header");
                    understood.push("Số trang ở đầu trang".into());
                }
                if low.contains("phải") {
                    patch["page_numbers"]["align"] = json!("right");
                    understood.push("Số trang bên phải".into());
                }
                if low.contains("hiện") && (low.contains("trang đầu") || low.contains("trang thứ nhất")) {
                    patch["page_numbers"]["hide_first_page"] = json!(false);
                    understood.push("Hiện số trang ở trang đầu".into());
                }
            }
            ok = true;
        } else if (low.contains("đường kẻ") || low.contains("gạch ngang") || low.contains("kẻ ngang"))
            && (low.contains("không") || low.contains("bỏ"))
        {
            patch["draw_rules"] = json!(false);
            understood.push("Không kẻ đường ngang".into());
            ok = true;
        } else if low.contains("khổ") && low.contains("a5") {
            patch["page"]["width_mm"] = json!(148.0);
            patch["page"]["height_mm"] = json!(210.0);
            understood.push("Khổ giấy A5".into());
            ok = true;
        } else if low.contains("khổ") && low.contains("a4") {
            patch["page"]["width_mm"] = json!(210.0);
            patch["page"]["height_mm"] = json!(297.0);
            understood.push("Khổ giấy A4".into());
            ok = true;
        } else if let Some(m) = RE_STYLE.captures(&c) {
            let neg = m.get(1).is_some();
            let what = m[2].to_lowercase();
            let target = m[3].to_string();
            let mut style = json!({});
            match what.as_str() {
                "in đậm" => style["bold"] = json!(!neg),
                "in nghiêng" => style["italic"] = json!(!neg),
                "gạch chân" => style["underline"] = json!(!neg),
                "in hoa" => style["uppercase"] = json!(!neg),
                "căn giữa" => style["align"] = json!("center"),
                "căn trái" => style["align"] = json!("left"),
                "căn phải" => style["align"] = json!("right"),
                _ => style["align"] = json!("justify"),
            }
            if let Some(q) = RE_QUOTED.captures(&target) {
                overrides.push(json!({"contains": q[1].to_string(), "style": style}));
                understood.push(format!("{}{} đoạn chứa \"{}\"", if neg { "Bỏ " } else { "" }, what, &q[1]));
                ok = true;
            } else if let Some(m) = RE_NUMBERED.find(target.trim()) {
                let head = m.as_str().to_string();
                overrides.push(json!({"starts_with": head, "style": style}));
                understood.push(format!("{}{} đoạn \"{}\"", if neg { "Bỏ " } else { "" }, what, head));
                ok = true;
            } else if let Some(r) = find_role(&target) {
                merge(&mut patch["roles"][r.key()], &style);
                understood.push(format!("{}{} {}", if neg { "Bỏ " } else { "" }, what, r.label()));
                ok = true;
            }
        }
        if !ok {
            leftover.push(c);
        }
    }
    if !overrides.is_empty() {
        patch["overrides"] = Value::Array(overrides);
    }
    RuleParse {
        patch,
        understood,
        leftover,
    }
}

fn merge(a: &mut Value, b: &Value) {
    if a.is_null() {
        *a = json!({});
    }
    super::spec::merge_json(a, b);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nd30::FormatSpec;

    #[test]
    fn rules() {
        let r = parse_rules("cỡ chữ 13; lề trái 35mm; giãn dòng 1.5; in nghiêng căn cứ; đánh số trang ở chân trang bên phải");
        assert!(r.leftover.is_empty(), "{:?}", r.leftover);
        let mut s = FormatSpec::default();
        s.apply_json_patch(&r.patch).unwrap();
        assert_eq!(s.body_size, 13.0);
        assert_eq!(s.page.margin_left_mm, 35.0);
        assert_eq!(s.page_numbers.position, crate::nd30::spec::PageNumberPos::Footer);
        assert_eq!(s.roles[&Role::CanCu].italic, Some(true));
    }
}
