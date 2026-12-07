//! Cửa sổ sửa PDF trực quan: bấm vào dòng chữ để sửa, kéo chuột để chọn vùng xóa thông tin, thêm chữ mới.

use crate::app::App;
use crate::jobs::Msg;
use crate::theme::{self, ic};
use egui::{Color32, RichText, Stroke, TextureHandle};
use fuai_core::pdf::{self, edit::LineEdit, edit::RedactArea, text::TextLine};
use std::path::PathBuf;

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Mode {
    EditText,
    Redact,
    AddText,
}

pub struct Editor {
    pub path: PathBuf,
    pub page: u32,
    pub n_pages: u32,
    pub lines: Vec<TextLine>,
    pub tex: Option<TextureHandle>,
    pub img_size: [usize; 2],
    /// (rộng, cao) trang theo hướng nhìn (pt) và ma trận visual›user
    pub vis: (f32, f32),
    pub cm: [f32; 6],
    pub selected: Option<usize>,
    pub edit_text: String,
    pub edit_size: f32,
    pub edits: Vec<LineEdit>,
    pub mode: Mode,
    pub drag: Option<egui::Pos2>,
    pub areas: Vec<RedactArea>,
    pub redact_black: bool,
    pub add_text: String,
    pub add_size: f32,
    pub add_pos: Option<(f32, f32)>,
    pub version: u32,
}

impl Editor {
    pub fn new(path: PathBuf) -> Self {
        Editor {
            path,
            page: 1,
            n_pages: 1,
            lines: vec![],
            tex: None,
            img_size: [1, 1],
            vis: (595.0, 842.0),
            cm: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            selected: None,
            edit_text: String::new(),
            edit_size: 0.0,
            edits: vec![],
            mode: Mode::EditText,
            drag: None,
            areas: vec![],
            redact_black: true,
            add_text: String::new(),
            add_size: 13.0,
            add_pos: None,
            version: 0,
        }
    }
}

pub fn load_page(app: &mut App) {
    let Some(ed) = app.pdf.editor.as_mut() else { return };
    let path = ed.path.clone();
    let page = ed.page;
    match pdf::open(&path, None) {
        Ok(doc) => {
            let pages = doc.get_pages();
            ed.n_pages = pages.len() as u32;
            if let Some(pid) = pages.get(&page) {
                let g = pdf::geom(&doc, *pid);
                ed.vis = (g.w, g.h);
                ed.cm = g.cm;
            }
            ed.lines = pdf::text::page_lines(&doc, page).unwrap_or_default();
            ed.selected = None;
        }
        Err(e) => {
            app.error(format!("{e:#}"));
            return;
        }
    }
    app.jobs.spawn("Đang hiển thị trang…", move |tx| {
        let mut t = pdf::render::render_page(&path, page, 1100)?;
        t.file = usize::MAX; // đánh dấu là trang của trình sửa
        tx.send(Msg::Preview(t))?;
        Ok(())
    });
}

fn user_to_px(ed: &Editor, x: f32, y: f32) -> egui::Pos2 {
    let inv = fuai_core::pdf::text::invert(&ed.cm).unwrap_or(ed.cm);
    let (vx, vy) = fuai_core::pdf::text::apply(&inv, x, y);
    egui::pos2(vx / ed.vis.0, (ed.vis.1 - vy) / ed.vis.1)
}

fn apply_changes(app: &mut App) {
    let Some(ed) = app.pdf.editor.as_mut() else { return };
    if ed.edits.is_empty() && ed.areas.is_empty() {
        return;
    }
    let edits = std::mem::take(&mut ed.edits);
    let areas = std::mem::take(&mut ed.areas);
    let black = ed.redact_black;
    let input = ed.path.clone();
    ed.version += 1;
    let out = input.with_file_name(format!("sua_{}_{}.pdf", std::process::id(), ed.version));
    let r = (|| -> anyhow::Result<String> {
        let mut doc = pdf::open(&input, None)?;
        pdf::flatten_inherited(&mut doc);
        let mut msg = String::new();
        if !edits.is_empty() {
            let n = pdf::edit::edit_lines_doc(&mut doc, &edits)?;
            msg.push_str(&format!("sửa {n} dòng; "));
        }
        if !areas.is_empty() {
            let r = pdf::edit::redact_areas_doc(&mut doc, &areas, black)?;
            msg.push_str(&format!(
                "xóa {} ký tự, {} ảnh bị tô, {} ảnh bị gỡ",
                r.glyphs_removed, r.images_modified, r.images_removed
            ));
        }
        doc.prune_objects();
        doc.compress();
        pdf::save(&mut doc, &out)?;
        Ok(msg)
    })();
    match r {
        Ok(m) => {
            ed.path = out;
            app.info(format!("✔ Đã áp dụng: {m}"));
            load_page(app);
        }
        Err(e) => app.error(format!("{e:#}")),
    }
}

pub fn ui(app: &mut App, ctx: &egui::Context) {
    let mut open = true;
    let mut action_load = false;
    let mut action_apply = false;
    let mut action_save = false;
    let mut action_use = false;
    let mut action_add: Option<(u32, f32, f32, String, f32)> = None;
    {
        let Some(ed) = app.pdf.editor.as_mut() else { return };
        egui::Window::new(format!("{}  Sửa PDF", ic::PENCIL_SIMPLE_LINE))
            .open(&mut open)
            .default_size([1100.0, 820.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if theme::icon_button(ui, ic::CARET_LEFT, "Trang trước", ed.page > 1).clicked() {
                        ed.page -= 1;
                        action_load = true;
                    }
                    ui.label(format!("Trang {}/{}", ed.page, ed.n_pages));
                    if theme::icon_button(ui, ic::CARET_RIGHT, "Trang sau", ed.page < ed.n_pages).clicked() {
                        ed.page += 1;
                        action_load = true;
                    }
                    ui.separator();
                    let o1 = format!("{}  Sửa chữ", ic::CURSOR_TEXT);
                    let o2 = format!("{}  Xóa vùng", ic::ERASER);
                    let o3 = format!("{}  Thêm chữ", ic::TEXT_T);
                    theme::segmented(
                        ui,
                        &mut ed.mode,
                        &[
                            (Mode::EditText, o1.as_str()),
                            (Mode::Redact, o2.as_str()),
                            (Mode::AddText, o3.as_str()),
                        ],
                    );
                    ui.separator();
                    let pending = ed.edits.len() + ed.areas.len();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::primary_button(ui, ic::FLOPPY_DISK, "Lưu", true).clicked() {
                            action_save = true;
                        }
                        if theme::icon_button(ui, ic::ARROW_U_UP_LEFT, "Đưa về bàn làm việc PDF", true).clicked() {
                            action_use = true;
                        }
                        if theme::button(ui, ic::CHECK, &format!("Áp dụng ({pending})"), pending > 0).clicked() {
                            action_apply = true;
                        }
                    });
                });
                ui.separator();
                egui::SidePanel::right("ed_side")
                    .default_width(330.0)
                    .show_inside(ui, |ui| match ed.mode {
                        Mode::EditText => {
                            ui.label(theme::muted(ui, "Bấm vào dòng chữ để sửa"));
                            if let Some(i) = ed.selected {
                                if let Some(l) = ed.lines.get(i) {
                                    ui.label(
                                        RichText::new(format!(
                                            "Dòng {} · {:.1}pt{}{}",
                                            i,
                                            l.size,
                                            if l.bold { " · đậm" } else { "" },
                                            if l.italic { " · nghiêng" } else { "" }
                                        ))
                                        .strong(),
                                    );
                                    ui.label(RichText::new(&l.font).small().weak());
                                    ui.add(
                                        egui::TextEdit::multiline(&mut ed.edit_text)
                                            .desired_rows(3)
                                            .desired_width(f32::INFINITY),
                                    );
                                    ui.horizontal(|ui| {
                                        ui.label("Cỡ chữ");
                                        ui.add(egui::DragValue::new(&mut ed.edit_size).range(4.0..=72.0).speed(0.2));
                                    });
                                    ui.horizontal(|ui| {
                                        if theme::button(ui, ic::CHECK, "Ghi nhận", true).clicked() {
                                            ed.edits.retain(|e| !(e.page == ed.page && e.line == i));
                                            ed.edits.push(LineEdit {
                                                page: ed.page,
                                                line: i,
                                                text: ed.edit_text.clone(),
                                                size: Some(ed.edit_size),
                                                color: None,
                                            });
                                        }
                                        if theme::button(ui, ic::TRASH, "Xóa dòng", true).clicked() {
                                            ed.edits.retain(|e| !(e.page == ed.page && e.line == i));
                                            ed.edits.push(LineEdit {
                                                page: ed.page,
                                                line: i,
                                                text: String::new(),
                                                size: None,
                                                color: None,
                                            });
                                        }
                                    });
                                }
                            }
                            ui.separator();
                            ui.label(format!("Chờ áp dụng: {} dòng", ed.edits.len()));
                            for e in &ed.edits {
                                ui.label(
                                    RichText::new(format!(
                                        "tr.{} dòng {} › {}",
                                        e.page,
                                        e.line,
                                        if e.text.is_empty() {
                                            "(xóa)".into()
                                        } else {
                                            e.text.chars().take(40).collect::<String>()
                                        }
                                    ))
                                    .small(),
                                );
                            }
                        }
                        Mode::Redact => {
                            ui.label(theme::muted(ui, "Kéo chuột để chọn vùng — nội dung bị xóa thật khỏi tệp"));
                            ui.checkbox(&mut ed.redact_black, "Tô đen vùng đã xóa (bỏ chọn = tô trắng)");
                            ui.label(format!("{} vùng chờ xóa", ed.areas.len()));
                            if ui.small_button("Bỏ các vùng đã chọn").clicked() {
                                ed.areas.clear();
                            }
                        }
                        Mode::AddText => {
                            ui.label(theme::muted(ui, "Bấm chọn vị trí trên trang"));
                            ui.add(
                                egui::TextEdit::multiline(&mut ed.add_text)
                                    .desired_rows(2)
                                    .desired_width(f32::INFINITY),
                            );
                            ui.horizontal(|ui| {
                                ui.label("Cỡ");
                                ui.add(egui::DragValue::new(&mut ed.add_size).range(4.0..=72.0));
                            });
                            if let Some((x, y)) = ed.add_pos {
                                ui.label(format!("Vị trí: {x:.0} mm, {y:.0} mm"));
                                if theme::button(ui, ic::PLUS, "Thêm", true).clicked() && !ed.add_text.trim().is_empty() {
                                    action_add = Some((ed.page, x, y, ed.add_text.clone(), ed.add_size));
                                }
                            }
                        }
                    });
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    egui::ScrollArea::both().show(ui, |ui| {
                        let Some(tex) = ed.tex.clone() else {
                            ui.spinner();
                            return;
                        };
                        let w = ui.available_width().min(ed.img_size[0] as f32).max(300.0);
                        let h = w * ed.img_size[1] as f32 / ed.img_size[0] as f32;
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click_and_drag());
                        let painter = ui.painter_at(rect);
                        painter.image(
                            tex.id(),
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        let to_screen = |p: egui::Pos2| rect.min + egui::vec2(p.x * w, p.y * h);
                        // các dòng chữ
                        if ed.mode == Mode::EditText {
                            for (i, l) in ed.lines.iter().enumerate() {
                                let a = user_to_px(ed, l.bbox[0], l.bbox[1]);
                                let b = user_to_px(ed, l.bbox[2], l.bbox[3]);
                                let r = egui::Rect::from_two_pos(to_screen(a), to_screen(b));
                                let pending = ed.edits.iter().any(|e| e.page == ed.page && e.line == i);
                                let col = if Some(i) == ed.selected {
                                    Color32::from_rgb(30, 120, 230)
                                } else if pending {
                                    Color32::from_rgb(230, 140, 20)
                                } else {
                                    Color32::from_rgba_unmultiplied(30, 120, 230, 60)
                                };
                                painter.rect_stroke(r, 1.0, Stroke::new(1.0_f32, col), egui::StrokeKind::Outside);
                                if resp.clicked() {
                                    if let Some(pos) = resp.interact_pointer_pos() {
                                        if r.contains(pos) {
                                            ed.selected = Some(i);
                                            ed.edit_text = ed
                                                .edits
                                                .iter()
                                                .find(|e| e.page == ed.page && e.line == i)
                                                .map(|e| e.text.clone())
                                                .unwrap_or_else(|| l.text.clone());
                                            ed.edit_size = (l.size * 10.0).round() / 10.0;
                                        }
                                    }
                                }
                            }
                        }
                        let mm = 72.0 / 25.4;
                        let px_to_mm = |p: egui::Pos2| (((p.x - rect.min.x) / w) * ed.vis.0 / mm, ((p.y - rect.min.y) / h) * ed.vis.1 / mm);
                        if ed.mode == Mode::Redact {
                            if resp.drag_started() {
                                ed.drag = resp.interact_pointer_pos();
                            }
                            if let (Some(s), Some(cur)) = (ed.drag, resp.interact_pointer_pos()) {
                                let r = egui::Rect::from_two_pos(s, cur);
                                painter.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 120));
                                if resp.drag_stopped() {
                                    let (x0, y0) = px_to_mm(r.min);
                                    let (x1, y1) = px_to_mm(r.max);
                                    if (x1 - x0) > 1.0 && (y1 - y0) > 1.0 {
                                        ed.areas.push(RedactArea {
                                            page: ed.page,
                                            x_mm: x0,
                                            y_mm: y0,
                                            w_mm: x1 - x0,
                                            h_mm: y1 - y0,
                                        });
                                    }
                                    ed.drag = None;
                                }
                            }
                        }
                        if ed.mode == Mode::AddText && resp.clicked() {
                            if let Some(p) = resp.interact_pointer_pos() {
                                ed.add_pos = Some(px_to_mm(p));
                            }
                        }
                        if let (Mode::AddText, Some((x, y))) = (ed.mode, ed.add_pos) {
                            let p = rect.min + egui::vec2(x * mm / ed.vis.0 * w, y * mm / ed.vis.1 * h);
                            painter.circle_filled(p, 4.0, Color32::from_rgb(220, 40, 40));
                        }
                        for a in ed.areas.iter().filter(|a| a.page == ed.page) {
                            let p0 = rect.min + egui::vec2(a.x_mm * mm / ed.vis.0 * w, a.y_mm * mm / ed.vis.1 * h);
                            let p1 = p0 + egui::vec2(a.w_mm * mm / ed.vis.0 * w, a.h_mm * mm / ed.vis.1 * h);
                            painter.rect_filled(egui::Rect::from_two_pos(p0, p1), 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 160));
                        }
                    });
                });
            });
    }
    if !open {
        app.pdf.editor = None;
        return;
    }
    if action_load {
        load_page(app);
    }
    if action_apply {
        apply_changes(app);
    }
    if let Some((page, x, y, text, size)) = action_add {
        if let Some(ed) = app.pdf.editor.as_mut() {
            ed.version += 1;
            let out = ed.path.with_file_name(format!("sua_{}_{}.pdf", std::process::id(), ed.version));
            match pdf::edit::add_text(&ed.path, page, x, y, &text, size, [0.0, 0.0, 0.0], false, &out, None) {
                Ok(()) => {
                    ed.path = out;
                    ed.add_text.clear();
                    ed.add_pos = None;
                    load_page(app);
                }
                Err(e) => app.error(format!("{e:#}")),
            }
        }
    }
    if action_save {
        apply_changes(app);
        if let Some(ed) = &app.pdf.editor {
            if let Some(out) = rfd::FileDialog::new()
                .set_file_name("da_sua.pdf")
                .add_filter("PDF", &["pdf"])
                .save_file()
            {
                match std::fs::copy(&ed.path, &out) {
                    Ok(_) => {
                        app.info(format!("✔ Đã lưu {}", out.display()));
                        crate::app::open_path(&out);
                    }
                    Err(e) => app.error(e.to_string()),
                }
            }
        }
    }
    if action_use {
        apply_changes(app);
        if let Some(ed) = app.pdf.editor.take() {
            app.pdf.files.clear();
            app.pdf.items.clear();
            app.pdf.thumbs.clear();
            crate::pdf_tab::add_file(app, ed.path);
        }
    }
}
