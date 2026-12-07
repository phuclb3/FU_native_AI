//! Kiểm tra thể thức văn bản theo NĐ30 (dựa trên vai trò đã nhận diện và nội dung).

use super::spec::Role;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    Loi,
    CanhBao,
    GoiY,
}

impl Severity {
    pub fn label(&self) -> &'static str {
        match self {
            Severity::Loi => "Lỗi",
            Severity::CanhBao => "Cảnh báo",
            Severity::GoiY => "Gợi ý",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Issue {
    pub severity: Severity,
    pub paragraph: Option<usize>,
    pub message: String,
}

static RE_DATE_NUM: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)ngày\s+(\d{1,2})\s+tháng\s+(\d{1,2})\s+năm\s+(\d{4})").unwrap());
static RE_SO: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^số\s*:\s*\S+").unwrap());

/// `items`: (chỉ số, text, vai trò)
pub fn check(items: &[(usize, String, Role)]) -> Vec<Issue> {
    let mut v = Vec::new();
    let has = |r: Role| items.iter().any(|(_, _, x)| *x == r);
    let first = |r: Role| items.iter().find(|(_, _, x)| *x == r);
    let mut push = |s: Severity, p: Option<usize>, m: String| {
        v.push(Issue {
            severity: s,
            paragraph: p,
            message: m,
        })
    };

    let is_cong_van = has(Role::TrichYeuCongVan) || (has(Role::KinhGui) && !has(Role::TenLoai));

    if !has(Role::QuocHieu) {
        push(
            Severity::Loi,
            None,
            "Thiếu Quốc hiệu \"CỘNG HÒA XÃ HỘI CHỦ NGHĨA VIỆT NAM\".".into(),
        );
    }
    if !has(Role::TieuNgu) {
        push(Severity::Loi, None, "Thiếu Tiêu ngữ \"Độc lập - Tự do - Hạnh phúc\".".into());
    } else if let Some((i, t, _)) = first(Role::TieuNgu) {
        let norm: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if norm != "Độc lập - Tự do - Hạnh phúc" {
            push(
                Severity::CanhBao,
                Some(*i),
                format!("Tiêu ngữ nên viết đúng \"Độc lập - Tự do - Hạnh phúc\" (chữ hoa đầu cụm từ, gạch nối có cách chữ). Hiện tại: \"{norm}\"."),
            );
        }
    }
    if !has(Role::CoQuanBanHanh) {
        push(
            Severity::Loi,
            None,
            "Không nhận diện được tên cơ quan, tổ chức ban hành văn bản.".into(),
        );
    }
    match first(Role::SoKyHieu) {
        None => push(Severity::Loi, None, "Thiếu số, ký hiệu văn bản (\"Số: …/…\").".into()),
        Some((i, t, _)) => {
            if !RE_SO.is_match(t.trim()) {
                push(
                    Severity::CanhBao,
                    Some(*i),
                    "Số, ký hiệu nên có dạng \"Số: 15/QĐ-UBND\" (có dấu hai chấm sau chữ Số).".into(),
                );
            }
            if t.contains("Số:") && !t.contains('/') {
                push(
                    Severity::CanhBao,
                    Some(*i),
                    "Số, ký hiệu thiếu dấu \"/\" giữa số và ký hiệu.".into(),
                );
            }
        }
    }
    match first(Role::DiaDanhNgayThang) {
        None => push(Severity::Loi, None, "Thiếu địa danh và thời gian ban hành văn bản.".into()),
        Some((i, t, _)) => {
            if let Some(c) = RE_DATE_NUM.captures(t) {
                let d: u32 = c[1].parse().unwrap_or(0);
                let m: u32 = c[2].parse().unwrap_or(0);
                if d < 10 && c[1].len() == 1 {
                    push(
                        Severity::CanhBao,
                        Some(*i),
                        format!("Ngày dưới 10 phải thêm số 0 phía trước: \"ngày 0{d}\"."),
                    );
                }
                if m <= 2 && c[2].len() == 1 {
                    push(
                        Severity::CanhBao,
                        Some(*i),
                        format!("Tháng 1, 2 phải thêm số 0 phía trước: \"tháng 0{m}\"."),
                    );
                }
                if d > 31 || m > 12 || m == 0 || d == 0 {
                    push(Severity::Loi, Some(*i), "Ngày tháng không hợp lệ.".into());
                }
            }
            if !t.contains(',') {
                push(
                    Severity::GoiY,
                    Some(*i),
                    "Giữa địa danh và ngày tháng năm cần có dấu phẩy (VD: \"Hà Nội, ngày …\").".into(),
                );
            }
        }
    }
    if is_cong_van {
        if !has(Role::TrichYeuCongVan) {
            push(
                Severity::CanhBao,
                None,
                "Công văn nên có trích yếu \"V/v …\" dưới số, ký hiệu.".into(),
            );
        }
        if !has(Role::KinhGui) {
            push(Severity::CanhBao, None, "Công văn nên có phần \"Kính gửi:\".".into());
        }
    } else {
        if !has(Role::TenLoai) {
            push(
                Severity::Loi,
                None,
                "Không nhận diện được tên loại văn bản (QUYẾT ĐỊNH, KẾ HOẠCH, BÁO CÁO…).".into(),
            );
        }
        if has(Role::TenLoai) && !has(Role::TrichYeu) {
            let ten = first(Role::TenLoai).map(|x| x.1.to_uppercase()).unwrap_or_default();
            if !ten.contains("CÔNG ĐIỆN") {
                push(
                    Severity::CanhBao,
                    None,
                    "Không thấy trích yếu nội dung ngay dưới tên loại văn bản.".into(),
                );
            }
        }
    }
    // Căn cứ: kết thúc bằng ";" (dòng cuối bằng ".")
    let can_cu: Vec<&(usize, String, Role)> = items.iter().filter(|x| x.2 == Role::CanCu).collect();
    for (k, (i, t, _)) in can_cu.iter().enumerate() {
        let t = t.trim();
        let last = k + 1 == can_cu.len();
        if !last && !t.ends_with(';') {
            push(
                Severity::GoiY,
                Some(*i),
                "Mỗi căn cứ ban hành nên kết thúc bằng dấu chấm phẩy (;).".into(),
            );
        }
        if last && !(t.ends_with('.') || t.ends_with(';')) {
            push(Severity::GoiY, Some(*i), "Căn cứ cuối cùng nên kết thúc bằng dấu chấm (.).".into());
        }
    }
    if !has(Role::NoiNhan) {
        push(Severity::CanhBao, None, "Thiếu phần \"Nơi nhận:\".".into());
    } else {
        let items_nn: Vec<&(usize, String, Role)> = items.iter().filter(|x| x.2 == Role::NoiNhanMuc).collect();
        match items_nn.last() {
            Some((i, t, _)) => {
                if !t.to_lowercase().contains("lưu") {
                    push(Severity::GoiY, Some(*i), "Dòng cuối nơi nhận thường là \"- Lưu: VT, …\".".into());
                }
            }
            None => push(Severity::CanhBao, None, "Phần Nơi nhận chưa có danh sách.".into()),
        }
    }
    if !has(Role::QuyenHanChucVu) {
        push(
            Severity::CanhBao,
            None,
            "Không nhận diện được quyền hạn, chức vụ của người ký.".into(),
        );
    }
    if !has(Role::HoTen) {
        push(Severity::CanhBao, None, "Không nhận diện được họ tên người ký.".into());
    }
    // Điều: số thứ tự liên tục
    let re_dieu = Regex::new(r"(?i)^điều\s+(\d+)").unwrap();
    let mut expect = 1u32;
    for (i, t, r) in items {
        if *r == Role::Dieu {
            if let Some(c) = re_dieu.captures(t.trim()) {
                let n: u32 = c[1].parse().unwrap_or(0);
                if n != expect {
                    push(
                        Severity::CanhBao,
                        Some(*i),
                        format!("Số thứ tự Điều không liên tục: gặp Điều {n}, dự kiến Điều {expect}."),
                    );
                }
                expect = n + 1;
            }
        }
    }
    v
}
