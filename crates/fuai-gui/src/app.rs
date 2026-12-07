use crate::jobs::{Jobs, Msg};
use crate::theme::{self, ic};
use crate::{ai_tab, doc_tab, flow_tab, pdf_tab, sheet_tab, slide_tab, word_tab};
use egui::{Color32, RichText, Vec2};
use fuai_core::ai::{AiClient, AiConfig};
use fuai_core::nd30::FormatSpec;

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Tab {
    Doc,
    Sheet,
    Slides,
    Word,
    Pdf,
    Flow,
    Ai,
    Settings,
}

pub struct App {
    pub tab: Tab,
    pub spec: FormatSpec,
    pub ai_cfg: AiConfig,
    pub jobs: Jobs,
    pub status: String,
    pub log: Vec<(bool, String)>,
    pub word: word_tab::WordState,
    pub pdf: pdf_tab::PdfState,
    pub ai: ai_tab::AiState,
    pub flow: flow_tab::FlowState,
    pub doc: doc_tab::DocState,
    pub sheet: sheet_tab::SheetState,
    pub slides: slide_tab::SlideState,
    pub dark: bool,
    pub logo: Option<egui::TextureHandle>,
    frames: u32,
    pub upd: crate::updater::UpdateState,
    pub upd_settings: crate::updater::UpdateSettings,
}

const KEY_SPEC: &str = "fuai.spec";
const KEY_AI: &str = "fuai.ai";
const KEY_DARK: &str = "fuai.dark";
const KEY_UPD: &str = "fuai.update";

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (spec, ai_cfg) = match cc.storage {
            Some(s) => (
                s.get_string(KEY_SPEC)
                    .and_then(|j| serde_json::from_str(&j).ok())
                    .unwrap_or_default(),
                s.get_string(KEY_AI).and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default(),
            ),
            None => (FormatSpec::default(), AiConfig::default()),
        };
        let dark = std::env::var("FUAI_DARK").is_ok() || cc.storage.and_then(|s| s.get_string(KEY_DARK)).map(|v| v == "1").unwrap_or(false);
        theme::apply(&cc.egui_ctx, dark);
        let logo = image::load_from_memory(include_bytes!("../../../assets/icon.png")).ok().map(|i| {
            let i = i.resize(64, 64, image::imageops::FilterType::Triangle).to_rgba8();
            cc.egui_ctx.load_texture(
                "logo",
                egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i),
                egui::TextureOptions::LINEAR,
            )
        });
        let mut app = App {
            dark,
            logo,
            frames: 0,
            upd: Default::default(),
            upd_settings: cc
                .storage
                .and_then(|s| s.get_string(KEY_UPD))
                .and_then(|j| serde_json::from_str(&j).ok())
                .unwrap_or_default(),
            tab: Tab::Word,
            spec,
            ai_cfg,
            jobs: Jobs::new(cc.egui_ctx.clone()),
            status: "Sẵn sàng".into(),
            log: vec![],
            word: Default::default(),
            pdf: pdf_tab::PdfState::new(),
            ai: Default::default(),
            flow: Default::default(),
            doc: Default::default(),
            sheet: Default::default(),
            slides: Default::default(),
        };
        flow_tab::init(&mut app, &cc.egui_ctx);
        ai_tab::refresh_models(&mut app);
        crate::updater::on_start(&mut app);
        // Mở tệp truyền qua dòng lệnh / "Open with…"
        for a in std::env::args().skip(1) {
            let p = std::path::PathBuf::from(&a);
            if !p.exists() {
                continue;
            }
            match ext(&p).as_str() {
                "docx" | "doc" | "rtf" | "odt" | "txt" => doc_tab::open_path(&mut app, p),
                "xlsx" | "xls" | "ods" | "csv" => sheet_tab::open_path(&mut app, p),
                "pptx" | "ppt" | "odp" => slide_tab::open_path(&mut app, p),
                "pdf" | "png" | "jpg" | "jpeg" => {
                    app.tab = Tab::Pdf;
                    pdf_tab::add_file(&mut app, p);
                }
                _ => {}
            }
        }
        match std::env::var("FUAI_TAB").as_deref() {
            Ok("ai") => app.tab = Tab::Ai,
            Ok("flow") => app.tab = Tab::Flow,
            Ok("doc") => app.tab = Tab::Doc,
            Ok("sheet") => app.tab = Tab::Sheet,
            Ok("slides") => app.tab = Tab::Slides,
            Ok("settings") => app.tab = Tab::Settings,
            _ => {}
        }
        // móc kiểm thử / demo: gửi sẵn một lệnh cho trợ lý hoặc dựng workflow từ mô tả
        if let Ok(c) = std::env::var("FUAI_CMD") {
            app.tab = Tab::Ai;
            app.ai.mode = ai_tab::AiMode::Command;
            app.ai.cmd_files = std::env::var("FUAI_CMD_FILES")
                .map(|f| f.split(';').map(std::path::PathBuf::from).collect())
                .unwrap_or_default();
            app.ai.cmd_text = c;
            ai_tab::send_command(&mut app);
        }
        if let Ok(pr) = std::env::var("FUAI_BUILD") {
            app.tab = Tab::Flow;
            app.flow.prompt = pr.clone();
            flow_tab::start_build(&mut app, pr);
        }
        app
    }

    pub fn ai_client(&self) -> Option<AiClient> {
        if self.ai_cfg.enabled {
            Some(AiClient::new(self.ai_cfg.clone()))
        } else {
            None
        }
    }

    /// Chỉ trả về AI khi đã bật và kết nối/được nạp model (tránh lỗi chờ khi chưa có model).
    pub fn ai_ready(&self) -> Option<AiClient> {
        if self.ai.connected {
            self.ai_client()
        } else {
            None
        }
    }

    pub fn info(&mut self, s: impl Into<String>) {
        let s = s.into();
        self.status = s.clone();
        self.log.push((false, s));
    }

    pub fn error(&mut self, s: impl Into<String>) {
        let s = s.into();
        self.status = format!("⚠ {s}");
        self.log.push((true, s));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.jobs.rx.try_recv() {
            match m {
                Msg::Status(s) => {
                    if s.starts_with('✔') {
                        self.info(s)
                    } else {
                        self.status = s
                    }
                }
                Msg::Error(e) => self.error(e),
                Msg::Done(s) => {
                    self.jobs.busy = self.jobs.busy.saturating_sub(1);
                    if !s.is_empty() {
                        self.info(s);
                    } else if self.jobs.busy == 0
                        && !self.status.starts_with('⚠')
                        && !self.status.starts_with('✔')
                        && !self.status.starts_with("AI")
                    {
                        self.status = "Xong".into();
                    }
                }
                Msg::Analyzed { .. } | Msg::AiRoles(_) | Msg::PromptPatched(_) | Msg::Formatted { .. } | Msg::Proofread(_) => {
                    word_tab::on_msg(self, m)
                }
                Msg::Thumb(_) | Msg::PdfLoaded { .. } | Msg::Preview(_) => pdf_tab::on_msg(self, ctx, m),
                Msg::Models(_) | Msg::Pull(..) | Msg::Answer(_) => ai_tab::on_msg(self, m),
                Msg::Update(u) => crate::updater::on_msg(self, u),
                Msg::WfBuilt(_) => flow_tab::on_msg(self, m),
                Msg::Office(o) => match self.tab {
                    Tab::Sheet => sheet_tab::on_msg(self, o),
                    Tab::Slides => slide_tab::on_msg(self, o),
                    _ => match &o {
                        crate::office_common::OfficeMsg::SheetTable { .. }
                        | crate::office_common::OfficeMsg::SheetFormula { .. }
                        | crate::office_common::OfficeMsg::SheetAnswer(_) => sheet_tab::on_msg(self, o),
                        crate::office_common::OfficeMsg::Deck { .. } | crate::office_common::OfficeMsg::SlideText { .. } => {
                            slide_tab::on_msg(self, o)
                        }
                        _ => doc_tab::on_msg(self, o),
                    },
                },
                Msg::Plan(..) => ai_tab::on_msg(self, m),
            }
        }
    }
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Ok(j) = serde_json::to_string(&self.spec) {
            storage.set_string(KEY_SPEC, j);
        }
        if let Ok(j) = serde_json::to_string(&self.ai_cfg) {
            storage.set_string(KEY_AI, j);
        }
        storage.set_string(KEY_DARK, if self.dark { "1".into() } else { "0".into() });
        if let Ok(j) = serde_json::to_string(&self.upd_settings) {
            storage.set_string(KEY_UPD, j);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        flow_tab::on_exit(self);
        crate::updater::on_exit(self);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        flow_tab::poll(self);
        // vài khung hình đầu: vẽ lại để bố cục ổn định
        if self.frames < 6 {
            self.frames += 1;
            ctx.request_repaint();
        }
        if self.jobs.busy > 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
        // kéo-thả tệp
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() && self.tab == Tab::Flow && self.flow.draft.is_some() {
            flow_tab::on_drop(self, dropped);
        } else if !dropped.is_empty() && self.tab == Tab::Ai && self.ai.mode == ai_tab::AiMode::Command {
            self.ai.cmd_files.extend(dropped);
        } else if let Some(f) = dropped
            .iter()
            .find(|p| matches!(ext(p).as_str(), "xlsx" | "xls" | "ods" | "csv"))
            .cloned()
        {
            sheet_tab::open_path(self, f);
        } else if let Some(f) = dropped.iter().find(|p| matches!(ext(p).as_str(), "pptx" | "ppt" | "odp")).cloned() {
            slide_tab::open_path(self, f);
        } else if let Some(f) = dropped
            .iter()
            .find(|p| self.tab == Tab::Doc && matches!(ext(p).as_str(), "docx" | "doc" | "rtf" | "odt" | "txt"))
            .cloned()
        {
            doc_tab::open_path(self, f);
        } else if !dropped.is_empty() {
            let docx: Vec<_> = dropped
                .iter()
                .filter(|p| matches!(ext(p).as_str(), "docx" | "doc" | "rtf" | "odt"))
                .cloned()
                .collect();
            let pdfs: Vec<_> = dropped
                .iter()
                .filter(|p| matches!(ext(p).as_str(), "pdf" | "png" | "jpg" | "jpeg"))
                .cloned()
                .collect();
            if let Some(d) = docx.first() {
                self.tab = Tab::Word;
                word_tab::open_file(self, d.clone());
            }
            if !pdfs.is_empty() {
                self.tab = Tab::Pdf;
                for p in pdfs {
                    pdf_tab::add_file(self, p);
                }
            }
        }

        if self.slides.presenting.is_some() && self.tab == Tab::Slides {
            slide_tab::ui(self, ctx);
            return;
        }
        self.nav(ctx);
        self.status_bar(ctx);
        match self.tab {
            Tab::Word => word_tab::ui(self, ctx),
            Tab::Pdf => pdf_tab::ui(self, ctx),
            Tab::Flow => flow_tab::ui(self, ctx),
            Tab::Doc => doc_tab::ui(self, ctx),
            Tab::Sheet => sheet_tab::ui(self, ctx),
            Tab::Slides => slide_tab::ui(self, ctx),
            Tab::Ai => ai_tab::ui(self, ctx),
            Tab::Settings => crate::updater::settings_page(self, ctx),
        }
        crate::updater::banner(self, ctx);
    }
}

impl App {
    fn nav(&mut self, ctx: &egui::Context) {
        let p = theme::palette(self.dark);
        egui::SidePanel::left("nav")
            .exact_width(212.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(p.nav_bg).inner_margin(egui::Margin {
                left: 12,
                right: 12,
                top: 16,
                bottom: 12,
            }))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(l) = &self.logo {
                        ui.add(egui::Image::new(l).fit_to_exact_size(Vec2::splat(34.0)).corner_radius(8));
                    }
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("FU Native AI")
                                .font(egui::FontId::new(16.0, theme::semibold()))
                                .color(Color32::WHITE),
                        );
                        ui.label(RichText::new("Văn thư · PDF · AI").size(11.5).color(p.nav_text));
                    });
                });
                ui.add_space(22.0);
                ui.label(RichText::new("CHỨC NĂNG").size(10.5).color(p.nav_text.gamma_multiply(0.7)));
                ui.add_space(4.0);
                for (tab, icon, label) in [
                    (Tab::Doc, ic::FILE_TEXT, "Soạn thảo"),
                    (Tab::Sheet, ic::TABLE, "Bảng tính"),
                    (Tab::Slides, ic::PRESENTATION_CHART, "Trình chiếu"),
                    (Tab::Word, ic::SEAL_CHECK, "Định dạng NĐ30"),
                    (Tab::Pdf, ic::FILE_PDF, "Công cụ PDF"),
                    (Tab::Flow, ic::FLOW_ARROW, "Tự động hóa"),
                    (Tab::Ai, ic::SPARKLE, "Trợ lý AI"),
                ] {
                    let r = theme::nav_item(ui, icon, label, self.tab == tab);
                    if tab == Tab::Flow {
                        // chấm: xanh = có workflow tự chạy; vàng = đang chạy
                        let on = self.flow.list.iter().filter(|w| w.enabled).count();
                        if on > 0 || self.flow.running.is_some() {
                            let c = r.rect.right_center() - Vec2::new(16.0, 0.0);
                            let col = if self.flow.running.is_some() { p.warning } else { p.success };
                            ui.painter().circle_filled(c, 4.0, col);
                        }
                        let r = r.on_hover_text(if on > 0 {
                            format!("{on} workflow đang tự chạy")
                        } else {
                            "Tự động hóa".into()
                        });
                        if r.clicked() {
                            self.tab = tab;
                        }
                    } else if r.clicked() {
                        self.tab = tab;
                    }
                    ui.add_space(2.0);
                }
                {
                    let rest = ui.available_height() - 178.0;
                    ui.add_space(rest.max(8.0));
                    // trạng thái AI
                    let (dot, txt) = if self.ai.connected {
                        (p.success, "AI sẵn sàng")
                    } else {
                        (p.muted, "AI chưa sẵn sàng")
                    };
                    let r = egui::Frame::new()
                        .fill(Color32::from_white_alpha(8))
                        .corner_radius(10)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(ic::CIRCLE).color(dot).size(10.0));
                                ui.label(RichText::new(txt).color(Color32::WHITE).size(12.5));
                            });
                            let m: String = self
                                .ai_cfg
                                .model
                                .rsplit(['/', '\\'])
                                .next()
                                .unwrap_or("")
                                .chars()
                                .take(26)
                                .collect();
                            ui.label(RichText::new(m).color(p.nav_text).size(11.0));
                        });
                    if r.response
                        .interact(egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.tab = Tab::Ai;
                    }
                    ui.add_space(8.0);
                    let settings_resp = theme::nav_item(ui, ic::GEAR_SIX, "Cài đặt", self.tab == Tab::Settings);
                    if self.upd.available.is_some() {
                        // chấm báo có bản mới
                        let c = settings_resp.rect.left_center() + Vec2::new(30.0, -8.0);
                        ui.painter().circle_filled(c, 4.5, p.brand);
                    }
                    if settings_resp
                        .on_hover_text(if self.upd.available.is_some() {
                            "Có bản cập nhật mới"
                        } else {
                            "Cài đặt"
                        })
                        .clicked()
                    {
                        self.tab = Tab::Settings;
                    }
                    // chế độ sáng / tối
                    let (icon, label) = if self.dark {
                        (ic::SUN, "Giao diện sáng")
                    } else {
                        (ic::MOON, "Giao diện tối")
                    };
                    if theme::nav_item(ui, icon, label, false).clicked() {
                        self.dark = !self.dark;
                        theme::apply(ctx, self.dark);
                    }
                    ui.add_space(4.0);
                }
            });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        let p = theme::palette(self.dark);
        egui::TopBottomPanel::bottom("status")
            .exact_height(30.0)
            .frame(
                egui::Frame::new()
                    .fill(p.panel)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(14, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if self.jobs.busy > 0 {
                        ui.add(egui::Spinner::new().size(14.0));
                    } else if self.status.starts_with('⚠') {
                        ui.label(RichText::new(ic::WARNING_CIRCLE).color(p.danger));
                    } else if self.status.starts_with('✔')
                        || self.status.starts_with("Xong")
                        || self.status.starts_with("Sẵn sàng")
                        || self.status.starts_with("Đã")
                    {
                        ui.label(RichText::new(ic::CHECK_CIRCLE).color(p.success));
                    } else {
                        ui.label(RichText::new(ic::INFO).color(p.accent));
                    }
                    let text = self.status.trim_start_matches('⚠').trim_start_matches('✔').trim();
                    let col = if self.status.starts_with('⚠') { p.danger } else { p.muted };
                    ui.label(RichText::new(text).color(col).size(12.5));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button(
                            RichText::new(format!("{}  {}", ic::CLOCK_COUNTER_CLOCKWISE, self.log.len())).size(12.5),
                            |ui| {
                                ui.set_min_width(420.0);
                                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                                    if self.log.is_empty() {
                                        ui.label(theme::muted(ui, "Chưa có hoạt động"));
                                    }
                                    for (err, l) in self.log.iter().rev().take(200) {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new(if *err { ic::WARNING_CIRCLE } else { ic::CHECK }).color(if *err {
                                                p.danger
                                            } else {
                                                p.success
                                            }));
                                            ui.label(RichText::new(l.trim_start_matches('✔').trim()).size(12.5));
                                        });
                                    }
                                });
                            },
                        )
                        .response
                        .on_hover_text("Nhật ký hoạt động");
                    });
                });
            });
    }
}

pub fn ext(p: &std::path::Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn open_path(p: &std::path::Path) {
    let _ = open::that(p);
}
