use crate::app::{open_path, App};
use crate::jobs::Msg;
use crate::theme::{self, ic};
use egui::{Color32, RichText};
use std::path::PathBuf;
use fuai_core::ai::tasks::{self, Correction};
use fuai_core::docx::DocxPackage;
use fuai_core::nd30::spec::{PageNumberPos, RoleStyle};
use fuai_core::nd30::{self, Align, FormatSpec, Issue, LineSpacing, Role, Severity};

#[derive(Default)]
pub struct WordState {
    pub path: Option<PathBuf>,
    pub texts: Vec<String>,
    pub in_table: Vec<bool>,
    pub roles: Vec<Role>,
    pub auto_roles: Vec<Role>,
    pub prompt: String,
    pub prompt_note: String,
    pub issues: Vec<Issue>,
    pub corrections: Vec<Correction>,
    pub last_output: Option<PathBuf>,
    pub export_pdf: bool,
    pub open_after: bool,
    pub hide_empty: bool,
    pub filter: String,
    /// Tệp gốc nếu là .doc/.rtf/.odt đã được chuyển đổi
    pub original: Option<PathBuf>,
    pub side: Side,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum Side {
    #[default]
    Spec,
    Check,
}

const EXAMPLES: &[&str] = &[
    "cỡ chữ 13",
    "lề trái 35mm; lề phải 20mm",
    "giãn dòng 1.5",
    "cách đoạn sau 6pt",
    "đánh số trang ở chân trang bên phải",
    "in nghiêng căn cứ",
    "tên loại văn bản cỡ 15 và trích yếu cỡ 14",
    "in đậm các đoạn có chữ \"chịu trách nhiệm thi hành\"",
];

pub fn role_color(r: Role) -> Color32 {
    use Role::*;
    match r {
        QuocHieu | TieuNgu | CoQuanChuQuan | CoQuanBanHanh | SoKyHieu | TrichYeuCongVan | DiaDanhNgayThang => {
            Color32::from_rgb(0xD1, 0x4B, 0x4B)
        }
        TenLoai | TrichYeu | ThamQuyen | BanHanh | KinhGui => Color32::from_rgb(0x2F, 0x6F, 0xE0),
        CanCu => Color32::from_rgb(0x8A, 0x5C, 0xD6),
        Phan | Chuong | Muc | TieuMuc | TieuDe | DeMuc | Dieu => Color32::from_rgb(0x12, 0x9A, 0x84),
        Khoan | Diem => Color32::from_rgb(0x3A, 0x9C, 0xC4),
        NoiNhan | NoiNhanMuc | QuyenHanChucVu | HoTen => Color32::from_rgb(0xD0, 0x8A, 0x16),
        _ => Color32::from_rgb(0x8B, 0x93, 0xA3),
    }
}

fn role_icon(r: Role) -> &'static str {
    use Role::*;
    match r {
        QuocHieu | TieuNgu => ic::FLAG,
        CoQuanChuQuan | CoQuanBanHanh => ic::BUILDINGS,
        SoKyHieu => ic::HASH,
        TrichYeuCongVan | TrichYeu => ic::TEXT_ALIGN_CENTER,
        DiaDanhNgayThang => ic::CALENDAR_BLANK,
        TenLoai => ic::TEXT_T,
        ThamQuyen | QuyenHanChucVu => ic::USER_CIRCLE,
        CanCu => ic::SCALES,
        BanHanh => ic::GAVEL,
        KinhGui => ic::ENVELOPE_SIMPLE,
        Phan | Chuong | Muc | TieuMuc | TieuDe | DeMuc => ic::BOOKMARK_SIMPLE,
        Dieu => ic::PARAGRAPH,
        Khoan | Diem => ic::LIST_NUMBERS,
        NoiNhan | NoiNhanMuc => ic::PAPER_PLANE_TILT,
        HoTen => ic::SIGNATURE,
        BangBieu => ic::TABLE,
        DongTrong => ic::MINUS,
        NoiDung => ic::TEXT_ALIGN_JUSTIFY,
    }
}

pub fn open_file(app: &mut App, path: PathBuf) {
    // .doc/.rtf/.odt › .docx
    let path = match fuai_core::convert::ensure_docx(&path) {
        Ok(p) => {
            if p != path {
                app.info(format!("Đã chuyển {} sang .docx", path.display()));
                app.word.original = Some(path.clone());
            } else {
                app.word.original = None;
            }
            p
        }
        Err(e) => {
            app.error(format!("{e:#}"));
            return;
        }
    };
    app.word.path = Some(path.clone());
    app.word.corrections.clear();
    app.word.last_output = None;
    app.jobs.spawn("Đang phân tích cấu trúc văn bản…", move |tx| {
        let mut pkg = DocxPackage::open(&path)?;
        let (paras, roles) = nd30::analyze(&mut pkg)?;
        tx.send(Msg::Analyzed {
            texts: paras.iter().map(|p| p.trimmed()).collect(),
            in_table: paras.iter().map(|p| p.table.is_some()).collect(),
            roles,
        })?;
        Ok(())
    });
}

fn recheck(app: &mut App) {
    let items: Vec<(usize, String, Role)> = app
        .word
        .texts
        .iter()
        .enumerate()
        .map(|(i, t)| (i, t.clone(), app.word.roles[i]))
        .collect();
    app.word.issues = nd30::check(&items);
}

pub fn on_msg(app: &mut App, m: Msg) {
    match m {
        Msg::Analyzed { texts, in_table, roles } => {
            app.word.texts = texts;
            app.word.in_table = in_table;
            app.word.auto_roles = roles.clone();
            app.word.roles = roles;
            recheck(app);
            app.info(format!("Đã nhận diện {} đoạn", app.word.texts.len()));
        }
        Msg::AiRoles(r) => {
            let changed = r.iter().zip(&app.word.roles).filter(|(a, b)| a != b).count();
            if r.len() == app.word.roles.len() {
                app.word.roles = r;
            }
            recheck(app);
            app.info(format!("AI đã rà soát cấu trúc: sửa {changed} đoạn"));
        }
        Msg::PromptPatched(r) => match app.spec.apply_json_patch(&r.patch) {
            Ok(()) => {
                app.word.prompt_note = format!("✔ {}{}", r.explanation, if r.used_ai { "  (AI)" } else { "" });
                app.info(app.word.prompt_note.clone());
            }
            Err(e) => app.error(format!("Không áp dụng được: {e}")),
        },
        Msg::Formatted { report, issues, output } => {
            app.word.issues = issues;
            app.info(format!("✔ Đã định dạng {} đoạn › {}", report.paragraphs.len(), output.display()));
            if app.word.open_after {
                open_path(&output);
            }
            app.word.last_output = Some(output);
        }
        Msg::Proofread(c) => {
            app.info(format!("Soát lỗi xong: {} gợi ý", c.len()));
            app.word.corrections = c;
        }
        _ => {}
    }
}

fn do_format(app: &mut App) {
    let Some(input) = app.word.path.clone() else { return };
    let named = app.word.original.clone().unwrap_or(input.clone());
    let stem = named.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let Some(out) = rfd::FileDialog::new()
        .set_title("Lưu văn bản đã định dạng")
        .set_directory(named.parent().unwrap_or(std::path::Path::new(".")))
        .set_file_name(format!("{stem}_ND30.docx"))
        .add_filter("Word", &["docx"])
        .save_file()
    else {
        return;
    };
    let spec = app.spec.clone();
    let roles = app.word.roles.clone();
    let pdf = app.word.export_pdf;
    app.jobs.spawn("Đang định dạng theo NĐ30…", move |tx| {
        let mut pkg = DocxPackage::open(&input)?;
        let report = nd30::format_document(&mut pkg, &spec, Some(roles))?;
        pkg.save(&out)?;
        let items: Vec<_> = report.paragraphs.iter().map(|p| (p.index, p.text.clone(), p.role)).collect();
        let issues = nd30::check(&items);
        if pdf {
            tx.send(Msg::Status("Đang xuất PDF…".into()))?;
            let p = out.with_extension("pdf");
            fuai_core::convert::docx_to_pdf(&out, &p)?;
        }
        tx.send(Msg::Formatted {
            report,
            issues,
            output: out,
        })?;
        Ok(())
    });
}

fn do_batch(app: &mut App) {
    let Some(dir) = rfd::FileDialog::new().set_title("Chọn thư mục chứa các tệp .docx").pick_folder() else {
        return;
    };
    let spec = app.spec.clone();
    app.jobs.spawn("Đang định dạng hàng loạt…", move |tx| {
        let out_dir = dir.join("Da_dinh_dang_ND30");
        std::fs::create_dir_all(&out_dir)?;
        let mut ok = 0;
        let mut fail = 0;
        for e in std::fs::read_dir(&dir)? {
            let p = e?.path();
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if crate::app::ext(&p) != "docx" || name.starts_with("~$") {
                continue;
            }
            tx.send(Msg::Status(format!("Đang xử lý {name}…")))?;
            match nd30::format_file(&p, &out_dir.join(&name), &spec) {
                Ok(_) => ok += 1,
                Err(e) => {
                    fail += 1;
                    tx.send(Msg::Error(format!("{name}: {e}")))?;
                }
            }
        }
        tx.send(Msg::Status(format!(
            "Hàng loạt: {ok} tệp thành công, {fail} lỗi › {}",
            out_dir.display()
        )))?;
        open_path(&out_dir);
        Ok(())
    });
}

fn tri(ui: &mut egui::Ui, icon: &str, tip: &str, v: &mut Option<bool>) {
    let p = theme::pal(ui);
    let (txt, col) = match v {
        None => (RichText::new(icon).color(p.muted), p.subtle),
        Some(true) => (RichText::new(icon).color(Color32::WHITE), p.accent),
        Some(false) => (RichText::new(icon).color(p.muted).strikethrough(), p.subtle),
    };
    let r = ui.add(egui::Button::new(txt.size(15.0)).fill(col).min_size(egui::vec2(30.0, 28.0)));
    if r.clicked() {
        *v = match v {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) => None,
        };
    }
    r.on_hover_text(format!(
        "{tip}: {}",
        match v {
            None => "giữ nguyên",
            Some(true) => "bật",
            Some(false) => "tắt",
        }
    ));
}

fn align_combo(ui: &mut egui::Ui, v: &mut Option<Align>, id: impl std::hash::Hash) {
    let icon = |a: &Option<Align>| match a {
        None | Some(Align::Keep) => ic::MINUS,
        Some(Align::Left) => ic::TEXT_ALIGN_LEFT,
        Some(Align::Center) => ic::TEXT_ALIGN_CENTER,
        Some(Align::Right) => ic::TEXT_ALIGN_RIGHT,
        Some(Align::Justify) => ic::TEXT_ALIGN_JUSTIFY,
    };
    egui::ComboBox::from_id_salt(id)
        .width(46.0)
        .selected_text(RichText::new(icon(v)).size(15.0))
        .show_ui(ui, |ui| {
            for (a, n) in [
                (Some(Align::Justify), "Căn đều"),
                (Some(Align::Left), "Căn trái"),
                (Some(Align::Center), "Căn giữa"),
                (Some(Align::Right), "Căn phải"),
                (Some(Align::Keep), "Giữ nguyên"),
            ] {
                ui.selectable_value(v, a, format!("{}  {n}", icon(&a)));
            }
        });
}

fn spec_panel(ui: &mut egui::Ui, spec: &mut FormatSpec) {
    let p = theme::pal(ui);
    theme::card(ui, |ui| {
        theme::section(ui, ic::FRAME_CORNERS, "Trang & lề");
        theme::field_row(ui, "Khổ giấy", |ui| {
            let mut a4 = spec.page.width_mm == 210.0;
            if theme::segmented(ui, &mut a4, &[(true, "A4"), (false, "A5")]) {
                (spec.page.width_mm, spec.page.height_mm) = if a4 { (210.0, 297.0) } else { (148.0, 210.0) };
            }
        });
        theme::field_row(ui, "Trên · Dưới", |ui| {
            ui.add(egui::DragValue::new(&mut spec.page.margin_top_mm).range(0.0..=60.0).suffix(" mm"));
            ui.add(
                egui::DragValue::new(&mut spec.page.margin_bottom_mm)
                    .range(0.0..=60.0)
                    .suffix(" mm"),
            );
        });
        theme::field_row(ui, "Trái · Phải", |ui| {
            ui.add(egui::DragValue::new(&mut spec.page.margin_left_mm).range(0.0..=60.0).suffix(" mm"));
            ui.add(egui::DragValue::new(&mut spec.page.margin_right_mm).range(0.0..=60.0).suffix(" mm"));
        });
    });
    ui.add_space(8.0);
    theme::card(ui, |ui| {
        theme::section(ui, ic::TEXT_AA, "Chữ & đoạn");
        theme::field_row(ui, "Phông", |ui| {
            ui.add(egui::TextEdit::singleline(&mut spec.font_family).desired_width(150.0));
        });
        theme::field_row(ui, "Cỡ chữ", |ui| {
            ui.add(egui::DragValue::new(&mut spec.body_size).range(8.0..=20.0).speed(0.5).suffix(" pt"));
        });
        theme::field_row(ui, "Giãn dòng", |ui| {
            let (mut mode, mut val) = match spec.line_spacing {
                LineSpacing::Multiple(v) => (0, v),
                LineSpacing::Exact(v) => (1, v),
                LineSpacing::AtLeast(v) => (2, v),
            };
            egui::ComboBox::from_id_salt("lsmode")
                .width(80.0)
                .selected_text(["Bội số", "Chính xác", "Tối thiểu"][mode])
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut mode, 0, "Bội số");
                    ui.selectable_value(&mut mode, 1, "Chính xác (pt)");
                    ui.selectable_value(&mut mode, 2, "Tối thiểu (pt)");
                });
            if mode == 0 && val > 4.0 {
                val = 1.2;
            }
            if mode != 0 && val < 4.0 {
                val = 17.0;
            }
            ui.add(egui::DragValue::new(&mut val).speed(0.05).range(0.8..=40.0));
            spec.line_spacing = match mode {
                0 => LineSpacing::Multiple(val),
                1 => LineSpacing::Exact(val),
                _ => LineSpacing::AtLeast(val),
            };
        });
        theme::field_row(ui, "Cách đoạn", |ui| {
            ui.add(
                egui::DragValue::new(&mut spec.space_before_pt)
                    .range(0.0..=48.0)
                    .prefix("trước ")
                    .suffix(" pt"),
            );
            ui.add(
                egui::DragValue::new(&mut spec.space_after_pt)
                    .range(0.0..=48.0)
                    .prefix("sau ")
                    .suffix(" pt"),
            );
        });
        theme::field_row(ui, "Thụt đầu dòng", |ui| {
            ui.add(
                egui::DragValue::new(&mut spec.first_line_indent_cm)
                    .range(0.0..=3.0)
                    .speed(0.01)
                    .suffix(" cm"),
            );
        });
    });
    ui.add_space(8.0);
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            theme::section(ui, ic::HASH, "Số trang");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                toggle(ui, &mut spec.page_numbers.enabled);
            });
        });
        if spec.page_numbers.enabled {
            theme::field_row(ui, "Vị trí", |ui| {
                theme::segmented(
                    ui,
                    &mut spec.page_numbers.position,
                    &[(PageNumberPos::Header, "Đầu trang"), (PageNumberPos::Footer, "Chân trang")],
                );
            });
            theme::field_row(ui, "Căn · Cỡ", |ui| {
                theme::segmented(
                    ui,
                    &mut spec.page_numbers.align,
                    &[(Align::Center, ic::TEXT_ALIGN_CENTER), (Align::Right, ic::TEXT_ALIGN_RIGHT)],
                );
                ui.add(egui::DragValue::new(&mut spec.page_numbers.size).range(8.0..=20.0).suffix(" pt"));
            });
            theme::field_row(ui, "Ẩn trang đầu", |ui| {
                toggle(ui, &mut spec.page_numbers.hide_first_page);
            });
        }
    });
    ui.add_space(8.0);
    theme::card(ui, |ui| {
        theme::section(ui, ic::SLIDERS_HORIZONTAL, "Tự động");
        for (v, label, tip) in [
            (&mut spec.draw_rules, "Kẻ đường ngang", "Dưới tiêu ngữ, tên cơ quan, trích yếu"),
            (
                &mut spec.force_uppercase,
                "Chữ in hoa bắt buộc",
                "Quốc hiệu, tên cơ quan, tên loại…",
            ),
            (
                &mut spec.adjust_tables,
                "Căn bảng tiêu đề / chữ ký",
                "Bỏ viền, chia lại độ rộng cột",
            ),
            (
                &mut spec.signature_table,
                "Nơi nhận ↔ chữ ký 2 cột",
                "Đưa nơi nhận và chữ ký về bảng 2 cột",
            ),
            (&mut spec.black_text, "Chữ màu đen", ""),
            (&mut spec.clean_direct_format, "Xóa tô nền", ""),
        ] {
            ui.horizontal(|ui| {
                let l = ui.label(label);
                if !tip.is_empty() {
                    l.on_hover_text(tip);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    toggle(ui, v);
                });
            });
        }
    });
    ui.add_space(8.0);
    theme::card(ui, |ui| {
        egui::CollapsingHeader::new(
            RichText::new(format!("{}  Từng thành phần", ic::LIST_BULLETS)).font(egui::FontId::new(14.5, theme::semibold())),
        )
        .id_salt("roles")
        .show(ui, |ui| {
            for r in Role::ALL {
                if matches!(r, Role::DongTrong) {
                    continue;
                }
                let eff = spec.effective(r);
                let st: &mut RoleStyle = spec.roles.entry(r).or_default();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(role_icon(r)).color(role_color(r)));
                    ui.label(RichText::new(r.label()).size(13.0));
                });
                ui.horizontal(|ui| {
                    let mut sz = st.size.unwrap_or(eff.size.unwrap_or(14.0));
                    if ui
                        .add(egui::DragValue::new(&mut sz).range(8.0..=24.0).speed(0.5).suffix("pt"))
                        .changed()
                    {
                        st.size = Some(sz);
                    }
                    tri(ui, ic::TEXT_B, "Đậm", &mut st.bold);
                    tri(ui, ic::TEXT_ITALIC, "Nghiêng", &mut st.italic);
                    tri(ui, ic::TEXT_AA, "In hoa", &mut st.uppercase);
                    align_combo(ui, &mut st.align, ("a", r));
                });
                ui.add_space(4.0);
            }
        });
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if theme::button(ui, ic::ARROW_COUNTER_CLOCKWISE, "Mặc định NĐ30", true).clicked() {
            *spec = FormatSpec::default();
        }
        if theme::icon_button(ui, ic::FLOPPY_DISK, "Lưu mẫu thông số", true).clicked() {
            if let Some(f) = rfd::FileDialog::new()
                .set_file_name("mau_dinh_dang.json")
                .add_filter("JSON", &["json"])
                .save_file()
            {
                let _ = spec.save(&f);
            }
        }
        if theme::icon_button(ui, ic::FOLDER_OPEN, "Mở mẫu thông số", true).clicked() {
            if let Some(f) = rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file() {
                if let Ok(s) = FormatSpec::load(&f) {
                    *spec = s;
                }
            }
        }
    });
    if !spec.overrides.is_empty() {
        ui.horizontal(|ui| {
            theme::pill(ui, &format!("{} quy tắc riêng", spec.overrides.len()), p.accent);
            if ui.small_button(ic::X).on_hover_text("Xóa các quy tắc riêng").clicked() {
                spec.overrides.clear();
            }
        });
    }
}

/// Công tắc bật/tắt.
pub fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let p = theme::pal(ui);
    let size = egui::vec2(36.0, 20.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let bg = if *on { p.accent } else { p.border };
    ui.painter().rect_filled(rect, 10.0, bg);
    let x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), t);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 7.5, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn check_panel(ui: &mut egui::Ui, app: &mut App) {
    let p = theme::pal(ui);
    let n_err = app.word.issues.iter().filter(|i| i.severity == Severity::Loi).count();
    let n_warn = app.word.issues.iter().filter(|i| i.severity == Severity::CanhBao).count();
    let n_tip = app.word.issues.len() - n_err - n_warn;
    theme::card(ui, |ui| {
        theme::section(ui, ic::SEAL_CHECK, "Kiểm tra thể thức");
        if app.word.roles.is_empty() {
            ui.label(theme::muted(ui, "Mở một văn bản để kiểm tra"));
            return;
        }
        ui.horizontal(|ui| {
            theme::pill(
                ui,
                &format!("{} {n_err} lỗi", ic::X_CIRCLE),
                if n_err > 0 { p.danger } else { p.muted },
            );
            theme::pill(
                ui,
                &format!("{} {n_warn} cảnh báo", ic::WARNING),
                if n_warn > 0 { p.warning } else { p.muted },
            );
            theme::pill(ui, &format!("{} {n_tip} gợi ý", ic::LIGHTBULB), p.accent);
        });
        ui.add_space(6.0);
        if app.word.issues.is_empty() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(ic::CHECK_CIRCLE).color(p.success).size(18.0));
                ui.label("Đúng thể thức NĐ30");
            });
        }
        for i in &app.word.issues {
            let (icon, c) = match i.severity {
                Severity::Loi => (ic::X_CIRCLE, p.danger),
                Severity::CanhBao => (ic::WARNING, p.warning),
                Severity::GoiY => (ic::LIGHTBULB, p.accent),
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(icon).color(c));
                ui.label(RichText::new(&i.message).size(13.0));
                if let Some(pg) = i.paragraph {
                    ui.label(theme::muted(ui, &format!("#{pg}")));
                }
            });
            ui.add_space(2.0);
        }
    });
    if !app.word.corrections.is_empty() {
        ui.add_space(8.0);
        theme::card(ui, |ui| {
            theme::section(ui, ic::TEXT_A_UNDERLINE, &format!("Chính tả ({})", app.word.corrections.len()));
            for c in &app.word.corrections {
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::muted(ui, &format!("#{}", c.paragraph)));
                    ui.label(RichText::new(&c.original).strikethrough().color(p.danger));
                    ui.label(RichText::new(ic::ARROW_RIGHT).color(p.muted));
                    ui.label(RichText::new(&c.suggestion).color(p.success).strong());
                })
                .response
                .on_hover_text(&c.reason);
            }
        });
    }
}

pub fn ui(app: &mut App, ctx: &egui::Context) {
    let p = theme::palette(app.dark);
    egui::SidePanel::right("word_side")
        .resizable(true)
        .default_width(360.0)
        .frame(
            egui::Frame::new()
                .fill(p.bg)
                .inner_margin(egui::Margin::same(14))
                .stroke(egui::Stroke::new(1.0_f32, p.border)),
        )
        .show(ctx, |ui| {
            theme::segmented(
                ui,
                &mut app.word.side,
                &[
                    (Side::Spec, &format!("{}  Thông số", ic::SLIDERS)),
                    (Side::Check, &format!("{}  Kiểm tra", ic::SEAL_CHECK)),
                ],
            );
            ui.add_space(8.0);
            egui::ScrollArea::vertical().show(ui, |ui| match app.word.side {
                Side::Spec => spec_panel(ui, &mut app.spec),
                Side::Check => check_panel(ui, app),
            });
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::same(20)))
        .show(ctx, |ui| {
            let has = app.word.path.is_some() && !app.word.roles.is_empty();
            // --- tiêu đề + hành động
            ui.horizontal(|ui| {
                let sub = app
                    .word
                    .original
                    .as_ref()
                    .or(app.word.path.as_ref())
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Theo Nghị định 30/2020/NĐ-CP".into());
                theme::page_title(ui, ic::FILE_DOC, "Định dạng văn bản", &sub);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.menu_button(RichText::new(ic::CARET_DOWN).size(15.0), |ui| {
                        ui.checkbox(&mut app.word.export_pdf, "Xuất kèm PDF");
                        ui.checkbox(&mut app.word.open_after, "Mở sau khi lưu");
                    })
                    .response
                    .on_hover_text("Tùy chọn lưu");
                    if theme::primary_button(ui, ic::MAGIC_WAND, "Định dạng & lưu", has).clicked() {
                        do_format(app);
                    }
                    ui.add_space(6.0);
                    if let Some(o) = app.word.last_output.clone() {
                        if theme::icon_button(ui, ic::ARROW_SQUARE_OUT, "Mở tệp kết quả", true).clicked() {
                            open_path(&o);
                        }
                    }
                    if theme::icon_button(ui, ic::TEXT_A_UNDERLINE, "AI soát chính tả", has).clicked() {
                        if let Some(c) = app.ai_client() {
                            let texts = app.word.texts.clone();
                            app.word.side = Side::Check;
                            app.jobs.spawn("AI đang soát lỗi chính tả…", move |tx| {
                                let t2 = tx.clone();
                                let r = tasks::proofread(&c, &texts, move |f| {
                                    let _ = t2.send(Msg::Status(format!("AI đang soát lỗi… {:.0}%", f * 100.0)));
                                })?;
                                tx.send(Msg::Proofread(r))?;
                                Ok(())
                            });
                        } else {
                            app.error("Hãy bật Trợ lý AI");
                        }
                    }
                    if theme::icon_button(ui, ic::SPARKLE, "AI nhận diện lại cấu trúc", has).clicked() {
                        if let Some(c) = app.ai_client() {
                            let texts = app.word.texts.clone();
                            let roles = app.word.roles.clone();
                            app.jobs.spawn("AI đang rà soát cấu trúc…", move |tx| {
                                tx.send(Msg::AiRoles(tasks::refine_roles(&c, &texts, &roles)?))?;
                                Ok(())
                            });
                        } else {
                            app.error("Hãy bật Trợ lý AI");
                        }
                    }
                    if theme::icon_button(ui, ic::FOLDERS, "Định dạng cả thư mục", true).clicked() {
                        do_batch(app);
                    }
                    if theme::icon_button(ui, ic::FOLDER_OPEN, "Mở tệp Word (.docx, .doc)", true).clicked() {
                        if let Some(f) = rfd::FileDialog::new()
                            .add_filter("Word", &["docx", "doc", "rtf", "odt"])
                            .pick_file()
                        {
                            open_file(app, f);
                        }
                    }
                });
            });
            ui.add_space(14.0);

            // --- ô lệnh bằng lời
            egui::Frame::new()
                .fill(p.panel)
                .stroke(egui::Stroke::new(1.0_f32, p.border))
                .corner_radius(12)
                .inner_margin(egui::Margin {
                    left: 12,
                    right: 8,
                    top: 8,
                    bottom: 8,
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(ic::MAGIC_WAND).size(18.0).color(p.accent));
                        let w = ui.available_width() - 90.0;
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut app.word.prompt)
                                .hint_text("Ra lệnh định dạng… VD: cỡ chữ 13; lề trái 35mm; in nghiêng căn cứ")
                                .frame(false)
                                .desired_width(w)
                                .font(egui::FontId::new(14.0, egui::FontFamily::Proportional)),
                        );
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.menu_button(RichText::new(ic::LIGHTBULB).size(16.0), |ui| {
                            ui.label(theme::muted(ui, "Ví dụ"));
                            for e in EXAMPLES {
                                if ui.button(*e).clicked() {
                                    if !app.word.prompt.trim().is_empty() {
                                        app.word.prompt.push_str("; ");
                                    }
                                    app.word.prompt.push_str(e);
                                    ui.close_menu();
                                }
                            }
                        })
                        .response
                        .on_hover_text("Gợi ý câu lệnh");
                        let send = ui
                            .add(
                                egui::Button::new(RichText::new(ic::PAPER_PLANE_RIGHT).size(16.0).color(Color32::WHITE))
                                    .fill(p.accent)
                                    .min_size(egui::vec2(34.0, 30.0)),
                            )
                            .on_hover_text("Áp dụng (Enter)");
                        if (send.clicked() || enter) && !app.word.prompt.trim().is_empty() {
                            let prompt = app.word.prompt.clone();
                            let spec = app.spec.clone();
                            let client = app.ai_client();
                            app.jobs.spawn("Đang hiểu yêu cầu…", move |tx| {
                                let r = tasks::prompt_to_patch(client.as_ref(), &spec, &prompt)?;
                                tx.send(Msg::PromptPatched(r))?;
                                Ok(())
                            });
                        }
                    });
                });
            if !app.word.prompt_note.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.label(RichText::new(ic::CHECK).color(p.success));
                    ui.label(
                        RichText::new(app.word.prompt_note.trim_start_matches('✔').trim())
                            .color(p.muted)
                            .size(12.5),
                    );
                });
            }
            ui.add_space(12.0);

            if !has {
                if theme::empty_state(
                    ui,
                    ic::FILE_ARROW_UP,
                    "Kéo thả tệp Word vào đây",
                    "hoặc bấm để chọn tệp .docx / .doc",
                ) {
                    if let Some(f) = rfd::FileDialog::new()
                        .add_filter("Word", &["docx", "doc", "rtf", "odt"])
                        .pick_file()
                    {
                        open_file(app, f);
                    }
                }
                return;
            }

            // --- cấu trúc văn bản
            let mut changed = false;
            theme::card(ui, |ui| {
                ui.horizontal(|ui| {
                    theme::section(ui, ic::TREE_STRUCTURE, "Cấu trúc văn bản");
                    theme::pill(
                        ui,
                        &format!("{} đoạn", app.word.texts.iter().filter(|t| !t.is_empty()).count()),
                        p.muted,
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::icon_button(ui, ic::ARROW_COUNTER_CLOCKWISE, "Nhận diện lại", true).clicked() {
                            app.word.roles = app.word.auto_roles.clone();
                            changed = true;
                        }
                        let eye = if app.word.hide_empty { ic::EYE_SLASH } else { ic::EYE };
                        if theme::icon_button(ui, eye, "Ẩn/hiện dòng trống", true).clicked() {
                            app.word.hide_empty = !app.word.hide_empty;
                        }
                        ui.add(
                            egui::TextEdit::singleline(&mut app.word.filter)
                                .hint_text(format!("{}  Tìm…", ic::MAGNIFYING_GLASS))
                                .desired_width(160.0),
                        );
                    });
                });
                ui.add_space(6.0);
                let filter = app.word.filter.to_lowercase();
                let rows: Vec<usize> = (0..app.word.texts.len())
                    .filter(|&i| !(app.word.hide_empty && app.word.texts[i].is_empty()))
                    .filter(|&i| filter.is_empty() || app.word.texts[i].to_lowercase().contains(&filter))
                    .collect();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show_rows(ui, 30.0, rows.len(), |ui, range| {
                        for &i in &rows[range] {
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [28.0, 22.0],
                                    egui::Label::new(RichText::new(format!("{i}")).color(p.muted).size(11.5)),
                                );
                                let r = app.word.roles[i];
                                egui::ComboBox::from_id_salt(("role", i))
                                    .width(196.0)
                                    .selected_text(
                                        RichText::new(format!("{}  {}", role_icon(r), r.label()))
                                            .color(role_color(r))
                                            .size(13.0),
                                    )
                                    .show_ui(ui, |ui| {
                                        for cand in Role::ALL {
                                            if ui
                                                .selectable_value(
                                                    &mut app.word.roles[i],
                                                    cand,
                                                    RichText::new(format!("{}  {}", role_icon(cand), cand.label())).color(role_color(cand)),
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                        }
                                    });
                                if app.word.in_table.get(i).copied().unwrap_or(false) {
                                    ui.label(RichText::new(ic::TABLE).color(p.muted)).on_hover_text("Trong bảng");
                                }
                                let t: String = app.word.texts[i].chars().take(150).collect();
                                ui.label(if t.is_empty() {
                                    RichText::new("—").color(p.muted)
                                } else {
                                    RichText::new(t).size(13.5)
                                });
                            });
                        }
                    });
            });
            if changed {
                recheck(app);
            }
        });
}
