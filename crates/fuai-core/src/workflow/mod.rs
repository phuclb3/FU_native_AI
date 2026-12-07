//! Tự động hóa (workflow) kiểu n8n: các khối (node) nối với nhau, mỗi khối nhận danh sách tệp,
//! xử lý rồi chuyển tiếp. Kích hoạt bằng tay, theo dõi thư mục hoặc hẹn giờ.

pub mod ai_build;
pub mod assistant;
pub mod exec;
pub mod extract;
pub mod presets;
pub mod scheduler;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcrOut {
    /// PDF tìm kiếm được
    Pdf,
    /// Word
    Docx,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CondField {
    /// Đuôi tệp (pdf, docx…)
    Ext,
    /// Tên tệp
    Name,
    /// Nội dung chữ trong tệp
    Text,
    /// Trường dữ liệu đã trích (meta)
    Field,
    /// Số trang (PDF)
    Pages,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CondOp {
    Equals,
    Contains,
    StartsWith,
    Regex,
    Greater,
    Less,
    NotEmpty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleKind {
    /// Mỗi N phút
    Interval,
    /// Hằng ngày vào giờ cố định
    Daily,
}

/// Loại khối và tham số.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NodeKind {
    // ---- kích hoạt
    /// Chạy bằng tay (chọn tệp khi chạy)
    Manual,
    /// Theo dõi thư mục: chạy khi có tệp mới
    WatchFolder {
        folder: String,
        patterns: String,
        recursive: bool,
        process_existing: bool,
    },
    /// Hẹn giờ
    Schedule {
        kind: ScheduleKind,
        every_minutes: u32,
        at: String,
        weekdays_only: bool,
    },

    // ---- nguồn & điều kiện
    /// Lấy các tệp trong thư mục
    ListFolder {
        folder: String,
        patterns: String,
        recursive: bool,
    },
    /// Điều kiện: lối ra 1 = đúng, lối ra 2 = sai
    Condition {
        field: CondField,
        key: String,
        op: CondOp,
        value: String,
    },

    // ---- văn bản Word
    /// .doc/.rtf/.odt › .docx
    ToDocx,
    /// Định dạng theo NĐ30 (kèm yêu cầu bằng lời tuỳ chọn)
    FormatNd30 {
        prompt: String,
        spec_file: String,
    },
    /// Word › PDF
    ToPdf,

    // ---- PDF
    Ocr {
        output: OcrOut,
        lang: String,
    },
    MergePdf {
        name: String,
    },
    SplitPdf {
        every: u32,
    },
    Watermark {
        text: String,
        opacity: f32,
    },
    PageNumbers {
        format: String,
        skip_first: bool,
    },
    StampImage {
        image: String,
        width_mm: f32,
        pages: String,
    },
    DigitalSign {
        pfx: String,
        password: String,
        thumbprint: String,
        reason: String,
        visible: bool,
    },
    Compress,
    Encrypt {
        password: String,
    },
    Redact {
        terms: String,
    },

    // ---- dữ liệu & AI
    /// Trích chữ của tệp vào trường `text`
    ExtractText,
    /// Trích thông tin văn bản (số ký hiệu, ngày, cơ quan, trích yếu, loại…) — luật + AI
    ExtractInfo {
        use_ai: bool,
        extra_fields: String,
    },
    /// AI phân loại văn bản vào một trong các nhóm (lưu ở trường `key`)
    AiClassify {
        categories: String,
        key: String,
    },
    /// AI tóm tắt nội dung vào trường `tom_tat`
    AiSummarize {
        max_words: u32,
    },

    // ---- lưu & ghi
    /// Đổi tên theo mẫu, VD "{ngay}_{so_ky_hieu}_{ten}"
    Rename {
        template: String,
    },
    /// Lưu bản sao vào thư mục (mẫu thư mục được phép dùng trường, VD "D:/VB/{loai}")
    SaveTo {
        folder: String,
        overwrite: bool,
    },
    /// Chuyển tệp GỐC (tệp kích hoạt) sang thư mục khác (VD "Đã xử lý")
    MoveSource {
        folder: String,
    },
    /// Ghi một dòng vào sổ (CSV mở bằng Excel)
    WriteLog {
        file: String,
        columns: String,
    },
    /// Ghi thông báo vào nhật ký ứng dụng
    Notify {
        message: String,
    },
}

impl NodeKind {
    pub fn is_trigger(&self) -> bool {
        matches!(self, NodeKind::Manual | NodeKind::WatchFolder { .. } | NodeKind::Schedule { .. })
    }

    pub fn inputs(&self) -> usize {
        if self.is_trigger() {
            0
        } else {
            1
        }
    }

    pub fn outputs(&self) -> usize {
        match self {
            NodeKind::Condition { .. } => 2,
            _ => 1,
        }
    }

    /// Khóa ngắn (dùng cho AI và tệp JSON)
    pub fn type_key(&self) -> &'static str {
        match self {
            NodeKind::Manual => "manual",
            NodeKind::WatchFolder { .. } => "watch_folder",
            NodeKind::Schedule { .. } => "schedule",
            NodeKind::ListFolder { .. } => "list_folder",
            NodeKind::Condition { .. } => "condition",
            NodeKind::ToDocx => "to_docx",
            NodeKind::FormatNd30 { .. } => "format_nd30",
            NodeKind::ToPdf => "to_pdf",
            NodeKind::Ocr { .. } => "ocr",
            NodeKind::MergePdf { .. } => "merge_pdf",
            NodeKind::SplitPdf { .. } => "split_pdf",
            NodeKind::Watermark { .. } => "watermark",
            NodeKind::PageNumbers { .. } => "page_numbers",
            NodeKind::StampImage { .. } => "stamp_image",
            NodeKind::DigitalSign { .. } => "digital_sign",
            NodeKind::Compress => "compress",
            NodeKind::Encrypt { .. } => "encrypt",
            NodeKind::Redact { .. } => "redact",
            NodeKind::ExtractText => "extract_text",
            NodeKind::ExtractInfo { .. } => "extract_info",
            NodeKind::AiClassify { .. } => "ai_classify",
            NodeKind::AiSummarize { .. } => "ai_summarize",
            NodeKind::Rename { .. } => "rename",
            NodeKind::SaveTo { .. } => "save_to",
            NodeKind::MoveSource { .. } => "move_source",
            NodeKind::WriteLog { .. } => "write_log",
            NodeKind::Notify { .. } => "notify",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            NodeKind::Manual => "Chạy bằng tay",
            NodeKind::WatchFolder { .. } => "Theo dõi thư mục",
            NodeKind::Schedule { .. } => "Hẹn giờ",
            NodeKind::ListFolder { .. } => "Lấy tệp trong thư mục",
            NodeKind::Condition { .. } => "Điều kiện",
            NodeKind::ToDocx => "Chuyển sang .docx",
            NodeKind::FormatNd30 { .. } => "Định dạng NĐ30",
            NodeKind::ToPdf => "Xuất PDF",
            NodeKind::Ocr { .. } => "OCR nhận dạng chữ",
            NodeKind::MergePdf { .. } => "Gộp PDF",
            NodeKind::SplitPdf { .. } => "Tách PDF",
            NodeKind::Watermark { .. } => "Đóng dấu chữ",
            NodeKind::PageNumbers { .. } => "Đánh số trang",
            NodeKind::StampImage { .. } => "Chèn ảnh dấu/chữ ký",
            NodeKind::DigitalSign { .. } => "Ký số",
            NodeKind::Compress => "Nén PDF",
            NodeKind::Encrypt { .. } => "Đặt mật khẩu",
            NodeKind::Redact { .. } => "Xóa thông tin",
            NodeKind::ExtractText => "Trích chữ",
            NodeKind::ExtractInfo { .. } => "Trích thông tin VB",
            NodeKind::AiClassify { .. } => "AI phân loại",
            NodeKind::AiSummarize { .. } => "AI tóm tắt",
            NodeKind::Rename { .. } => "Đổi tên",
            NodeKind::SaveTo { .. } => "Lưu vào thư mục",
            NodeKind::MoveSource { .. } => "Chuyển tệp gốc",
            NodeKind::WriteLog { .. } => "Ghi sổ (Excel/CSV)",
            NodeKind::Notify { .. } => "Thông báo",
        }
    }

    pub fn group(&self) -> &'static str {
        match self {
            NodeKind::Manual | NodeKind::WatchFolder { .. } | NodeKind::Schedule { .. } => "Kích hoạt",
            NodeKind::ListFolder { .. } | NodeKind::Condition { .. } => "Luồng",
            NodeKind::ToDocx | NodeKind::FormatNd30 { .. } | NodeKind::ToPdf => "Văn bản Word",
            NodeKind::ExtractText | NodeKind::ExtractInfo { .. } | NodeKind::AiClassify { .. } | NodeKind::AiSummarize { .. } => {
                "Dữ liệu & AI"
            }
            NodeKind::Rename { .. }
            | NodeKind::SaveTo { .. }
            | NodeKind::MoveSource { .. }
            | NodeKind::WriteLog { .. }
            | NodeKind::Notify { .. } => "Lưu & ghi",
            _ => "PDF",
        }
    }

    /// Mô tả ngắn thông số chính (hiện trên khối).
    pub fn summary(&self) -> String {
        fn short(p: &str) -> String {
            let t = p.trim().trim_end_matches(['/', '\\']);
            if t.is_empty() {
                return "chưa chọn".into();
            }
            let parts: Vec<&str> = t.rsplit(['/', '\\']).take(2).collect();
            match parts.as_slice() {
                [a] => a.to_string(),
                [a, b] if !b.is_empty() => format!("{b}/{a}"),
                [a, _] => a.to_string(),
                _ => t.into(),
            }
        }
        let cut = |s: &str, n: usize| -> String {
            let s = s.trim();
            if s.chars().count() > n {
                format!("{}…", s.chars().take(n).collect::<String>())
            } else {
                s.to_string()
            }
        };
        match self {
            NodeKind::Manual => "Chọn hoặc kéo-thả tệp".into(),
            NodeKind::WatchFolder { folder, patterns, .. } => format!("{} · {}", short(folder), cut(patterns, 18)),
            NodeKind::Schedule {
                kind: ScheduleKind::Daily,
                at,
                weekdays_only,
                ..
            } => {
                format!("{} {}", at, if *weekdays_only { "thứ 2–6" } else { "mỗi ngày" })
            }
            NodeKind::Schedule { every_minutes, .. } => format!("mỗi {every_minutes} phút"),
            NodeKind::ListFolder { folder, patterns, .. } => format!("{} · {}", short(folder), cut(patterns, 18)),
            NodeKind::Condition { field, key, op, value } => {
                let f = match field {
                    CondField::Ext => "đuôi tệp".to_string(),
                    CondField::Name => "tên tệp".into(),
                    CondField::Text => "nội dung".into(),
                    CondField::Pages => "số trang".into(),
                    CondField::Field => format!("{{{key}}}"),
                };
                let o = match op {
                    CondOp::Equals => "=",
                    CondOp::Contains => "chứa",
                    CondOp::StartsWith => "bắt đầu",
                    CondOp::Regex => "khớp",
                    CondOp::Greater => ">",
                    CondOp::Less => "<",
                    CondOp::NotEmpty => "có giá trị",
                };
                format!("{f} {o} {}", cut(value, 16))
            }
            NodeKind::FormatNd30 { prompt, .. } => {
                if prompt.trim().is_empty() {
                    "Chuẩn mặc định".into()
                } else {
                    cut(prompt, 26)
                }
            }
            NodeKind::Ocr { output, lang } => format!(
                "{} · {lang}",
                if *output == OcrOut::Docx {
                    "ra Word"
                } else {
                    "PDF tìm kiếm được"
                }
            ),
            NodeKind::MergePdf { name } => format!("{}.pdf", cut(name, 22)),
            NodeKind::SplitPdf { every } => format!("mỗi {every} trang"),
            NodeKind::Watermark { text, .. } => format!("\"{}\"", cut(text, 20)),
            NodeKind::PageNumbers { format, skip_first } => format!("{format}{}", if *skip_first { " · bỏ trang 1" } else { "" }),
            NodeKind::StampImage { image, pages, .. } => format!("{} · trang {pages}", short(image)),
            NodeKind::DigitalSign { pfx, thumbprint, .. } => {
                if !pfx.trim().is_empty() {
                    short(pfx)
                } else if !thumbprint.trim().is_empty() {
                    "Chứng thư / USB token".into()
                } else {
                    "chưa chọn chứng thư".into()
                }
            }
            NodeKind::Encrypt { .. } => "AES-128".into(),
            NodeKind::Redact { terms } => cut(&terms.replace('\n', "; "), 26),
            NodeKind::ExtractInfo { use_ai, .. } => {
                if *use_ai {
                    "Số, ngày, trích yếu · AI".into()
                } else {
                    "Số, ngày, trích yếu".into()
                }
            }
            NodeKind::AiClassify { categories, key } => format!("{{{key}}} = {}", cut(categories, 22)),
            NodeKind::AiSummarize { max_words } => format!("≤ {max_words} từ › {{tom_tat}}"),
            NodeKind::Rename { template } => cut(template, 28),
            NodeKind::SaveTo { folder, overwrite } => format!("{}{}", short(folder), if *overwrite { " · ghi đè" } else { "" }),
            NodeKind::MoveSource { folder } => short(folder),
            NodeKind::WriteLog { file, .. } => short(file),
            NodeKind::Notify { message } => cut(message, 26),
            NodeKind::ToDocx | NodeKind::ToPdf | NodeKind::Compress | NodeKind::ExtractText => String::new(),
        }
    }

    /// Khối có thể thay đổi/di chuyển tệp gốc hoặc không hoàn tác được.
    pub fn risk(&self) -> Option<&'static str> {
        match self {
            NodeKind::MoveSource { .. } => Some("Di chuyển tệp gốc sang thư mục khác"),
            NodeKind::SaveTo { overwrite: true, .. } => Some("Ghi đè tệp trùng tên ở thư mục đích"),
            NodeKind::DigitalSign { .. } => Some("Ký số bằng chứng thư của bạn"),
            NodeKind::Redact { .. } => Some("Xóa vĩnh viễn nội dung trong bản xuất"),
            NodeKind::Encrypt { .. } => Some("Khóa PDF bằng mật khẩu"),
            _ => None,
        }
    }

    /// Khối mặc định theo khóa loại (VD "ocr").
    pub fn from_type_key(k: &str) -> Option<NodeKind> {
        Self::catalog().into_iter().find(|n| n.type_key() == k)
    }

    /// Tất cả loại khối với tham số mặc định (cho menu thêm khối).
    pub fn catalog() -> Vec<NodeKind> {
        vec![
            NodeKind::Manual,
            NodeKind::WatchFolder { folder: String::new(), patterns: "*.pdf;*.docx;*.doc".into(), recursive: false, process_existing: false },
            NodeKind::Schedule { kind: ScheduleKind::Daily, every_minutes: 60, at: "17:00".into(), weekdays_only: true },
            NodeKind::ListFolder { folder: String::new(), patterns: "*.pdf".into(), recursive: false },
            NodeKind::Condition { field: CondField::Ext, key: String::new(), op: CondOp::Equals, value: "pdf".into() },
            NodeKind::ToDocx,
            NodeKind::FormatNd30 { prompt: String::new(), spec_file: String::new() },
            NodeKind::ToPdf,
            NodeKind::Ocr { output: OcrOut::Pdf, lang: "vie+eng".into() },
            NodeKind::MergePdf { name: "ho_so_{ngay}".into() },
            NodeKind::SplitPdf { every: 1 },
            NodeKind::Watermark { text: "BẢN SAO".into(), opacity: 0.25 },
            NodeKind::PageNumbers { format: "{n}".into(), skip_first: true },
            NodeKind::StampImage { image: String::new(), width_mm: 40.0, pages: "last".into() },
            NodeKind::DigitalSign { pfx: String::new(), password: String::new(), thumbprint: String::new(), reason: "Phê duyệt văn bản".into(), visible: true },
            NodeKind::Compress,
            NodeKind::Encrypt { password: String::new() },
            NodeKind::Redact { terms: String::new() },
            NodeKind::ExtractText,
            NodeKind::ExtractInfo { use_ai: false, extra_fields: String::new() },
            NodeKind::AiClassify { categories: "Quyết định; Công văn; Kế hoạch; Báo cáo; Thông báo; Tờ trình; Khác".into(), key: "loai".into() },
            NodeKind::AiSummarize { max_words: 60 },
            NodeKind::Rename { template: "{ngay}_{ten}".into() },
            NodeKind::SaveTo { folder: String::new(), overwrite: false },
            NodeKind::MoveSource { folder: String::new() },
            NodeKind::WriteLog { file: "so_van_ban.csv".into(), columns: "Ngày xử lý={ngay}; Số ký hiệu={so_ky_hieu}; Ngày VB={ngay_van_ban}; Cơ quan={co_quan}; Trích yếu={trich_yeu}; Tệp={tep}".into() },
            NodeKind::Notify { message: "Đã xử lý {tep}".into() },
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WfNode {
    pub id: usize,
    pub kind: NodeKind,
    #[serde(default)]
    pub pos: (f32, f32),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WfEdge {
    pub from: usize,
    #[serde(default)]
    pub from_port: usize,
    pub to: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workflow {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub enabled: bool,
    pub nodes: Vec<WfNode>,
    pub edges: Vec<WfEdge>,
}

impl Workflow {
    pub fn new(name: &str) -> Self {
        Workflow {
            id: new_id(),
            name: name.into(),
            description: String::new(),
            enabled: false,
            nodes: vec![],
            edges: vec![],
        }
    }

    pub fn trigger(&self) -> Option<&WfNode> {
        self.nodes.iter().find(|n| n.kind.is_trigger())
    }

    /// Kiểm tra cấu trúc: có đúng một khối kích hoạt, không vòng lặp, cạnh hợp lệ.
    pub fn validate(&self) -> Vec<String> {
        let mut errs = vec![];
        let triggers = self.nodes.iter().filter(|n| n.kind.is_trigger()).count();
        if triggers == 0 {
            errs.push("Chưa có khối kích hoạt (Chạy bằng tay / Theo dõi thư mục / Hẹn giờ)".into());
        }
        if triggers > 1 {
            errs.push("Chỉ được có một khối kích hoạt".into());
        }
        for e in &self.edges {
            let (Some(a), Some(b)) = (self.nodes.iter().find(|n| n.id == e.from), self.nodes.iter().find(|n| n.id == e.to)) else {
                errs.push("Có dây nối tới khối không tồn tại".into());
                continue;
            };
            if e.from_port >= a.kind.outputs() || b.kind.inputs() == 0 {
                errs.push(format!("Dây nối không hợp lệ: {} › {}", a.kind.label(), b.kind.label()));
            }
        }
        if exec::topo_order(self).is_none() {
            errs.push("Workflow có vòng lặp".into());
        }
        for n in &self.nodes {
            let missing = match &n.kind {
                NodeKind::WatchFolder { folder, .. }
                | NodeKind::ListFolder { folder, .. }
                | NodeKind::SaveTo { folder, .. }
                | NodeKind::MoveSource { folder } => folder.trim().is_empty(),
                NodeKind::DigitalSign { pfx, thumbprint, .. } => pfx.trim().is_empty() && thumbprint.trim().is_empty(),
                NodeKind::StampImage { image, .. } => image.trim().is_empty(),
                NodeKind::Encrypt { password } => password.is_empty(),
                _ => false,
            };
            if missing {
                errs.push(format!("Khối \"{}\" chưa điền đủ thông tin", n.kind.label()));
            }
        }
        errs
    }

    pub fn dir() -> PathBuf {
        let d = crate::config_dir().join("workflows");
        let _ = std::fs::create_dir_all(&d);
        d
    }

    pub fn path(&self) -> PathBuf {
        Self::dir().join(format!("{}.json", self.id))
    }

    pub fn save(&self) -> anyhow::Result<()> {
        std::fs::write(self.path(), serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn delete(&self) {
        let _ = std::fs::remove_file(self.path());
        let _ = std::fs::remove_file(scheduler::state_path(&self.id));
    }

    pub fn load_all() -> Vec<Workflow> {
        let mut v: Vec<Workflow> = std::fs::read_dir(Self::dir())
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
                    .filter_map(|e| std::fs::read_to_string(e.path()).ok())
                    .filter_map(|s| serde_json::from_str(&s).ok())
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }
}

pub fn new_id() -> String {
    let n = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64;
    format!("wf{:x}", n ^ (std::process::id() as u64) << 20)
}
