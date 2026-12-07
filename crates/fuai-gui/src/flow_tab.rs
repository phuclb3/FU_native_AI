//! Thẻ "Tự động hóa": trình soạn workflow kéo-thả kiểu n8n, chạy nền, lịch sử, AI dựng workflow.

use crate::app::App;
use crate::jobs::Msg;
use crate::theme::{self, ic, Palette};
use egui::{Color32, CornerRadius, FontId, Margin, Pos2, RichText, Stroke, Vec2};
use egui_snarl::ui::{AnyPins, BackgroundPattern, PinInfo, SnarlStyle, SnarlViewer, WireStyle};
use egui_snarl::{InPin, InPinId, NodeId, OutPin, OutPinId, Snarl};
use fuai_core::ai::AiConfig;
use fuai_core::workflow::ai_build::BuildResult;
use fuai_core::workflow::exec::{self, RunRecord};
use fuai_core::workflow::scheduler::{self, SchedEvent, SchedulerHandle};
use fuai_core::workflow::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

pub struct FlowState {
    pub list: Vec<Workflow>,
    /// workflow đang mở (meta: id, tên, bật/tắt…)
    pub draft: Option<Workflow>,
    pub snarl: Snarl<NodeKind>,
    pub selected: Option<NodeId>,
    pub sched: Option<SchedulerHandle>,
    ev_rx: Option<Receiver<SchedEvent>>,
    pub running: Option<String>,
    pub live: Vec<String>,
    pub history: Vec<RunRecord>,
    pub prompt: String,
    pub building: bool,
    pub review: Option<(Vec<String>, bool)>,
    ai_sent: Option<Option<AiConfig>>,
    pub expanded_run: Option<usize>,
    pub confirm_delete: bool,
    /// đổi mỗi lần mở workflow để khung nhìn tự căn vừa các khối
    view_gen: u64,
}

impl Default for FlowState {
    fn default() -> Self {
        FlowState {
            list: vec![],
            draft: None,
            snarl: Snarl::new(),
            selected: None,
            sched: None,
            ev_rx: None,
            running: None,
            live: vec![],
            history: vec![],
            prompt: String::new(),
            building: false,
            review: None,
            ai_sent: None,
            expanded_run: None,
            confirm_delete: false,
            view_gen: 0,
        }
    }
}

// ------------------------------------------------------------------ khởi động & sự kiện

pub fn init(app: &mut App, ctx: &egui::Context) {
    app.flow.list = Workflow::load_all();
    app.flow.history = exec::load_history();
    let (tx, rx) = std::sync::mpsc::channel();
    let c = ctx.clone();
    let ai = app.ai_cfg.enabled.then(|| app.ai_cfg.clone());
    app.flow.ai_sent = Some(ai.clone());
    app.flow.sched = Some(scheduler::start(app.flow.list.clone(), ai, tx, move || c.request_repaint()));
    app.flow.ev_rx = Some(rx);
    if let Some(w) = app.flow.list.first().cloned() {
        open_wf(&mut app.flow, &w);
    }
}

pub fn poll(app: &mut App) {
    // đồng bộ cấu hình AI cho luồng nền
    let want = app.ai_cfg.enabled.then(|| app.ai_cfg.clone());
    if app.flow.ai_sent.as_ref() != Some(&want) {
        if let Some(s) = &app.flow.sched {
            s.set_ai(want.clone());
        }
        app.flow.ai_sent = Some(want);
    }
    let mut evs = vec![];
    if let Some(rx) = &app.flow.ev_rx {
        while let Ok(e) = rx.try_recv() {
            evs.push(e);
        }
    }
    for e in evs {
        match e {
            SchedEvent::Started { name, files, .. } => {
                app.flow.running = Some(name.clone());
                app.flow.live.clear();
                app.status = format!("Đang chạy \"{name}\" ({files} tệp)…");
            }
            SchedEvent::Log { line, .. } => {
                if let Some(m) = line.strip_prefix("🔔 ") {
                    app.info(format!("✔ {m}"));
                }
                app.flow.live.push(line);
                if app.flow.live.len() > 300 {
                    app.flow.live.remove(0);
                }
            }
            SchedEvent::Finished(rec) => {
                app.flow.running = None;
                if rec.ok {
                    app.info(format!("✔ {} — xong, {} tệp kết quả", rec.workflow_name, rec.outputs.len()));
                } else {
                    app.error(format!(
                        "{}: {}",
                        rec.workflow_name,
                        rec.errors.first().cloned().unwrap_or_default()
                    ));
                }
                crate::ai_tab::on_run_finished(app, &rec);
                app.flow.history.insert(0, rec);
                app.flow.history.truncate(300);
                app.flow.expanded_run = Some(0);
            }
        }
    }
}

pub fn on_msg(app: &mut App, m: Msg) {
    if let Msg::WfBuilt(r) = m {
        app.flow.building = false;
        match r {
            Ok(b) => load_built(app, b),
            Err(e) => app.error(e),
        }
    }
}

/// Đưa workflow AI vừa dựng vào trình soạn để người dùng xem lại (chưa lưu, chưa bật).
pub fn load_built(app: &mut App, b: BuildResult) {
    let mut wf = b.workflow;
    wf.enabled = false;
    open_wf(&mut app.flow, &wf);
    app.flow.review = Some((b.warnings, b.used_ai));
    app.tab = crate::app::Tab::Flow;
    app.info(format!("✔ Đã dựng {} khối — xem lại rồi bấm Lưu", wf.nodes.len()));
}

fn reload_sched(st: &FlowState) {
    if let Some(s) = &st.sched {
        s.reload(st.list.clone());
    }
}

pub fn open_wf(st: &mut FlowState, wf: &Workflow) {
    let mut snarl = Snarl::new();
    let mut map = HashMap::new();
    for n in &wf.nodes {
        map.insert(n.id, snarl.insert_node(Pos2::new(n.pos.0, n.pos.1), n.kind.clone()));
    }
    for e in &wf.edges {
        if let (Some(a), Some(b)) = (map.get(&e.from), map.get(&e.to)) {
            snarl.connect(
                OutPinId {
                    node: *a,
                    output: e.from_port,
                },
                InPinId { node: *b, input: 0 },
            );
        }
    }
    st.snarl = snarl;
    st.draft = Some(wf.clone());
    st.selected = None;
    st.review = None;
    st.confirm_delete = false;
    st.view_gen += 1;
}

pub fn current(st: &FlowState) -> Option<Workflow> {
    let mut wf = st.draft.clone()?;
    wf.nodes = st
        .snarl
        .nodes_pos_ids()
        .map(|(id, pos, k)| WfNode {
            id: id.0,
            kind: k.clone(),
            pos: (pos.x.round(), pos.y.round()),
        })
        .collect();
    wf.nodes.sort_by_key(|n| n.id);
    wf.edges = st
        .snarl
        .wires()
        .map(|(o, i)| WfEdge {
            from: o.node.0,
            from_port: o.output,
            to: i.node.0,
        })
        .collect();
    wf.edges.sort_by_key(|e| (e.from, e.from_port, e.to));
    Some(wf)
}

fn saved_version(st: &FlowState, id: &str) -> Option<Workflow> {
    st.list.iter().find(|w| w.id == id).cloned()
}

fn is_dirty(st: &FlowState) -> bool {
    match current(st) {
        Some(mut w) => match saved_version(st, &w.id) {
            Some(mut s) => {
                s.nodes.sort_by_key(|n| n.id);
                s.edges.sort_by_key(|e| (e.from, e.from_port, e.to));
                for n in s.nodes.iter_mut() {
                    n.pos = (n.pos.0.round(), n.pos.1.round());
                }
                w.enabled = s.enabled;
                w != s
            }
            None => true,
        },
        None => false,
    }
}

pub fn save_current(app: &mut App) -> bool {
    let Some(wf) = current(&app.flow) else { return false };
    if let Err(e) = wf.save() {
        app.error(format!("Không lưu được: {e:#}"));
        return false;
    }
    match app.flow.list.iter_mut().find(|w| w.id == wf.id) {
        Some(w) => *w = wf.clone(),
        None => app.flow.list.push(wf.clone()),
    }
    app.flow.list.sort_by(|a, b| a.name.cmp(&b.name));
    app.flow.draft = Some(wf.clone());
    app.flow.review = None;
    reload_sched(&app.flow);
    app.info(format!("✔ Đã lưu \"{}\"", wf.name));
    true
}

pub fn set_enabled(app: &mut App, id: &str, on: bool) {
    if on {
        if let Some(w) = app.flow.list.iter().find(|w| w.id == id) {
            let errs = w.validate();
            if !errs.is_empty() {
                app.error(format!("Chưa bật được \"{}\": {}", w.name, errs[0]));
                return;
            }
        }
    }
    if let Some(w) = app.flow.list.iter_mut().find(|w| w.id == id) {
        w.enabled = on;
        let _ = w.save();
        let name = w.name.clone();
        if let Some(d) = app.flow.draft.as_mut().filter(|d| d.id == id) {
            d.enabled = on;
        }
        reload_sched(&app.flow);
        app.info(if on {
            format!("✔ Đã bật tự động \"{name}\"")
        } else {
            format!("Đã tắt \"{name}\"")
        });
    }
}

const FILE_FILTER: &[&str] = &["pdf", "docx", "doc", "rtf", "odt", "png", "jpg", "jpeg"];

/// Chạy workflow; `files` = None › tự chọn theo kiểu kích hoạt.
pub fn run_wf(app: &mut App, wf: Workflow, files: Option<Vec<PathBuf>>) {
    let errs = wf.validate();
    if !errs.is_empty() {
        app.error(errs.join("; "));
        return;
    }
    let files = match files {
        Some(f) => f,
        None => match wf.trigger().map(|t| t.kind.clone()) {
            Some(NodeKind::Manual) => {
                let Some(f) = rfd::FileDialog::new()
                    .set_title("Chọn tệp cần xử lý")
                    .add_filter("Văn bản, PDF, ảnh", FILE_FILTER)
                    .pick_files()
                else {
                    return;
                };
                f
            }
            Some(NodeKind::WatchFolder {
                folder,
                patterns,
                recursive,
                ..
            }) => exec::list_files(&exec::expand_home(&folder), &patterns, recursive),
            _ => vec![],
        },
    };
    let busy = app
        .flow
        .sched
        .as_ref()
        .map(|s| s.busy.load(std::sync::atomic::Ordering::Relaxed))
        .unwrap_or(false);
    if busy {
        app.info("Đang có workflow chạy — lượt này sẽ chạy ngay sau");
    }
    if let Some(s) = &app.flow.sched {
        app.flow.live.clear();
        app.flow.running = Some(wf.name.clone());
        s.run_now(wf, files);
    }
}

pub fn on_drop(app: &mut App, files: Vec<PathBuf>) {
    if let Some(wf) = current(&app.flow) {
        run_wf(app, wf, Some(files));
    }
}

pub fn on_exit(app: &mut App) {
    if app.flow.draft.is_some()
        && is_dirty(&app.flow)
        && app.flow.list.iter().any(|w| Some(&w.id) == app.flow.draft.as_ref().map(|d| &d.id))
    {
        let _ = current(&app.flow).map(|w| w.save());
    }
}

// ------------------------------------------------------------------ màu & icon

pub fn group_color(p: &Palette, group: &str) -> Color32 {
    match group {
        "Kích hoạt" => p.success,
        "Luồng" => p.warning,
        "Văn bản Word" => p.accent,
        "PDF" => p.danger,
        "Dữ liệu & AI" => Color32::from_rgb(0x8B, 0x5C, 0xF6),
        _ => Color32::from_rgb(0x0E, 0x9F, 0x9A),
    }
}

pub fn kind_icon(k: &NodeKind) -> &'static str {
    match k {
        NodeKind::Manual => ic::CURSOR_CLICK,
        NodeKind::WatchFolder { .. } => ic::FOLDER_OPEN,
        NodeKind::Schedule { .. } => ic::CLOCK,
        NodeKind::ListFolder { .. } => ic::FILES,
        NodeKind::Condition { .. } => ic::GIT_BRANCH,
        NodeKind::ToDocx => ic::FILE_DOC,
        NodeKind::FormatNd30 { .. } => ic::TEXT_AA,
        NodeKind::ToPdf => ic::FILE_PDF,
        NodeKind::Ocr { .. } => ic::SCAN,
        NodeKind::MergePdf { .. } => ic::STACK,
        NodeKind::SplitPdf { .. } => ic::SCISSORS,
        NodeKind::Watermark { .. } => ic::STAMP,
        NodeKind::PageNumbers { .. } => ic::LIST_NUMBERS,
        NodeKind::StampImage { .. } => ic::SEAL,
        NodeKind::DigitalSign { .. } => ic::SIGNATURE,
        NodeKind::Compress => ic::FILE_ZIP,
        NodeKind::Encrypt { .. } => ic::LOCK,
        NodeKind::Redact { .. } => ic::EYE_SLASH,
        NodeKind::ExtractText => ic::TEXT_T,
        NodeKind::ExtractInfo { .. } => ic::IDENTIFICATION_CARD,
        NodeKind::AiClassify { .. } => ic::TAG,
        NodeKind::AiSummarize { .. } => ic::SPARKLE,
        NodeKind::Rename { .. } => ic::PENCIL_SIMPLE,
        NodeKind::SaveTo { .. } => ic::FLOPPY_DISK,
        NodeKind::MoveSource { .. } => ic::ARROW_BEND_UP_RIGHT,
        NodeKind::WriteLog { .. } => ic::TABLE,
        NodeKind::Notify { .. } => ic::BELL,
    }
}

fn trigger_icon(wf: &Workflow) -> &'static str {
    wf.trigger().map(|t| kind_icon(&t.kind)).unwrap_or(ic::FLOW_ARROW)
}

const GROUPS: [&str; 6] = ["Kích hoạt", "Luồng", "Văn bản Word", "PDF", "Dữ liệu & AI", "Lưu & ghi"];

// ------------------------------------------------------------------ trình soạn

struct Viewer {
    p: Palette,
}

fn creates_cycle(snarl: &Snarl<NodeKind>, from: NodeId, to: NodeId) -> bool {
    // có đường từ `to` tới `from` không?
    let mut stack = vec![to];
    let mut seen = std::collections::HashSet::new();
    while let Some(n) = stack.pop() {
        if n == from {
            return true;
        }
        if !seen.insert(n) {
            continue;
        }
        for (o, i) in snarl.wires() {
            if o.node == n {
                stack.push(i.node);
            }
        }
    }
    false
}

fn add_menu(ui: &mut egui::Ui, p: &Palette, include_triggers: bool) -> Option<NodeKind> {
    let mut picked = None;
    for g in GROUPS {
        if g == "Kích hoạt" && !include_triggers {
            continue;
        }
        let col = group_color(p, g);
        ui.menu_button(RichText::new(format!("{}  {g}", ic::CIRCLE)).color(col), |ui| {
            ui.set_min_width(210.0);
            for k in NodeKind::catalog().into_iter().filter(|k| k.group() == g) {
                if ui.button(format!("{}  {}", kind_icon(&k), k.label())).clicked() {
                    picked = Some(k);
                    ui.close_menu();
                }
            }
        });
    }
    picked
}

impl SnarlViewer<NodeKind> for Viewer {
    fn title(&mut self, node: &NodeKind) -> String {
        node.label().to_string()
    }

    fn show_header(
        &mut self,
        node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut egui::Ui,
        _scale: f32,
        snarl: &mut Snarl<NodeKind>,
    ) {
        let k = &snarl[node];
        let col = group_color(&self.p, k.group());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(r, 6.0, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 36));
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                kind_icon(k),
                FontId::proportional(15.0),
                col,
            );
            ui.label(
                RichText::new(k.label())
                    .font(FontId::new(13.5, theme::semibold()))
                    .color(self.p.text),
            );
            if k.risk().is_some() {
                ui.label(RichText::new(ic::WARNING).size(12.0).color(self.p.warning))
                    .on_hover_text(k.risk().unwrap_or(""));
            }
        });
    }

    fn inputs(&mut self, node: &NodeKind) -> usize {
        node.inputs()
    }

    fn outputs(&mut self, node: &NodeKind) -> usize {
        node.outputs()
    }

    #[allow(refining_impl_trait)]
    fn show_input(&mut self, _pin: &InPin, _ui: &mut egui::Ui, _scale: f32, _snarl: &mut Snarl<NodeKind>) -> PinInfo {
        PinInfo::circle().with_fill(self.p.muted)
    }

    #[allow(refining_impl_trait)]
    fn show_output(&mut self, pin: &OutPin, ui: &mut egui::Ui, _scale: f32, snarl: &mut Snarl<NodeKind>) -> PinInfo {
        let k = &snarl[pin.id.node];
        if matches!(k, NodeKind::Condition { .. }) {
            let (t, c) = if pin.id.output == 0 {
                ("Đúng", self.p.success)
            } else {
                ("Sai", self.p.danger)
            };
            ui.label(RichText::new(t).size(11.5).color(c));
            return PinInfo::circle().with_fill(c).with_wire_color(c);
        }
        let c = group_color(&self.p, k.group());
        PinInfo::circle().with_fill(c).with_wire_color(c.gamma_multiply(0.85))
    }

    fn has_body(&mut self, node: &NodeKind) -> bool {
        !node.summary().is_empty()
    }

    fn show_body(
        &mut self,
        node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut egui::Ui,
        _scale: f32,
        snarl: &mut Snarl<NodeKind>,
    ) {
        ui.set_max_width(190.0);
        ui.add(egui::Label::new(RichText::new(snarl[node].summary()).size(11.5).color(self.p.muted)).truncate());
    }

    fn connect(&mut self, from: &OutPin, to: &InPin, snarl: &mut Snarl<NodeKind>) {
        if from.id.node == to.id.node || creates_cycle(snarl, from.id.node, to.id.node) {
            return;
        }
        snarl.connect(from.id, to.id);
    }

    fn has_graph_menu(&mut self, _pos: Pos2, _snarl: &mut Snarl<NodeKind>) -> bool {
        true
    }

    fn show_graph_menu(&mut self, pos: Pos2, ui: &mut egui::Ui, _scale: f32, snarl: &mut Snarl<NodeKind>) {
        ui.label(RichText::new("Thêm khối").strong());
        let has_trigger = snarl.nodes().any(|k| k.is_trigger());
        if let Some(k) = add_menu(ui, &self.p, !has_trigger) {
            snarl.insert_node(pos, k);
        }
    }

    fn has_dropped_wire_menu(&mut self, _src: AnyPins, _snarl: &mut Snarl<NodeKind>) -> bool {
        true
    }

    fn show_dropped_wire_menu(&mut self, pos: Pos2, ui: &mut egui::Ui, _scale: f32, src: AnyPins, snarl: &mut Snarl<NodeKind>) {
        ui.label(RichText::new("Nối tới khối mới").strong());
        if let Some(k) = add_menu(ui, &self.p, false) {
            let id = snarl.insert_node(pos, k);
            match src {
                AnyPins::Out(outs) => {
                    for o in outs {
                        snarl.connect(*o, InPinId { node: id, input: 0 });
                    }
                }
                AnyPins::In(ins) => {
                    for i in ins {
                        snarl.connect(OutPinId { node: id, output: 0 }, *i);
                    }
                }
            }
        }
    }

    fn has_node_menu(&mut self, _node: &NodeKind) -> bool {
        true
    }

    fn show_node_menu(
        &mut self,
        node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut egui::Ui,
        _scale: f32,
        snarl: &mut Snarl<NodeKind>,
    ) {
        if ui.button(format!("{}  Nhân bản", ic::COPY)).clicked() {
            let k = snarl[node].clone();
            let pos = snarl.get_node_info(node).map(|n| n.pos).unwrap_or_default() + Vec2::new(30.0, 40.0);
            if !k.is_trigger() {
                snarl.insert_node(pos, k);
            }
            ui.close_menu();
        }
        if ui
            .button(RichText::new(format!("{}  Xóa khối", ic::TRASH)).color(self.p.danger))
            .clicked()
        {
            snarl.remove_node(node);
            ui.close_menu();
        }
    }
}

fn snarl_style(p: &Palette) -> SnarlStyle {
    let mut s = SnarlStyle::new();
    s.wire_style = Some(WireStyle::Bezier5);
    s.wire_width = Some(2.2);
    s.pin_size = Some(10.0);
    s.collapsible = Some(false);
    s.bg_frame = Some(egui::Frame::new().fill(p.subtle));
    s.bg_pattern = Some(BackgroundPattern::new());
    s.bg_pattern_stroke = Some(Stroke::new(0.6_f32, p.border));
    s.node_frame = Some(
        egui::Frame::new()
            .fill(p.panel)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(10, 6))
            .shadow(egui::epaint::Shadow {
                offset: [0, 2],
                blur: 10,
                spread: 0,
                color: Color32::from_black_alpha(28),
            }),
    );
    s.header_frame = Some(
        egui::Frame::new()
            .fill(p.panel)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(10, 6)),
    );
    s.select_stoke = Some(Stroke::new(1.5_f32, p.accent));
    s.select_fill = Some(Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 24));
    s.min_scale = Some(0.4);
    s.max_scale = Some(1.6);
    s
}

// ------------------------------------------------------------------ biểu mẫu thông số

fn text_field(ui: &mut egui::Ui, label: &str, v: &mut String, hint: &str, multiline: bool) -> bool {
    ui.label(theme::muted(ui, label));
    let r = if multiline {
        ui.add(
            egui::TextEdit::multiline(v)
                .hint_text(hint)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        )
    } else {
        ui.add(egui::TextEdit::singleline(v).hint_text(hint).desired_width(f32::INFINITY))
    };
    ui.add_space(4.0);
    r.changed()
}

fn path_field(ui: &mut egui::Ui, label: &str, v: &mut String, folder: bool, filters: &[&str]) -> bool {
    ui.label(theme::muted(ui, label));
    let mut changed = false;
    ui.horizontal(|ui| {
        changed |= ui
            .add(
                egui::TextEdit::singleline(v)
                    .hint_text(if folder { "Chọn thư mục…" } else { "Chọn tệp…" })
                    .desired_width(ui.available_width() - 40.0),
            )
            .changed();
        if theme::icon_button(ui, if folder { ic::FOLDER_OPEN } else { ic::FILE }, "Chọn", true).clicked() {
            let d = rfd::FileDialog::new();
            let r = if folder {
                d.pick_folder()
            } else {
                d.add_filter("Tệp", filters).pick_file()
            };
            if let Some(p) = r {
                *v = p.display().to_string();
                changed = true;
            }
        }
    });
    ui.add_space(4.0);
    changed
}

fn check(ui: &mut egui::Ui, label: &str, v: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        changed = crate::word_tab::toggle(ui, v).changed();
        ui.label(label);
    });
    ui.add_space(2.0);
    changed
}

fn num<T: egui::emath::Numeric>(ui: &mut egui::Ui, label: &str, v: &mut T, range: std::ops::RangeInclusive<T>, suffix: &str) -> bool {
    let mut c = false;
    ui.horizontal(|ui| {
        ui.label(theme::muted(ui, label));
        c = ui.add(egui::DragValue::new(v).range(range).suffix(suffix)).changed();
    });
    ui.add_space(2.0);
    c
}

const VARS_HINT: &str = "Biến: {ten} {ngay} {nam} {thang} {so_ky_hieu} {ngay_van_ban} {co_quan} {loai} {trich_yeu} {tom_tat}";

fn edit_kind(ui: &mut egui::Ui, k: &mut NodeKind) -> bool {
    let mut c = false;
    match k {
        NodeKind::Manual => {
            ui.label(theme::muted(
                ui,
                "Bấm Chạy để chọn tệp, hoặc kéo-thả tệp vào cửa sổ khi đang mở workflow này.",
            ));
        }
        NodeKind::WatchFolder {
            folder,
            patterns,
            recursive,
            process_existing,
        } => {
            c |= path_field(ui, "Thư mục theo dõi", folder, true, &[]);
            c |= text_field(ui, "Loại tệp", patterns, "*.pdf;*.docx", false);
            c |= check(ui, "Gồm thư mục con", recursive);
            c |= check(ui, "Xử lý cả tệp có sẵn khi bật", process_existing);
            ui.label(theme::muted(ui, "Tệp mới được xử lý khi đã ghi xong (kiểm tra mỗi 3 giây)."));
        }
        NodeKind::Schedule {
            kind,
            every_minutes,
            at,
            weekdays_only,
        } => {
            c |= theme::segmented(ui, kind, &[(ScheduleKind::Daily, "Hằng ngày"), (ScheduleKind::Interval, "Lặp lại")]);
            ui.add_space(6.0);
            if *kind == ScheduleKind::Daily {
                c |= text_field(ui, "Giờ chạy (HH:MM)", at, "17:00", false);
                c |= check(ui, "Chỉ ngày làm việc (thứ 2–6)", weekdays_only);
            } else {
                c |= num(ui, "Mỗi", every_minutes, 1..=10080, " phút");
            }
        }
        NodeKind::ListFolder {
            folder,
            patterns,
            recursive,
        } => {
            c |= path_field(ui, "Thư mục", folder, true, &[]);
            c |= text_field(ui, "Loại tệp", patterns, "*.pdf", false);
            c |= check(ui, "Gồm thư mục con", recursive);
        }
        NodeKind::Condition { field, key, op, value } => {
            ui.label(theme::muted(ui, "Kiểm tra"));
            egui::ComboBox::from_id_salt("cond_field")
                .width(ui.available_width())
                .selected_text(match field {
                    CondField::Ext => "Đuôi tệp",
                    CondField::Name => "Tên tệp",
                    CondField::Text => "Nội dung văn bản",
                    CondField::Field => "Trường đã trích",
                    CondField::Pages => "Số trang PDF",
                })
                .show_ui(ui, |ui| {
                    for (v, l) in [
                        (CondField::Ext, "Đuôi tệp"),
                        (CondField::Name, "Tên tệp"),
                        (CondField::Text, "Nội dung văn bản"),
                        (CondField::Field, "Trường đã trích"),
                        (CondField::Pages, "Số trang PDF"),
                    ] {
                        c |= ui.selectable_value(field, v, l).changed();
                    }
                });
            ui.add_space(4.0);
            if *field == CondField::Field {
                c |= text_field(ui, "Tên trường", key, "loai, so_ky_hieu, co_quan…", false);
            }
            egui::ComboBox::from_id_salt("cond_op")
                .width(ui.available_width())
                .selected_text(match op {
                    CondOp::Equals => "bằng",
                    CondOp::Contains => "chứa (nhiều giá trị cách bởi |)",
                    CondOp::StartsWith => "bắt đầu bằng",
                    CondOp::Regex => "khớp biểu thức (regex)",
                    CondOp::Greater => "lớn hơn",
                    CondOp::Less => "nhỏ hơn",
                    CondOp::NotEmpty => "có giá trị",
                })
                .show_ui(ui, |ui| {
                    for (v, l) in [
                        (CondOp::Equals, "bằng"),
                        (CondOp::Contains, "chứa (nhiều giá trị cách bởi |)"),
                        (CondOp::StartsWith, "bắt đầu bằng"),
                        (CondOp::Regex, "khớp biểu thức (regex)"),
                        (CondOp::Greater, "lớn hơn"),
                        (CondOp::Less, "nhỏ hơn"),
                        (CondOp::NotEmpty, "có giá trị"),
                    ] {
                        c |= ui.selectable_value(op, v, l).changed();
                    }
                });
            ui.add_space(4.0);
            if *op != CondOp::NotEmpty {
                c |= text_field(ui, "Giá trị", value, "pdf", false);
            }
            ui.label(theme::muted(ui, "Cổng xanh: đúng · cổng đỏ: sai"));
        }
        NodeKind::FormatNd30 { prompt, spec_file } => {
            c |= text_field(ui, "Yêu cầu thêm (tùy chọn)", prompt, "VD: cỡ chữ 14, lề trái 30mm", true);
            c |= path_field(ui, "Tệp thông số (tùy chọn)", spec_file, false, &["json"]);
        }
        NodeKind::Ocr { output, lang } => {
            c |= theme::segmented(ui, output, &[(OcrOut::Pdf, "PDF tìm kiếm được"), (OcrOut::Docx, "Word")]);
            ui.add_space(6.0);
            c |= text_field(ui, "Ngôn ngữ", lang, "vie+eng", false);
        }
        NodeKind::MergePdf { name } => {
            c |= text_field(ui, "Tên tệp gộp", name, "ho_so_{ngay}", false);
            ui.label(theme::muted(ui, "Gộp toàn bộ tệp đến khối này thành một PDF."));
        }
        NodeKind::SplitPdf { every } => {
            c |= num(ui, "Mỗi phần", every, 1..=1000, " trang");
        }
        NodeKind::Watermark { text, opacity } => {
            c |= text_field(ui, "Nội dung", text, "BẢN SAO", false);
            ui.label(theme::muted(ui, "Độ đậm"));
            c |= ui.add(egui::Slider::new(opacity, 0.05..=1.0).show_value(false)).changed();
        }
        NodeKind::PageNumbers { format, skip_first } => {
            c |= text_field(ui, "Mẫu", format, "{n} hoặc Trang {n}/{total}", false);
            c |= check(ui, "Không đánh trang đầu (NĐ30)", skip_first);
        }
        NodeKind::StampImage { image, width_mm, pages } => {
            c |= path_field(ui, "Ảnh con dấu / chữ ký (PNG)", image, false, &["png", "jpg", "jpeg"]);
            c |= num(ui, "Rộng", width_mm, 5.0..=200.0, " mm");
            c |= text_field(ui, "Trang", pages, "last, 1, 1-3, all", false);
        }
        NodeKind::DigitalSign {
            pfx,
            password,
            thumbprint,
            reason,
            visible,
        } => {
            c |= path_field(ui, "Tệp chứng thư (.pfx/.p12)", pfx, false, &["pfx", "p12"]);
            if !pfx.trim().is_empty() {
                ui.label(theme::muted(ui, "Mật khẩu"));
                c |= ui
                    .add(egui::TextEdit::singleline(password).password(true).desired_width(f32::INFINITY))
                    .changed();
                ui.add_space(4.0);
            } else {
                c |= text_field(
                    ui,
                    if cfg!(windows) {
                        "Hoặc thumbprint (USB token / kho Windows)"
                    } else {
                        "Hoặc tên chứng thư trong Keychain"
                    },
                    thumbprint,
                    "",
                    false,
                );
            }
            c |= text_field(ui, "Lý do ký", reason, "Phê duyệt văn bản", false);
            c |= check(ui, "Hiện ô chữ ký trên trang", visible);
        }
        NodeKind::Compress | NodeKind::ToDocx | NodeKind::ToPdf | NodeKind::ExtractText => {
            ui.label(theme::muted(
                ui,
                match k {
                    NodeKind::Compress => "Nén lại luồng dữ liệu và ảnh trong PDF.",
                    NodeKind::ToDocx => "Chuyển .doc/.rtf/.odt sang .docx (cần LibreOffice).",
                    NodeKind::ToPdf => "Xuất PDF từ Word (cần LibreOffice hoặc MS Word).",
                    _ => "Đọc toàn bộ chữ để dùng cho điều kiện hoặc AI.",
                },
            ));
        }
        NodeKind::Encrypt { password } => {
            ui.label(theme::muted(ui, "Mật khẩu mở tệp"));
            c |= ui
                .add(egui::TextEdit::singleline(password).password(true).desired_width(f32::INFINITY))
                .changed();
        }
        NodeKind::Redact { terms } => {
            c |= text_field(ui, "Cụm từ cần xóa (mỗi dòng một cụm)", terms, "Số CCCD\n0912 345 678", true);
        }
        NodeKind::ExtractInfo { use_ai, extra_fields } => {
            ui.label(theme::muted(ui, "Lấy: số ký hiệu, ngày, cơ quan, loại, trích yếu, người ký."));
            c |= check(ui, "Dùng AI để đọc chính xác hơn", use_ai);
            c |= text_field(ui, "Trường thêm (AI, cách bởi ;)", extra_fields, "hạn xử lý; số tiền", false);
        }
        NodeKind::AiClassify { categories, key } => {
            c |= text_field(ui, "Các nhóm (cách bởi ;)", categories, "Quyết định; Công văn; Khác", true);
            c |= text_field(ui, "Lưu kết quả vào biến", key, "nhom", false);
        }
        NodeKind::AiSummarize { max_words } => {
            c |= num(ui, "Tối đa", max_words, 10..=500, " từ");
            ui.label(theme::muted(ui, "Kết quả ở biến {tom_tat}."));
        }
        NodeKind::Rename { template } => {
            c |= text_field(ui, "Mẫu tên", template, "{ngay_van_ban}_{so_ky_hieu}", false);
            ui.label(theme::muted(ui, VARS_HINT));
        }
        NodeKind::SaveTo { folder, overwrite } => {
            c |= path_field(ui, "Thư mục lưu", folder, true, &[]);
            c |= check(ui, "Ghi đè tệp trùng tên", overwrite);
            ui.label(theme::muted(ui, "Có thể dùng biến, VD …/{nam}/{loai}"));
        }
        NodeKind::MoveSource { folder } => {
            c |= path_field(ui, "Chuyển tệp gốc vào", folder, true, &[]);
        }
        NodeKind::WriteLog { file, columns } => {
            c |= path_field(ui, "Tệp sổ (.csv mở bằng Excel)", file, false, &["csv"]);
            c |= text_field(ui, "Cột (Tên cột=mẫu; …)", columns, "Số={so_ky_hieu}; Trích yếu={trich_yeu}", true);
        }
        NodeKind::Notify { message } => {
            c |= text_field(ui, "Nội dung", message, "Đã xử lý {tep}", false);
        }
    }
    c
}

// ------------------------------------------------------------------ giao diện

pub fn ui(app: &mut App, ctx: &egui::Context) {
    let p = theme::palette(app.dark);
    list_panel(app, ctx, &p);
    inspector_panel(app, ctx, &p);
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg).inner_margin(Margin::same(16)))
        .show(ctx, |ui| {
            if app.flow.draft.is_none() {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(ic::FLOW_ARROW).size(44.0).color(p.accent));
                    ui.label(RichText::new("Tự động hóa văn bản").font(FontId::new(18.0, theme::semibold())));
                    ui.label(theme::muted(
                        ui,
                        "Chọn một mẫu bên trái, tạo mới, hoặc mô tả bằng lời để AI dựng giúp",
                    ));
                });
                ui.add_space(16.0);
                ai_bar(app, ui, &p);
                return;
            }
            toolbar(app, ui, &p);
            ui.add_space(8.0);
            ai_bar(app, ui, &p);
            if let Some((warn, used_ai)) = app.flow.review.clone() {
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(p.accent_soft)
                    .corner_radius(10)
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(ic::MAGIC_WAND).color(p.accent).size(16.0));
                            ui.label(
                                RichText::new(if used_ai {
                                    "AI đã dựng workflow — kiểm tra từng khối rồi bấm Lưu"
                                } else {
                                    "Đã dựng workflow theo mô tả — kiểm tra rồi bấm Lưu"
                                })
                                .color(p.text),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button(ic::X).clicked() {
                                    app.flow.review = None;
                                }
                            });
                        });
                        for w in warn {
                            ui.label(RichText::new(format!("{}  {w}", ic::WARNING)).color(p.warning).size(12.5));
                        }
                    });
            }
            if let Some(name) = app.flow.running.clone() {
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(p.panel)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(10)
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new(&name).strong());
                            ui.label(theme::muted(
                                ui,
                                app.flow.live.last().map(|s| s.as_str()).unwrap_or("Đang khởi động…"),
                            ));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::icon_button(ui, ic::STOP, "Dừng sau bước hiện tại", true).clicked() {
                                    if let Some(s) = &app.flow.sched {
                                        s.stop_current();
                                    }
                                }
                            });
                        });
                    });
            }
            ui.add_space(8.0);
            let style = snarl_style(&p);
            let mut viewer = Viewer { p };
            egui::Frame::new()
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(12)
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    let salt = format!("wf_snarl_{}", app.flow.view_gen);
                    app.flow.snarl.show(&mut viewer, &style, &salt, ui);
                    let sel = Snarl::<NodeKind>::get_selected_nodes(&salt, ui);
                    app.flow.selected = if sel.len() == 1 { sel.first().copied() } else { None };
                    if app.flow.snarl.nodes().count() == 0 {
                        let r = ui.max_rect();
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            "Chuột phải để thêm khối · kéo từ chấm tròn để nối",
                            FontId::proportional(14.0),
                            p.muted,
                        );
                    }
                });
        });
}

fn list_panel(app: &mut App, ctx: &egui::Context, p: &Palette) {
    egui::SidePanel::left("flow_list")
        .resizable(false)
        .exact_width(256.0)
        .frame(
            egui::Frame::new()
                .fill(p.bg)
                .inner_margin(Margin::same(16))
                .stroke(Stroke::new(1.0_f32, p.border)),
        )
        .show(ctx, |ui| {
            theme::page_title(ui, ic::FLOW_ARROW, "Tự động hóa", "Quy trình tự chạy");
            ui.add_space(12.0);
            if theme::primary_button(ui, ic::PLUS, "Workflow mới", true).clicked() {
                let mut wf = Workflow::new("Workflow mới");
                wf.add_node(NodeKind::Manual, (40.0, 80.0));
                open_wf(&mut app.flow, &wf);
            }
            ui.add_space(12.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let cur = app.flow.draft.as_ref().map(|d| d.id.clone());
                if !app.flow.list.is_empty() {
                    ui.label(RichText::new("CỦA BẠN").size(10.5).color(p.muted));
                    ui.add_space(4.0);
                }
                let mut open: Option<Workflow> = None;
                let mut toggle: Option<(String, bool)> = None;
                let running = app.flow.running.clone();
                for w in &app.flow.list {
                    let sel = cur.as_deref() == Some(&w.id);
                    let resp = egui::Frame::new()
                        .fill(if sel { p.accent_soft } else { p.panel })
                        .stroke(Stroke::new(1.0_f32, if sel { p.accent } else { p.border }))
                        .corner_radius(10)
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let col = if w.enabled { p.success } else { p.muted };
                                ui.label(RichText::new(trigger_icon(w)).size(18.0).color(col));
                                ui.vertical(|ui| {
                                    ui.set_max_width(150.0);
                                    ui.add(egui::Label::new(RichText::new(&w.name).font(FontId::new(13.5, theme::semibold()))).truncate());
                                    let sub = if running.as_deref() == Some(w.name.as_str()) {
                                        "đang chạy…".to_string()
                                    } else {
                                        scheduler::next_run_text(w)
                                    };
                                    ui.add(egui::Label::new(theme::muted(ui, &sub)).truncate());
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let manual = w.trigger().map(|t| matches!(t.kind, NodeKind::Manual)).unwrap_or(true);
                                    if !manual {
                                        let mut on = w.enabled;
                                        if crate::word_tab::toggle(ui, &mut on)
                                            .on_hover_text(if on {
                                                "Đang tự chạy — bấm để tắt"
                                            } else {
                                                "Bật chạy tự động"
                                            })
                                            .changed()
                                        {
                                            toggle = Some((w.id.clone(), on));
                                        }
                                    }
                                });
                            });
                        })
                        .response;
                    if resp
                        .interact(egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                        && !sel
                    {
                        open = Some(w.clone());
                    }
                    ui.add_space(6.0);
                }
                if let Some((id, on)) = toggle {
                    set_enabled(app, &id, on);
                }
                if let Some(w) = open {
                    if is_dirty(&app.flow) && app.flow.list.iter().any(|x| Some(&x.id) == app.flow.draft.as_ref().map(|d| &d.id)) {
                        save_current(app);
                    }
                    open_wf(&mut app.flow, &w);
                }
                ui.add_space(10.0);
                ui.label(RichText::new("MẪU CÓ SẴN").size(10.5).color(p.muted));
                ui.add_space(4.0);
                for pr in presets::all() {
                    let wf = (pr.build)();
                    let resp = egui::Frame::new()
                        .corner_radius(10)
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(trigger_icon(&wf)).size(16.0).color(p.accent));
                                ui.vertical(|ui| {
                                    ui.add(egui::Label::new(RichText::new(pr.title).size(13.0)).truncate());
                                    ui.add(egui::Label::new(theme::muted(ui, pr.summary)).truncate());
                                });
                            });
                        })
                        .response
                        .interact(egui::Sense::click())
                        .on_hover_text(pr.summary)
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.hovered() {
                        ui.painter()
                            .rect_stroke(resp.rect, 10.0, Stroke::new(1.0_f32, p.border), egui::StrokeKind::Inside);
                    }
                    if resp.clicked() {
                        open_wf(&mut app.flow, &wf);
                        if save_current(app) {
                            app.info(format!("✔ Đã thêm mẫu \"{}\" — chỉnh thư mục rồi bật", wf.name));
                        }
                    }
                }
            });
        });
}

fn toolbar(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    let dirty = is_dirty(&app.flow);
    ui.horizontal(|ui| {
        let Some(d) = app.flow.draft.as_mut() else { return };
        let pill_w = if dirty || d.enabled { 28.0 } else { 0.0 };
        ui.add(
            egui::TextEdit::singleline(&mut d.name)
                .font(FontId::new(18.0, theme::semibold()))
                .frame(false)
                .desired_width((ui.available_width() - 300.0 - pill_w).max(120.0)),
        )
        .on_hover_text("Đổi tên");
        if dirty {
            ui.label(RichText::new(ic::CIRCLE).size(11.0).color(p.warning))
                .on_hover_text("Chưa lưu");
        } else if d.enabled {
            ui.label(RichText::new(ic::LIGHTNING).size(16.0).color(p.success))
                .on_hover_text("Đang chạy nền");
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // xóa
            let in_list = app.flow.list.iter().any(|w| Some(&w.id) == app.flow.draft.as_ref().map(|d| &d.id));
            if app.flow.confirm_delete {
                if ui
                    .add(egui::Button::new(RichText::new("Xóa thật").color(Color32::WHITE)).fill(p.danger))
                    .clicked()
                {
                    if let Some(d) = app.flow.draft.take() {
                        d.delete();
                        app.flow.list.retain(|w| w.id != d.id);
                        reload_sched(&app.flow);
                        app.info(format!("Đã xóa \"{}\"", d.name));
                    }
                    app.flow.confirm_delete = false;
                    app.flow.snarl = Snarl::new();
                    return;
                }
                if ui.button("Hủy").clicked() {
                    app.flow.confirm_delete = false;
                }
            } else if theme::icon_button(ui, ic::TRASH, "Xóa workflow", true).clicked() {
                if in_list {
                    app.flow.confirm_delete = true;
                } else {
                    app.flow.draft = None;
                    app.flow.snarl = Snarl::new();
                    return;
                }
            }
            ui.menu_button(RichText::new(ic::DOTS_THREE_VERTICAL).size(17.0), |ui| {
                ui.set_min_width(190.0);
                if ui.button(format!("{}  Nhân bản", ic::COPY)).clicked() {
                    if let Some(mut w) = current(&app.flow) {
                        w.id = new_id();
                        w.name = format!("{} (bản sao)", w.name);
                        w.enabled = false;
                        open_wf(&mut app.flow, &w);
                    }
                    ui.close_menu();
                }
                if ui.button(format!("{}  Xuất tệp .json", ic::EXPORT)).clicked() {
                    if let Some(w) = current(&app.flow) {
                        if let Some(f) = rfd::FileDialog::new()
                            .set_file_name(format!("{}.json", w.name))
                            .add_filter("Workflow", &["json"])
                            .save_file()
                        {
                            let _ = std::fs::write(f, serde_json::to_string_pretty(&w).unwrap_or_default());
                        }
                    }
                    ui.close_menu();
                }
                if ui.button(format!("{}  Nhập tệp .json", ic::DOWNLOAD_SIMPLE)).clicked() {
                    if let Some(f) = rfd::FileDialog::new().add_filter("Workflow", &["json"]).pick_file() {
                        match std::fs::read_to_string(&f)
                            .ok()
                            .and_then(|s| serde_json::from_str::<Workflow>(&s).ok())
                        {
                            Some(mut w) => {
                                w.id = new_id();
                                w.enabled = false;
                                open_wf(&mut app.flow, &w);
                            }
                            None => app.error("Tệp không phải workflow hợp lệ"),
                        }
                    }
                    ui.close_menu();
                }
                if ui.button(format!("{}  Sắp xếp lại khối", ic::TREE_STRUCTURE)).clicked() {
                    if let Some(mut w) = current(&app.flow) {
                        ai_build::layout(&mut w);
                        let d = app.flow.draft.clone();
                        open_wf(&mut app.flow, &w);
                        app.flow.draft = d.map(|mut d| {
                            d.nodes = w.nodes.clone();
                            d
                        });
                    }
                    ui.close_menu();
                }
            });
            if theme::icon_button(ui, ic::FLOPPY_DISK, "Lưu (Ctrl+S)", dirty).clicked()
                || (dirty && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::S)))
            {
                save_current(app);
            }
            let add_resp = ui.menu_button(RichText::new(ic::PLUS).size(17.0), |ui| {
                let has_trigger = app.flow.snarl.nodes().any(|k| k.is_trigger());
                if let Some(k) = add_menu(ui, p, !has_trigger) {
                    // khối cuối chuỗi = khối chưa có dây ra, nằm thấp nhất
                    let last = app
                        .flow
                        .snarl
                        .nodes_pos_ids()
                        .filter(|(nid, _, _)| !app.flow.snarl.wires().any(|(o, _)| o.node == *nid))
                        .max_by(|a, b| (a.1.y, a.1.x).partial_cmp(&(b.1.y, b.1.x)).unwrap_or(std::cmp::Ordering::Equal))
                        .map(|(nid, pos, kind)| (nid, pos, kind.outputs()));
                    let pos = match last {
                        Some((_, pos, _)) if pos.x < 300.0 => pos + Vec2::new(290.0, 0.0),
                        Some((_, pos, _)) => Pos2::new(40.0, pos.y + 160.0),
                        None => Pos2::new(40.0, 40.0),
                    };
                    let id = app.flow.snarl.insert_node(pos, k.clone());
                    if let Some((l, _, outs)) = last {
                        if k.inputs() > 0 && outs > 0 {
                            app.flow
                                .snarl
                                .connect(OutPinId { node: l, output: 0 }, InPinId { node: id, input: 0 });
                        }
                    }
                }
            });
            add_resp.response.on_hover_text("Thêm khối (hoặc chuột phải trên khung)");
            if theme::primary_button(ui, ic::PLAY, "Chạy", true)
                .on_hover_text("Chạy ngay (chạy tay: chọn tệp; theo dõi thư mục: chạy với tệp đang có)")
                .clicked()
            {
                if let Some(w) = current(&app.flow) {
                    run_wf(app, w, None);
                }
            }
        });
    });
}

fn ai_bar(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    egui::Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(12)
        .inner_margin(Margin { left: 12, right: 8, top: 6, bottom: 6 })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(ic::MAGIC_WAND).size(17.0).color(p.accent));
                let r = ui.add(
                    egui::TextEdit::singleline(&mut app.flow.prompt)
                        .frame(false)
                        .hint_text("Mô tả quy trình, VD: khi có file mới trong thư mục Scan thì OCR, trích số ký hiệu, đổi tên rồi lưu vào thư mục Văn bản đến")
                        .desired_width(ui.available_width() - 140.0),
                );
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let busy = app.flow.building;
                if busy {
                    ui.spinner();
                }
                let go = theme::primary_button(ui, ic::SPARKLE, "Dựng", !busy && !app.flow.prompt.trim().is_empty()).on_hover_text(if app.ai_cfg.enabled {
                    "AI dựng workflow (dự phòng bằng bộ luật)"
                } else {
                    "Dựng bằng bộ luật (bật AI để hiểu câu tự do hơn)"
                });
                if (go.clicked() || enter) && !busy && !app.flow.prompt.trim().is_empty() {
                    start_build(app, app.flow.prompt.clone());
                }
            });
        });
}

pub fn start_build(app: &mut App, prompt: String) {
    app.flow.building = true;
    let ai = app.ai_ready();
    app.jobs.spawn("Đang dựng workflow…", move |tx| {
        let r = ai_build::build(ai.as_ref(), &prompt).map_err(|e| format!("{e:#}"));
        tx.send(Msg::WfBuilt(r))?;
        Ok(())
    });
}

fn inspector_panel(app: &mut App, ctx: &egui::Context, p: &Palette) {
    if app.flow.draft.is_none() {
        return;
    }
    egui::SidePanel::right("flow_inspect")
        .resizable(false)
        .exact_width(296.0)
        .frame(
            egui::Frame::new()
                .fill(p.bg)
                .inner_margin(Margin::same(16))
                .stroke(Stroke::new(1.0_f32, p.border)),
        )
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                if let Some(nid) = app.flow.selected.filter(|n| app.flow.snarl.get_node(*n).is_some()) {
                    let k = &mut app.flow.snarl[nid];
                    let col = group_color(p, k.group());
                    theme::card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(kind_icon(k)).size(20.0).color(col));
                            ui.vertical(|ui| {
                                ui.label(RichText::new(k.label()).font(FontId::new(15.0, theme::semibold())));
                                ui.label(theme::muted(ui, k.group()));
                            });
                        });
                        if let Some(r) = k.risk() {
                            ui.add_space(4.0);
                            ui.label(RichText::new(format!("{}  {r}", ic::WARNING)).color(p.warning).size(12.5));
                        }
                        ui.separator();
                        ui.push_id(nid.0, |ui| edit_kind(ui, k));
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if theme::button(ui, ic::TRASH, "Xóa khối", true).clicked() {
                            app.flow.snarl.remove_node(nid);
                            app.flow.selected = None;
                        }
                    });
                    return;
                }
                workflow_card(app, ui, p);
                ui.add_space(10.0);
                history_card(app, ui, p);
            });
        });
}

fn workflow_card(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    let wf = current(&app.flow);
    theme::card(ui, |ui| {
        theme::section(ui, ic::INFO, "Workflow");
        if let Some(d) = app.flow.draft.as_mut() {
            ui.add(
                egui::TextEdit::multiline(&mut d.description)
                    .hint_text("Mô tả ngắn…")
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
        }
        ui.add_space(6.0);
        let Some(wf) = wf else { return };
        let errs = wf.validate();
        if errs.is_empty() {
            ui.label(RichText::new(format!("{}  Sẵn sàng · {} khối", ic::CHECK_CIRCLE, wf.nodes.len())).color(p.success));
        } else {
            for e in &errs {
                ui.label(RichText::new(format!("{}  {e}", ic::WARNING_CIRCLE)).color(p.danger).size(12.5));
            }
        }
        let next = scheduler::next_run_text(&wf);
        if !next.is_empty() {
            ui.label(theme::muted(ui, &format!("Kích hoạt: {next}")));
        }
        let manual = wf.trigger().map(|t| matches!(t.kind, NodeKind::Manual)).unwrap_or(true);
        let in_list = app.flow.list.iter().any(|w| w.id == wf.id);
        if !manual {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let mut on = app.flow.draft.as_ref().map(|d| d.enabled).unwrap_or(false);
                let resp = crate::word_tab::toggle(ui, &mut on);
                ui.label(if on { "Đang chạy nền" } else { "Chạy tự động" });
                if resp.changed() {
                    if (!in_list || is_dirty(&app.flow)) && !save_current(app) {
                        return;
                    }
                    set_enabled(app, &wf.id, on);
                }
            });
        }
        let risks: Vec<&str> = wf.nodes.iter().filter_map(|n| n.kind.risk()).collect();
        if !risks.is_empty() {
            ui.add_space(6.0);
            for r in risks {
                ui.label(RichText::new(format!("{}  {r}", ic::WARNING)).color(p.warning).size(12.0));
            }
        }
    });
}

fn history_card(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    let id = app.flow.draft.as_ref().map(|d| d.id.clone()).unwrap_or_default();
    theme::card(ui, |ui| {
        theme::section(ui, ic::CLOCK_COUNTER_CLOCKWISE, "Lần chạy gần đây");
        let runs: Vec<(usize, RunRecord)> = app
            .flow
            .history
            .iter()
            .cloned()
            .enumerate()
            .filter(|(_, r)| r.workflow_id == id)
            .take(10)
            .collect();
        if runs.is_empty() {
            ui.label(theme::muted(ui, "Chưa chạy lần nào"));
        }
        if app.flow.running.is_some() && !app.flow.live.is_empty() {
            egui::Frame::new().fill(p.subtle).corner_radius(8).inner_margin(8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for l in app.flow.live.iter().rev().take(6).rev() {
                    ui.label(RichText::new(l).size(11.5).color(p.muted));
                }
            });
        }
        for (i, r) in runs {
            let open = app.flow.expanded_run == Some(i);
            let resp = ui
                .horizontal(|ui| {
                    let (icon, col) = if r.ok {
                        (ic::CHECK_CIRCLE, p.success)
                    } else {
                        (ic::X_CIRCLE, p.danger)
                    };
                    ui.label(RichText::new(icon).color(col));
                    ui.label(RichText::new(&r.started).size(12.5));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(theme::muted(ui, &format!("{} vào · {} ra", r.inputs.len(), r.outputs.len())));
                    });
                })
                .response
                .interact(egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                app.flow.expanded_run = if open { None } else { Some(i) };
            }
            if open {
                egui::Frame::new().fill(p.subtle).corner_radius(8).inner_margin(8).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for o in &r.outputs {
                        let name = std::path::Path::new(o)
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_default();
                        ui.horizontal(|ui| {
                            if ui.link(format!("{}  {name}", ic::FILE)).on_hover_text(o).clicked() {
                                let _ = open::that(o);
                            }
                            if ui.small_button(ic::FOLDER_OPEN).on_hover_text("Mở thư mục").clicked() {
                                if let Some(d) = std::path::Path::new(o).parent() {
                                    let _ = open::that(d);
                                }
                            }
                        });
                    }
                    for e in &r.errors {
                        ui.label(RichText::new(e).color(p.danger).size(12.0));
                    }
                    for l in &r.log {
                        ui.label(RichText::new(l).color(p.muted).size(11.5));
                    }
                });
            }
        }
    });
}
