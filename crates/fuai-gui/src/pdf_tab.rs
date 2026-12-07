use crate::app::{ext, open_path, App};
use crate::jobs::Msg;
use crate::theme::{self, ic};
use egui::{Color32, RichText, TextureHandle};
use fuai_core::pdf::{self, Anchor, ImageStamp, Metadata, PageNumbering, PagePick, SplitMode, TextStamp, WhiteoutBox};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct SrcFile {
    pub path: PathBuf,
    pub name: String,
    /// (rộng mm, cao mm, xoay gốc)
    pub pages: Vec<(f32, f32, i64)>,
    pub password: Option<String>,
    pub loaded: bool,
}

#[derive(Clone)]
pub struct Item {
    pub pick: PagePick,
    pub selected: bool,
}

#[derive(PartialEq, Eq, Clone, Copy)]
#[allow(dead_code)]
pub enum Tool {
    Edit,
    FindReplace,
    Redact,
    DigitalSign,
    Ocr,
    ExportImages,
    Split,
    Watermark,
    Numbers,
    Signature,
    Whiteout,
    Meta,
    Security,
    Compress,
    Text,
}

impl Tool {
    const ALL: [Tool; 14] = [
        Tool::Edit,
        Tool::FindReplace,
        Tool::Redact,
        Tool::DigitalSign,
        Tool::Ocr,
        Tool::Split,
        Tool::Watermark,
        Tool::Numbers,
        Tool::Signature,
        Tool::ExportImages,
        Tool::Meta,
        Tool::Security,
        Tool::Compress,
        Tool::Text,
    ];
    fn icon(&self) -> &'static str {
        match self {
            Tool::Edit => ic::PENCIL_SIMPLE_LINE,
            Tool::FindReplace => ic::MAGNIFYING_GLASS,
            Tool::Redact => ic::ERASER,
            Tool::DigitalSign => ic::SEAL_CHECK,
            Tool::Ocr => ic::SCAN,
            Tool::ExportImages => ic::IMAGE,
            Tool::Split => ic::SCISSORS,
            Tool::Watermark => ic::DROP,
            Tool::Numbers => ic::LIST_NUMBERS,
            Tool::Signature => ic::SIGNATURE,
            Tool::Whiteout => ic::RECTANGLE,
            Tool::Meta => ic::INFO,
            Tool::Security => ic::LOCK_KEY,
            Tool::Compress => ic::ARROWS_IN,
            Tool::Text => ic::TEXT_ALIGN_LEFT,
        }
    }
    fn short(&self) -> &'static str {
        match self {
            Tool::Edit => "Sửa PDF",
            Tool::FindReplace => "Tìm & thay",
            Tool::Redact => "Xóa thông tin",
            Tool::DigitalSign => "Ký số",
            Tool::Ocr => "OCR",
            Tool::ExportImages => "Xuất ảnh",
            Tool::Split => "Tách tệp",
            Tool::Watermark => "Hình mờ",
            Tool::Numbers => "Số trang",
            Tool::Signature => "Chèn ảnh ký",
            Tool::Whiteout => "Che vùng",
            Tool::Meta => "Thông tin",
            Tool::Security => "Mật khẩu",
            Tool::Compress => "Nén",
            Tool::Text => "Trích chữ",
        }
    }
    fn label(&self) -> &'static str {
        match self {
            Tool::Edit => "✏ Sửa chữ / xóa vùng / thêm chữ",
            Tool::FindReplace => "🔎 Tìm & thay chữ",
            Tool::Redact => "⬛ Xóa thông tin nhạy cảm",
            Tool::DigitalSign => "🔏 Ký số (USB token / .pfx)",
            Tool::Ocr => "🔤 OCR — nhận dạng chữ bản scan",
            Tool::ExportImages => "🖼 Xuất trang thành ảnh",
            Tool::Split => "✂ Tách tệp",
            Tool::Watermark => "💧 Hình mờ / đóng dấu chữ",
            Tool::Numbers => "🔢 Đánh số trang",
            Tool::Signature => "✒ Chèn chữ ký / con dấu (ảnh)",
            Tool::Whiteout => "▭ Che vùng",
            Tool::Meta => "ℹ Thông tin tài liệu",
            Tool::Security => "🔒 Mật khẩu & quyền",
            Tool::Compress => "🗜 Nén / tối ưu",
            Tool::Text => "📃 Trích văn bản",
        }
    }
}

pub struct PdfState {
    pub files: Vec<SrcFile>,
    pub items: Vec<Item>,
    pub thumbs: HashMap<(usize, u32), TextureHandle>,
    pub pdfium: bool,
    pub thumb_size: f32,
    pub tool: Tool,
    pub wm: TextStamp,
    pub pn: PageNumbering,
    pub sig_path: Option<PathBuf>,
    pub sig: ImageStamp,
    pub wo: WhiteoutBox,
    pub meta: Metadata,
    pub enc_user: String,
    pub enc_owner: String,
    pub enc_print: bool,
    pub enc_copy: bool,
    pub enc_edit: bool,
    pub split_mode: u8,
    pub split_n: u32,
    pub split_ranges: String,
    pub preview: Option<(TextureHandle, String)>,
    pub ask_password: Option<(PathBuf, String)>,
    tmp_counter: u32,
    pub editor: Option<crate::pdf_editor::Editor>,
    pub find: String,
    pub replace: String,
    pub find_ci: bool,
    pub redact_terms: String,
    pub redact_black: bool,
    pub sign_use_pfx: bool,
    pub pfx_path: Option<PathBuf>,
    pub pfx_pass: String,
    pub certs: Vec<fuai_core::pdf::sign::CertInfo>,
    pub cert_sel: Option<String>,
    pub sign_opts: fuai_core::pdf::sign::SignOptions,
    pub sign_visible: bool,
    pub sign_rect: (f32, f32, f32, f32),
    pub sign_image: Option<PathBuf>,
    pub tsa: String,
    pub ocr: fuai_core::ocr::OcrOptions,
    pub ocr_to_word: bool,
    pub ocr_status: String,
    pub img_dpi: f32,
    pub img_jpg: bool,
    pub tess: Option<Option<(PathBuf, Vec<String>)>>,
}

impl PdfState {
    pub fn new() -> Self {
        PdfState {
            files: vec![],
            items: vec![],
            thumbs: HashMap::new(),
            pdfium: fuai_core::pdf::render::available(),
            thumb_size: 150.0,
            tool: Tool::Edit,
            wm: TextStamp::default(),
            pn: PageNumbering::default(),
            sig_path: None,
            sig: ImageStamp {
                image: PathBuf::new(),
                width_mm: 40.0,
                anchor: Anchor::BottomRight,
                offset_mm: (0.0, 0.0),
                margin_mm: 20.0,
                opacity: 1.0,
                pages: "last".into(),
            },
            wo: WhiteoutBox {
                page: 1,
                x_mm: 20.0,
                y_mm: 20.0,
                w_mm: 60.0,
                h_mm: 15.0,
                black: false,
            },
            meta: Metadata::default(),
            enc_user: String::new(),
            enc_owner: String::new(),
            enc_print: true,
            enc_copy: false,
            enc_edit: false,
            split_mode: 0,
            split_n: 2,
            split_ranges: "1-2, 3-last".into(),
            preview: None,
            ask_password: None,
            tmp_counter: 0,
            editor: None,
            find: String::new(),
            replace: String::new(),
            find_ci: true,
            redact_terms: String::new(),
            redact_black: true,
            sign_use_pfx: !cfg!(windows),
            pfx_path: None,
            pfx_pass: String::new(),
            certs: vec![],
            cert_sel: None,
            sign_opts: Default::default(),
            sign_visible: true,
            sign_rect: (110.0, 230.0, 80.0, 30.0),
            sign_image: None,
            tsa: String::new(),
            ocr: Default::default(),
            ocr_to_word: false,
            ocr_status: String::new(),
            img_dpi: 150.0,
            img_jpg: false,
            tess: None,
        }
    }
}

fn tmp_path(app: &mut App, name: &str) -> PathBuf {
    app.pdf.tmp_counter += 1;
    let d = std::env::temp_dir().join("fu-native-ai");
    let _ = std::fs::create_dir_all(&d);
    d.join(format!("{}-{}-{name}", std::process::id(), app.pdf.tmp_counter))
}

/// Thêm tệp PDF / ảnh / Word vào bàn làm việc.
pub fn add_file(app: &mut App, path: PathBuf) {
    add_file_pw(app, path, None)
}

fn add_file_pw(app: &mut App, path: PathBuf, password: Option<String>) {
    let e = ext(&path);
    let real = if matches!(e.as_str(), "png" | "jpg" | "jpeg") {
        let out = tmp_path(app, "anh.pdf");
        if let Err(err) = pdf::images_to_pdf(std::slice::from_ref(&path), &out, 10.0, false) {
            app.error(format!("{err:#}"));
            return;
        }
        out
    } else if e == "docx" || e == "doc" || e == "rtf" || e == "odt" {
        let out = tmp_path(app, "word.pdf");
        app.info("Đang chuyển Word › PDF…");
        if let Err(err) = fuai_core::convert::docx_to_pdf(&path, &out) {
            app.error(format!("{err:#}"));
            return;
        }
        out
    } else {
        path.clone()
    };
    // mật khẩu?
    match lopdf::Document::load(&real) {
        Ok(d) if d.is_encrypted() && password.is_none() => {
            app.pdf.ask_password = Some((path, String::new()));
            return;
        }
        Err(e) => {
            app.error(format!("Không mở được {}: {e}", path.display()));
            return;
        }
        _ => {}
    }
    let idx = app.pdf.files.len();
    app.pdf.files.push(SrcFile {
        name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        path: real.clone(),
        pages: vec![],
        password: password.clone(),
        loaded: false,
    });
    let pdfium = app.pdf.pdfium;
    let size = (app.pdf.thumb_size * 1.5) as i32;
    app.jobs.spawn("Đang đọc PDF…", move |tx| {
        let doc = pdf::open(&real, password.as_deref())?;
        let pages: Vec<(f32, f32, i64)> = doc
            .get_pages()
            .values()
            .map(|&pid| {
                let b = pdf::page_box(&doc, pid);
                (
                    (b[2] - b[0]) * 25.4 / 72.0,
                    (b[3] - b[1]) * 25.4 / 72.0,
                    pdf::page_rotation(&doc, pid),
                )
            })
            .collect();
        tx.send(Msg::PdfLoaded { file: idx, pages })?;
        if pdfium {
            let t = tx.clone();
            fuai_core::pdf::render::render(idx, &real, password.as_deref(), size, move |th| {
                let _ = t.send(Msg::Thumb(th));
            })?;
        }
        Ok(())
    });
}

pub fn on_msg(app: &mut App, ctx: &egui::Context, m: Msg) {
    match m {
        Msg::PdfLoaded { file, pages } => {
            if let Some(f) = app.pdf.files.get_mut(file) {
                for p in 1..=pages.len() as u32 {
                    app.pdf.items.push(Item {
                        pick: PagePick::page(file, p),
                        selected: false,
                    });
                }
                f.pages = pages;
                f.loaded = true;
                if app.pdf.meta.title.is_none() {
                    if let Ok(i) = pdf::info(&f.path, f.password.as_deref()) {
                        app.pdf.meta = Metadata {
                            title: Some(i.title),
                            author: Some(i.author),
                            subject: Some(i.subject),
                            keywords: Some(i.keywords),
                        };
                    }
                }
            }
        }
        Msg::Thumb(t) => {
            let img = egui::ColorImage::from_rgba_unmultiplied([t.width, t.height], &t.rgba);
            let tex = ctx.load_texture(format!("th-{}-{}", t.file, t.page), img, egui::TextureOptions::LINEAR);
            app.pdf.thumbs.insert((t.file, t.page), tex);
        }
        Msg::Preview(t) if t.file == usize::MAX => {
            let img = egui::ColorImage::from_rgba_unmultiplied([t.width, t.height], &t.rgba);
            let tex = ctx.load_texture("editor-page", img, egui::TextureOptions::LINEAR);
            if let Some(ed) = app.pdf.editor.as_mut() {
                ed.img_size = [t.width, t.height];
                ed.tex = Some(tex);
            }
        }
        Msg::Preview(t) => {
            let img = egui::ColorImage::from_rgba_unmultiplied([t.width, t.height], &t.rgba);
            let tex = ctx.load_texture("preview", img, egui::TextureOptions::LINEAR);
            app.pdf.preview = Some((tex, format!("Trang {}", t.page)));
        }
        _ => {}
    }
}

/// Lắp ráp thứ tự trang hiện tại thành một tệp PDF.
fn build_current(app: &App, out: &Path) -> anyhow::Result<()> {
    if app.pdf.items.is_empty() {
        anyhow::bail!("Chưa có trang nào");
    }
    let docs: Vec<lopdf::Document> = app
        .pdf
        .files
        .iter()
        .map(|f| pdf::open(&f.path, f.password.as_deref()))
        .collect::<anyhow::Result<_>>()?;
    let picks: Vec<PagePick> = app.pdf.items.iter().map(|i| i.pick.clone()).collect();
    let mut d = pdf::assemble(docs, &picks)?;
    pdf::save(&mut d, out)
}

fn save_dialog(name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_file_name(name).add_filter("PDF", &["pdf"]).save_file()
}

fn base_name(app: &App) -> String {
    app.pdf
        .files
        .first()
        .map(|f| {
            Path::new(&f.name)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()
        })
        .unwrap_or_else(|| "tai_lieu".into())
}

/// Chạy công cụ trên bản lắp ráp hiện tại.
fn run_tool(app: &mut App) {
    let input = tmp_path(app, "hien_tai.pdf");
    if let Err(e) = build_current(app, &input) {
        app.error(format!("{e:#}"));
        return;
    }
    let base = base_name(app);
    let tool = app.pdf.tool;
    match tool {
        Tool::Edit => {
            app.pdf.editor = Some(crate::pdf_editor::Editor::new(input));
            crate::pdf_editor::load_page(app);
        }
        Tool::ExportImages => {
            let Some(dir) = rfd::FileDialog::new().set_title("Chọn thư mục lưu ảnh").pick_folder() else {
                return;
            };
            let (dpi, jpg) = (app.pdf.img_dpi, app.pdf.img_jpg);
            let named = tmp_path(app, &format!("{base}.pdf"));
            let _ = std::fs::rename(&input, &named);
            app.jobs.spawn("Đang xuất ảnh…", move |tx| {
                let n = pdf::open(&named, None)?.get_pages().len() as u32;
                let outs = pdf::render::export_images(&named, &(1..=n).collect::<Vec<_>>(), dpi, &dir, jpg)?;
                tx.send(Msg::Status(format!("✔ Đã xuất {} ảnh vào {}", outs.len(), dir.display())))?;
                open_path(&dir);
                Ok(())
            });
        }
        Tool::Ocr if app.pdf.ocr_to_word => {
            let Some(out) = rfd::FileDialog::new()
                .set_file_name(format!("{base}_OCR.docx"))
                .add_filter("Word", &["docx"])
                .save_file()
            else {
                return;
            };
            let opts = app.pdf.ocr.clone();
            let ai = app.ai_client();
            app.jobs.spawn("Đang nhận dạng chữ…", move |tx| {
                let t = tx.clone();
                let n = fuai_core::ocr::ocr_to_docx(&input, &out, &opts, ai.as_ref(), move |a, b| {
                    let _ = t.send(Msg::Status(format!("OCR trang {a}/{b}…")));
                })?;
                tx.send(Msg::Status(format!(
                    "✔ OCR xong: {n} đoạn › {} (có thể mở ở thẻ Định dạng Word để trình bày NĐ30)",
                    out.display()
                )))?;
                open_path(&out);
                Ok(())
            });
        }
        Tool::Split => {
            let Some(dir) = rfd::FileDialog::new().set_title("Chọn thư mục lưu các tệp tách").pick_folder() else {
                return;
            };
            let mode = match app.pdf.split_mode {
                0 => SplitMode::EachPage,
                1 => SplitMode::Every(app.pdf.split_n),
                2 => SplitMode::Parts(app.pdf.split_n),
                _ => SplitMode::Ranges(
                    app.pdf
                        .split_ranges
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect(),
                ),
            };
            let named = tmp_path(app, &format!("{base}.pdf"));
            let _ = std::fs::rename(&input, &named);
            app.jobs.spawn("Đang tách tệp…", move |tx| {
                let outs = pdf::split(&named, &mode, &dir, None)?;
                tx.send(Msg::Status(format!("✔ Đã tách thành {} tệp trong {}", outs.len(), dir.display())))?;
                open_path(&dir);
                Ok(())
            });
        }
        Tool::Text => {
            let Some(out) = rfd::FileDialog::new()
                .set_file_name(format!("{base}.txt"))
                .add_filter("Văn bản", &["txt"])
                .save_file()
            else {
                return;
            };
            app.jobs.spawn("Đang trích văn bản…", move |_tx| {
                let t = pdf::extract_text(&input, "all", None)?;
                std::fs::write(&out, t)?;
                open_path(&out);
                Ok(())
            });
        }
        _ => {
            let suffix = match tool {
                Tool::FindReplace => "da_thay",
                Tool::Redact => "da_xoa_thong_tin",
                Tool::DigitalSign => "da_ky_so",
                Tool::Ocr => "OCR",
                Tool::Watermark => "dong_dau",
                Tool::Numbers => "danh_so",
                Tool::Signature => "da_ky",
                Tool::Whiteout => "da_che",
                Tool::Meta => "metadata",
                Tool::Security => "bao_mat",
                _ => "nen",
            };
            let Some(out) = save_dialog(&format!("{base}_{suffix}.pdf")) else {
                return;
            };
            let st = &app.pdf;
            let (find, rep, ci) = (st.find.clone(), st.replace.clone(), st.find_ci);
            let terms: Vec<String> = st
                .redact_terms
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            let redact_black = st.redact_black;
            let signer = if st.sign_use_pfx {
                st.pfx_path.clone().map(|p| pdf::sign::Signer::Pfx {
                    path: p,
                    password: st.pfx_pass.clone(),
                })
            } else {
                st.cert_sel.clone().map(|id| {
                    if cfg!(windows) {
                        pdf::sign::Signer::WindowsStore { thumbprint: id }
                    } else {
                        pdf::sign::Signer::MacKeychain { name: id }
                    }
                })
            };
            let mut sign_opts = st.sign_opts.clone();
            sign_opts.rect_mm = st.sign_visible.then_some(st.sign_rect);
            sign_opts.image = st.sign_image.clone();
            sign_opts.tsa_url = Some(st.tsa.clone()).filter(|t| !t.trim().is_empty());
            let ocr = st.ocr.clone();
            let (wm, pn, sig, wo, meta) = (st.wm.clone(), st.pn.clone(), st.sig.clone(), st.wo.clone(), st.meta.clone());
            let sig_path = st.sig_path.clone();
            let (u, o, pr, cp, ed) = (st.enc_user.clone(), st.enc_owner.clone(), st.enc_print, st.enc_copy, st.enc_edit);
            app.jobs.spawn("Đang xử lý PDF…", move |tx| {
                match tool {
                    Tool::FindReplace => {
                        let n = pdf::edit::replace_text(&input, &find, &rep, ci, &out, None)?;
                        tx.send(Msg::Status(format!("Đã thay {n} chỗ")))?;
                        if n == 0 {
                            anyhow::bail!("Không tìm thấy \"{find}\" trong tài liệu");
                        }
                    }
                    Tool::Redact => {
                        if terms.is_empty() {
                            anyhow::bail!("Nhập các cụm từ cần xóa (mỗi dòng một cụm), hoặc dùng công cụ Sửa chữ để kéo chọn vùng");
                        }
                        let r = pdf::edit::redact_text(&input, &terms, true, redact_black, &out, None)?;
                        tx.send(Msg::Status(format!("Đã xóa {} ký tự", r.glyphs_removed)))?;
                    }
                    Tool::DigitalSign => {
                        let Some(s) = signer else {
                            anyhow::bail!("Chưa chọn chứng thư số (tệp .pfx hoặc chứng thư trong máy)")
                        };
                        pdf::sign::sign_pdf(&input, &out, &s, &sign_opts)?;
                    }
                    Tool::Ocr => {
                        let t = tx.clone();
                        let st = fuai_core::ocr::ocr_pdf_searchable(&input, &out, &ocr, move |a, b| {
                            let _ = t.send(Msg::Status(format!("OCR trang {a}/{b}…")));
                        })?;
                        tx.send(Msg::Status(format!("OCR {} trang, {} từ", st.pages_ocr, st.words)))?;
                    }
                    Tool::Watermark => {
                        pdf::stamp_text(&input, &wm, &out, None)?;
                    }
                    Tool::Numbers => {
                        pdf::number_pages(&input, &pn, &out, None)?;
                    }
                    Tool::Signature => {
                        let Some(p) = sig_path else {
                            anyhow::bail!("Chưa chọn ảnh chữ ký / con dấu")
                        };
                        pdf::stamp_image(&input, &ImageStamp { image: p, ..sig }, &out, None)?;
                    }
                    Tool::Whiteout => pdf::whiteout(&input, &[wo], &out, None)?,
                    Tool::Meta => pdf::set_metadata(&input, &meta, &out, None)?,
                    Tool::Security => pdf::encrypt(&input, &out, &u, &o, pr, cp, ed)?,
                    _ => {
                        let (a, b) = pdf::compress(&input, &out, None)?;
                        tx.send(Msg::Status(format!("Nén: {} KB › {} KB", a / 1024, b / 1024)))?;
                    }
                }
                tx.send(Msg::Status(format!("✔ Đã lưu {}", out.display())))?;
                open_path(&out);
                Ok(())
            });
        }
    }
}

fn anchor_combo(ui: &mut egui::Ui, a: &mut Anchor, id: &str) {
    egui::ComboBox::from_id_salt(id).selected_text(a.label()).show_ui(ui, |ui| {
        for x in Anchor::ALL {
            ui.selectable_value(a, x, x.label());
        }
    });
}

fn tools_panel(app: &mut App, ui: &mut egui::Ui) {
    theme::section(ui, ic::TOOLBOX, "Công cụ");
    ui.add_space(4.0);
    let cols = 3;
    let gap = 8.0;
    let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
    for row in Tool::ALL.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for t in row {
                if theme::tool_tile(ui, t.icon(), t.short(), app.pdf.tool == *t, w)
                    .on_hover_text(t.label())
                    .clicked()
                {
                    app.pdf.tool = *t;
                }
            }
        });
        ui.add_space(gap - 8.0 + 2.0);
    }
    ui.add_space(10.0);
    let tool = app.pdf.tool;
    let p = theme::pal(ui);
    egui::Frame::new()
        .fill(p.panel)
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .corner_radius(12)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            theme::section(
                ui,
                tool.icon(),
                tool.label().trim_start_matches(|c: char| !c.is_alphabetic()).trim(),
            );
            ui.add_space(4.0);
            tool_settings(app, ui);
        });
}

fn tool_settings(app: &mut App, ui: &mut egui::Ui) {
    if app.pdf.tool == Tool::DigitalSign
        && !app.pdf.sign_use_pfx
        && app.pdf.certs.is_empty()
        && theme::button(ui, ic::USB, "Đọc USB token / chứng thư", true).clicked()
    {
        match pdf::sign::list_system_certs() {
            Ok(c) => {
                if c.is_empty() {
                    app.error("Không thấy chứng thư có khóa bí mật. Hãy cắm USB token và cài driver của nhà cung cấp (Viettel-CA, VNPT-CA…), hoặc dùng tệp .pfx");
                }
                app.pdf.certs = c;
            }
            Err(e) => app.error(format!("{e:#}")),
        }
    }
    let st = &mut app.pdf;
    match st.tool {
        Tool::Edit => {
            ui.label(theme::muted(ui, "Sửa chữ, xóa vùng, thêm chữ trực tiếp trên trang"));
        }
        Tool::FindReplace => {
            ui.label("Tìm");
            ui.text_edit_singleline(&mut st.find);
            ui.label("Thay bằng");
            ui.text_edit_singleline(&mut st.replace);
            ui.checkbox(&mut st.find_ci, "Không phân biệt hoa/thường");
            ui.label(RichText::new("Giữ nguyên vị trí và phông gốc").small().weak());
        }
        Tool::Redact => {
            ui.label("Các cụm từ cần xóa (mỗi dòng một cụm) — VD số CCCD, số điện thoại, họ tên:");
            ui.add(egui::TextEdit::multiline(&mut st.redact_terms).desired_rows(4));
            ui.checkbox(&mut st.redact_black, "Tô đen chỗ đã xóa");
            ui.label(
                RichText::new(
                    "Chữ bị xóa khỏi tệp thật sự (không thể chép/tìm lại). Muốn xóa vùng có ảnh/chữ ký: dùng \"Sửa chữ\" › kéo chọn vùng.",
                )
                .small()
                .weak(),
            );
        }
        Tool::DigitalSign => {
            let sys_label = if cfg!(windows) { "USB token" } else { "Keychain" };
            theme::segmented(ui, &mut st.sign_use_pfx, &[(false, sys_label), (true, "Tệp .pfx")]);
            ui.add_space(4.0);
            if st.sign_use_pfx {
                if theme::button(ui, ic::CERTIFICATE, "Chọn tệp chứng thư", true).clicked() {
                    st.pfx_path = rfd::FileDialog::new().add_filter("Chứng thư", &["pfx", "p12"]).pick_file();
                }
                if let Some(p) = &st.pfx_path {
                    ui.label(
                        RichText::new(format!(
                            "{}  {}",
                            ic::PAPERCLIP,
                            p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
                        ))
                        .weak(),
                    );
                }
                ui.add(
                    egui::TextEdit::singleline(&mut st.pfx_pass)
                        .password(true)
                        .hint_text(format!("{}  Mật khẩu", ic::KEY)),
                );
            } else {
                for c in &st.certs {
                    ui.radio_value(
                        &mut st.cert_sel,
                        Some(c.id.clone()),
                        format!("{} (hết hạn {})", c.subject.chars().take(60).collect::<String>(), c.not_after),
                    );
                }
                if !st.certs.is_empty() && ui.small_button("Đọc lại").clicked() {
                    st.certs.clear();
                }
            }
            ui.add_space(4.0);
            theme::field_row(ui, "Lý do", |ui| {
                ui.add(egui::TextEdit::singleline(&mut st.sign_opts.reason).desired_width(170.0));
            });
            theme::field_row(ui, "Nơi ký", |ui| {
                ui.add(egui::TextEdit::singleline(&mut st.sign_opts.location).desired_width(170.0));
            });
            theme::field_row(ui, "Hiện ô ký", |ui| {
                crate::word_tab::toggle(ui, &mut st.sign_visible);
            });
            if st.sign_visible {
                theme::field_row(ui, "Trang", |ui| {
                    ui.add(egui::DragValue::new(&mut st.sign_opts.page).range(0..=9999))
                        .on_hover_text("0 = trang cuối");
                });
                theme::field_row(ui, "Vị trí (mm)", |ui| {
                    ui.add(egui::DragValue::new(&mut st.sign_rect.0).prefix("x "));
                    ui.add(egui::DragValue::new(&mut st.sign_rect.1).prefix("y "));
                });
                theme::field_row(ui, "Kích thước", |ui| {
                    ui.add(egui::DragValue::new(&mut st.sign_rect.2).prefix("r "));
                    ui.add(egui::DragValue::new(&mut st.sign_rect.3).prefix("c "));
                });
                if theme::button(ui, ic::STAMP, "Ảnh con dấu / chữ ký", true).clicked() {
                    st.sign_image = rfd::FileDialog::new().add_filter("Ảnh", &["png", "jpg", "jpeg"]).pick_file();
                }
                if let Some(p) = &st.sign_image {
                    ui.label(
                        RichText::new(format!(
                            "{}  {}",
                            ic::PAPERCLIP,
                            p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
                        ))
                        .weak(),
                    );
                }
            }
            theme::field_row(ui, "Dấu thời gian", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut st.tsa)
                        .hint_text("URL máy chủ TSA")
                        .desired_width(170.0),
                );
            });
            ui.add_space(4.0);
            if theme::button(ui, ic::SHIELD_CHECK, "Kiểm tra chữ ký tệp khác", true).clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).pick_file() {
                    match pdf::sign::verify(&p) {
                        Ok(v) if v.is_empty() => st.ocr_status = "Tệp không có chữ ký số".into(),
                        Ok(v) => {
                            st.ocr_status = v
                                .iter()
                                .map(|s| {
                                    format!(
                                        "{} — {} — {}{}",
                                        s.name,
                                        s.date,
                                        if s.intact { "✔ nguyên vẹn" } else { "✘ ĐÃ BỊ SỬA" },
                                        if s.covers_whole_file {
                                            ""
                                        } else {
                                            " (có cập nhật sau khi ký)"
                                        }
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("\n")
                        }
                        Err(e) => st.ocr_status = format!("{e:#}"),
                    }
                }
            }
            if !st.ocr_status.is_empty() {
                ui.label(&st.ocr_status);
            }
        }
        Tool::Ocr => {
            use fuai_core::ocr::*;
            theme::segmented(
                ui,
                &mut st.ocr.engine,
                &[(OcrEngine::Tesseract, "Tesseract"), (OcrEngine::AiVision, "AI thị giác")],
            );
            ui.add_space(4.0);
            theme::field_row(ui, "Kết quả", |ui| {
                theme::segmented(ui, &mut st.ocr_to_word, &[(false, "PDF tìm được"), (true, "Word")]);
            });
            if st.ocr.engine == OcrEngine::Tesseract {
                if st.tess.is_none() {
                    st.tess = Some(find_tesseract().map(|t| {
                        let l = installed_langs(&t);
                        (t, l)
                    }));
                }
                match st.tess.clone().flatten() {
                    Some((t, langs)) => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(ic::CHECK_CIRCLE).color(theme::pal(ui).success));
                            ui.label(theme::muted(
                                ui,
                                &format!(
                                    "Tesseract · {}",
                                    langs
                                        .iter()
                                        .filter(|l| *l == "vie" || *l == "eng")
                                        .cloned()
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                ),
                            ))
                            .on_hover_text(t.display().to_string());
                        });
                        if !langs.iter().any(|l| l == "vie") && theme::button(ui, ic::DOWNLOAD_SIMPLE, "Tải tiếng Việt", true).clicked()
                        {
                            st.ocr_status = match download_lang("vie").and_then(|_| download_lang("eng")) {
                                Ok(_) => "✔ Đã tải dữ liệu tiếng Việt".into(),
                                Err(e) => format!("{e:#}"),
                            };
                            st.tess = None;
                        }
                    }
                    None => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(ic::WARNING_CIRCLE).color(theme::pal(ui).warning));
                            ui.label("Chưa cài Tesseract");
                        });
                        if ui
                            .link(format!(
                                "{}  {}",
                                ic::ARROW_SQUARE_OUT,
                                if cfg!(windows) {
                                    "Tải bộ cài"
                                } else {
                                    "brew install tesseract tesseract-lang"
                                }
                            ))
                            .clicked()
                        {
                            let _ = open::that("https://github.com/UB-Mannheim/tesseract/wiki");
                        }
                        if theme::icon_button(ui, ic::ARROWS_CLOCKWISE, "Kiểm tra lại", true).clicked() {
                            st.tess = None;
                        }
                    }
                }
                theme::field_row(ui, "Ngôn ngữ", |ui| {
                    ui.add(egui::TextEdit::singleline(&mut st.ocr.lang).desired_width(120.0));
                });
            } else {
                ui.label(theme::muted(ui, "Model thị giác qua Ollama (qwen2.5vl, gemma3)"));
                st.ocr_to_word = true;
            }
            ui.horizontal(|ui| {
                ui.label("Độ phân giải");
                ui.add(egui::DragValue::new(&mut st.ocr.dpi).range(100.0..=600.0).suffix(" dpi"));
            });
            ui.checkbox(&mut st.ocr.force, "OCR cả trang đã có chữ");
            if !st.ocr_status.is_empty() {
                ui.label(&st.ocr_status);
            }
        }
        Tool::ExportImages => {
            ui.horizontal(|ui| {
                ui.label("Độ phân giải");
                ui.add(egui::DragValue::new(&mut st.img_dpi).range(50.0..=600.0).suffix(" dpi"));
            });
            ui.checkbox(&mut st.img_jpg, "JPG (nhỏ hơn) thay vì PNG");
        }
        Tool::Split => {
            ui.radio_value(&mut st.split_mode, 0, "Mỗi trang một tệp");
            ui.horizontal(|ui| {
                ui.radio_value(&mut st.split_mode, 1, "Mỗi");
                ui.add(egui::DragValue::new(&mut st.split_n).range(1..=999));
                ui.label("trang một tệp");
            });
            ui.radio_value(&mut st.split_mode, 2, format!("Chia đều thành {} phần", st.split_n));
            ui.radio_value(&mut st.split_mode, 3, "Theo khoảng trang:");
            ui.add(egui::TextEdit::singleline(&mut st.split_ranges).hint_text("1-3, 4-7, 8-last"));
        }
        Tool::Watermark => {
            ui.label("Nội dung (nhiều dòng được):");
            ui.add(egui::TextEdit::multiline(&mut st.wm.text).desired_rows(2));
            ui.horizontal(|ui| {
                ui.label("Cỡ");
                ui.add(egui::DragValue::new(&mut st.wm.size).range(6.0..=200.0));
                ui.label("Góc");
                ui.add(egui::DragValue::new(&mut st.wm.angle).range(-90.0..=90.0).suffix("°"));
            });
            ui.add(egui::Slider::new(&mut st.wm.opacity, 0.05..=1.0).text("Độ đậm"));
            ui.horizontal(|ui| {
                ui.label("Màu");
                ui.color_edit_button_rgb(&mut st.wm.color);
                ui.checkbox(&mut st.wm.bold, "Đậm");
                ui.checkbox(&mut st.wm.behind, "Nằm dưới nội dung");
            });
            anchor_combo(ui, &mut st.wm.anchor, "wm_anchor");
            ui.horizontal(|ui| {
                ui.label("Trang");
                ui.text_edit_singleline(&mut st.wm.pages);
            });
            ui.horizontal_wrapped(|ui| {
                for preset in ["BẢN SAO", "MẬT", "KHẨN", "DỰ THẢO", "ĐÃ KÝ SỐ"] {
                    if ui.small_button(preset).clicked() {
                        st.wm.text = preset.into();
                    }
                }
            });
        }
        Tool::Numbers => {
            ui.horizontal(|ui| {
                ui.label("Mẫu");
                ui.text_edit_singleline(&mut st.pn.format);
            });
            ui.label(RichText::new("{n} = số trang, {total} = tổng số trang").small().weak());
            ui.horizontal(|ui| {
                ui.label("Bắt đầu từ");
                ui.add(egui::DragValue::new(&mut st.pn.start).range(0..=9999));
                ui.label("Cỡ");
                ui.add(egui::DragValue::new(&mut st.pn.size).range(6.0..=30.0));
            });
            anchor_combo(ui, &mut st.pn.anchor, "pn_anchor");
            ui.checkbox(&mut st.pn.skip_first, "Không đánh số trang đầu (NĐ30)");
            ui.horizontal(|ui| {
                ui.label("Trang");
                ui.text_edit_singleline(&mut st.pn.pages);
            });
        }
        Tool::Signature => {
            if ui.button("Chọn ảnh chữ ký / con dấu (PNG nền trong suốt)…").clicked() {
                st.sig_path = rfd::FileDialog::new().add_filter("Ảnh", &["png", "jpg", "jpeg"]).pick_file();
            }
            if let Some(p) = &st.sig_path {
                ui.label(RichText::new(p.display().to_string()).weak());
            }
            ui.horizontal(|ui| {
                ui.label("Rộng");
                ui.add(egui::DragValue::new(&mut st.sig.width_mm).range(5.0..=200.0).suffix(" mm"));
                ui.label("Lề");
                ui.add(egui::DragValue::new(&mut st.sig.margin_mm).range(0.0..=100.0).suffix(" mm"));
            });
            anchor_combo(ui, &mut st.sig.anchor, "sig_anchor");
            ui.horizontal(|ui| {
                ui.label("Dịch X/Y");
                ui.add(egui::DragValue::new(&mut st.sig.offset_mm.0).suffix(" mm"));
                ui.add(egui::DragValue::new(&mut st.sig.offset_mm.1).suffix(" mm"));
            });
            ui.add(egui::Slider::new(&mut st.sig.opacity, 0.1..=1.0).text("Độ đậm"));
            ui.horizontal(|ui| {
                ui.label("Trang");
                ui.text_edit_singleline(&mut st.sig.pages);
            });
        }
        Tool::Whiteout => {
            ui.label(
                RichText::new("Chỉ phủ màu — dùng \"Xóa thông tin\" để xóa thật")
                    .small()
                    .color(Color32::from_rgb(200, 120, 20)),
            );
            egui::Grid::new("wo").show(ui, |ui| {
                ui.label("Trang");
                ui.add(egui::DragValue::new(&mut st.wo.page).range(1..=9999));
                ui.end_row();
                ui.label("Cách trái / trên");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut st.wo.x_mm).suffix(" mm"));
                    ui.add(egui::DragValue::new(&mut st.wo.y_mm).suffix(" mm"));
                });
                ui.end_row();
                ui.label("Rộng / cao");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut st.wo.w_mm).suffix(" mm"));
                    ui.add(egui::DragValue::new(&mut st.wo.h_mm).suffix(" mm"));
                });
                ui.end_row();
            });
            ui.checkbox(&mut st.wo.black, "Tô màu đen");
        }
        Tool::Meta => {
            let field = |ui: &mut egui::Ui, l: &str, v: &mut Option<String>| {
                ui.label(l);
                let mut s = v.clone().unwrap_or_default();
                if ui.text_edit_singleline(&mut s).changed() {
                    *v = Some(s);
                }
            };
            field(ui, "Tiêu đề", &mut st.meta.title);
            field(ui, "Tác giả", &mut st.meta.author);
            field(ui, "Chủ đề", &mut st.meta.subject);
            field(ui, "Từ khóa", &mut st.meta.keywords);
        }
        Tool::Security => {
            ui.label("Mật khẩu mở tệp (để trống = không cần)");
            ui.add(egui::TextEdit::singleline(&mut st.enc_user).password(true));
            ui.label("Mật khẩu chủ sở hữu (quản lý quyền)");
            ui.add(egui::TextEdit::singleline(&mut st.enc_owner).password(true));
            ui.checkbox(&mut st.enc_print, "Cho phép in");
            ui.checkbox(&mut st.enc_copy, "Cho phép sao chép nội dung");
            ui.checkbox(&mut st.enc_edit, "Cho phép chỉnh sửa");
            ui.label(RichText::new("Mã hóa AES-128").small().weak());
        }
        Tool::Compress => {
            ui.label(theme::muted(ui, "Nén luồng dữ liệu, bỏ đối tượng thừa"));
        }
        Tool::Text => {
            ui.label(theme::muted(ui, "Xuất toàn bộ chữ ra tệp .txt"));
        }
    }
    ui.add_space(12.0);
    let enabled = !app.pdf.items.is_empty();
    let (icon, label) = if app.pdf.tool == Tool::Edit {
        (ic::PENCIL_SIMPLE_LINE, "Mở trình sửa")
    } else {
        (ic::PLAY, "Thực hiện & lưu")
    };
    ui.vertical_centered_justified(|ui| {
        if theme::primary_button(ui, icon, label, enabled).clicked() {
            run_tool(app);
        }
    });
}

fn paint_thumb(ui: &mut egui::Ui, rect: egui::Rect, tex: Option<&TextureHandle>, page_mm: (f32, f32), rot: i64, label: &str) {
    let painter = ui.painter_at(rect);
    let (w, h) = match tex {
        Some(t) => (t.size()[0] as f32, t.size()[1] as f32),
        None => {
            // khổ trang theo hướng hiển thị gốc
            (page_mm.0, page_mm.1)
        }
    };
    let s = if rot % 180 != 0 {
        (rect.width() / h).min(rect.height() / w)
    } else {
        (rect.width() / w).min(rect.height() / h)
    };
    let r = egui::Rect::from_center_size(rect.center(), egui::vec2(w * s, h * s));
    let angle = (rot as f32).to_radians();
    match tex {
        Some(t) => {
            egui::Image::new(t).rotate(angle, egui::vec2(0.5, 0.5)).paint_at(ui, r);
        }
        None => {
            let vis = if rot % 180 != 0 {
                egui::Rect::from_center_size(r.center(), egui::vec2(r.height(), r.width()))
            } else {
                r
            };
            painter.rect_filled(vis, 3.0, Color32::WHITE);
            painter.rect_stroke(
                vis,
                3.0,
                egui::Stroke::new(1.0_f32, Color32::from_gray(210)),
                egui::StrokeKind::Inside,
            );
            painter.text(
                vis.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(18.0),
                Color32::DARK_GRAY,
            );
        }
    }
}

pub fn ui(app: &mut App, ctx: &egui::Context) {
    // hộp nhập mật khẩu
    if let Some((path, mut pw)) = app.pdf.ask_password.take() {
        let mut open = true;
        let mut submit = false;
        egui::Window::new(format!("{}  PDF có mật khẩu", ic::LOCK_KEY))
            .collapsible(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(path.display().to_string());
                let r = ui.add(egui::TextEdit::singleline(&mut pw).password(true).hint_text("Mật khẩu"));
                if ui.button("Mở").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                    submit = true;
                }
            });
        if submit {
            add_file_pw(app, path, Some(pw));
        } else if open {
            app.pdf.ask_password = Some((path, pw));
        }
    }
    if let Some((tex, title)) = &app.pdf.preview {
        let mut open = true;
        let tex = tex.clone();
        egui::Window::new(title.clone())
            .open(&mut open)
            .default_size([700.0, 900.0])
            .show(ctx, |ui| {
                egui::ScrollArea::both().show(ui, |ui| {
                    ui.add(egui::Image::new(&tex).max_width(ui.available_width()));
                });
            });
        if !open {
            app.pdf.preview = None;
        }
    }

    if app.pdf.editor.is_some() {
        crate::pdf_editor::ui(app, ctx);
    }
    let p = theme::palette(app.dark);
    egui::SidePanel::right("pdf_tools")
        .resizable(true)
        .default_width(340.0)
        .frame(
            egui::Frame::new()
                .fill(p.bg)
                .inner_margin(egui::Margin::same(14))
                .stroke(egui::Stroke::new(1.0_f32, p.border)),
        )
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| tools_panel(app, ui));
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::same(20)))
        .show(ctx, |ui| {
            let has = !app.pdf.items.is_empty();
            let nsel = app.pdf.items.iter().filter(|i| i.selected).count();
            ui.horizontal(|ui| {
                let sub = if has {
                    format!(
                        "{} trang · {} tệp{}",
                        app.pdf.items.len(),
                        app.pdf.files.len(),
                        if nsel > 0 { format!(" · chọn {nsel}") } else { String::new() }
                    )
                } else {
                    "Gộp, tách, sửa, ký số, OCR".into()
                };
                theme::page_title(ui, ic::FILE_PDF, "Công cụ PDF", &sub);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::primary_button(ui, ic::FLOPPY_DISK, "Lưu PDF", has)
                        .on_hover_text("Lưu các trang theo thứ tự hiện tại (gộp, sắp xếp, xoay)")
                        .clicked()
                    {
                        if let Some(out) = save_dialog(&format!("{}_moi.pdf", base_name(app))) {
                            match build_current(app, &out) {
                                Ok(()) => {
                                    app.info(format!("✔ Đã lưu {} trang › {}", app.pdf.items.len(), out.display()));
                                    open_path(&out);
                                }
                                Err(e) => app.error(format!("{e:#}")),
                            }
                        }
                    }
                    ui.add_space(6.0);
                    if theme::icon_button(ui, ic::TRASH_SIMPLE, "Đóng tất cả", has).clicked() {
                        app.pdf.files.clear();
                        app.pdf.items.clear();
                        app.pdf.thumbs.clear();
                    }
                    if theme::icon_button(ui, ic::EXPORT, &format!("Trích {nsel} trang đã chọn ra tệp mới"), nsel > 0).clicked() {
                        if let Some(out) = save_dialog(&format!("{}_trich.pdf", base_name(app))) {
                            let keep: Vec<Item> = app.pdf.items.iter().filter(|i| i.selected).cloned().collect();
                            let all = std::mem::replace(&mut app.pdf.items, keep);
                            let r = build_current(app, &out);
                            app.pdf.items = all;
                            match r {
                                Ok(()) => {
                                    app.info(format!("✔ Đã trích {nsel} trang › {}", out.display()));
                                    open_path(&out);
                                }
                                Err(e) => app.error(format!("{e:#}")),
                            }
                        }
                    }
                    if theme::icon_button(ui, ic::PLUS, "Thêm PDF, ảnh hoặc Word", true).clicked() {
                        if let Some(ps) = rfd::FileDialog::new()
                            .add_filter("PDF, ảnh, Word", &["pdf", "png", "jpg", "jpeg", "docx", "doc"])
                            .pick_files()
                        {
                            for p in ps {
                                add_file(app, p);
                            }
                        }
                    }
                });
            });
            ui.add_space(14.0);

            if !has {
                if theme::empty_state(ui, ic::FILE_ARROW_UP, "Kéo thả PDF, ảnh hoặc Word vào đây", "hoặc bấm để chọn tệp")
                {
                    if let Some(ps) = rfd::FileDialog::new()
                        .add_filter("PDF, ảnh, Word", &["pdf", "png", "jpg", "jpeg", "docx", "doc"])
                        .pick_files()
                    {
                        for p in ps {
                            add_file(app, p);
                        }
                    }
                }
                return;
            }

            // thanh thao tác trang
            egui::Frame::new()
                .fill(p.panel)
                .stroke(egui::Stroke::new(1.0_f32, p.border))
                .corner_radius(12)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let en = nsel > 0;
                        if theme::icon_button(ui, ic::CHECK_SQUARE, "Chọn tất cả", true).clicked() {
                            app.pdf.items.iter_mut().for_each(|i| i.selected = true);
                        }
                        if theme::icon_button(ui, ic::SQUARE, "Bỏ chọn", en).clicked() {
                            app.pdf.items.iter_mut().for_each(|i| i.selected = false);
                        }
                        ui.separator();
                        if theme::icon_button(ui, ic::ARROW_COUNTER_CLOCKWISE, "Xoay trái", en).clicked() {
                            app.pdf
                                .items
                                .iter_mut()
                                .filter(|i| i.selected)
                                .for_each(|i| i.pick.rotate = (i.pick.rotate - 90).rem_euclid(360));
                        }
                        if theme::icon_button(ui, ic::ARROW_CLOCKWISE, "Xoay phải", en).clicked() {
                            app.pdf
                                .items
                                .iter_mut()
                                .filter(|i| i.selected)
                                .for_each(|i| i.pick.rotate = (i.pick.rotate + 90).rem_euclid(360));
                        }
                        if theme::icon_button(ui, ic::CARET_LEFT, "Đưa lên trước", en).clicked() {
                            for k in 1..app.pdf.items.len() {
                                if app.pdf.items[k].selected && !app.pdf.items[k - 1].selected {
                                    app.pdf.items.swap(k, k - 1);
                                }
                            }
                        }
                        if theme::icon_button(ui, ic::CARET_RIGHT, "Đưa ra sau", en).clicked() {
                            for k in (0..app.pdf.items.len().saturating_sub(1)).rev() {
                                if app.pdf.items[k].selected && !app.pdf.items[k + 1].selected {
                                    app.pdf.items.swap(k, k + 1);
                                }
                            }
                        }
                        if theme::icon_button(ui, ic::COPY, "Nhân bản trang", en).clicked() {
                            let mut v = vec![];
                            for it in app.pdf.items.drain(..) {
                                let dup = it.selected;
                                v.push(it.clone());
                                if dup {
                                    v.push(Item { selected: false, ..it });
                                }
                            }
                            app.pdf.items = v;
                        }
                        if theme::icon_button(ui, ic::FILE_PLUS, "Chèn trang trắng phía sau", en).clicked() {
                            let mut v = vec![];
                            for it in app.pdf.items.drain(..) {
                                let add = it.selected;
                                v.push(it);
                                if add {
                                    v.push(Item {
                                        pick: PagePick::blank_a4(),
                                        selected: false,
                                    });
                                }
                            }
                            app.pdf.items = v;
                        }
                        if theme::icon_button(ui, ic::ARROWS_DOWN_UP, "Đảo ngược thứ tự", true).clicked() {
                            app.pdf.items.reverse();
                        }
                        if theme::icon_button(ui, ic::TRASH, "Xóa trang đã chọn", en).clicked() {
                            app.pdf.items.retain(|i| !i.selected);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::icon_button(ui, ic::MAGNIFYING_GLASS_PLUS, "Phóng to", app.pdf.thumb_size < 320.0).clicked() {
                                app.pdf.thumb_size = (app.pdf.thumb_size + 30.0).min(320.0);
                            }
                            if theme::icon_button(ui, ic::MAGNIFYING_GLASS_MINUS, "Thu nhỏ", app.pdf.thumb_size > 100.0).clicked() {
                                app.pdf.thumb_size = (app.pdf.thumb_size - 30.0).max(100.0);
                            }
                        });
                    });
                });
            ui.add_space(12.0);
            let size = app.pdf.thumb_size;
            let mut move_req: Option<(usize, usize)> = None;
            let mut preview_req: Option<usize> = None;
            let mut click_req: Option<(usize, bool, bool)> = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let gap = 12.0;
                let per_row = (((ui.available_width() + gap) / (size + gap)).floor() as usize).max(1);
                let n_items = app.pdf.items.len();
                for row_start in (0..n_items).step_by(per_row) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for k in row_start..(row_start + per_row).min(n_items) {
                            let it = app.pdf.items[k].clone();
                            let id = egui::Id::new(("pdfcard", k));
                            let inner = ui.dnd_drag_source(id, k, |ui| {
                                let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size + 26.0), egui::Sense::click());
                                let pp = theme::pal(ui);
                                let (bg, stroke) = if it.selected {
                                    (pp.accent_soft, egui::Stroke::new(2.0_f32, pp.accent))
                                } else if resp.hovered() {
                                    (pp.panel, egui::Stroke::new(1.0_f32, pp.accent))
                                } else {
                                    (pp.panel, egui::Stroke::new(1.0_f32, pp.border))
                                };
                                ui.painter().rect(rect, 10.0, bg, stroke, egui::StrokeKind::Inside);
                                let thumb_rect =
                                    egui::Rect::from_min_size(rect.min + egui::vec2(10.0, 10.0), egui::vec2(size - 20.0, size - 14.0));
                                let (tex, mm, lbl) = if it.pick.blank.is_some() {
                                    (None, (210.0, 297.0), "Trang trắng".to_string())
                                } else {
                                    let f = &app.pdf.files[it.pick.doc];
                                    let (w, h, r0) = f.pages.get(it.pick.page as usize - 1).copied().unwrap_or((210.0, 297.0, 0));
                                    let mm = if r0 % 180 != 0 { (h, w) } else { (w, h) };
                                    (app.pdf.thumbs.get(&(it.pick.doc, it.pick.page)), mm, format!("{}", it.pick.page))
                                };
                                paint_thumb(ui, thumb_rect, tex, mm, it.pick.rotate, &lbl);
                                let src = if it.pick.blank.is_some() {
                                    "trắng".to_string()
                                } else if app.pdf.files.len() > 1 {
                                    format!("T{} · tr.{}", it.pick.doc + 1, it.pick.page)
                                } else {
                                    format!("tr.{}", it.pick.page)
                                };
                                ui.painter().text(
                                    egui::pos2(rect.center().x, rect.max.y - 13.0),
                                    egui::Align2::CENTER_CENTER,
                                    format!(
                                        "{}   {src}{}",
                                        k + 1,
                                        if it.pick.rotate != 0 {
                                            format!("  {} {}°", ic::ARROW_CLOCKWISE, it.pick.rotate)
                                        } else {
                                            String::new()
                                        }
                                    ),
                                    egui::FontId::proportional(11.5),
                                    if it.selected { pp.accent } else { pp.muted },
                                );
                                if it.selected {
                                    let c = rect.right_top() + egui::vec2(-14.0, 14.0);
                                    ui.painter().circle_filled(c, 9.0, pp.accent);
                                    ui.painter().text(
                                        c,
                                        egui::Align2::CENTER_CENTER,
                                        ic::CHECK,
                                        egui::FontId::proportional(11.0),
                                        Color32::WHITE,
                                    );
                                }
                                resp
                            });
                            let resp = inner.inner;
                            if resp.clicked() {
                                let m = ui.input(|i| i.modifiers);
                                click_req = Some((k, m.command || m.ctrl, m.shift));
                            }
                            if resp.double_clicked() {
                                preview_req = Some(k);
                            }
                            let drop_resp = inner.response;
                            if let Some(from) = drop_resp.dnd_hover_payload::<usize>() {
                                if *from != k {
                                    ui.painter().rect_stroke(
                                        drop_resp.rect,
                                        6.0,
                                        egui::Stroke::new(2.0_f32, Color32::from_rgb(40, 120, 220)),
                                        egui::StrokeKind::Outside,
                                    );
                                }
                            }
                            if let Some(from) = drop_resp.dnd_release_payload::<usize>() {
                                move_req = Some((*from, k));
                            }
                        }
                    });
                    ui.add_space(gap - 8.0);
                }
            });
            if let Some((k, ctrl, shift)) = click_req {
                if shift {
                    let last = app.pdf.items.iter().rposition(|i| i.selected).unwrap_or(k);
                    let (a, b) = if last < k { (last, k) } else { (k, last) };
                    for i in a..=b {
                        app.pdf.items[i].selected = true;
                    }
                } else if ctrl {
                    app.pdf.items[k].selected = !app.pdf.items[k].selected;
                } else {
                    let was = app.pdf.items[k].selected;
                    app.pdf.items.iter_mut().for_each(|i| i.selected = false);
                    app.pdf.items[k].selected = !was;
                }
            }
            if let Some((from, to)) = move_req {
                if from != to && from < app.pdf.items.len() {
                    let it = app.pdf.items.remove(from);
                    app.pdf.items.insert(to.min(app.pdf.items.len()), it);
                }
            }
            if let Some(k) = preview_req {
                let it = app.pdf.items[k].clone();
                if it.pick.blank.is_none() && app.pdf.pdfium {
                    let path = app.pdf.files[it.pick.doc].path.clone();
                    app.jobs.spawn("Đang hiển thị trang…", move |tx| {
                        tx.send(Msg::Preview(fuai_core::pdf::render::render_page(&path, it.pick.page, 1000)?))?;
                        Ok(())
                    });
                }
            }
        });
}
