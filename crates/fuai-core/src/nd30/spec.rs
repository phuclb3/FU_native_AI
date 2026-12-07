//! Thông số thể thức theo Phụ lục I, Nghị định 30/2020/NĐ-CP (có thể chỉnh, lưu dạng JSON).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Vai trò (thành phần thể thức) của một đoạn văn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    QuocHieu,
    TieuNgu,
    CoQuanChuQuan,
    CoQuanBanHanh,
    SoKyHieu,
    TrichYeuCongVan,
    DiaDanhNgayThang,
    TenLoai,
    TrichYeu,
    ThamQuyen,
    CanCu,
    BanHanh,
    KinhGui,
    Phan,
    Chuong,
    Muc,
    TieuMuc,
    TieuDe,
    DeMuc,
    Dieu,
    Khoan,
    Diem,
    NoiDung,
    NoiNhan,
    NoiNhanMuc,
    QuyenHanChucVu,
    HoTen,
    BangBieu,
    DongTrong,
}

impl Role {
    pub const ALL: [Role; 29] = [
        Role::QuocHieu,
        Role::TieuNgu,
        Role::CoQuanChuQuan,
        Role::CoQuanBanHanh,
        Role::SoKyHieu,
        Role::TrichYeuCongVan,
        Role::DiaDanhNgayThang,
        Role::TenLoai,
        Role::TrichYeu,
        Role::ThamQuyen,
        Role::CanCu,
        Role::BanHanh,
        Role::KinhGui,
        Role::Phan,
        Role::Chuong,
        Role::Muc,
        Role::TieuMuc,
        Role::TieuDe,
        Role::DeMuc,
        Role::Dieu,
        Role::Khoan,
        Role::Diem,
        Role::NoiDung,
        Role::NoiNhan,
        Role::NoiNhanMuc,
        Role::QuyenHanChucVu,
        Role::HoTen,
        Role::BangBieu,
        Role::DongTrong,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Role::QuocHieu => "Quốc hiệu",
            Role::TieuNgu => "Tiêu ngữ",
            Role::CoQuanChuQuan => "Cơ quan chủ quản",
            Role::CoQuanBanHanh => "Cơ quan ban hành",
            Role::SoKyHieu => "Số, ký hiệu",
            Role::TrichYeuCongVan => "Trích yếu công văn (V/v)",
            Role::DiaDanhNgayThang => "Địa danh, ngày tháng",
            Role::TenLoai => "Tên loại văn bản",
            Role::TrichYeu => "Trích yếu nội dung",
            Role::ThamQuyen => "Thẩm quyền ban hành",
            Role::CanCu => "Căn cứ ban hành",
            Role::BanHanh => "Dòng QUYẾT ĐỊNH:",
            Role::KinhGui => "Kính gửi",
            Role::Phan => "Phần",
            Role::Chuong => "Chương",
            Role::Muc => "Mục",
            Role::TieuMuc => "Tiểu mục",
            Role::TieuDe => "Tên Phần/Chương/Mục",
            Role::DeMuc => "Đề mục (I., II., …)",
            Role::Dieu => "Điều",
            Role::Khoan => "Khoản",
            Role::Diem => "Điểm",
            Role::NoiDung => "Nội dung",
            Role::NoiNhan => "Nơi nhận (nhãn)",
            Role::NoiNhanMuc => "Nơi nhận (danh sách)",
            Role::QuyenHanChucVu => "Quyền hạn, chức vụ người ký",
            Role::HoTen => "Họ tên người ký",
            Role::BangBieu => "Ô bảng biểu",
            Role::DongTrong => "Dòng trống",
        }
    }

    pub fn key(&self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default()
    }

    pub fn from_key(k: &str) -> Option<Role> {
        serde_json::from_value(serde_json::Value::String(k.trim().to_lowercase())).ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
    /// Giữ nguyên căn lề hiện có.
    Keep,
}

impl Align {
    pub fn ooxml(&self) -> Option<&'static str> {
        match self {
            Align::Left => Some("left"),
            Align::Center => Some("center"),
            Align::Right => Some("right"),
            Align::Justify => Some("both"),
            Align::Keep => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "value", rename_all = "snake_case")]
pub enum LineSpacing {
    /// Bội số dòng (1.0 = single, 1.5 = 1.5 lines).
    Multiple(f32),
    /// Chính xác (pt).
    Exact(f32),
    /// Tối thiểu (pt).
    AtLeast(f32),
}

/// Kiểu trình bày cho một vai trò. Trường `None` = dùng mặc định chung / giữ nguyên.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleStyle {
    pub size: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub uppercase: Option<bool>,
    pub align: Option<Align>,
    /// Thụt dòng đầu (cm). Some(0) = không thụt.
    pub first_line_indent_cm: Option<f32>,
    pub left_indent_cm: Option<f32>,
    pub space_before_pt: Option<f32>,
    pub space_after_pt: Option<f32>,
    pub line_spacing: Option<LineSpacing>,
    /// Chỉ in đậm phần đầu (VD: "Điều 1.") khi đoạn dài.
    pub bold_prefix_only: Option<bool>,
    /// Kẻ đường ngang bên dưới: tỉ lệ so với độ dài dòng chữ (1.0 = bằng; 0.4 = 2/5).
    pub rule_below: Option<f32>,
}

impl RoleStyle {
    /// Gộp `other` đè lên `self` (chỉ các trường có giá trị).
    pub fn merged(&self, other: &RoleStyle) -> RoleStyle {
        macro_rules! pick {
            ($f:ident) => {
                other.$f.clone().or(self.$f.clone())
            };
        }
        RoleStyle {
            size: pick!(size),
            bold: pick!(bold),
            italic: pick!(italic),
            underline: pick!(underline),
            uppercase: pick!(uppercase),
            align: pick!(align),
            first_line_indent_cm: pick!(first_line_indent_cm),
            left_indent_cm: pick!(left_indent_cm),
            space_before_pt: pick!(space_before_pt),
            space_after_pt: pick!(space_after_pt),
            line_spacing: pick!(line_spacing),
            bold_prefix_only: pick!(bold_prefix_only),
            rule_below: pick!(rule_below),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageSpec {
    pub width_mm: f32,
    pub height_mm: f32,
    pub margin_top_mm: f32,
    pub margin_bottom_mm: f32,
    pub margin_left_mm: f32,
    pub margin_right_mm: f32,
    pub header_distance_mm: f32,
    pub footer_distance_mm: f32,
}

impl Default for PageSpec {
    fn default() -> Self {
        PageSpec {
            width_mm: 210.0,
            height_mm: 297.0,
            margin_top_mm: 20.0,
            margin_bottom_mm: 20.0,
            margin_left_mm: 30.0,
            margin_right_mm: 15.0,
            header_distance_mm: 10.0,
            footer_distance_mm: 10.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageNumberPos {
    Header,
    Footer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageNumberSpec {
    pub enabled: bool,
    pub position: PageNumberPos,
    pub align: Align,
    pub size: f32,
    /// NĐ30: không hiển thị số trang thứ nhất.
    pub hide_first_page: bool,
}

impl Default for PageNumberSpec {
    fn default() -> Self {
        PageNumberSpec {
            enabled: true,
            position: PageNumberPos::Header,
            align: Align::Center,
            size: 14.0,
            hide_first_page: true,
        }
    }
}

/// Ghi đè định dạng cho đoạn cụ thể (thường do AI sinh ra từ prompt).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParagraphOverride {
    /// Đoạn chứa chuỗi này (không phân biệt hoa thường).
    pub contains: Option<String>,
    /// Đoạn bắt đầu bằng chuỗi này.
    pub starts_with: Option<String>,
    /// Chỉ áp dụng cho vai trò này.
    pub role: Option<Role>,
    /// Chỉ số đoạn (0-based, theo danh sách đoạn hiển thị).
    pub index: Option<usize>,
    /// Gán lại vai trò.
    pub set_role: Option<Role>,
    pub style: RoleStyle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FormatSpec {
    pub font_family: String,
    pub body_size: f32,
    pub line_spacing: LineSpacing,
    pub space_before_pt: f32,
    pub space_after_pt: f32,
    pub first_line_indent_cm: f32,
    pub page: PageSpec,
    pub page_numbers: PageNumberSpec,
    /// Kẻ các đường ngang dưới tiêu ngữ, tên cơ quan, trích yếu.
    pub draw_rules: bool,
    /// Chuyển chữ in hoa cho các thành phần NĐ30 yêu cầu in hoa.
    pub force_uppercase: bool,
    /// Đặt màu chữ đen.
    pub black_text: bool,
    /// Xóa định dạng gạch chân/tô nền thừa trong nội dung.
    pub clean_direct_format: bool,
    /// Bỏ viền bảng tiêu đề/chữ ký, chia lại độ rộng cột bảng tiêu đề.
    pub adjust_tables: bool,
    /// Nơi nhận + chữ ký dạng đoạn → bảng 2 cột không viền.
    pub signature_table: bool,
    /// Khoảng chừa để ký giữa chức vụ và họ tên (pt) khi văn bản chưa có dòng trống.
    pub signature_space_pt: f32,
    pub roles: BTreeMap<Role, RoleStyle>,
    pub overrides: Vec<ParagraphOverride>,
}

impl Default for FormatSpec {
    fn default() -> Self {
        FormatSpec {
            font_family: "Times New Roman".into(),
            body_size: 14.0,
            line_spacing: LineSpacing::Multiple(1.2),
            space_before_pt: 0.0,
            space_after_pt: 6.0,
            first_line_indent_cm: 1.27,
            page: PageSpec::default(),
            page_numbers: PageNumberSpec::default(),
            draw_rules: true,
            force_uppercase: true,
            black_text: true,
            clean_direct_format: false,
            adjust_tables: true,
            signature_table: true,
            signature_space_pt: 56.0,
            roles: default_roles(),
            overrides: vec![],
        }
    }
}

fn st() -> RoleStyle {
    RoleStyle::default()
}

/// Kiểu cho khối tiêu đề (đứng ngoài nội dung): căn giữa, không thụt, giãn dòng đơn, không cách đoạn.
fn header_block(size: f32, bold: bool, italic: bool, upper: bool) -> RoleStyle {
    RoleStyle {
        size: Some(size),
        bold: Some(bold),
        italic: Some(italic),
        uppercase: Some(upper),
        align: Some(Align::Center),
        first_line_indent_cm: Some(0.0),
        left_indent_cm: Some(0.0),
        space_before_pt: Some(0.0),
        space_after_pt: Some(0.0),
        line_spacing: Some(LineSpacing::Multiple(1.0)),
        ..st()
    }
}

fn centered_heading(bold: bool, upper: bool) -> RoleStyle {
    RoleStyle {
        bold: Some(bold),
        italic: Some(false),
        uppercase: Some(upper),
        align: Some(Align::Center),
        first_line_indent_cm: Some(0.0),
        left_indent_cm: Some(0.0),
        space_before_pt: Some(6.0),
        space_after_pt: Some(0.0),
        ..st()
    }
}

pub fn default_roles() -> BTreeMap<Role, RoleStyle> {
    use Role::*;
    let mut m = BTreeMap::new();
    m.insert(QuocHieu, header_block(13.0, true, false, true));
    m.insert(
        TieuNgu,
        RoleStyle {
            rule_below: Some(1.0),
            ..header_block(14.0, true, false, false)
        },
    );
    m.insert(CoQuanChuQuan, header_block(13.0, false, false, true));
    m.insert(
        CoQuanBanHanh,
        RoleStyle {
            rule_below: Some(0.4),
            ..header_block(13.0, true, false, true)
        },
    );
    m.insert(
        SoKyHieu,
        RoleStyle {
            space_before_pt: Some(6.0),
            ..header_block(13.0, false, false, false)
        },
    );
    m.insert(TrichYeuCongVan, header_block(12.0, false, false, false));
    m.insert(
        DiaDanhNgayThang,
        RoleStyle {
            space_before_pt: Some(6.0),
            ..header_block(14.0, false, true, false)
        },
    );
    m.insert(
        TenLoai,
        RoleStyle {
            space_before_pt: Some(18.0),
            ..header_block(14.0, true, false, true)
        },
    );
    m.insert(
        TrichYeu,
        RoleStyle {
            rule_below: Some(0.4),
            ..header_block(14.0, true, false, false)
        },
    );
    m.insert(
        ThamQuyen,
        RoleStyle {
            space_before_pt: Some(12.0),
            space_after_pt: Some(6.0),
            ..header_block(14.0, true, false, true)
        },
    );
    m.insert(
        CanCu,
        RoleStyle {
            italic: Some(true),
            bold: Some(false),
            align: Some(Align::Justify),
            ..st()
        },
    );
    m.insert(
        BanHanh,
        RoleStyle {
            space_after_pt: Some(6.0),
            ..centered_heading(true, true)
        },
    );
    m.insert(
        KinhGui,
        RoleStyle {
            align: Some(Align::Center),
            first_line_indent_cm: Some(0.0),
            space_before_pt: Some(12.0),
            space_after_pt: Some(12.0),
            bold: Some(false),
            italic: Some(false),
            ..st()
        },
    );
    m.insert(Phan, centered_heading(true, false));
    m.insert(Chuong, centered_heading(true, false));
    m.insert(Muc, centered_heading(true, false));
    m.insert(TieuMuc, centered_heading(true, false));
    m.insert(
        TieuDe,
        RoleStyle {
            space_before_pt: Some(0.0),
            space_after_pt: Some(6.0),
            ..centered_heading(true, true)
        },
    );
    m.insert(
        DeMuc,
        RoleStyle {
            bold: Some(true),
            italic: Some(false),
            align: Some(Align::Justify),
            bold_prefix_only: Some(false),
            ..st()
        },
    );
    m.insert(
        Dieu,
        RoleStyle {
            bold: Some(true),
            italic: Some(false),
            align: Some(Align::Justify),
            bold_prefix_only: Some(true),
            ..st()
        },
    );
    m.insert(
        Khoan,
        RoleStyle {
            align: Some(Align::Justify),
            ..st()
        },
    );
    m.insert(
        Diem,
        RoleStyle {
            align: Some(Align::Justify),
            ..st()
        },
    );
    m.insert(
        NoiDung,
        RoleStyle {
            align: Some(Align::Justify),
            ..st()
        },
    );
    m.insert(
        NoiNhan,
        RoleStyle {
            size: Some(12.0),
            bold: Some(true),
            italic: Some(true),
            align: Some(Align::Left),
            first_line_indent_cm: Some(0.0),
            left_indent_cm: Some(0.0),
            space_before_pt: Some(6.0),
            space_after_pt: Some(0.0),
            line_spacing: Some(LineSpacing::Multiple(1.0)),
            ..st()
        },
    );
    m.insert(
        NoiNhanMuc,
        RoleStyle {
            size: Some(11.0),
            bold: Some(false),
            italic: Some(false),
            align: Some(Align::Left),
            first_line_indent_cm: Some(0.0),
            left_indent_cm: Some(0.0),
            space_before_pt: Some(0.0),
            space_after_pt: Some(0.0),
            line_spacing: Some(LineSpacing::Multiple(1.0)),
            ..st()
        },
    );
    m.insert(
        QuyenHanChucVu,
        RoleStyle {
            space_before_pt: Some(0.0),
            ..header_block(14.0, true, false, true)
        },
    );
    m.insert(HoTen, header_block(14.0, true, false, false));
    m.insert(
        BangBieu,
        RoleStyle {
            size: Some(13.0),
            align: Some(Align::Keep),
            first_line_indent_cm: Some(0.0),
            space_before_pt: Some(0.0),
            space_after_pt: Some(0.0),
            line_spacing: Some(LineSpacing::Multiple(1.0)),
            ..st()
        },
    );
    m.insert(
        DongTrong,
        RoleStyle {
            first_line_indent_cm: Some(0.0),
            space_after_pt: Some(0.0),
            ..st()
        },
    );
    m
}

impl FormatSpec {
    /// Kiểu hiệu lực cho một vai trò (đã điền mặc định chung).
    pub fn effective(&self, role: Role) -> RoleStyle {
        let base = RoleStyle {
            size: Some(self.body_size),
            bold: None,
            italic: None,
            underline: None,
            uppercase: Some(false),
            align: Some(Align::Justify),
            first_line_indent_cm: Some(self.first_line_indent_cm),
            left_indent_cm: Some(0.0),
            space_before_pt: Some(self.space_before_pt),
            space_after_pt: Some(self.space_after_pt),
            line_spacing: Some(self.line_spacing),
            bold_prefix_only: Some(false),
            rule_below: None,
        };
        match self.roles.get(&role) {
            Some(r) => base.merged(r),
            None => base,
        }
    }

    /// Áp dụng bản vá JSON (gộp sâu) lên thông số — dùng cho AI/prompt.
    pub fn apply_json_patch(&mut self, patch: &serde_json::Value) -> anyhow::Result<()> {
        let mut cur = serde_json::to_value(&*self)?;
        let mut patch = patch.clone();
        // overrides: nối thêm thay vì thay thế
        let extra_overrides = patch
            .as_object_mut()
            .and_then(|o| o.remove("overrides"))
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();
        merge_json(&mut cur, &patch);
        let mut new: FormatSpec = serde_json::from_value(cur)?;
        for o in extra_overrides {
            if let Ok(ov) = serde_json::from_value::<ParagraphOverride>(o) {
                new.overrides.push(ov);
            }
        }
        *self = new;
        Ok(())
    }

    pub fn load(path: &std::path::Path) -> anyhow::Result<Self> {
        Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
    }

    pub fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

pub fn merge_json(a: &mut serde_json::Value, b: &serde_json::Value) {
    match (a, b) {
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            for (k, v) in b {
                match a.get_mut(k) {
                    Some(av) if av.is_object() && v.is_object() => merge_json(av, v),
                    _ => {
                        a.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (a, b) => *a = b.clone(),
    }
}

pub fn mm_to_twips(mm: f32) -> i64 {
    (mm * 1440.0 / 25.4).round() as i64
}

pub fn cm_to_twips(cm: f32) -> i64 {
    mm_to_twips(cm * 10.0)
}
