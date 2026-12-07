//! Soạn thảo văn bản (kiểu Word): trang giấy, định dạng chữ/đoạn, bảng, ảnh, AI viết & định dạng.

use crate::app::App;
use crate::jobs::Msg;
use crate::office_common::{self as oc, OfficeMsg, TexCache};
use crate::theme::{self, ic};
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::{Color32, FontId, Key, RichText, Stroke, Vec2};
use fuai_core::office::ai as oai;
use fuai_core::office::doc::*;
use std::path::PathBuf;

const PX_CM: f32 = 37.8;
const PT_PX: f32 = 96.0 / 72.0;

pub struct DocState {
    pub doc: Document,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub focus: Option<usize>,
    /// vùng chọn trong đoạn đang gõ (ký tự)
    pub sel: (usize, usize),
    want_focus: Option<(usize, usize, usize)>,
    pending_focus: Option<(usize, usize, usize)>,
    /// đoạn đang gõ dở bằng bộ gõ (IME): (khối, vị trí bắt đầu, số ký tự)
    ime: Option<(usize, usize, usize)>,
    pub zoom: f32,
    pub fit: bool,
    undo: Vec<Document>,
    redo: Vec<Document>,
    typed_since_snap: bool,
    pub show_ai: bool,
    pub ai_text: String,
    pub busy: bool,
    pub note: String,
    tex: TexCache,
    pub cell: Option<(usize, usize, usize)>,
    pub show_find: bool,
    pub find: String,
    pub replace: String,
}

impl Default for DocState {
    fn default() -> Self {
        DocState {
            doc: Document::default(),
            path: None,
            dirty: false,
            focus: Some(0),
            sel: (0, 0),
            want_focus: Some((0, 0, 0)),
            pending_focus: None,
            ime: None,
            zoom: 1.0,
            fit: true,
            undo: vec![],
            redo: vec![],
            typed_since_snap: false,
            show_ai: true,
            ai_text: String::new(),
            busy: false,
            note: String::new(),
            tex: TexCache::default(),
            cell: None,
            show_find: false,
            find: String::new(),
            replace: String::new(),
        }
    }
}

impl DocState {
    fn snap(&mut self) {
        self.undo.push(self.doc.clone());
        if self.undo.len() > 80 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
        self.typed_since_snap = false;
    }
    fn undo(&mut self) {
        if let Some(d) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.doc, d));
            self.clamp_focus();
        }
    }
    fn redo(&mut self) {
        if let Some(d) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.doc, d));
            self.clamp_focus();
        }
    }
    fn clamp_focus(&mut self) {
        if let Some(f) = self.focus {
            if f >= self.doc.blocks.len() {
                self.focus = Some(self.doc.blocks.len().saturating_sub(1));
            }
        }
        self.sel = (0, 0);
    }
    fn para_mut(&mut self) -> Option<&mut Para> {
        match self.focus.and_then(|i| self.doc.blocks.get_mut(i)) {
            Some(Block::Para(p)) => Some(p),
            _ => None,
        }
    }
    fn focused_para(&self) -> Option<&Para> {
        match self.focus.and_then(|i| self.doc.blocks.get(i)) {
            Some(Block::Para(p)) => Some(p),
            _ => None,
        }
    }
    /// Định dạng ký tự cho vùng chọn (hoặc cả đoạn nếu chưa chọn).
    fn apply_run(&mut self, f: impl Fn(&mut RunFmt)) {
        let (a, b) = self.sel;
        let Some(i) = self.focus else { return };
        self.snap();
        if let Some(Block::Para(p)) = self.doc.blocks.get_mut(i) {
            if a < b {
                p.apply(a, b, f);
            } else {
                p.apply_all(f);
            }
        }
        self.want_focus = Some((i, a, b));
    }
    fn current_fmt(&self) -> RunFmt {
        let Some(p) = self.focused_para() else { return RunFmt::default() };
        let (a, b) = self.sel;
        let i = if a < b { a } else { a.saturating_sub(1) };
        p.fmts.get(i).copied().unwrap_or_default()
    }
    fn insert_after_focus(&mut self, blocks: Vec<Block>) -> usize {
        let at = self
            .focus
            .map(|i| i + 1)
            .unwrap_or(self.doc.blocks.len())
            .min(self.doc.blocks.len());
        // đoạn trống đang đứng → thay luôn
        let replace_empty =
            matches!(self.focus.and_then(|i| self.doc.blocks.get(i)), Some(Block::Para(p)) if p.text.is_empty()) && !blocks.is_empty();
        let at = if replace_empty {
            let i = self.focus.unwrap();
            self.doc.blocks.remove(i);
            i
        } else {
            at
        };
        let n = blocks.len();
        for (k, b) in blocks.into_iter().enumerate() {
            self.doc.blocks.insert(at + k, b);
        }
        at + n.saturating_sub(1)
    }
}

// ------------------------------------------------------------------ tệp

pub fn open_path(app: &mut App, p: PathBuf) {
    match Document::open(&p) {
        Ok(d) => {
            app.doc = DocState {
                doc: d,
                path: Some(p.clone()),
                ..Default::default()
            };
            app.tab = crate::app::Tab::Doc;
            app.info(format!(
                "✔ Đã mở {}",
                p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
            ));
        }
        Err(e) => app.error(format!("Không mở được: {e:#}")),
    }
}

fn open_dialog(app: &mut App) {
    if let Some(p) = rfd::FileDialog::new()
        .add_filter("Văn bản", &["docx", "doc", "odt", "rtf", "txt"])
        .pick_file()
    {
        open_path(app, p);
    }
}

fn save(app: &mut App, as_new: bool) {
    let path = match (&app.doc.path, as_new) {
        (Some(p), false) if p.extension().map(|e| e == "docx").unwrap_or(false) => p.clone(),
        _ => {
            let name = oc::file_name(&app.doc.path, "Văn bản mới.docx");
            let stem = name.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or(name);
            let Some(p) = rfd::FileDialog::new()
                .set_file_name(format!("{stem}.docx"))
                .add_filter("Word (.docx)", &["docx"])
                .add_filter("PDF", &["pdf"])
                .add_filter("Văn bản thuần (.txt)", &["txt"])
                .save_file()
            else {
                return;
            };
            p
        }
    };
    match app.doc.doc.save(&path) {
        Ok(()) => {
            let is_docx = path.extension().map(|e| e == "docx").unwrap_or(false);
            if is_docx {
                app.doc.path = Some(path.clone());
                app.doc.dirty = false;
            }
            app.info(format!("✔ Đã lưu {}", path.display()));
        }
        Err(e) => app.error(format!("Không lưu được: {e:#}")),
    }
}

/// Định dạng NĐ30 bằng bộ máy có sẵn rồi nạp lại.
fn nd30(app: &mut App) {
    let doc = app.doc.doc.clone();
    let spec = app.spec.clone();
    app.doc.busy = true;
    app.jobs.spawn("Đang định dạng theo NĐ30…", move |tx| {
        let dir = std::env::temp_dir();
        let a = dir.join(format!("fuai-nd30-in-{}.docx", std::process::id()));
        let b = dir.join(format!("fuai-nd30-out-{}.docx", std::process::id()));
        doc.save(&a)?;
        let (rep, issues) = fuai_core::nd30::format_file(&a, &b, &spec)?;
        let d = Document::open(&b)?;
        let errs = issues.iter().filter(|i| i.severity == fuai_core::nd30::Severity::Loi).count();
        tx.send(Msg::Office(OfficeMsg::DocReplaced {
            doc: d,
            note: format!(
                "Đã áp thể thức NĐ30 cho {} đoạn{}",
                rep.paragraphs.len(),
                if errs > 0 {
                    format!(", còn {errs} lỗi cần xem")
                } else {
                    String::new()
                }
            ),
        }))?;
        Ok(())
    });
}

pub fn on_msg(app: &mut App, m: OfficeMsg) {
    let st = &mut app.doc;
    st.busy = false;
    match m {
        OfficeMsg::DocInsert { at, paras } => {
            st.snap();
            let n = paras.len();
            st.focus = Some(at.saturating_sub(1).min(st.doc.blocks.len().saturating_sub(1)));
            let last = st.insert_after_focus(paras.into_iter().map(Block::Para).collect());
            st.focus = Some(last);
            st.note = format!("✔ AI đã viết {n} đoạn");
        }
        OfficeMsg::DocFormat {
            ops,
            understood,
            sel,
            used_ai,
        } => {
            st.snap();
            let n = oai::apply_ops(&mut st.doc, &ops, &sel);
            st.note = format!("✔ {} ({n} đoạn){}", understood.join("; "), if used_ai { " · AI" } else { "" });
        }
        OfficeMsg::DocRewrite { block, text } => {
            if let Some(Block::Para(p)) = st.doc.blocks.get(block).cloned() {
                st.snap();
                let f = p.fmts.first().copied().unwrap_or_default();
                if let Some(Block::Para(q)) = st.doc.blocks.get_mut(block) {
                    q.set_text(&text, f);
                }
                st.note = "✔ Đã viết lại đoạn".into();
            }
        }
        OfficeMsg::DocReplaced { doc, note } => {
            st.snap();
            st.doc = doc;
            st.clamp_focus();
            st.note = format!("✔ {note}");
        }
        OfficeMsg::Error(e) => st.note = format!("⚠ {e}"),
        _ => {}
    }
}

// ------------------------------------------------------------------ vẽ đoạn văn

fn para_job(p: &Para, text: &str, doc: &Document, zoom: f32, wrap: f32) -> LayoutJob {
    let (base_size, style_bold) = p.style.base(doc.size);
    let mut job = LayoutJob {
        wrap: egui::text::TextWrapping {
            max_width: wrap,
            ..Default::default()
        },
        ..Default::default()
    };
    job.halign = match p.align {
        Align::Center => egui::Align::Center,
        Align::Right => egui::Align::RIGHT,
        _ => egui::Align::LEFT,
    };
    // egui giãn đều cả khoảng cách giữa các chữ cái nên không đẹp — hiển thị căn trái, khi lưu vẫn căn đều
    job.justify = false;
    let chars: Vec<char> = text.chars().collect();
    let fmt_at = |i: usize| p.fmts.get(i).or(p.fmts.last()).copied().unwrap_or_default();
    let mut i = 0;
    let mut first = true;
    let make = |f: RunFmt| -> TextFormat {
        let size = f.size.unwrap_or(base_size) * PT_PX * zoom * if f.superscript || f.subscript { 0.65 } else { 1.0 };
        let font = f
            .font
            .map(|k| FONTS[(k as usize).min(FONTS.len() - 1)].to_string())
            .unwrap_or_else(|| doc.font.clone());
        let (family, fake_italic) = oc::doc_family(&font, f.bold || style_bold, f.italic);
        let color = f.color.map(oc::c32).unwrap_or(Color32::from_rgb(20, 20, 20));
        TextFormat {
            font_id: FontId::new(size, family),
            color,
            italics: fake_italic,
            underline: if f.underline {
                Stroke::new(1.0_f32 * zoom, color)
            } else {
                Stroke::NONE
            },
            strikethrough: if f.strike {
                Stroke::new(1.0_f32 * zoom, color)
            } else {
                Stroke::NONE
            },
            background: f.highlight.map(oc::c32).unwrap_or(Color32::TRANSPARENT),
            line_height: Some(f.size.unwrap_or(base_size) * PT_PX * zoom * 1.17 * p.line_spacing.max(0.8)),
            valign: if f.superscript {
                egui::Align::TOP
            } else if f.subscript {
                egui::Align::BOTTOM
            } else {
                egui::Align::BOTTOM
            },
            ..Default::default()
        }
    };
    if chars.is_empty() {
        let mut tf = make(fmt_at(0));
        tf.color = Color32::TRANSPARENT;
        job.append("", 0.0, tf);
        return job;
    }
    while i < chars.len() {
        let f = fmt_at(i);
        let mut j = i + 1;
        while j < chars.len() && fmt_at(j) == f {
            j += 1;
        }
        let s: String = chars[i..j].iter().collect();
        let lead = if first && p.list == ListKind::None && p.first_line_cm > 0.0 {
            p.first_line_cm * PX_CM * zoom
        } else {
            0.0
        };
        job.append(&s, lead, make(f));
        first = false;
        i = j;
    }
    job
}

fn number_of(blocks: &[Block], i: usize) -> usize {
    let mut n = 0;
    let mut k = i as isize;
    while k >= 0 {
        match &blocks[k as usize] {
            Block::Para(p) if p.list == ListKind::Number => n += 1,
            _ => break,
        }
        k -= 1;
    }
    n
}

// ------------------------------------------------------------------ giao diện

pub fn ui(app: &mut App, ctx: &egui::Context) {
    let p = theme::palette(app.dark);
    shortcuts(app, ctx);
    if let Some(pf) = app.doc.pending_focus {
        if !ctx.input(|i| i.pointer.any_click() || i.pointer.any_down()) {
            app.doc.pending_focus = None;
            if ctx.memory(|m| m.focused().is_none()) {
                app.doc.want_focus = Some(pf);
            }
        }
    }
    if app.doc.show_ai {
        ai_panel(app, ctx, &p);
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::same(12)))
        .show(ctx, |ui| {
            let focus_before = app.doc.focus;
            let tb = ui.scope(|ui| toolbar(app, ui)).response;
            // bấm nút trên thanh công cụ → trả con trỏ về đoạn đang soạn
            if tb.contains_pointer()
                && ui.input(|i| i.pointer.primary_released())
                && app.doc.want_focus.is_none()
                && app.doc.focus == focus_before
            {
                if let Some(f) = app.doc.focus.filter(|f| matches!(app.doc.doc.blocks.get(*f), Some(Block::Para(_)))) {
                    if !ui.memory(|m| m.any_popup_open()) {
                        // khung hình sau mới trả focus (TextEdit tự nhả focus khi bấm chỗ khác trong khung này)
                        app.doc.pending_focus = Some((f, app.doc.sel.0, app.doc.sel.1));
                    }
                }
            }
            if app.doc.show_find {
                ui.add_space(4.0);
                find_bar(app, ui);
            }
            ui.add_space(8.0);
            page(app, ui);
        });
}

fn shortcuts(app: &mut App, ctx: &egui::Context) {
    let (save_k, b, i, u, z, y, f) = ctx.input(|i| {
        let c = i.modifiers.command;
        (
            c && i.key_pressed(Key::S),
            c && i.key_pressed(Key::B),
            c && i.key_pressed(Key::I),
            c && i.key_pressed(Key::U),
            c && !i.modifiers.shift && i.key_pressed(Key::Z) && false,
            c && i.key_pressed(Key::Y),
            c && i.key_pressed(Key::F),
        )
    });
    if save_k {
        save(app, false);
    }
    let cur = app.doc.current_fmt();
    if b {
        app.doc.apply_run(|r| r.bold = !cur.bold);
    }
    if i {
        app.doc.apply_run(|r| r.italic = !cur.italic);
    }
    if u {
        app.doc.apply_run(|r| r.underline = !cur.underline);
    }
    if z {
        app.doc.undo();
    }
    if y {
        app.doc.redo();
    }
    if f {
        app.doc.show_find = !app.doc.show_find;
    }
}

fn toolbar(app: &mut App, ui: &mut egui::Ui) {
    let cur = app.doc.current_fmt();
    let para = app.doc.focused_para().cloned().unwrap_or_default();
    oc::toolbar_frame(ui, |ui| {
        if oc::tool_btn(ui, ic::FILE_PLUS, "Văn bản mới", true) {
            app.doc = DocState::default();
        }
        if oc::tool_btn(ui, ic::FOLDER_OPEN, "Mở (.docx, .doc, .odt, .txt)", true) {
            open_dialog(app);
        }
        if oc::tool_btn(ui, ic::FLOPPY_DISK, "Lưu (Ctrl+S)", true) {
            save(app, false);
        }
        ui.menu_button(RichText::new(ic::EXPORT).size(17.0), |ui| {
            if ui.button(format!("{}  Lưu thành .docx khác…", ic::FILE_DOC)).clicked() {
                save(app, true);
                ui.close_menu();
            }
            if ui.button(format!("{}  Xuất PDF…", ic::FILE_PDF)).clicked() {
                let name = oc::file_name(&app.doc.path, "Văn bản.docx");
                if let Some(p) = rfd::FileDialog::new()
                    .set_file_name(name.replace(".docx", ".pdf"))
                    .add_filter("PDF", &["pdf"])
                    .save_file()
                {
                    match app.doc.doc.save(&p) {
                        Ok(()) => app.info(format!("✔ Đã xuất {}", p.display())),
                        Err(e) => app.error(format!("{e:#}")),
                    }
                }
                ui.close_menu();
            }
            if ui.button(format!("{}  Định dạng NĐ30 nâng cao (thẻ NĐ30)", ic::TEXT_AA)).clicked() {
                let tmp = std::env::temp_dir().join(format!("fuai-edit-{}.docx", std::process::id()));
                if app.doc.doc.save(&tmp).is_ok() {
                    crate::word_tab::open_file(app, tmp);
                    app.tab = crate::app::Tab::Word;
                }
                ui.close_menu();
            }
        })
        .response
        .on_hover_text("Lưu thành / Xuất PDF");
        oc::sep(ui);
        if oc::tool_btn(
            ui,
            ic::ARROW_COUNTER_CLOCKWISE,
            "Hoàn tác (định dạng, chèn, xóa)",
            !app.doc.undo.is_empty(),
        ) {
            app.doc.undo();
        }
        if oc::tool_btn(ui, ic::ARROW_CLOCKWISE, "Làm lại (Ctrl+Y)", !app.doc.redo.is_empty()) {
            app.doc.redo();
        }
        oc::sep(ui);
        // kiểu đoạn
        let mut style = para.style;
        egui::ComboBox::from_id_salt("doc_style")
            .width(104.0)
            .selected_text(style.label())
            .show_ui(ui, |ui| {
                for s in ParaStyle::ALL {
                    ui.selectable_value(&mut style, s, s.label());
                }
            });
        if style != para.style {
            app.doc.snap();
            if let Some(p) = app.doc.para_mut() {
                p.style = style;
                if style == ParaStyle::Title {
                    p.align = Align::Center;
                }
            }
        }
        // phông & cỡ
        let font_name = cur
            .font
            .map(|k| FONTS[k as usize].to_string())
            .unwrap_or_else(|| app.doc.doc.font.clone());
        let mut fi: Option<u8> = cur.font;
        egui::ComboBox::from_id_salt("doc_font")
            .width(124.0)
            .selected_text(&font_name)
            .show_ui(ui, |ui| {
                for (k, n) in FONTS.iter().enumerate() {
                    ui.selectable_value(&mut fi, Some(k as u8), *n);
                }
            });
        if fi != cur.font {
            app.doc.apply_run(|r| r.font = fi);
        }
        let base = para.style.base(app.doc.doc.size).0;
        let size = cur.size.unwrap_or(base);
        let mut ns = size;
        egui::ComboBox::from_id_salt("doc_size")
            .width(46.0)
            .selected_text(format!("{}", ns))
            .show_ui(ui, |ui| {
                for s in [
                    8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0, 48.0,
                ] {
                    ui.selectable_value(&mut ns, s, format!("{s}"));
                }
            });
        if (ns - size).abs() > 0.01 {
            app.doc.apply_run(|r| r.size = Some(ns));
        }
        oc::sep(ui);
        if oc::tool_toggle(ui, ic::TEXT_B, "Đậm (Ctrl+B)", cur.bold) {
            app.doc.apply_run(|r| r.bold = !cur.bold);
        }
        if oc::tool_toggle(ui, ic::TEXT_ITALIC, "Nghiêng (Ctrl+I)", cur.italic) {
            app.doc.apply_run(|r| r.italic = !cur.italic);
        }
        if oc::tool_toggle(ui, ic::TEXT_UNDERLINE, "Gạch chân (Ctrl+U)", cur.underline) {
            app.doc.apply_run(|r| r.underline = !cur.underline);
        }
        if oc::tool_toggle(ui, ic::TEXT_STRIKETHROUGH, "Gạch ngang", cur.strike) {
            app.doc.apply_run(|r| r.strike = !cur.strike);
        }
        if let Some(c) = oc::color_button(ui, ic::TEXT_A_UNDERLINE, "Màu chữ", cur.color.or(Some([0, 0, 0])), "Tự động (đen)") {
            app.doc.apply_run(|r| r.color = c.filter(|c| *c != [0, 0, 0]));
        }
        if let Some(c) = oc::color_button(ui, ic::HIGHLIGHTER, "Tô nền chữ", cur.highlight, "Không tô") {
            app.doc.apply_run(|r| r.highlight = c);
        }
        oc::sep(ui);
        for (a, icon, tip) in [
            (Align::Left, ic::TEXT_ALIGN_LEFT, "Căn trái"),
            (Align::Center, ic::TEXT_ALIGN_CENTER, "Căn giữa"),
            (Align::Right, ic::TEXT_ALIGN_RIGHT, "Căn phải"),
            (Align::Justify, ic::TEXT_ALIGN_JUSTIFY, "Căn đều hai bên"),
        ] {
            if oc::tool_toggle(ui, icon, tip, para.align == a) {
                app.doc.snap();
                if let Some(p) = app.doc.para_mut() {
                    p.align = a;
                }
            }
        }
        oc::sep(ui);
        if oc::tool_toggle(ui, ic::LIST_BULLETS, "Gạch đầu dòng", para.list == ListKind::Bullet) {
            app.doc.snap();
            if let Some(p) = app.doc.para_mut() {
                p.list = if p.list == ListKind::Bullet {
                    ListKind::None
                } else {
                    ListKind::Bullet
                };
            }
        }
        if oc::tool_toggle(ui, ic::LIST_NUMBERS, "Đánh số", para.list == ListKind::Number) {
            app.doc.snap();
            if let Some(p) = app.doc.para_mut() {
                p.list = if p.list == ListKind::Number {
                    ListKind::None
                } else {
                    ListKind::Number
                };
            }
        }
        if oc::tool_btn(ui, ic::TEXT_OUTDENT, "Giảm lề", para.indent_cm > 0.0) {
            app.doc.snap();
            if let Some(p) = app.doc.para_mut() {
                p.indent_cm = (p.indent_cm - 1.0).max(0.0);
            }
        }
        if oc::tool_btn(ui, ic::TEXT_INDENT, "Tăng lề", true) {
            app.doc.snap();
            if let Some(p) = app.doc.para_mut() {
                p.indent_cm += 1.0;
            }
        }
        ui.menu_button(RichText::new(ic::ARROWS_DOWN_UP).size(17.0), |ui| {
            ui.label(theme::muted(ui, "Giãn dòng"));
            for l in [1.0, 1.15, 1.3, 1.5, 2.0] {
                if ui.selectable_label((para.line_spacing - l).abs() < 0.01, format!("{l}")).clicked() {
                    app.doc.snap();
                    if let Some(p) = app.doc.para_mut() {
                        p.line_spacing = l;
                    }
                    ui.close_menu();
                }
            }
            ui.separator();
            ui.label(theme::muted(ui, "Thụt đầu dòng"));
            for (cm, l) in [(0.0, "Không"), (1.0, "1 cm"), (1.27, "1,27 cm")] {
                if ui.selectable_label((para.first_line_cm - cm).abs() < 0.01, l).clicked() {
                    app.doc.snap();
                    if let Some(p) = app.doc.para_mut() {
                        p.first_line_cm = cm;
                    }
                    ui.close_menu();
                }
            }
            ui.separator();
            ui.label(theme::muted(ui, "Cách đoạn sau"));
            for pt in [0.0, 6.0, 12.0] {
                if ui
                    .selectable_label((para.space_after - pt).abs() < 0.01, format!("{pt} pt"))
                    .clicked()
                {
                    app.doc.snap();
                    if let Some(p) = app.doc.para_mut() {
                        p.space_after = pt;
                    }
                    ui.close_menu();
                }
            }
        })
        .response
        .on_hover_text("Giãn dòng, thụt đầu dòng, cách đoạn");
        oc::sep(ui);
        ui.menu_button(RichText::new(ic::TABLE).size(17.0), |ui| {
            ui.label(theme::muted(ui, "Chèn bảng"));
            egui::Grid::new("tbl_pick").spacing([3.0, 3.0]).show(ui, |ui| {
                for r in 1..=6 {
                    for c in 1..=6 {
                        if ui.small_button(format!("{r}×{c}")).clicked() {
                            app.doc.snap();
                            let i = app.doc.insert_after_focus(vec![Block::Table(Table::new(r, c))]);
                            app.doc.focus = Some(i);
                            app.doc.cell = Some((i, 0, 0));
                            ui.close_menu();
                        }
                    }
                    ui.end_row();
                }
            });
        })
        .response
        .on_hover_text("Chèn bảng");
        if oc::tool_btn(ui, ic::IMAGE, "Chèn ảnh", true) {
            if let Some(f) = rfd::FileDialog::new().add_filter("Ảnh", &["png", "jpg", "jpeg", "gif"]).pick_file() {
                if let Ok(bytes) = std::fs::read(&f) {
                    let (pw, ph) = fuai_core::office::pkg::image_size(&bytes).unwrap_or((800, 600));
                    let max_w = app.doc.doc.page.width_cm - app.doc.doc.page.left_cm - app.doc.doc.page.right_cm;
                    let w = (pw as f32 / PX_CM).min(max_w).max(2.0);
                    app.doc.snap();
                    app.doc.insert_after_focus(vec![Block::Image(Image {
                        bytes,
                        width_cm: w,
                        height_cm: w * ph as f32 / pw.max(1) as f32,
                        align: Align::Center,
                    })]);
                }
            }
        }
        if oc::tool_btn(ui, ic::FILE_DASHED, "Ngắt trang", true) {
            app.doc.snap();
            app.doc.insert_after_focus(vec![Block::PageBreak, Block::Para(Para::default())]);
        }
        oc::sep(ui);
        if ui
            .add(egui::Button::new(RichText::new(format!("{}  NĐ30", ic::SEAL_CHECK)).size(13.5)).min_size(Vec2::new(0.0, 30.0)))
            .on_hover_text("Định dạng toàn văn bản theo Nghị định 30 (lề, phông, quốc hiệu, chữ ký…)")
            .clicked()
            && !app.doc.busy
        {
            nd30(app);
        }
        if oc::tool_toggle(ui, ic::MAGNIFYING_GLASS, "Tìm & thay (Ctrl+F)", app.doc.show_find) {
            app.doc.show_find = !app.doc.show_find;
        }
        ui.menu_button(RichText::new(ic::FILE_TEXT).size(17.0), |ui| {
            ui.label(theme::muted(ui, "Trang giấy"));
            let pg = &mut app.doc.doc.page;
            let mut land = pg.landscape();
            if ui.checkbox(&mut land, "Khổ ngang").changed() {
                pg.rotate();
            }
            for (l, v) in [
                ("Lề trên (cm)", &mut pg.top_cm),
                ("Lề dưới", &mut pg.bottom_cm),
                ("Lề trái", &mut pg.left_cm),
                ("Lề phải", &mut pg.right_cm),
            ] {
                ui.horizontal(|ui| {
                    ui.label(l);
                    ui.add(egui::DragValue::new(v).range(0.5..=6.0).speed(0.1));
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Cỡ chữ mặc định");
                ui.add(egui::DragValue::new(&mut app.doc.doc.size).range(8.0..=24.0).speed(0.5));
            });
        })
        .response
        .on_hover_text("Khổ giấy, lề, cỡ chữ mặc định");
        oc::sep(ui);
        if oc::tool_btn(ui, ic::MAGNIFYING_GLASS_MINUS, "Thu nhỏ", app.doc.zoom > 0.5) {
            app.doc.zoom = (app.doc.zoom - 0.1).max(0.5);
            app.doc.fit = false;
        }
        ui.label(theme::muted(ui, &format!("{:.0}%", app.doc.zoom * 100.0)));
        if oc::tool_btn(ui, ic::MAGNIFYING_GLASS_PLUS, "Phóng to", app.doc.zoom < 2.0) {
            app.doc.zoom = (app.doc.zoom + 0.1).min(2.0);
            app.doc.fit = false;
        }
        if oc::tool_toggle(ui, ic::SPARKLE, "Trợ lý AI", app.doc.show_ai) {
            app.doc.show_ai = !app.doc.show_ai;
        }
    });
}

fn find_bar(app: &mut App, ui: &mut egui::Ui) {
    oc::toolbar_frame(ui, |ui| {
        ui.label(RichText::new(ic::MAGNIFYING_GLASS).size(16.0));
        ui.add(egui::TextEdit::singleline(&mut app.doc.find).hint_text("Tìm…").desired_width(180.0));
        ui.add(
            egui::TextEdit::singleline(&mut app.doc.replace)
                .hint_text("Thay bằng…")
                .desired_width(180.0),
        );
        let n: usize = app
            .doc
            .doc
            .blocks
            .iter()
            .map(|b| {
                if let Block::Para(p) = b {
                    if app.doc.find.is_empty() {
                        0
                    } else {
                        p.text.matches(app.doc.find.as_str()).count()
                    }
                } else {
                    0
                }
            })
            .sum();
        ui.label(theme::muted(ui, &format!("{n} kết quả")));
        if ui.add_enabled(n > 0, egui::Button::new("Thay tất cả")).clicked() {
            app.doc.snap();
            let (f, r) = (app.doc.find.clone(), app.doc.replace.clone());
            for b in app.doc.doc.blocks.iter_mut() {
                if let Block::Para(p) = b {
                    if p.text.contains(&f) {
                        let new = p.text.replace(&f, &r);
                        p.sync_edit(&new);
                    }
                }
            }
            app.doc.note = format!("✔ Đã thay {n} chỗ");
        }
        if oc::tool_btn(ui, ic::X, "Đóng", true) {
            app.doc.show_find = false;
        }
    });
}

fn page(app: &mut App, ui: &mut egui::Ui) {
    if app.doc.fit {
        let w1 = app.doc.doc.page.width_cm * PX_CM;
        app.doc.zoom = ((ui.available_width() - 40.0) / w1).clamp(0.5, 1.0);
    }
    let zoom = app.doc.zoom;
    let pg = app.doc.doc.page;
    let page_w = pg.width_cm * PX_CM * zoom;
    let (ml, mr, mt, mb) = (
        pg.left_cm * PX_CM * zoom,
        pg.right_cm * PX_CM * zoom,
        pg.top_cm * PX_CM * zoom,
        pg.bottom_cm * PX_CM * zoom,
    );
    let text_w = page_w - ml - mr;
    let page_h = pg.height_cm * PX_CM * zoom;
    let words = app.doc.doc.word_count();
    let note = app.doc.note.clone();
    let p = theme::pal(ui);
    ui.horizontal(|ui| {
        ui.label(theme::muted(
            ui,
            &format!(
                "{}{}",
                oc::file_name(&app.doc.path, "Văn bản mới"),
                if app.doc.dirty { " •" } else { "" }
            ),
        ));
        ui.label(theme::muted(ui, &format!("· {words} từ")));
        if app.doc.busy {
            ui.spinner();
        }
        if !note.is_empty() {
            ui.label(
                RichText::new(&note)
                    .size(12.5)
                    .color(if note.starts_with('⚠') { p.danger } else { p.success }),
            );
        }
    });
    ui.add_space(4.0);
    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .id_salt("doc_scroll")
        .show(ui, |ui| {
            let avail = ui.available_width();
            let left = ((avail - page_w) / 2.0).max(8.0);
            ui.horizontal(|ui| {
                ui.add_space(left);
                ui.vertical(|ui| {
                    ui.set_width(page_w);
                    let bg = ui.painter().add(egui::Shape::Noop);
                    let top = ui.cursor().min;
                    ui.add_space(mt);
                    ui.horizontal(|ui| {
                        ui.add_space(ml);
                        ui.vertical(|ui| {
                            ui.set_width(text_w);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.visuals_mut().override_text_color = Some(Color32::from_rgb(20, 20, 20));
                            ui.visuals_mut().selection.bg_fill = Color32::from_rgb(180, 210, 255);
                            ui.visuals_mut().text_cursor.stroke = Stroke::new(1.5_f32, Color32::BLACK);
                            blocks_ui(app, ui, text_w);
                            // vùng trống cuối trang: bấm để thêm đoạn
                            let (r, resp) = ui.allocate_exact_size(Vec2::new(text_w, 80.0 * zoom), egui::Sense::click());
                            if resp.on_hover_cursor(egui::CursorIcon::Text).clicked() {
                                let last = app.doc.doc.blocks.len();
                                if !matches!(app.doc.doc.blocks.last(), Some(Block::Para(p)) if p.text.is_empty()) {
                                    app.doc.doc.blocks.push(Block::Para(Para::default()));
                                    app.doc.want_focus = Some((last, 0, 0));
                                } else {
                                    app.doc.want_focus = Some((last - 1, 0, 0));
                                }
                            }
                            let _ = r;
                        });
                    });
                    ui.add_space(mb);
                    let bottom = ui.cursor().min.y.max(top.y + page_h);
                    let rect = egui::Rect::from_min_max(top, egui::pos2(top.x + page_w, bottom));
                    ui.painter().set(
                        bg,
                        egui::Shape::Vec(vec![
                            egui::Shape::rect_filled(rect.translate(Vec2::new(0.0, 3.0)), 2.0, Color32::from_black_alpha(30)),
                            egui::Shape::rect_filled(rect, 2.0, Color32::WHITE),
                        ]),
                    );
                    // vạch báo trang (ước lượng)
                    let mut y = top.y + page_h;
                    let mut n = 1;
                    while y < bottom - 4.0 {
                        n += 1;
                        for k in 0..(page_w / 12.0) as i32 {
                            let x = top.x + k as f32 * 12.0;
                            ui.painter().hline(x..=x + 6.0, y, Stroke::new(1.0_f32, Color32::from_gray(200)));
                        }
                        ui.painter().text(
                            egui::pos2(top.x + page_w + 6.0, y),
                            egui::Align2::LEFT_CENTER,
                            format!("tr.{n}"),
                            FontId::proportional(10.0),
                            Color32::from_gray(150),
                        );
                        y += page_h;
                    }
                    if bottom < top.y + page_h {
                        ui.allocate_space(Vec2::new(0.0, top.y + page_h - bottom));
                    }
                    ui.add_space(24.0);
                });
            });
        });
}

enum Act {
    Split(usize, usize, usize),
    Merge(usize),
    Up(usize),
    Down(usize),
    DeleteBlock(usize),
}

fn blocks_ui(app: &mut App, ui: &mut egui::Ui, text_w: f32) {
    let zoom = app.doc.zoom;
    let mut act: Option<Act> = None;
    let n = app.doc.doc.blocks.len();
    let doc_snapshot_meta = (app.doc.doc.font.clone(), app.doc.doc.size);
    for i in 0..n {
        let id = egui::Id::new(("docp", i));
        let block = app.doc.doc.blocks[i].clone();
        match block {
            Block::Para(para) => {
                ui.add_space(para.space_before * PT_PX * zoom);
                let indent = para.indent_cm * PX_CM * zoom + if para.list != ListKind::None { 0.63 * PX_CM * zoom } else { 0.0 };
                let mut text = para.text.clone();
                let meta = Document {
                    blocks: vec![],
                    font: doc_snapshot_meta.0.clone(),
                    size: doc_snapshot_meta.1,
                    ..Default::default()
                };
                // đặt con trỏ theo yêu cầu
                if let Some((b, a, c)) = app.doc.want_focus {
                    if b == i {
                        let mut s = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                        s.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(c))));
                        s.store(ui.ctx(), id);
                        ui.memory_mut(|m| m.request_focus(id));
                        app.doc.want_focus = None;
                    }
                }
                let had_focus = ui.memory(|m| m.has_focus(id));
                let mut enter = had_focus && ui.input(|inp| inp.key_pressed(Key::Enter) && !inp.modifiers.shift);
                let mut backspace = had_focus && ui.input(|inp| inp.key_pressed(Key::Backspace));
                let mut up = had_focus && ui.input(|inp| inp.key_pressed(Key::ArrowUp));
                let mut down = had_focus && ui.input(|inp| inp.key_pressed(Key::ArrowDown));
                let before = if had_focus { app.doc.sel } else { (0, 0) };
                // Tự xử lý bộ gõ tiếng Việt (Telex/VNI của macOS, Windows): chữ đang gõ dở không bị bôi đen
                // và phím cách đầu tiên không bị "nuốt".
                if had_focus {
                    let evs: Vec<egui::ImeEvent> = ui.input_mut(|inp| {
                        let mut v = vec![];
                        inp.events.retain(|e| {
                            if let egui::Event::Ime(x) = e {
                                v.push(x.clone());
                                false
                            } else {
                                true
                            }
                        });
                        v
                    });
                    if !evs.is_empty() {
                        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                        let mut chars: Vec<char> = text.chars().collect();
                        let n = chars.len();
                        let (mut a, mut b) = state
                            .cursor
                            .char_range()
                            .map(|r| (r.primary.index.min(r.secondary.index), r.primary.index.max(r.secondary.index)))
                            .unwrap_or((n, n));
                        a = a.min(n);
                        b = b.min(n);
                        for ev in evs {
                            match ev {
                                egui::ImeEvent::Preedit(t) | egui::ImeEvent::Commit(t) if t == "\n" || t == "\r" => {}
                                egui::ImeEvent::Preedit(t) => {
                                    let (s0, e0) = match app.doc.ime.filter(|x| x.0 == i) {
                                        Some((_, st, l)) => (st.min(chars.len()), (st + l).min(chars.len())),
                                        None => (a, b),
                                    };
                                    let tc: Vec<char> = t.chars().collect();
                                    chars.splice(s0..e0, tc.iter().copied());
                                    app.doc.ime = if tc.is_empty() { None } else { Some((i, s0, tc.len())) };
                                    a = s0 + tc.len();
                                    b = a;
                                }
                                egui::ImeEvent::Commit(t) => {
                                    let (s0, e0) = match app.doc.ime.filter(|x| x.0 == i) {
                                        Some((_, st, l)) => (st.min(chars.len()), (st + l).min(chars.len())),
                                        None => (a, b),
                                    };
                                    let tc: Vec<char> = t.chars().collect();
                                    chars.splice(s0..e0, tc.iter().copied());
                                    app.doc.ime = None;
                                    a = s0 + tc.len();
                                    b = a;
                                }
                                egui::ImeEvent::Disabled => app.doc.ime = None,
                                egui::ImeEvent::Enabled => {}
                            }
                        }
                        text = chars.into_iter().collect();
                        state
                            .cursor
                            .set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
                        state.store(ui.ctx(), id);
                    }
                } else if app.doc.ime.map(|x| x.0 == i).unwrap_or(false) {
                    app.doc.ime = None;
                }
                // đang gõ dở bằng bộ gõ: phím xóa/mũi tên/Enter thuộc về bộ gõ, không xử lý ở đây
                if had_focus && app.doc.ime.map(|x| x.0 == i).unwrap_or(false) {
                    ui.input_mut(|inp| {
                        inp.events.retain(|e| {
                            !matches!(
                                e,
                                egui::Event::Key { repeat: true, .. }
                                    | egui::Event::Key {
                                        key: Key::Backspace | Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight | Key::Enter,
                                        ..
                                    }
                            )
                        })
                    });
                    enter = false;
                    backspace = false;
                    up = false;
                    down = false;
                }
                let out = ui
                    .with_layout(egui::Layout::left_to_right(egui::Align::TOP), |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if indent > 0.0 {
                            let (r, _) = ui.allocate_exact_size(Vec2::new(indent, 4.0), egui::Sense::hover());
                            if para.list != ListKind::None {
                                let (base, _) = para.style.base(meta.size);
                                let sz = para.fmts.first().and_then(|f| f.size).unwrap_or(base) * PT_PX * zoom;
                                let mark = if para.list == ListKind::Bullet {
                                    "•".to_string()
                                } else {
                                    format!("{}.", number_of(&app.doc.doc.blocks, i))
                                };
                                ui.painter().text(
                                    egui::pos2(r.right() - 0.5 * PX_CM * zoom, r.top()),
                                    egui::Align2::LEFT_TOP,
                                    mark,
                                    FontId::new(sz, oc::doc_family(&meta.font, false, false).0),
                                    Color32::from_rgb(20, 20, 20),
                                );
                            }
                        }
                        let w = text_w - indent;
                        let para_c = para.clone();
                        let meta_c = meta.clone();
                        let mut layouter = move |ui: &egui::Ui, s: &str, wrap: f32| {
                            let job = para_job(&para_c, s, &meta_c, zoom, wrap);
                            ui.fonts(|f| f.layout_job(job))
                        };
                        egui::TextEdit::multiline(&mut text)
                            .id(id)
                            .frame(false)
                            .margin(egui::Margin::ZERO)
                            .desired_width(w)
                            .desired_rows(1)
                            .lock_focus(true)
                            .return_key(Some(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, Key::Enter)))
                            .layouter(&mut layouter)
                            .show(ui)
                    })
                    .inner;
                let changed = text != para.text;
                if changed {
                    if !app.doc.typed_since_snap {
                        app.doc.snap();
                        app.doc.typed_since_snap = true;
                    }
                    if let Block::Para(p) = &mut app.doc.doc.blocks[i] {
                        p.sync_edit(&text);
                    }
                    app.doc.dirty = true;
                }
                if out.response.has_focus() {
                    if app.doc.focus != Some(i) {
                        app.doc.typed_since_snap = false;
                    }
                    app.doc.focus = Some(i);
                    app.doc.cell = None;
                    if let Some(cr) = out.cursor_range {
                        let (a, b) = (cr.primary.ccursor.index, cr.secondary.ccursor.index);
                        app.doc.sel = (a.min(b), a.max(b));
                    }
                }
                let len = text.chars().count();
                if enter && act.is_none() {
                    // Enter đã không chèn ký tự; tách đoạn tại con trỏ
                    act = Some(Act::Split(i, app.doc.sel.0.min(len), app.doc.sel.1.min(len)));
                } else if backspace && !changed && before == (0, 0) && i > 0 && act.is_none() {
                    act = Some(Act::Merge(i));
                } else if up && before.0 == 0 && before.1 == 0 && i > 0 {
                    act = Some(Act::Up(i));
                } else if down && before.0 >= len && i + 1 < n {
                    act = Some(Act::Down(i));
                }
                ui.add_space(para.space_after * PT_PX * zoom * 0.8);
            }
            Block::PageBreak => {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(text_w, 22.0), egui::Sense::click());
                let sel = app.doc.focus == Some(i);
                ui.painter().hline(
                    r.x_range(),
                    r.center().y,
                    Stroke::new(
                        1.0_f32,
                        if sel {
                            Color32::from_rgb(37, 99, 235)
                        } else {
                            Color32::from_gray(170)
                        },
                    ),
                );
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    "  Ngắt trang  ",
                    FontId::proportional(11.0),
                    Color32::from_gray(120),
                );
                if resp.clicked() {
                    app.doc.focus = Some(i);
                    ui.memory_mut(|m| m.request_focus(egui::Id::new(("docblk", i))));
                }
                if sel
                    && ui.input(|inp| inp.key_pressed(Key::Delete) || inp.key_pressed(Key::Backspace))
                    && !ui.memory(|m| m.focused().is_some_and(|f| f != egui::Id::new(("docblk", i))))
                {
                    act = Some(Act::DeleteBlock(i));
                }
            }
            Block::Image(im) => {
                let sel = app.doc.focus == Some(i);
                let w = (im.width_cm * PX_CM * zoom).min(text_w);
                let h = w * im.height_cm / im.width_cm.max(0.01);
                let tex = app.doc.tex.get(ui.ctx(), &im.bytes);
                let layout = match im.align {
                    Align::Center | Align::Justify => egui::Layout::top_down(egui::Align::Center),
                    Align::Right => egui::Layout::top_down(egui::Align::RIGHT),
                    _ => egui::Layout::top_down(egui::Align::LEFT),
                };
                let resp = ui
                    .allocate_ui_with_layout(Vec2::new(text_w, h), layout, |ui| {
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::click());
                        match &tex {
                            Some(t) => {
                                ui.painter().image(
                                    t.id(),
                                    r,
                                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            }
                            None => {
                                ui.painter().rect_filled(r, 2.0, Color32::from_gray(230));
                            }
                        }
                        if sel {
                            ui.painter().rect_stroke(
                                r,
                                0.0,
                                Stroke::new(2.0_f32, Color32::from_rgb(37, 99, 235)),
                                egui::StrokeKind::Outside,
                            );
                        }
                        resp
                    })
                    .inner;
                if resp.clicked() {
                    app.doc.focus = Some(i);
                    ui.memory_mut(|m| m.surrender_focus(egui::Id::new(("docp", i))));
                }
                if sel {
                    ui.horizontal(|ui| {
                        ui.visuals_mut().override_text_color = None;
                        if ui.small_button(ic::MINUS).on_hover_text("Nhỏ hơn").clicked() {
                            if let Block::Image(m) = &mut app.doc.doc.blocks[i] {
                                let k = 0.85;
                                m.width_cm *= k;
                                m.height_cm *= k;
                            }
                        }
                        if ui.small_button(ic::PLUS).on_hover_text("Lớn hơn").clicked() {
                            if let Block::Image(m) = &mut app.doc.doc.blocks[i] {
                                let k = 1.15;
                                m.width_cm *= k;
                                m.height_cm *= k;
                            }
                        }
                        for (a, icn) in [
                            (Align::Left, ic::TEXT_ALIGN_LEFT),
                            (Align::Center, ic::TEXT_ALIGN_CENTER),
                            (Align::Right, ic::TEXT_ALIGN_RIGHT),
                        ] {
                            if ui.small_button(icn).clicked() {
                                if let Block::Image(m) = &mut app.doc.doc.blocks[i] {
                                    m.align = a;
                                }
                            }
                        }
                        if ui.small_button(ic::TRASH).on_hover_text("Xóa ảnh").clicked() {
                            act = Some(Act::DeleteBlock(i));
                        }
                    });
                }
                ui.add_space(6.0);
            }
            Block::Table(t) => {
                table_ui(app, ui, i, &t, text_w, &mut act);
                ui.add_space(6.0);
            }
        }
    }
    if let Some(a) = act {
        let st = &mut app.doc;
        match a {
            Act::Split(i, at, end) => {
                st.snap();
                if let Block::Para(p) = &mut st.doc.blocks[i] {
                    if end > at {
                        // Enter khi đang bôi đen: xóa phần chọn rồi xuống đoạn
                        let new: String = p.text.chars().take(at).chain(p.text.chars().skip(end)).collect();
                        p.sync_edit(&new);
                    }
                    let mut rest = p.split_at(at);
                    if p.list != ListKind::None && p.text.is_empty() && rest.text.is_empty() {
                        // Enter trên dòng danh sách trống → thoát danh sách
                        p.list = ListKind::None;
                        st.want_focus = Some((i, 0, 0));
                        return;
                    }
                    rest.space_before = 0.0;
                    st.doc.blocks.insert(i + 1, Block::Para(rest));
                    st.want_focus = Some((i + 1, 0, 0));
                    st.focus = Some(i + 1);
                }
            }
            Act::Merge(i) => match st.doc.blocks.get(i - 1).cloned() {
                Some(Block::Para(mut prev)) => {
                    st.snap();
                    let Block::Para(cur) = st.doc.blocks.remove(i) else { return };
                    let at = prev.len();
                    prev.append(cur);
                    st.doc.blocks[i - 1] = Block::Para(prev);
                    st.want_focus = Some((i - 1, at, at));
                    st.focus = Some(i - 1);
                }
                Some(Block::PageBreak) | Some(Block::Image(_)) => {
                    st.snap();
                    st.doc.blocks.remove(i - 1);
                    st.want_focus = Some((i - 1, 0, 0));
                }
                _ => {}
            },
            Act::Up(i) => {
                if let Some(j) = (0..i).rev().find(|j| matches!(st.doc.blocks[*j], Block::Para(_))) {
                    let l = if let Block::Para(p) = &st.doc.blocks[j] { p.len() } else { 0 };
                    st.want_focus = Some((j, l, l));
                }
            }
            Act::Down(i) => {
                if let Some(j) = (i + 1..st.doc.blocks.len()).find(|j| matches!(st.doc.blocks[*j], Block::Para(_))) {
                    st.want_focus = Some((j, 0, 0));
                }
            }
            Act::DeleteBlock(i) => {
                st.snap();
                st.doc.blocks.remove(i);
                if st.doc.blocks.is_empty() {
                    st.doc.blocks.push(Block::Para(Para::default()));
                }
                st.focus = Some(i.min(st.doc.blocks.len() - 1));
            }
        }
        // chuyển con trỏ ngay trong khung hình này để phím gõ tiếp vào đúng đoạn
        if let Some((b, a, c)) = app.doc.want_focus {
            let id = egui::Id::new(("docp", b));
            let mut s = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            s.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(c))));
            s.store(ui.ctx(), id);
            ui.memory_mut(|m| m.request_focus(id));
            app.doc.focus = Some(b);
            app.doc.sel = (a.min(c), a.max(c));
        }
    }
}

fn table_ui(app: &mut App, ui: &mut egui::Ui, bi: usize, t: &Table, text_w: f32, act: &mut Option<Act>) {
    let zoom = app.doc.zoom;
    let cols = t.cols().max(1);
    let total: f32 = t.widths.iter().take(cols).sum::<f32>().max(0.01);
    let fs = app.doc.doc.size * PT_PX * zoom * 0.95;
    let family = oc::doc_family(&app.doc.doc.font, false, false).0;
    let bold_family = oc::doc_family(&app.doc.doc.font, true, false).0;
    let mut new_rows = t.rows.clone();
    let mut changed = false;
    let top = ui.cursor().min;
    egui::Grid::new(("tbl", bi))
        .spacing([0.0, 0.0])
        .min_row_height(fs * 1.6)
        .show(ui, |ui| {
            for (r, row) in t.rows.iter().enumerate() {
                for c in 0..cols {
                    let w = t.widths.get(c).copied().unwrap_or(1.0) / total * text_w;
                    let mut s = row.get(c).cloned().unwrap_or_default();
                    let header = r == 0 && t.header;
                    let id = egui::Id::new(("tcell", bi, r, c));
                    let fam = if header { bold_family.clone() } else { family.clone() };
                    let resp = egui::Frame::new()
                        .stroke(Stroke::new(1.0_f32, Color32::from_gray(90)))
                        .fill(if header { Color32::from_rgb(232, 238, 247) } else { Color32::WHITE })
                        .inner_margin(egui::Margin::symmetric(4, 2))
                        .show(ui, |ui| {
                            ui.set_width(w - 9.0);
                            ui.add(
                                egui::TextEdit::multiline(&mut s)
                                    .id(id)
                                    .frame(false)
                                    .desired_rows(1)
                                    .desired_width(w - 9.0)
                                    .font(FontId::new(fs, fam))
                                    .horizontal_align(if header { egui::Align::Center } else { egui::Align::LEFT }),
                            )
                        })
                        .inner;
                    if resp.changed() {
                        if let Some(rr) = new_rows.get_mut(r) {
                            if rr.len() <= c {
                                rr.resize(c + 1, String::new());
                            }
                            rr[c] = s;
                        }
                        changed = true;
                    }
                    if resp.has_focus() {
                        app.doc.cell = Some((bi, r, c));
                        app.doc.focus = Some(bi);
                    }
                }
                ui.end_row();
            }
        });
    if changed {
        if !app.doc.typed_since_snap {
            app.doc.snap();
            app.doc.typed_since_snap = true;
        }
        if let Block::Table(tt) = &mut app.doc.doc.blocks[bi] {
            tt.rows = new_rows;
        }
    }
    let _ = top;
    // thanh công cụ bảng khi đang ở trong bảng
    if let Some((b, r, c)) = app.doc.cell.filter(|x| x.0 == bi) {
        ui.horizontal(|ui| {
            ui.visuals_mut().override_text_color = None;
            let mut op: Option<u8> = None;
            if ui
                .small_button(format!("{} Hàng", ic::PLUS))
                .on_hover_text("Thêm hàng bên dưới")
                .clicked()
            {
                op = Some(0);
            }
            if ui
                .small_button(format!("{} Cột", ic::PLUS))
                .on_hover_text("Thêm cột bên phải")
                .clicked()
            {
                op = Some(1);
            }
            if ui
                .small_button(format!("{} Hàng", ic::MINUS))
                .on_hover_text("Xóa hàng này")
                .clicked()
            {
                op = Some(2);
            }
            if ui.small_button(format!("{} Cột", ic::MINUS)).on_hover_text("Xóa cột này").clicked() {
                op = Some(3);
            }
            let mut hdr = t.header;
            if ui.checkbox(&mut hdr, "Hàng tiêu đề").changed() {
                op = Some(4);
            }
            if ui.small_button(format!("{} Xóa bảng", ic::TRASH)).clicked() {
                *act = Some(Act::DeleteBlock(b));
                return;
            }
            if let Some(o) = op {
                app.doc.snap();
                if let Block::Table(tt) = &mut app.doc.doc.blocks[b] {
                    let cols = tt.cols();
                    match o {
                        0 => tt.rows.insert(r + 1, vec![String::new(); cols]),
                        1 => {
                            for row in tt.rows.iter_mut() {
                                row.insert((c + 1).min(row.len()), String::new());
                            }
                            tt.widths.insert((c + 1).min(tt.widths.len()), 1.0);
                        }
                        2 if tt.rows.len() > 1 => {
                            tt.rows.remove(r);
                        }
                        3 if cols > 1 => {
                            for row in tt.rows.iter_mut() {
                                if c < row.len() {
                                    row.remove(c);
                                }
                            }
                            if c < tt.widths.len() {
                                tt.widths.remove(c);
                            }
                        }
                        4 => tt.header = !tt.header,
                        _ => {}
                    }
                    tt.normalize();
                }
                app.doc.cell = None;
            }
        });
    }
}

// ------------------------------------------------------------------ AI

fn ai_panel(app: &mut App, ctx: &egui::Context, p: &theme::Palette) {
    egui::SidePanel::right("doc_ai")
        .resizable(false)
        .exact_width(300.0)
        .frame(
            egui::Frame::new()
                .fill(p.bg)
                .inner_margin(egui::Margin::same(14))
                .stroke(Stroke::new(1.0_f32, p.border)),
        )
        .show(ctx, |ui| {
            let ready = app.ai.connected && app.ai_cfg.enabled;
            oc::ai_panel_header(ui, ready);
            egui::ScrollArea::vertical().show(ui, |ui| {
                theme::card(ui, |ui| {
                    theme::section(ui, ic::CHAT_TEXT, "Bạn muốn làm gì?");
                    let go = oc::prompt_box(
                        ui,
                        &mut app.doc.ai_text,
                        "VD: viết công văn mời họp giao ban tuần…\nhoặc: cỡ chữ 14, căn đều, in đậm tiêu đề",
                        4,
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let busy = app.doc.busy;
                        let has = !app.doc.ai_text.trim().is_empty();
                        if theme::primary_button(ui, ic::PEN_NIB, "Viết", has && !busy && ready)
                            .on_disabled_hover_text("Cần bật AI và có model")
                            .clicked()
                            || (go && ready)
                        {
                            ai_write(app);
                        }
                        if theme::button(ui, ic::PAINT_BRUSH, "Định dạng", has && !busy).clicked() {
                            ai_format(app);
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(theme::muted(ui, "Gợi ý định dạng (không cần AI):"));
                    if let Some(c) = oc::chips(
                        ui,
                        &[
                            "Thể thức NĐ30",
                            "Cỡ chữ 14, căn đều",
                            "Giãn dòng 1,5",
                            "In đậm tiêu đề",
                            "Thụt đầu dòng 1cm",
                            "Phông Times New Roman",
                        ],
                    ) {
                        app.doc.ai_text = c;
                        ai_format(app);
                    }
                    if ready {
                        ui.add_space(6.0);
                        ui.label(theme::muted(ui, "Gợi ý viết:"));
                        if let Some(c) = oc::chips(
                            ui,
                            &[
                                "Công văn mời họp",
                                "Thông báo nghỉ lễ",
                                "Báo cáo tổng kết năm",
                                "Kế hoạch tổ chức sự kiện",
                                "Biên bản cuộc họp",
                            ],
                        ) {
                            app.doc.ai_text = format!("Soạn {} (có đủ các phần, nội dung mẫu)", c.to_lowercase());
                            ai_write(app);
                        }
                    }
                });
                ui.add_space(10.0);
                theme::card(ui, |ui| {
                    theme::section(ui, ic::TEXT_T, "Đoạn đang chọn");
                    let has_para = app.doc.focused_para().map(|p| !p.text.trim().is_empty()).unwrap_or(false);
                    if !has_para {
                        ui.label(theme::muted(ui, "Bấm vào một đoạn văn để AI viết lại"));
                    }
                    ui.horizontal_wrapped(|ui| {
                        for (label, how) in oai::REWRITE_MODES {
                            if ui
                                .add_enabled(has_para && ready && !app.doc.busy, egui::Button::new(label))
                                .clicked()
                            {
                                let i = app.doc.focus.unwrap();
                                let text = app.doc.focused_para().map(|p| p.text.clone()).unwrap_or_default();
                                let c = app.ai_ready();
                                app.doc.busy = true;
                                app.jobs.spawn("AI đang viết lại…", move |tx| {
                                    let Some(c) = c else { return Ok(()) };
                                    match oai::rewrite(&c, &text, how) {
                                        Ok(t) => tx.send(Msg::Office(OfficeMsg::DocRewrite { block: i, text: t }))?,
                                        Err(e) => tx.send(Msg::Office(OfficeMsg::Error(format!("{e:#}"))))?,
                                    }
                                    Ok(())
                                });
                            }
                        }
                    });
                });
                ui.add_space(10.0);
                theme::card(ui, |ui| {
                    theme::section(ui, ic::INFO, "Mẹo");
                    for t in [
                        "Enter: đoạn mới · Shift+Enter: xuống dòng",
                        "Bôi đen chữ rồi bấm B/I/U để định dạng phần đó",
                        "Không bôi đen: định dạng áp cho cả đoạn",
                        "Nút NĐ30: chuẩn hóa toàn bộ thể thức",
                    ] {
                        ui.label(theme::muted(ui, &format!("• {t}")));
                    }
                });
            });
        });
}

fn ai_write(app: &mut App) {
    let Some(c) = app.ai_ready() else {
        app.doc.note = "⚠ Cần bật AI (thẻ Trợ lý AI) để viết nội dung".into();
        return;
    };
    let req = app.doc.ai_text.trim().to_string();
    let ctx_text: String = app.doc.doc.plain_text().chars().take(2000).collect();
    let at = app.doc.focus.map(|i| i + 1).unwrap_or(app.doc.doc.blocks.len());
    app.doc.busy = true;
    app.jobs.spawn("AI đang viết…", move |tx| {
        match oai::write_content(&c, &req, &ctx_text) {
            Ok(paras) => tx.send(Msg::Office(OfficeMsg::DocInsert { at, paras }))?,
            Err(e) => tx.send(Msg::Office(OfficeMsg::Error(format!("{e:#}"))))?,
        }
        Ok(())
    });
}

fn ai_format(app: &mut App) {
    let cmd = app.doc.ai_text.trim().to_string();
    let has_sel = false;
    let sel: Vec<usize> = app.doc.focus.into_iter().collect();
    // thử luật ngay (nhanh, không cần AI)
    let (ops, ok, left) = oai::parse_format_rules(&cmd, has_sel);
    if left.is_empty() && !ops.is_empty() {
        on_msg(
            app,
            OfficeMsg::DocFormat {
                ops,
                understood: ok,
                sel,
                used_ai: false,
            },
        );
        return;
    }
    let ai = app.ai_ready();
    if ai.is_none() && ops.is_empty() {
        app.doc.note = format!("⚠ Chưa hiểu \"{}\" — thử các gợi ý bên dưới hoặc bật AI", left.join("; "));
        return;
    }
    let doc = app.doc.doc.clone();
    app.doc.busy = true;
    app.jobs.spawn("Đang định dạng…", move |tx| {
        match oai::format_command(ai.as_ref(), &doc, &cmd, has_sel) {
            Ok(r) => tx.send(Msg::Office(OfficeMsg::DocFormat {
                ops: r.ops,
                understood: r.understood,
                sel,
                used_ai: r.used_ai,
            }))?,
            Err(e) => tx.send(Msg::Office(OfficeMsg::Error(format!("{e:#}"))))?,
        }
        Ok(())
    });
}
