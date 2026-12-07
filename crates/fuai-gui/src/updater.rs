//! Tự cập nhật: kiểm tra định kỳ, tải nền, thông báo và cài đặt.

use crate::app::App;
use crate::jobs::Msg;
use crate::theme::{self, ic};
use egui::{Color32, RichText};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use fuai_core::update::{self, UpdateInfo};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    /// Tự kiểm tra bản mới khi mở ứng dụng (tối đa mỗi 6 giờ)
    pub auto_check: bool,
    /// Tự tải bản mới ở chế độ nền
    pub auto_download: bool,
    /// Tự cài khi đóng ứng dụng (không hỏi)
    pub install_on_exit: bool,
    pub skip_version: String,
    pub last_check: i64,
    /// Địa chỉ latest.json riêng (máy chủ nội bộ). Trống = mặc định.
    pub custom_url: String,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        UpdateSettings {
            auto_check: true,
            auto_download: true,
            install_on_exit: false,
            skip_version: String::new(),
            last_check: 0,
            custom_url: String::new(),
        }
    }
}

#[derive(Default)]
pub struct UpdateState {
    pub checking: bool,
    pub available: Option<UpdateInfo>,
    pub progress: Option<f32>,
    pub ready: Option<PathBuf>,
    pub last_result: String,
    pub dismissed: bool,
}

pub enum UpdMsg {
    Checked(Result<Option<UpdateInfo>, String>, bool),
    Progress(f32),
    Downloaded(Result<PathBuf, String>),
}

pub fn manifest_url(app: &App) -> Option<String> {
    let c = app.upd_settings.custom_url.trim();
    if !c.is_empty() {
        Some(c.to_string())
    } else {
        update::default_manifest_url()
    }
}

/// Gọi khi khởi động.
pub fn on_start(app: &mut App) {
    update::cleanup();
    let now = chrono::Utc::now().timestamp();
    if app.upd_settings.auto_check && now - app.upd_settings.last_check > 6 * 3600 {
        check(app, true);
    }
}

pub fn check(app: &mut App, silent: bool) {
    let Some(url) = manifest_url(app) else {
        if !silent {
            app.upd.last_result = "Bản build này chưa gắn địa chỉ cập nhật".into();
        }
        return;
    };
    if app.upd.checking {
        return;
    }
    app.upd.checking = true;
    app.upd_settings.last_check = chrono::Utc::now().timestamp();
    let tx = app.jobs.tx.clone();
    let ctx = app.jobs.ctx.clone();
    std::thread::spawn(move || {
        let r = update::check(&url).map_err(|e| format!("{e:#}"));
        let _ = tx.send(Msg::Update(UpdMsg::Checked(r, silent)));
        ctx.request_repaint();
    });
}

pub fn download(app: &mut App) {
    let Some(info) = app.upd.available.clone() else { return };
    if app.upd.progress.is_some() {
        return;
    }
    app.upd.progress = Some(0.0);
    let tx = app.jobs.tx.clone();
    let ctx = app.jobs.ctx.clone();
    std::thread::spawn(move || {
        let t2 = tx.clone();
        let c2 = ctx.clone();
        let mut last = 0.0f32;
        let r = update::download(&info, move |f| {
            if f - last > 0.01 || f >= 1.0 {
                last = f;
                let _ = t2.send(Msg::Update(UpdMsg::Progress(f)));
                c2.request_repaint();
            }
        })
        .map_err(|e| format!("{e:#}"));
        let _ = tx.send(Msg::Update(UpdMsg::Downloaded(r)));
        ctx.request_repaint();
    });
}

pub fn on_msg(app: &mut App, m: UpdMsg) {
    match m {
        UpdMsg::Checked(r, silent) => {
            app.upd.checking = false;
            match r {
                Ok(Some(info)) => {
                    app.upd.last_result = format!("Có bản mới {}", info.version);
                    let skipped = silent && app.upd_settings.skip_version == info.version;
                    app.upd.dismissed = skipped;
                    app.upd.available = Some(info);
                    if app.upd_settings.auto_download && !skipped {
                        download(app);
                    }
                }
                Ok(None) => {
                    app.upd.last_result = format!("Đang dùng bản mới nhất ({})", update::CURRENT_VERSION);
                    if !silent {
                        app.info(app.upd.last_result.clone());
                    }
                }
                Err(e) => {
                    app.upd.last_result = e.clone();
                    if !silent {
                        app.error(e);
                    }
                }
            }
        }
        UpdMsg::Progress(f) => app.upd.progress = Some(f),
        UpdMsg::Downloaded(r) => {
            app.upd.progress = None;
            match r {
                Ok(p) => app.upd.ready = Some(p),
                Err(e) => app.error(e),
            }
        }
    }
}

/// Cài bản đã tải rồi đóng ứng dụng (ứng dụng tự mở lại sau khi cài).
pub fn install_now(app: &mut App, ctx: &egui::Context) {
    let Some(p) = app.upd.ready.clone() else { return };
    match update::install_and_restart(&p) {
        Ok(()) => {
            app.info("Đang cài bản cập nhật…");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        Err(e) => app.error(format!("{e:#}")),
    }
}

/// Khi đóng ứng dụng: tự cài nếu người dùng bật "cài khi thoát".
pub fn on_exit(app: &mut App) {
    if app.upd_settings.install_on_exit {
        if let Some(p) = app.upd.ready.clone() {
            let _ = update::install_and_restart(&p);
        }
    }
}

/// Thẻ thông báo bản mới ở góc dưới phải.
pub fn banner(app: &mut App, ctx: &egui::Context) {
    let Some(info) = app.upd.available.clone() else { return };
    if app.upd.dismissed || app.tab == crate::app::Tab::Settings {
        return;
    }
    let p = theme::palette(app.dark);
    let mut install = false;
    let mut later = false;
    let mut skip = false;
    let mut get = false;
    egui::Area::new(egui::Id::new("update_banner"))
        .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-18.0, -44.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(p.panel)
                .stroke(egui::Stroke::new(1.0_f32, p.border))
                .corner_radius(14)
                .inner_margin(16)
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(if app.dark { 120 } else { 40 }),
                })
                .show(ui, |ui| {
                    ui.set_width(340.0);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, 10.0, p.accent_soft);
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            ic::ROCKET_LAUNCH,
                            egui::FontId::proportional(19.0),
                            p.accent,
                        );
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!("Phiên bản {} đã sẵn sàng", info.version))
                                    .font(egui::FontId::new(14.5, theme::semibold())),
                            );
                            ui.label(theme::muted(ui, &format!("Bạn đang dùng {}", update::CURRENT_VERSION)));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                            if ui
                                .add(egui::Button::new(RichText::new(ic::X).color(p.muted)).frame(false))
                                .on_hover_text("Để sau")
                                .clicked()
                            {
                                later = true;
                            }
                        });
                    });
                    if !info.notes.is_empty() {
                        ui.add_space(6.0);
                        let notes: String = info.notes.lines().take(5).collect::<Vec<_>>().join("\n");
                        ui.label(RichText::new(notes).size(12.5).color(p.text));
                    }
                    ui.add_space(8.0);
                    match (app.upd.progress, &app.upd.ready) {
                        (Some(f), _) => {
                            ui.add(
                                egui::ProgressBar::new(f)
                                    .text(format!("Đang tải {:.0}%", f * 100.0))
                                    .corner_radius(6),
                            );
                        }
                        (None, Some(_)) => {
                            ui.horizontal(|ui| {
                                if theme::primary_button(ui, ic::ARROWS_CLOCKWISE, "Khởi động lại & cập nhật", true).clicked() {
                                    install = true;
                                }
                                if ui
                                    .add(egui::Button::new(RichText::new("Bỏ qua bản này").color(p.muted).size(12.5)).frame(false))
                                    .clicked()
                                {
                                    skip = true;
                                }
                            });
                        }
                        (None, None) => {
                            ui.horizontal(|ui| {
                                if theme::primary_button(ui, ic::DOWNLOAD_SIMPLE, "Tải bản cập nhật", true).clicked() {
                                    get = true;
                                }
                                if ui
                                    .add(egui::Button::new(RichText::new("Bỏ qua bản này").color(p.muted).size(12.5)).frame(false))
                                    .clicked()
                                {
                                    skip = true;
                                }
                            });
                        }
                    }
                    if info.signed {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(ic::SHIELD_CHECK).color(p.success).size(12.0));
                            ui.label(theme::muted(ui, "Đã xác minh chữ ký nhà phát hành"));
                        });
                    }
                });
        });
    if install {
        install_now(app, ctx);
    }
    if get {
        download(app);
    }
    if later {
        app.upd.dismissed = true;
    }
    if skip {
        app.upd_settings.skip_version = info.version.clone();
        app.upd.dismissed = true;
    }
}

/// Trang Cài đặt.
pub fn settings_page(app: &mut App, ctx: &egui::Context) {
    let p = theme::palette(app.dark);
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::same(20)))
        .show(ctx, |ui| {
            theme::page_title(ui, ic::GEAR_SIX, "Cài đặt", &format!("FU Native AI {}", update::CURRENT_VERSION));
            ui.add_space(14.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.set_max_width(720.0);
                // ---- cập nhật
                theme::card(ui, |ui| {
                    theme::section(ui, ic::ROCKET_LAUNCH, "Cập nhật phần mềm");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let (icon, col, txt) = if app.upd.checking {
                            (ic::CIRCLE_NOTCH, p.muted, "Đang kiểm tra…".to_string())
                        } else if let Some(i) = &app.upd.available {
                            if app.upd.ready.is_some() {
                                (
                                    ic::ARROW_CIRCLE_UP,
                                    p.accent,
                                    format!("Bản {} đã tải xong — sẵn sàng cài", i.version),
                                )
                            } else {
                                (ic::ARROW_CIRCLE_UP, p.accent, format!("Có bản mới {}", i.version))
                            }
                        } else if app.upd.last_result.is_empty() {
                            (ic::INFO, p.muted, format!("Phiên bản hiện tại {}", update::CURRENT_VERSION))
                        } else {
                            (ic::CHECK_CIRCLE, p.success, app.upd.last_result.clone())
                        };
                        ui.label(RichText::new(icon).color(col).size(18.0));
                        ui.label(RichText::new(txt).color(col));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if app.upd.ready.is_some() {
                                if theme::primary_button(ui, ic::ARROWS_CLOCKWISE, "Khởi động lại & cập nhật", true).clicked() {
                                    install_now(app, ctx);
                                }
                            } else if app.upd.available.is_some() && app.upd.progress.is_none() {
                                if theme::primary_button(ui, ic::DOWNLOAD_SIMPLE, "Tải về", true).clicked() {
                                    download(app);
                                }
                            } else if theme::button(ui, ic::ARROWS_CLOCKWISE, "Kiểm tra ngay", !app.upd.checking).clicked() {
                                app.upd.dismissed = false;
                                check(app, false);
                            }
                        });
                    });
                    if let Some(f) = app.upd.progress {
                        ui.add(
                            egui::ProgressBar::new(f)
                                .text(format!("Đang tải {:.0}%", f * 100.0))
                                .corner_radius(6),
                        );
                    }
                    if let Some(i) = &app.upd.available {
                        if !i.notes.is_empty() {
                            egui::Frame::new().fill(p.subtle).corner_radius(8).inner_margin(10).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new("Có gì mới").font(egui::FontId::new(13.0, theme::semibold())));
                                ui.label(RichText::new(&i.notes).size(13.0));
                            });
                        }
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    for (v, label) in [
                        (&mut app.upd_settings.auto_check, "Tự kiểm tra bản mới khi mở ứng dụng"),
                        (&mut app.upd_settings.auto_download, "Tự tải bản mới ở chế độ nền"),
                        (&mut app.upd_settings.install_on_exit, "Tự cài khi đóng ứng dụng"),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(label);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                crate::word_tab::toggle(ui, v);
                            });
                        });
                    }
                    egui::CollapsingHeader::new(theme::muted(ui, "Máy chủ cập nhật nội bộ"))
                        .id_salt("upd_adv")
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut app.upd_settings.custom_url)
                                    .hint_text(update::default_manifest_url().unwrap_or_else(|| "https://…/latest.json".into()))
                                    .desired_width(f32::INFINITY),
                            );
                            if !app.upd_settings.skip_version.is_empty() {
                                ui.horizontal(|ui| {
                                    ui.label(theme::muted(ui, &format!("Đang bỏ qua bản {}", app.upd_settings.skip_version)));
                                    if ui.small_button("Hủy").clicked() {
                                        app.upd_settings.skip_version.clear();
                                    }
                                });
                            }
                        });
                });
                ui.add_space(10.0);
                // ---- giao diện
                theme::card(ui, |ui| {
                    theme::section(ui, ic::PALETTE, "Giao diện");
                    ui.horizontal(|ui| {
                        ui.label("Chế độ");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let mut d = app.dark;
                            if theme::segmented(
                                ui,
                                &mut d,
                                &[(true, &format!("{}  Tối", ic::MOON)), (false, &format!("{}  Sáng", ic::SUN))],
                            ) {
                                app.dark = d;
                                theme::apply(ctx, d);
                            }
                        });
                    });
                });
                ui.add_space(10.0);
                // ---- dữ liệu
                theme::card(ui, |ui| {
                    theme::section(ui, ic::FOLDER_SIMPLE, "Dữ liệu");
                    ui.horizontal(|ui| {
                        ui.label(theme::muted(ui, &fuai_core::config_dir().display().to_string()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::icon_button(ui, ic::FOLDER_OPEN, "Mở thư mục dữ liệu (model AI, phông, cập nhật)", true).clicked()
                            {
                                let _ = open::that(fuai_core::config_dir());
                            }
                        });
                    });
                });
            });
        });
}
