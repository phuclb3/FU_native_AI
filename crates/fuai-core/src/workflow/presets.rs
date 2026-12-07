//! Các workflow mẫu dùng ngay.

use super::*;

impl Workflow {
    /// Thêm khối, trả về id.
    pub fn add_node(&mut self, kind: NodeKind, pos: (f32, f32)) -> usize {
        let id = self.nodes.iter().map(|n| n.id + 1).max().unwrap_or(0);
        self.nodes.push(WfNode { id, kind, pos });
        id
    }

    pub fn connect(&mut self, from: usize, from_port: usize, to: usize) {
        if !self.edges.iter().any(|e| e.from == from && e.from_port == from_port && e.to == to) {
            self.edges.push(WfEdge { from, from_port, to });
        }
    }

    /// Dựng workflow dạng chuỗi thẳng: khối 1 › khối 2 › …
    pub fn chain(name: &str, description: &str, kinds: Vec<NodeKind>) -> Workflow {
        let mut wf = Workflow::new(name);
        wf.description = description.into();
        let mut prev: Option<usize> = None;
        for (i, k) in kinds.into_iter().enumerate() {
            let id = wf.add_node(k, (40.0 + 240.0 * i as f32, 80.0 + if i % 2 == 1 { 50.0 } else { 0.0 }));
            if let Some(p) = prev {
                wf.connect(p, 0, id);
            }
            prev = Some(id);
        }
        super::ai_build::layout(&mut wf);
        wf
    }
}

fn docs(sub: &str) -> String {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("FU Native AI")
        .join(sub)
        .display()
        .to_string()
}

pub struct Preset {
    pub title: &'static str,
    pub summary: &'static str,
    pub build: fn() -> Workflow,
}

pub fn all() -> Vec<Preset> {
    vec![
        Preset {
            title: "Số hóa văn bản đến",
            summary: "Theo dõi thư mục scan › OCR › trích số, ngày, trích yếu › đổi tên › lưu + ghi sổ",
            build: so_hoa_vb_den,
        },
        Preset {
            title: "Phát hành văn bản đi",
            summary: "Word › định dạng NĐ30 › PDF › đánh số trang › ký số › lưu",
            build: phat_hanh_vb_di,
        },
        Preset {
            title: "Chuẩn hóa NĐ30 hàng loạt",
            summary: "Định dạng lại toàn bộ tệp Word trong một thư mục",
            build: chuan_hoa_hang_loat,
        },
        Preset {
            title: "Phân loại văn bản bằng AI",
            summary: "AI xếp văn bản vào thư mục theo loại (Quyết định, Công văn…)",
            build: phan_loai_ai,
        },
        Preset {
            title: "Gộp hồ sơ cuối ngày",
            summary: "17:00 mỗi ngày làm việc: gộp PDF trong thư mục thành một hồ sơ, nén, lưu",
            build: gop_ho_so,
        },
        Preset {
            title: "Bản sao có đóng dấu",
            summary: "Đóng chữ \"BẢN SAO\", đặt mật khẩu và lưu",
            build: ban_sao,
        },
    ]
}

pub fn so_hoa_vb_den() -> Workflow {
    let mut wf = Workflow::new("Số hóa văn bản đến");
    wf.description = "Tệp scan mới trong thư mục › PDF tìm kiếm được, đặt tên theo số/ngày, ghi sổ văn bản đến".into();
    let t = wf.add_node(
        NodeKind::WatchFolder {
            folder: docs("Scan"),
            patterns: "*.pdf;*.jpg;*.png".into(),
            recursive: false,
            process_existing: false,
        },
        (20.0, 120.0),
    );
    let ocr = wf.add_node(
        NodeKind::Ocr {
            output: OcrOut::Pdf,
            lang: "vie+eng".into(),
        },
        (260.0, 120.0),
    );
    let info = wf.add_node(
        NodeKind::ExtractInfo {
            use_ai: true,
            extra_fields: String::new(),
        },
        (500.0, 120.0),
    );
    let ren = wf.add_node(
        NodeKind::Rename {
            template: "{ngay_van_ban}_{so_ky_hieu}_{trich_yeu}".into(),
        },
        (740.0, 60.0),
    );
    let save = wf.add_node(
        NodeKind::SaveTo {
            folder: docs("Văn bản đến/{nam}/{thang}"),
            overwrite: false,
        },
        (980.0, 60.0),
    );
    let log = wf.add_node(
        NodeKind::WriteLog {
            file: docs("so_van_ban_den.csv"),
            columns: "Ngày đến={ngay}; Số ký hiệu={so_ky_hieu}; Ngày VB={ngay_van_ban}; Cơ quan ban hành={co_quan}; Loại={loai}; Trích yếu={trich_yeu}; Tệp={tep}".into(),
        },
        (1220.0, 60.0),
    );
    let mv = wf.add_node(
        NodeKind::MoveSource {
            folder: docs("Scan/Đã xử lý"),
        },
        (740.0, 220.0),
    );
    wf.connect(t, 0, ocr);
    wf.connect(ocr, 0, info);
    wf.connect(info, 0, ren);
    wf.connect(ren, 0, save);
    wf.connect(save, 0, log);
    wf.connect(info, 0, mv);
    super::ai_build::layout(&mut wf);
    wf
}

pub fn phat_hanh_vb_di() -> Workflow {
    Workflow::chain(
        "Phát hành văn bản đi",
        "Chọn tệp Word đã duyệt › chuẩn NĐ30 › PDF có số trang › ký số › lưu",
        vec![
            NodeKind::Manual,
            NodeKind::FormatNd30 {
                prompt: String::new(),
                spec_file: String::new(),
            },
            NodeKind::ToPdf,
            NodeKind::PageNumbers {
                format: "{n}".into(),
                skip_first: true,
            },
            NodeKind::DigitalSign {
                pfx: String::new(),
                password: String::new(),
                thumbprint: String::new(),
                reason: "Phát hành văn bản".into(),
                visible: true,
            },
            NodeKind::SaveTo {
                folder: docs("Văn bản đi/{nam}"),
                overwrite: false,
            },
        ],
    )
}

pub fn chuan_hoa_hang_loat() -> Workflow {
    Workflow::chain(
        "Chuẩn hóa NĐ30 hàng loạt",
        "Định dạng lại mọi tệp Word trong thư mục nguồn, lưu sang thư mục khác",
        vec![
            NodeKind::Manual,
            NodeKind::ListFolder {
                folder: docs("Cần chuẩn hóa"),
                patterns: "*.docx;*.doc".into(),
                recursive: true,
            },
            NodeKind::FormatNd30 {
                prompt: String::new(),
                spec_file: String::new(),
            },
            NodeKind::SaveTo {
                folder: docs("Đã chuẩn hóa"),
                overwrite: true,
            },
        ],
    )
}

pub fn phan_loai_ai() -> Workflow {
    Workflow::chain(
        "Phân loại văn bản bằng AI",
        "AI đọc nội dung và xếp vào thư mục theo loại văn bản",
        vec![
            NodeKind::WatchFolder {
                folder: docs("Hộp thư đến"),
                patterns: "*.pdf;*.docx".into(),
                recursive: false,
                process_existing: true,
            },
            NodeKind::ExtractInfo {
                use_ai: false,
                extra_fields: String::new(),
            },
            NodeKind::AiClassify {
                categories: "Quyết định; Công văn; Kế hoạch; Báo cáo; Thông báo; Tờ trình; Giấy mời; Khác".into(),
                key: "nhom".into(),
            },
            NodeKind::SaveTo {
                folder: docs("Phân loại/{nhom}"),
                overwrite: false,
            },
            NodeKind::MoveSource {
                folder: docs("Hộp thư đến/Đã phân loại"),
            },
        ],
    )
}

pub fn gop_ho_so() -> Workflow {
    Workflow::chain(
        "Gộp hồ sơ cuối ngày",
        "17:00 các ngày làm việc gộp mọi PDF trong thư mục thành một hồ sơ",
        vec![
            NodeKind::Schedule {
                kind: ScheduleKind::Daily,
                every_minutes: 60,
                at: "17:00".into(),
                weekdays_only: true,
            },
            NodeKind::ListFolder {
                folder: docs("Hồ sơ trong ngày"),
                patterns: "*.pdf".into(),
                recursive: false,
            },
            NodeKind::MergePdf {
                name: "ho_so_{ngay}".into(),
            },
            NodeKind::Compress,
            NodeKind::SaveTo {
                folder: docs("Lưu trữ/{nam}"),
                overwrite: false,
            },
        ],
    )
}

pub fn ban_sao() -> Workflow {
    Workflow::chain(
        "Bản sao có đóng dấu",
        "Đóng chữ BẢN SAO và khóa mật khẩu trước khi gửi ra ngoài",
        vec![
            NodeKind::Manual,
            NodeKind::ToPdf,
            NodeKind::Watermark {
                text: "BẢN SAO".into(),
                opacity: 0.25,
            },
            NodeKind::Encrypt { password: "123456".into() },
            NodeKind::SaveTo {
                folder: docs("Bản sao"),
                overwrite: false,
            },
        ],
    )
}
