use crate::app::App;
use crate::jobs::Msg;
use crate::theme::{self, ic};
use egui::{Color32, RichText};
use fuai_core::ai::{embedded, tasks, AiClient, Provider, SUGGESTED_MODELS};
use fuai_core::workflow::assistant::{self, Action, AppTab, Plan};
use fuai_core::workflow::exec::RunRecord;
use fuai_core::workflow::NodeKind;

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum AiMode {
    #[default]
    Ask,
    Command,
}

pub enum CmdState {
    Thinking,
    Ready,
    Running(String),
    Done { outputs: Vec<String>, errors: Vec<String> },
    Info(String),
    Cancelled,
}

pub struct CmdEntry {
    pub request: String,
    pub files: Vec<std::path::PathBuf>,
    pub plan: Option<Plan>,
    pub state: CmdState,
}

#[derive(Default)]
pub struct AiState {
    pub mode: AiMode,
    pub cmds: Vec<CmdEntry>,
    pub cmd_text: String,
    pub cmd_files: Vec<std::path::PathBuf>,
    pub models: Vec<String>,
    pub connected: bool,
    pub checked: bool,
    pub pull_name: String,
    pub pull: Option<(f32, String)>,
    pub question: String,
    pub chat: Vec<(String, String)>,
}

pub fn refresh_models(app: &mut App) {
    let c = AiClient::new(app.ai_cfg.clone());
    app.jobs.spawn("Đang kiểm tra kết nối AI local…", move |tx| {
        match c.list_models() {
            Ok(m) => {
                tx.send(Msg::Status(format!("AI local: tìm thấy {} model", m.len())))?;
                tx.send(Msg::Models(m))?;
            }
            Err(_) => {
                tx.send(Msg::Models(vec!["__offline__".into()]))?;
            }
        }
        Ok(())
    });
}

pub fn on_msg(app: &mut App, m: Msg) {
    match m {
        Msg::Models(list) => {
            app.ai.checked = true;
            if list.first().map(|s| s == "__offline__").unwrap_or(false) {
                app.ai.connected = false;
                app.ai.models.clear();
                app.status = "AI local chưa chạy — vẫn dùng được định dạng bằng luật".into();
            } else if app.ai_cfg.provider == Provider::Embedded && list.is_empty() {
                app.ai.connected = false;
                app.ai.models.clear();
                app.status = "AI nhúng: chưa có model — hãy tải một model ở thẻ Trợ lý AI".into();
            } else {
                app.ai.connected = true;
                if !list.is_empty() && !list.iter().any(|m| m == &app.ai_cfg.model) {
                    // chọn model gợi ý đầu tiên có sẵn
                    if let Some(m) = SUGGESTED_MODELS
                        .iter()
                        .map(|x| x.0)
                        .chain(embedded::GGUF_MODELS.iter().map(|x| x.1))
                        .find(|s| list.iter().any(|l| l == s))
                    {
                        app.ai_cfg.model = m.to_string();
                    } else {
                        app.ai_cfg.model = list[0].clone();
                    }
                }
                app.ai.models = list;
            }
        }
        Msg::Pull(f, s) => {
            if s == "success" {
                app.ai.pull = None;
                app.info("✔ Đã tải xong model");
                refresh_models(app);
            } else {
                app.ai.pull = Some((f, s));
            }
        }
        Msg::Plan(i, r) => {
            if let Some(e) = app.ai.cmds.get_mut(i) {
                match r {
                    Ok(p) => {
                        let auto = !p.actions.iter().any(|a| a.needs_confirm());
                        e.plan = Some(p);
                        e.state = CmdState::Ready;
                        if auto {
                            execute(app, i);
                        }
                    }
                    Err(err) => e.state = CmdState::Info(format!("⚠ {err}")),
                }
            }
        }
        Msg::Answer(a) => {
            if let Some(last) = app.ai.chat.last_mut() {
                last.1 = a;
            }
        }
        _ => {}
    }
}

pub fn ui(app: &mut App, ctx: &egui::Context) {
    let p = theme::palette(app.dark);
    let mut refresh = false;
    egui::SidePanel::left("ai_cfg")
        .resizable(true)
        .default_width(440.0)
        .frame(
            egui::Frame::new()
                .fill(p.bg)
                .inner_margin(egui::Margin::same(20))
                .stroke(egui::Stroke::new(1.0_f32, p.border)),
        )
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                theme::page_title(ui, ic::SPARKLE, "Trợ lý AI", "Chạy hoàn toàn trên máy — không gửi dữ liệu ra ngoài");
                ui.add_space(14.0);

                theme::card(ui, |ui| {
                    ui.horizontal(|ui| {
                        theme::section(ui, ic::CPU, "Nguồn AI");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            crate::word_tab::toggle(ui, &mut app.ai_cfg.enabled).on_hover_text("Bật / tắt trợ lý AI");
                        });
                    });
                    let mut prov = app.ai_cfg.provider;
                    let mut opts = vec![];
                    if embedded::available() {
                        opts.push((Provider::Embedded, "Nhúng sẵn"));
                    }
                    opts.push((Provider::Ollama, "Ollama"));
                    opts.push((Provider::OpenAiCompatible, "Máy chủ khác"));
                    if theme::segmented(ui, &mut prov, &opts) {
                        app.ai_cfg.provider = prov;
                        match prov {
                            Provider::Embedded => {
                                app.ai_cfg.model = embedded::local_models()
                                    .into_iter()
                                    .next()
                                    .unwrap_or_else(|| embedded::GGUF_MODELS[0].1.into())
                            }
                            Provider::Ollama => app.ai_cfg.base_url = "http://127.0.0.1:11434".into(),
                            Provider::OpenAiCompatible => app.ai_cfg.base_url = "http://127.0.0.1:8080".into(),
                        }
                        refresh = true;
                    }
                    ui.add_space(6.0);
                    if app.ai_cfg.provider != Provider::Embedded {
                        theme::field_row(ui, "Địa chỉ", |ui| {
                            ui.add(egui::TextEdit::singleline(&mut app.ai_cfg.base_url).desired_width(200.0));
                        });
                    }
                    theme::field_row(ui, "Model", |ui| {
                        egui::ComboBox::from_id_salt("model")
                            .width(200.0)
                            .selected_text(app.ai_cfg.model.rsplit(['/', '\\']).next().unwrap_or("").to_string())
                            .show_ui(ui, |ui| {
                                for m in app.ai.models.clone() {
                                    ui.selectable_value(&mut app.ai_cfg.model, m.clone(), m);
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        let (icon, txt, col) = if app.ai.connected {
                            (ic::CHECK_CIRCLE, format!("Sẵn sàng · {} model", app.ai.models.len()), p.success)
                        } else if app.ai.checked {
                            (ic::WARNING_CIRCLE, "Chưa sẵn sàng".to_string(), p.warning)
                        } else {
                            (ic::CIRCLE_DASHED, "Đang kiểm tra…".to_string(), p.muted)
                        };
                        ui.label(RichText::new(icon).color(col));
                        ui.label(RichText::new(txt).color(col).size(13.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::icon_button(ui, ic::ARROWS_CLOCKWISE, "Kiểm tra lại", true).clicked() {
                                refresh = true;
                            }
                        });
                    });
                    egui::CollapsingHeader::new(theme::muted(ui, "Nâng cao"))
                        .id_salt("adv")
                        .show(ui, |ui| {
                            theme::field_row(ui, "Nhiệt độ", |ui| {
                                ui.add(egui::Slider::new(&mut app.ai_cfg.temperature, 0.0..=1.0));
                            });
                            theme::field_row(ui, "Ngữ cảnh", |ui| {
                                ui.add(
                                    egui::DragValue::new(&mut app.ai_cfg.num_ctx)
                                        .range(2048..=131072)
                                        .speed(256)
                                        .suffix(" token"),
                                );
                            });
                            theme::field_row(ui, "Chờ tối đa", |ui| {
                                ui.add(egui::DragValue::new(&mut app.ai_cfg.timeout_secs).range(10..=1800).suffix(" giây"));
                            });
                            if app.ai_cfg.provider == Provider::OpenAiCompatible {
                                theme::field_row(ui, "API key", |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut app.ai_cfg.api_key)
                                            .password(true)
                                            .desired_width(200.0),
                                    );
                                });
                            }
                        });
                });
                ui.add_space(10.0);

                theme::card(ui, |ui| {
                    ui.horizontal(|ui| {
                        theme::section(ui, ic::DOWNLOAD_SIMPLE, "Thư viện model");
                        if app.ai_cfg.provider == Provider::Embedded {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::icon_button(ui, ic::FOLDER_OPEN, "Mở thư mục model", true).clicked() {
                                    let _ = open::that(embedded::models_dir());
                                }
                                if theme::icon_button(ui, ic::FILE_PLUS, "Chọn tệp .gguf có sẵn", true).clicked() {
                                    if let Some(f) = rfd::FileDialog::new().add_filter("GGUF", &["gguf"]).pick_file() {
                                        app.ai_cfg.model = f.display().to_string();
                                        app.ai.connected = true;
                                    }
                                }
                            });
                        }
                    });
                    ui.add_space(4.0);
                    let rows: Vec<(String, String, String)> = if app.ai_cfg.provider == Provider::Embedded {
                        embedded::GGUF_MODELS
                            .iter()
                            .map(|m| (m.1.to_string(), m.0.split(" (").next().unwrap_or(m.0).to_string(), m.3.to_string()))
                            .collect()
                    } else {
                        SUGGESTED_MODELS
                            .iter()
                            .map(|m| {
                                (
                                    m.0.to_string(),
                                    m.1.split(" — ").next().unwrap_or(m.1).to_string(),
                                    m.1.split(" (")
                                        .nth(1)
                                        .map(|x| x.trim_end_matches(')').to_string())
                                        .unwrap_or_default(),
                                )
                            })
                            .collect()
                    };
                    let local = if app.ai_cfg.provider == Provider::Embedded {
                        embedded::local_models()
                    } else {
                        app.ai.models.clone()
                    };
                    for (id, name, size) in rows {
                        let have = local.iter().any(|m| *m == id);
                        let active = app.ai_cfg.model.ends_with(&id);
                        egui::Frame::new()
                            .fill(if active { p.accent_soft } else { Color32::TRANSPARENT })
                            .corner_radius(8)
                            .inner_margin(egui::Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(if have { ic::CUBE } else { ic::CLOUD_ARROW_DOWN })
                                            .color(if have { p.accent } else { p.muted })
                                            .size(16.0),
                                    );
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&name).size(13.5));
                                        ui.label(theme::muted(ui, &size));
                                    });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if have {
                                            if active {
                                                theme::pill(ui, &format!("{} Đang dùng", ic::CHECK), p.success);
                                            } else if ui.button("Dùng").clicked() {
                                                app.ai_cfg.model = id.clone();
                                            }
                                        } else if theme::icon_button(
                                            ui,
                                            ic::DOWNLOAD_SIMPLE,
                                            "Tải model",
                                            app.ai.pull.is_none() && (app.ai_cfg.provider == Provider::Embedded || app.ai.connected),
                                        )
                                        .clicked()
                                        {
                                            app.ai.pull_name = id.clone();
                                            start_pull(app);
                                        }
                                    });
                                });
                            });
                    }
                    if let Some((f, s)) = &app.ai.pull {
                        ui.add_space(4.0);
                        if *f >= 0.0 {
                            ui.add(egui::ProgressBar::new(*f).text(format!("{s}  {:.0}%", f * 100.0)).corner_radius(6));
                        } else {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(theme::muted(ui, s));
                            });
                        }
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut app.ai.pull_name)
                                .hint_text(if app.ai_cfg.provider == Provider::Embedded {
                                    "URL tệp .gguf khác…"
                                } else {
                                    "Tên model khác…"
                                })
                                .desired_width(ui.available_width() - 44.0),
                        );
                        if theme::icon_button(ui, ic::DOWNLOAD_SIMPLE, "Tải", app.ai.pull.is_none()).clicked() {
                            start_pull(app);
                        }
                    });
                    if app.ai_cfg.provider == Provider::Ollama && !app.ai.connected {
                        ui.add_space(4.0);
                        if ui.link(format!("{}  Tải Ollama", ic::ARROW_SQUARE_OUT)).clicked() {
                            let _ = open::that("https://ollama.com/download");
                        }
                    }
                });
            });
        });

    if refresh {
        refresh_models(app);
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::same(20)))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                theme::segmented(
                    ui,
                    &mut app.ai.mode,
                    &[
                        (AiMode::Ask, &format!("{}  Hỏi đáp", ic::CHATS_CIRCLE)),
                        (AiMode::Command, &format!("{}  Ra lệnh", ic::ROBOT)),
                    ],
                );
                ui.add(
                    egui::Label::new(theme::muted(
                        ui,
                        if app.ai.mode == AiMode::Ask {
                            "Hỏi về thể thức văn bản theo NĐ30"
                        } else {
                            "Lập kế hoạch, bạn duyệt rồi mới làm"
                        },
                    ))
                    .truncate(),
                );
            });
            ui.add_space(8.0);
            if app.ai.mode == AiMode::Command {
                command_view(app, ui, &p);
                return;
            }
            let h = ui.available_height() - 64.0;
            egui::ScrollArea::vertical()
                .max_height(h)
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if app.ai.chat.is_empty() {
                        ui.add_space(60.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(ic::CHAT_CIRCLE_DOTS).size(42.0).color(p.accent));
                            ui.add_space(6.0);
                            ui.label(theme::muted(ui, "Hỏi bất cứ điều gì về Nghị định 30"));
                            ui.add_space(10.0);
                            for q in [
                                "Cách ghi nơi nhận của công văn?",
                                "Viết tắt tên loại Kế hoạch là gì?",
                                "Quy định về số trang văn bản?",
                            ] {
                                if ui.button(q).clicked() {
                                    app.ai.question = q.into();
                                }
                            }
                        });
                    }
                    for (q, a) in &app.ai.chat {
                        let bw = (ui.available_width() * 0.8).min(520.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                            egui::Frame::new()
                                .fill(p.accent)
                                .corner_radius(12)
                                .inner_margin(egui::Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.set_max_width(bw);
                                    ui.add(egui::Label::new(RichText::new(q).color(Color32::WHITE)).wrap());
                                });
                        });
                        ui.add_space(6.0);
                        egui::Frame::new()
                            .fill(p.panel)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(12)
                            .inner_margin(egui::Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_max_width(ui.available_width().min(640.0));
                                if a.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(theme::muted(ui, "Đang suy nghĩ…"));
                                    });
                                } else {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new(ic::SPARKLE).color(p.accent));
                                        ui.label(a);
                                    });
                                }
                            });
                        ui.add_space(12.0);
                    }
                });
            ui.add_space(8.0);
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
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut app.ai.question)
                                .frame(false)
                                .hint_text("Nhập câu hỏi…")
                                .desired_width(ui.available_width() - 48.0),
                        );
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let send = ui
                            .add(
                                egui::Button::new(RichText::new(ic::PAPER_PLANE_RIGHT).size(16.0).color(Color32::WHITE))
                                    .fill(p.accent)
                                    .min_size(egui::vec2(34.0, 30.0)),
                            )
                            .on_hover_text("Gửi (Enter)");
                        if (send.clicked() || enter) && !app.ai.question.trim().is_empty() {
                            let q = std::mem::take(&mut app.ai.question);
                            app.ai.chat.push((q.clone(), String::new()));
                            let c = AiClient::new(app.ai_cfg.clone());
                            app.jobs.spawn("AI đang trả lời…", move |tx| {
                                let a = tasks::ask(&c, &q).unwrap_or_else(|e| format!("⚠ {e}"));
                                tx.send(Msg::Answer(a))?;
                                Ok(())
                            });
                        }
                    });
                });
        });
}

fn start_pull(app: &mut App) {
    let name = app.ai.pull_name.trim().to_string();
    if name.is_empty() {
        return;
    }
    app.ai.pull = Some((-1.0, format!("Bắt đầu tải {name}…")));
    let c = AiClient::new(app.ai_cfg.clone());
    app.jobs.spawn(&format!("Đang tải model {name}…"), move |tx| {
        let t = tx.clone();
        let r = c.pull_model(&name, move |f, s| {
            let _ = t.send(Msg::Pull(f, s.to_string()));
        });
        match r {
            Ok(()) => tx.send(Msg::Pull(1.0, "success".into()))?,
            Err(e) => {
                tx.send(Msg::Pull(1.0, "success".into()))?;
                return Err(e);
            }
        }
        Ok(())
    });
}

// ------------------------------------------------------------------ trợ lý lệnh (bước 3)

pub fn on_run_finished(app: &mut App, rec: &RunRecord) {
    for e in app.ai.cmds.iter_mut() {
        if matches!(&e.state, CmdState::Running(id) if *id == rec.workflow_id) {
            e.state = CmdState::Done {
                outputs: rec.outputs.clone(),
                errors: rec.errors.clone(),
            };
        }
    }
}

pub fn send_command(app: &mut App) {
    let text = app.ai.cmd_text.trim().to_string();
    if text.is_empty() {
        return;
    }
    app.ai.cmd_text.clear();
    let files = std::mem::take(&mut app.ai.cmd_files);
    let has_files = !files.is_empty();
    app.ai.cmds.push(CmdEntry {
        request: text.clone(),
        files,
        plan: None,
        state: CmdState::Thinking,
    });
    let idx = app.ai.cmds.len() - 1;
    let ai = app.ai_ready();
    let saved = app.flow.list.clone();
    app.jobs.spawn("Trợ lý đang lập kế hoạch…", move |tx| {
        let r = assistant::plan(ai.as_ref(), &text, &saved, has_files).map_err(|e| format!("{e:#}"));
        tx.send(Msg::Plan(idx, r))?;
        Ok(())
    });
}

/// Thực hiện kế hoạch đã được xác nhận.
fn execute(app: &mut App, idx: usize) {
    let Some(e) = app.ai.cmds.get(idx) else { return };
    let Some(plan) = e.plan.clone() else { return };
    let files = e.files.clone();
    let mut state = CmdState::Info("✔ Đã thực hiện".into());
    for a in plan.actions {
        match a {
            Action::RunWorkflow { id, name } => match app.flow.list.iter().find(|w| w.id == id).cloned() {
                Some(w) => {
                    let manual = w.trigger().map(|t| matches!(t.kind, NodeKind::Manual)).unwrap_or(true);
                    crate::flow_tab::run_wf(app, w, if manual && !files.is_empty() { Some(files.clone()) } else { None });
                    state = CmdState::Running(id);
                }
                None => state = CmdState::Info(format!("⚠ Không còn workflow \"{name}\"")),
            },
            Action::SetEnabled { id, enabled, .. } => {
                crate::flow_tab::set_enabled(app, &id, enabled);
                let on = app.flow.list.iter().find(|w| w.id == id).map(|w| w.enabled).unwrap_or(false);
                state = CmdState::Info(if on == enabled {
                    if enabled {
                        "✔ Đã bật chạy tự động".into()
                    } else {
                        "✔ Đã tắt".into()
                    }
                } else {
                    "⚠ Chưa bật được — workflow còn thiếu thông tin, hãy mở trong Tự động hóa".into()
                });
            }
            Action::Process(b) => {
                let wf = assistant::one_off(&b);
                let lists = wf.nodes.iter().any(|n| matches!(n.kind, NodeKind::ListFolder { .. }));
                let f = if !files.is_empty() {
                    Some(files.clone())
                } else if lists {
                    Some(vec![])
                } else {
                    None
                };
                let id = wf.id.clone();
                let errs = wf.validate();
                if !errs.is_empty() {
                    state = CmdState::Info(format!("⚠ {} — mở trong Tự động hóa để bổ sung", errs.join("; ")));
                    crate::flow_tab::load_built(app, b);
                    break;
                }
                crate::flow_tab::run_wf(app, wf, f);
                state = if app.flow.running.is_some() {
                    CmdState::Running(id)
                } else {
                    CmdState::Info("Đã hủy chọn tệp".into())
                };
            }
            Action::Create(b) => {
                let name = b.workflow.name.clone();
                crate::flow_tab::load_built(app, b);
                crate::flow_tab::save_current(app);
                state = CmdState::Info(format!("✔ Đã tạo \"{name}\" — kiểm tra rồi bật trong Tự động hóa"));
            }
            Action::OpenTab(t) => {
                app.tab = match t {
                    AppTab::Word => crate::app::Tab::Word,
                    AppTab::Pdf => crate::app::Tab::Pdf,
                    AppTab::Flow => crate::app::Tab::Flow,
                    AppTab::Settings => crate::app::Tab::Settings,
                    AppTab::Ai => crate::app::Tab::Ai,
                };
            }
            Action::Answer(_) => state = CmdState::Ready,
        }
    }
    if let Some(e) = app.ai.cmds.get_mut(idx) {
        e.state = state;
    }
}

fn command_view(app: &mut App, ui: &mut egui::Ui, p: &theme::Palette) {
    let h = ui.available_height() - 64.0 - if app.ai.cmd_files.is_empty() { 0.0 } else { 30.0 };
    let mut run: Option<usize> = None;
    let mut cancel: Option<usize> = None;
    let mut edit: Option<usize> = None;
    egui::ScrollArea::vertical()
        .max_height(h)
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if app.ai.cmds.is_empty() {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(ic::ROBOT).size(42.0).color(p.accent));
                    ui.add_space(6.0);
                    ui.label(theme::muted(
                        ui,
                        "Ra lệnh bằng lời — trợ lý chỉ dùng công cụ của ứng dụng và luôn hỏi trước khi làm",
                    ));
                    ui.add_space(10.0);
                    for q in [
                        "Gộp các file đã chọn, đánh số trang rồi lưu vào thư mục Hồ sơ",
                        "Mỗi khi có file mới trong thư mục Scan thì OCR, trích số ký hiệu, đổi tên rồi lưu vào thư mục Văn bản đến",
                        "Chạy workflow Số hóa văn bản đến",
                        "17h hằng ngày gộp các file pdf trong thư mục Hồ sơ trong ngày rồi nén",
                    ] {
                        if ui.button(q).clicked() {
                            app.ai.cmd_text = q.into();
                        }
                    }
                });
            }
            for (i, e) in app.ai.cmds.iter().enumerate() {
                let bw = (ui.available_width() * 0.8).min(560.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    egui::Frame::new()
                        .fill(p.accent)
                        .corner_radius(12)
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_max_width(bw);
                            ui.vertical(|ui| {
                                ui.add(egui::Label::new(RichText::new(&e.request).color(Color32::WHITE)).wrap());
                                if !e.files.is_empty() {
                                    ui.label(
                                        RichText::new(format!("{}  {}", ic::PAPERCLIP, assistant::files_hint(&e.files)))
                                            .color(Color32::from_white_alpha(200))
                                            .size(12.0),
                                    );
                                }
                            });
                        });
                });
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(p.panel)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .corner_radius(12)
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width().min(680.0));
                        if matches!(e.state, CmdState::Thinking) {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(theme::muted(ui, "Đang lập kế hoạch…"));
                            });
                            return;
                        }
                        let Some(plan) = &e.plan else {
                            if let CmdState::Info(s) = &e.state {
                                ui.label(RichText::new(s).color(p.danger));
                            }
                            return;
                        };
                        for a in &plan.actions {
                            if let Action::Answer(t) = a {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(ic::SPARKLE).color(p.accent));
                                    ui.label(t);
                                });
                                continue;
                            }
                            ui.label(
                                RichText::new(format!("{}  {}", ic::LIST_CHECKS, a.title()))
                                    .font(egui::FontId::new(14.0, theme::semibold())),
                            );
                            if let Action::Process(b) | Action::Create(b) = a {
                                ui.add_space(2.0);
                                let manual_first = matches!(a, Action::Process(_));
                                for (n, s) in b.steps.iter().skip(if manual_first { 1 } else { 0 }).enumerate() {
                                    ui.label(RichText::new(format!("{}. {s}", n + 1)).size(12.5).color(p.text));
                                }
                                for w in &b.warnings {
                                    ui.label(RichText::new(format!("{}  {w}", ic::INFO)).size(12.0).color(p.muted));
                                }
                            }
                            for r in a.risks() {
                                ui.label(RichText::new(format!("{}  {r}", ic::WARNING)).size(12.5).color(p.warning));
                            }
                        }
                        for n in &plan.notes {
                            ui.label(RichText::new(format!("{}  {n}", ic::INFO)).size(12.5).color(p.muted));
                        }
                        if plan.used_ai {
                            ui.label(theme::muted(ui, "Kế hoạch do AI đề xuất"));
                        }
                        ui.add_space(6.0);
                        match &e.state {
                            CmdState::Ready if plan.actions.iter().any(|a| a.needs_confirm()) => {
                                ui.horizontal(|ui| {
                                    let label = if plan.actions.iter().any(|a| matches!(a, Action::Create(_))) {
                                        "Tạo workflow"
                                    } else {
                                        "Thực hiện"
                                    };
                                    if theme::primary_button(ui, ic::CHECK, label, true).clicked() {
                                        run = Some(i);
                                    }
                                    if plan.actions.iter().any(|a| matches!(a, Action::Process(_) | Action::Create(_)))
                                        && theme::button(ui, ic::PENCIL_SIMPLE, "Sửa trong trình soạn", true).clicked()
                                    {
                                        edit = Some(i);
                                    }
                                    if theme::button(ui, ic::X, "Hủy", true).clicked() {
                                        cancel = Some(i);
                                    }
                                });
                            }
                            CmdState::Running(_) => {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(theme::muted(ui, app.flow.live.last().map(|s| s.as_str()).unwrap_or("Đang chạy…")));
                                });
                            }
                            CmdState::Done { outputs, errors } => {
                                if errors.is_empty() {
                                    ui.label(RichText::new(format!("{}  Hoàn tất", ic::CHECK_CIRCLE)).color(p.success));
                                }
                                for o in outputs {
                                    let name = std::path::Path::new(o)
                                        .file_name()
                                        .map(|s| s.to_string_lossy().to_string())
                                        .unwrap_or_default();
                                    if ui.link(format!("{}  {name}", ic::FILE)).on_hover_text(o).clicked() {
                                        let _ = open::that(o);
                                    }
                                }
                                for er in errors {
                                    ui.label(RichText::new(format!("{}  {er}", ic::WARNING_CIRCLE)).color(p.danger).size(12.5));
                                }
                            }
                            CmdState::Info(s) => {
                                ui.label(RichText::new(s).color(if s.starts_with('⚠') { p.danger } else { p.success }));
                            }
                            CmdState::Cancelled => {
                                ui.label(theme::muted(ui, "Đã hủy"));
                            }
                            _ => {}
                        }
                    });
                ui.add_space(12.0);
            }
        });
    if let Some(i) = run {
        execute(app, i);
    }
    if let Some(i) = cancel {
        app.ai.cmds[i].state = CmdState::Cancelled;
    }
    if let Some(i) = edit {
        if let Some(b) = app.ai.cmds[i].plan.as_ref().and_then(|p| {
            p.actions.iter().find_map(|a| match a {
                Action::Process(b) | Action::Create(b) => Some(b.clone()),
                _ => None,
            })
        }) {
            crate::flow_tab::load_built(app, b);
            app.ai.cmds[i].state = CmdState::Info("Đã mở trong Tự động hóa".into());
        }
    }
    ui.add_space(8.0);
    if !app.ai.cmd_files.is_empty() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}  {}", ic::PAPERCLIP, assistant::files_hint(&app.ai.cmd_files))).color(p.accent));
            if ui.small_button(ic::X).on_hover_text("Bỏ tệp đính kèm").clicked() {
                app.ai.cmd_files.clear();
            }
        });
    }
    egui::Frame::new()
        .fill(p.panel)
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .corner_radius(12)
        .inner_margin(egui::Margin {
            left: 8,
            right: 8,
            top: 8,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if theme::icon_button(ui, ic::PAPERCLIP, "Đính kèm tệp (hoặc kéo-thả)", true).clicked() {
                    if let Some(f) = rfd::FileDialog::new()
                        .add_filter("Văn bản, PDF, ảnh", &["pdf", "docx", "doc", "rtf", "odt", "png", "jpg", "jpeg"])
                        .pick_files()
                    {
                        app.ai.cmd_files.extend(f);
                    }
                }
                let r = ui.add(
                    egui::TextEdit::singleline(&mut app.ai.cmd_text)
                        .frame(false)
                        .hint_text("VD: gộp các file này rồi đánh số trang, đặt mật khẩu 1234")
                        .desired_width(ui.available_width() - 48.0),
                );
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let send = ui
                    .add(
                        egui::Button::new(RichText::new(ic::PAPER_PLANE_RIGHT).size(16.0).color(Color32::WHITE))
                            .fill(p.accent)
                            .min_size(egui::vec2(34.0, 30.0)),
                    )
                    .on_hover_text("Gửi (Enter)");
                if send.clicked() || enter {
                    send_command(app);
                }
            });
        });
}
