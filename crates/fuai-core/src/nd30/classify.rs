//! Nhận diện thành phần thể thức của từng đoạn bằng luật (không cần AI).
//! Kết quả có thể được AI tinh chỉnh thêm (xem `ai::tasks`).

use super::spec::Role;
use super::walk::ParaInfo;
use once_cell::sync::Lazy;
use regex::Regex;

pub const DOC_TYPES: &[&str] = &[
    "NGHỊ QUYẾT",
    "QUYẾT ĐỊNH",
    "CHỈ THỊ",
    "QUY CHẾ",
    "QUY ĐỊNH",
    "THÔNG CÁO",
    "THÔNG BÁO",
    "HƯỚNG DẪN",
    "CHƯƠNG TRÌNH",
    "KẾ HOẠCH",
    "PHƯƠNG ÁN",
    "ĐỀ ÁN",
    "DỰ ÁN",
    "BÁO CÁO",
    "BIÊN BẢN",
    "TỜ TRÌNH",
    "HỢP ĐỒNG",
    "CÔNG ĐIỆN",
    "BẢN GHI NHỚ",
    "BẢN THỎA THUẬN",
    "BẢN THOẢ THUẬN",
    "GIẤY ỦY QUYỀN",
    "GIẤY UỶ QUYỀN",
    "GIẤY MỜI",
    "GIẤY GIỚI THIỆU",
    "GIẤY NGHỈ PHÉP",
    "PHIẾU GỬI",
    "PHIẾU CHUYỂN",
    "PHIẾU BÁO",
    "THƯ CÔNG",
    "THÔNG TƯ",
    "NGHỊ ĐỊNH",
    "LUẬT",
    "PHÁP LỆNH",
    "ĐIỀU LỆ",
    "CÔNG VĂN",
    "GIẤY XÁC NHẬN",
    "ĐƠN",
    "BẢN CAM KẾT",
    "QUY TRÌNH",
    "TRÍCH NGANG",
    "DANH SÁCH",
];

static RE_SO: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^số\s*[:.]").unwrap());
static RE_VV: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^(v/v|về việc)\b").unwrap());
static RE_DATE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)ngày\s*[\d.…_ ]*\s*tháng\s*[\d.…_ ]*\s*năm\s*[\d.…_ ]*").unwrap());
static RE_PHAN: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^phần\s+(thứ\s+)?([IVXLCDM]+|\d+|nhất|hai|ba|bốn|năm|sáu|bảy|tám|chín|mười)\b").unwrap());
static RE_CHUONG: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^chương\s+([IVXLCDM]+|\d+)\b").unwrap());
static RE_MUC: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^mục\s+(\d+|[IVXLCDM]+)\b").unwrap());
static RE_TIEUMUC: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^tiểu\s+mục\s+\d+").unwrap());
static RE_DIEU: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^điều\s+\d+[a-zđ]?\s*[.:]").unwrap());
static RE_KHOAN: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d+(\.\d+)*\s*[.)]\s*\S").unwrap());
static RE_DIEM: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[a-zđ]\)\s*\S").unwrap());
static RE_ROMAN: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[IVXLC]+\s*[.)]\s*\S").unwrap());
static RE_SIGN_PREFIX: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(TM|KT|TL|TUQ|Q|QUYỀN)\s*\.?\s").unwrap());
static RE_CANCU: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^(căn cứ|theo đề nghị|xét đề nghị|xét|theo)\b").unwrap());
static RE_AUTHORITY: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(bộ trưởng|thủ tướng|chủ tịch|giám đốc|tổng giám đốc|hiệu trưởng|viện trưởng|cục trưởng|vụ trưởng|tổng cục trưởng|trưởng ban|thủ trưởng|ủy ban|uỷ ban|hội đồng|ban chấp hành|chánh án|viện trưởng)\b").unwrap()
});
static RE_NOINHAN: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^nơi\s+nhận\s*:?").unwrap());
static RE_KINHGUI: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^kính\s+gửi\b").unwrap());

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn is_upper(s: &str) -> bool {
    let letters: Vec<char> = s.chars().filter(|c| c.is_alphabetic()).collect();
    letters.len() >= 2 && letters.iter().all(|c| !c.is_lowercase())
}

fn word_count(s: &str) -> usize {
    s.split_whitespace().count()
}

/// Dạng họ tên người: 2–6 từ, mỗi từ viết hoa chữ cái đầu, không có số/dấu câu đặc biệt.
pub fn looks_like_name(s: &str) -> bool {
    let w: Vec<&str> = s.split_whitespace().collect();
    if w.len() < 2 || w.len() > 6 || s.chars().any(|c| c.is_ascii_digit() || ":;,()/".contains(c)) {
        return false;
    }
    if is_upper(s) {
        return false;
    }
    w.iter().all(|x| x.chars().next().map(|c| c.is_uppercase()).unwrap_or(false))
}

fn doc_type_of(upper_line: &str) -> Option<&'static str> {
    let t = upper_line.trim_end_matches([':', '.']).trim();
    DOC_TYPES.iter().copied().find(|d| *d == t)
}

#[derive(Default)]
struct State {
    content_started: bool,
    seen_ten_loai: bool,
    trich_yeu_count: usize,
    expect_trich_yeu: bool,
    expect_tieu_de: bool,
    in_noi_nhan: bool,
    noi_nhan_cell: Option<(usize, usize, usize)>,
    seen_dieu: bool,
}

/// Phân loại toàn bộ đoạn.
pub fn classify(paras: &[ParaInfo]) -> Vec<Role> {
    let n = paras.len();
    let mut roles = vec![Role::NoiDung; n];

    // Bảng tiêu đề: bảng chứa Quốc hiệu. Bảng chữ ký: bảng chứa "Nơi nhận" hoặc TM./KT.
    let mut header_tables = std::collections::HashSet::new();
    let mut sign_tables = std::collections::HashSet::new();
    for p in paras {
        if let Some(t) = &p.table {
            let tx = norm(&p.text);
            let up = tx.to_uppercase();
            if up.contains("CỘNG HÒA XÃ HỘI CHỦ NGHĨA") || up.contains("CỘNG HOÀ XÃ HỘI CHỦ NGHĨA") {
                header_tables.insert(t.table);
            }
            if RE_NOINHAN.is_match(&tx) || RE_SIGN_PREFIX.is_match(&tx) {
                sign_tables.insert(t.table);
            }
        }
    }
    // Đoạn nội dung cuối cùng (ngoài bảng chữ ký) — để xác định vùng chữ ký khi không dùng bảng.
    let mut st = State::default();

    // Đếm số dòng in hoa liên tiếp trong vùng tiêu đề (để phân biệt cơ quan chủ quản / ban hành).
    for i in 0..n {
        let p = &paras[i];
        let t = norm(&p.text);
        let up = t.to_uppercase();
        let in_header_table = p.table.as_ref().map(|c| header_tables.contains(&c.table)).unwrap_or(false);
        let in_sign_table = p.table.as_ref().map(|c| sign_tables.contains(&c.table)).unwrap_or(false);

        if t.is_empty() {
            roles[i] = if p.has_drawing { Role::NoiDung } else { Role::DongTrong };
            continue;
        }

        // ---- Thành phần nhận diện được ở bất kỳ đâu ----
        if up.contains("CỘNG HÒA XÃ HỘI CHỦ NGHĨA VIỆT NAM") || up.contains("CỘNG HOÀ XÃ HỘI CHỦ NGHĨA VIỆT NAM") {
            roles[i] = Role::QuocHieu;
            continue;
        }
        if t.to_lowercase().starts_with("độc lập") && t.to_lowercase().contains("tự do") {
            roles[i] = Role::TieuNgu;
            continue;
        }

        // ---- Bảng tiêu đề ----
        if in_header_table {
            roles[i] = if RE_SO.is_match(&t) {
                Role::SoKyHieu
            } else if RE_VV.is_match(&t) {
                Role::TrichYeuCongVan
            } else if RE_DATE.is_match(&t) && word_count(&t) < 20 {
                Role::DiaDanhNgayThang
            } else if is_upper(&t) {
                Role::CoQuanBanHanh
            } else if i > 0 && roles[i - 1] == Role::TrichYeuCongVan {
                Role::TrichYeuCongVan
            } else {
                Role::CoQuanBanHanh
            };
            continue;
        }

        // ---- Bảng chữ ký / nơi nhận ----
        if in_sign_table {
            let cell = p.table.as_ref().map(|c| (c.table, c.row, c.col));
            if RE_NOINHAN.is_match(&t) {
                roles[i] = Role::NoiNhan;
                st.noi_nhan_cell = cell;
                continue;
            }
            if st.noi_nhan_cell.is_some() && st.noi_nhan_cell == cell {
                roles[i] = Role::NoiNhanMuc;
                continue;
            }
            roles[i] = if looks_like_name(&t) {
                Role::HoTen
            } else if is_upper(&t) || RE_SIGN_PREFIX.is_match(&t) {
                Role::QuyenHanChucVu
            } else {
                Role::BangBieu
            };
            continue;
        }

        // ---- Bảng dữ liệu thông thường ----
        if p.table.is_some() {
            roles[i] = Role::BangBieu;
            continue;
        }

        // ---- Văn bản dạng đoạn ----
        if RE_NOINHAN.is_match(&t) {
            roles[i] = Role::NoiNhan;
            st.in_noi_nhan = true;
            continue;
        }
        if st.in_noi_nhan {
            if t.starts_with('-') || t.starts_with('+') || t.starts_with('•') || t.to_lowercase().starts_with("lưu") {
                roles[i] = Role::NoiNhanMuc;
                continue;
            }
            st.in_noi_nhan = false;
        }

        if !st.content_started {
            if RE_SO.is_match(&t) {
                roles[i] = Role::SoKyHieu;
                continue;
            }
            if RE_VV.is_match(&t) && !st.seen_ten_loai {
                roles[i] = Role::TrichYeuCongVan;
                continue;
            }
            if RE_DATE.is_match(&t) && word_count(&t) < 20 && !st.seen_ten_loai {
                roles[i] = Role::DiaDanhNgayThang;
                continue;
            }
        }

        let type_hit = if is_upper(&t) {
            doc_type_of(&up)
        } else if !st.seen_ten_loai && !st.content_started && word_count(&t) <= 4 {
            doc_type_of(&up)
        } else {
            None
        };
        {
            if let Some(dt) = type_hit {
                if t.trim_end().ends_with(':') && st.seen_ten_loai {
                    roles[i] = Role::BanHanh;
                    st.content_started = true;
                } else if !st.seen_ten_loai {
                    roles[i] = Role::TenLoai;
                    st.seen_ten_loai = true;
                    st.expect_trich_yeu = dt != "CÔNG ĐIỆN";
                } else {
                    roles[i] = Role::TieuDe;
                }
                continue;
            }
        }

        if st.seen_ten_loai && !st.content_started && st.trich_yeu_count > 0 && RE_AUTHORITY.is_match(&t) && word_count(&t) <= 25 {
            roles[i] = Role::ThamQuyen;
            st.expect_trich_yeu = false;
            continue;
        }
        if st.expect_trich_yeu
            && st.trich_yeu_count < 3
            && !RE_CANCU.is_match(&t)
            && !RE_KINHGUI.is_match(&t)
            && !RE_DIEU.is_match(&t)
            && !RE_ROMAN.is_match(&t)
            && !is_upper(&t)
            && word_count(&t) <= 40
        {
            roles[i] = Role::TrichYeu;
            st.trich_yeu_count += 1;
            continue;
        }
        st.expect_trich_yeu = false;

        if RE_KINHGUI.is_match(&t) {
            roles[i] = Role::KinhGui;
            st.content_started = true;
            continue;
        }
        if i > 0 && roles[i - 1] == Role::KinhGui && (t.starts_with('-') || t.starts_with('+')) && word_count(&t) < 25 {
            roles[i] = Role::KinhGui;
            continue;
        }

        if RE_PHAN.is_match(&t) && word_count(&t) <= 12 {
            roles[i] = Role::Phan;
            st.expect_tieu_de = !t.contains('.') || word_count(&t) <= 3;
            st.content_started = true;
            continue;
        }
        if RE_CHUONG.is_match(&t) && word_count(&t) <= 12 {
            roles[i] = Role::Chuong;
            st.expect_tieu_de = word_count(&t) <= 3;
            st.content_started = true;
            continue;
        }
        if RE_TIEUMUC.is_match(&t) && word_count(&t) <= 12 {
            roles[i] = Role::TieuMuc;
            st.expect_tieu_de = word_count(&t) <= 4;
            continue;
        }
        if RE_MUC.is_match(&t) && word_count(&t) <= 12 {
            roles[i] = Role::Muc;
            st.expect_tieu_de = word_count(&t) <= 3;
            continue;
        }
        if st.expect_tieu_de {
            st.expect_tieu_de = false;
            if word_count(&t) <= 25 && !RE_DIEU.is_match(&t) {
                roles[i] = Role::TieuDe;
                continue;
            }
        }

        // Sau trích yếu (văn bản có tên loại): dòng IN HOA trước căn cứ = thẩm quyền ban hành
        if st.seen_ten_loai && !st.content_started && is_upper(&t) && word_count(&t) <= 25 && !RE_SIGN_PREFIX.is_match(&t) {
            roles[i] = Role::ThamQuyen;
            continue;
        }

        if RE_CANCU.is_match(&t) && !st.seen_dieu && st.seen_ten_loai && t.to_lowercase().starts_with("căn cứ")
            || (RE_CANCU.is_match(&t) && !st.seen_dieu && st.seen_ten_loai && i > 0 && roles[i - 1] == Role::CanCu)
        {
            roles[i] = Role::CanCu;
            continue;
        }

        if RE_DIEU.is_match(&t) {
            roles[i] = Role::Dieu;
            st.seen_dieu = true;
            st.content_started = true;
            continue;
        }
        if RE_ROMAN.is_match(&t) && word_count(&t) <= 30 {
            roles[i] = Role::DeMuc;
            st.content_started = true;
            continue;
        }
        if RE_KHOAN.is_match(&t) {
            roles[i] = Role::Khoan;
            st.content_started = true;
            continue;
        }
        if RE_DIEM.is_match(&t) {
            roles[i] = Role::Diem;
            st.content_started = true;
            continue;
        }

        // Vùng chữ ký không dùng bảng: gần cuối văn bản
        let near_end = n - i <= 10;
        if near_end && st.content_started && (RE_SIGN_PREFIX.is_match(&t) || (is_upper(&t) && word_count(&t) <= 10)) {
            roles[i] = Role::QuyenHanChucVu;
            continue;
        }
        if near_end && st.content_started && looks_like_name(&t) {
            // tên người ký: phải đứng sau chức vụ
            if roles[..i].iter().rev().take(6).any(|r| *r == Role::QuyenHanChucVu) {
                roles[i] = Role::HoTen;
                continue;
            }
        }

        // Dòng in hoa trước tên loại (vùng tiêu đề) = tên cơ quan
        if !st.seen_ten_loai && !st.content_started && is_upper(&t) && word_count(&t) <= 20 {
            roles[i] = Role::CoQuanBanHanh;
            continue;
        }

        roles[i] = Role::NoiDung;
        if word_count(&t) > 8 {
            st.content_started = true;
        }
    }

    // Hậu xử lý: trong mỗi nhóm cơ quan liên tiếp (cùng ô / liền nhau), các dòng trước là cơ quan chủ quản
    // nếu có >= 2 dòng và dòng cuối là cơ quan ban hành.
    let mut i = 0;
    while i < n {
        if roles[i] == Role::CoQuanBanHanh {
            let key = paras[i].table.as_ref().map(|c| (c.table, c.row, c.col));
            let mut j = i;
            while j + 1 < n && roles[j + 1] == Role::CoQuanBanHanh && paras[j + 1].table.as_ref().map(|c| (c.table, c.row, c.col)) == key {
                j += 1;
            }
            if j > i {
                for r in roles.iter_mut().take(j).skip(i) {
                    *r = Role::CoQuanChuQuan;
                }
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    roles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(i: usize, t: &str) -> ParaInfo {
        ParaInfo {
            index: i,
            text: t.into(),
            table: None,
            has_drawing: false,
            has_numbering: false,
            style_id: None,
        }
    }

    #[test]
    fn basic_decision() {
        let lines = [
            "UBND TỈNH CẦN THƠ",
            "SỞ GIÁO DỤC VÀ ĐÀO TẠO",
            "Số: 12/QĐ-SGDĐT",
            "CỘNG HÒA XÃ HỘI CHỦ NGHĨA VIỆT NAM",
            "Độc lập - Tự do - Hạnh phúc",
            "Cần Thơ, ngày 05 tháng 12 năm 2026",
            "QUYẾT ĐỊNH",
            "Về việc thành lập Tổ công tác",
            "GIÁM ĐỐC SỞ GIÁO DỤC VÀ ĐÀO TẠO",
            "Căn cứ Nghị định số 30/2020/NĐ-CP ngày 05 tháng 3 năm 2020 của Chính phủ;",
            "Theo đề nghị của Trưởng phòng Tổ chức cán bộ.",
            "QUYẾT ĐỊNH:",
            "Điều 1. Thành lập Tổ công tác gồm các ông bà có tên sau.",
            "1. Ông Nguyễn Văn A, Trưởng phòng.",
            "a) Nhiệm vụ thứ nhất;",
            "Điều 2. Quyết định này có hiệu lực kể từ ngày ký.",
            "Nơi nhận:",
            "- Như Điều 2;",
            "- Lưu: VT, TCCB.",
            "GIÁM ĐỐC",
            "Trần Thị B",
        ];
        let paras: Vec<_> = lines.iter().enumerate().map(|(i, t)| p(i, t)).collect();
        let r = classify(&paras);
        use Role::*;
        assert_eq!(
            r,
            vec![
                CoQuanChuQuan,
                CoQuanBanHanh,
                SoKyHieu,
                QuocHieu,
                TieuNgu,
                DiaDanhNgayThang,
                TenLoai,
                TrichYeu,
                ThamQuyen,
                CanCu,
                CanCu,
                BanHanh,
                Dieu,
                Khoan,
                Diem,
                Dieu,
                NoiNhan,
                NoiNhanMuc,
                NoiNhanMuc,
                QuyenHanChucVu,
                HoTen
            ]
        );
    }
}
