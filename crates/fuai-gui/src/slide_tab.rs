//! Trình chiếu (kiểu PowerPoint): danh sách slide, khung soạn kéo-thả, chủ đề màu, trình chiếu toàn màn hình, AI tạo slide.

use crate::app::App;
use crate::jobs::Msg;
use crate::office_common::{self as oc, OfficeMsg, TexCache};
use crate::theme::{self, ic};
use egui::{Color32, FontId, Key, Painter, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use fuai_core::office::ai as oai;
use fuai_core::office::slides::*;
use std::path::PathBuf;

#[derive(Clone, Copy)]
enum DragKind {
    Move,
    Resize(u8),
}

pub struct SlideState {
    pub deck: Deck,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub cur: usize,
    pub sel: Option<usize>,
    drag: Option<(DragKind, Pos2, (f32, f32, f32, f32))>,
    pub editing: Option<(usize, String)>,
    undo: Vec<Deck>,
    redo: Vec<Deck>,
    clip: Option<Shape>,
    tex: TexCache,
    pub presenting: Option<usize>,
    pub show_ai: bool,
    pub ai_text: String,
    pub ai_count: usize,
    pub busy: bool,
    pub note: String,
}

impl Default for SlideState {
    fn default() -> Self {
        SlideState {
            deck: Deck::default(),
            path: None,
            dirty: false,
            cur: 0,
            sel: None,
            drag: None,
            editing: None,
            undo: vec![],
            redo: vec![],
            clip: None,
            tex: TexCache::default(),
            presenting: None,
            show_ai: true,
            ai_text: String::new(),
            ai_count: 6,
            busy: false,
            note: String::new(),
        }
    }
}

impl SlideState {
    fn snap(&mut self) {
        self.undo.push(self.deck.clone());
        if self.undo.len() > 60 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }
    fn undo(&mut self) {
        if let Some(d) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.deck, d));
            self.fix();
        }
    }
    fn redo(&mut self) {
        if let Some(d) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.deck, d));
            self.fix();
        }
    }
    fn fix(&mut self) {
        if self.deck.slides.is_empty() {
            let s = self.deck.make(Layout::Blank, "", &[]);
            self.deck.slides.push(s);
        }
        self.cur = self.cur.min(self.deck.slides.len() - 1);
        if self.sel.map(|s| s >= self.deck.slides[self.cur].shapes.len()).unwrap_or(false) {
            self.sel = None;
        }
    }
    fn slide_mut(&mut self) -> &mut Slide {
        let i = self.cur.min(self.deck.slides.len() - 1);
        &mut self.deck.slides[i]
    }
    fn shape(&self) -> Option<&Shape> {
        self.sel.and_then(|i| self.deck.slides.get(self.cur)?.shapes.get(i))
    }
    /// Đổi định dạng chữ của khung đang chọn.
    fn para_fmt(&mut self, f: impl Fn(&mut SPara)) {
        let Some(i) = self.sel else { return };
        self.snap();
        if let Some(sh) = self.slide_mut().shapes.get_mut(i) {
            for p in sh.paras.iter_mut() {
                f(p);
            }
        }
    }
    fn add_shape(&mut self, s: Shape) {
        self.snap();
        self.slide_mut().shapes.push(s);
        self.sel = Some(self.deck.slides[self.cur].shapes.len() - 1);
    }
}

// ------------------------------------------------------------------ tệp

pub fn open_path(app: &mut App, p: PathBuf) {
    match Deck::open(&p) {
        Ok(d) => {
            app.slides = SlideState {
                deck: d,
                path: Some(p.clone()),
                ..Default::default()
            };
            app.tab = crate::app::Tab::Slides;
            app.info(format!(
                "✔ Đã mở {}",
                p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
            ));
        }
        Err(e) => app.error(format!("Không mở được: {e:#}")),
    }
}

fn save(app: &mut App, as_new: bool) {
    let path = match (&app.slides.path, as_new) {
        (Some(p), false) if p.extension().map(|e| e == "pptx").unwrap_or(false) => p.clone(),
        _ => {
            let name = oc::file_name(&app.slides.path, "Trình chiếu mới.pptx");
            let stem = name.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or(name);
            let Some(p) = rfd::FileDialog::new()
                .set_file_name(format!("{stem}.pptx"))
                .add_filter("PowerPoint (.pptx)", &["pptx"])
                .add_filter("PDF", &["pdf"])
                .save_file()
            else {
                return;
            };
            p
        }
    };
    match app.slides.deck.save(&path) {
        Ok(()) => {
            if path.extension().map(|e| e == "pptx").unwrap_or(false) {
                app.slides.path = Some(path.clone());
                app.slides.dirty = false;
            }
            app.info(format!("✔ Đã lưu {}", path.display()));
        }
        Err(e) => app.error(format!("Không lưu được: {e:#}")),
    }
}

pub fn on_msg(app: &mut App, m: OfficeMsg) {
    let st = &mut app.slides;
    st.busy = false;
    match m {
        OfficeMsg::Deck { deck, append } => {
            st.snap();
            let n = deck.slides.len();
            if append {
                st.deck.slides.extend(deck.slides);
                st.cur = st.deck.slides.len() - n;
            } else {
                st.deck = deck;
                st.cur = 0;
            }
            st.sel = None;
            st.note = format!("✔ Đã tạo {n} slide");
        }
        OfficeMsg::SlideText { slide, shape, text } => {
            if let Some(sh) = st.deck.slides.get(slide).and_then(|s| s.shapes.get(shape)).cloned() {
                st.snap();
                let mut sh = sh;
                sh.set_text(&text);
                st.deck.slides[slide].shapes[shape] = sh;
            }
            st.note = "✔ AI đã viết lại nội dung".into();
        }
        OfficeMsg::Error(e) => st.note = format!("⚠ {e}"),
        _ => {}
    }
}

// ------------------------------------------------------------------ vẽ slide

fn shape_rect(sh: &Shape, origin: Pos2, k: f32) -> Rect {
    Rect::from_min_size(
        origin + Vec2::new(sh.x * k, sh.y * k),
        Vec2::new(sh.w.max(1.0) * k, sh.h.max(1.0) * k),
    )
}

pub fn render_slide(painter: &Painter, rect: Rect, deck: &Deck, slide: &Slide, tex: &mut TexCache, skip: Option<usize>) {
    let k = rect.width() / deck.width;
    painter.rect_filled(rect, 0.0, oc::c32(deck.slide_bg(slide)));
    let th = deck.theme();
    for (i, sh) in slide.shapes.iter().enumerate() {
        let r = shape_rect(sh, rect.min, k);
        if let Some(img) = &sh.image {
            match tex.get(painter.ctx(), img) {
                Some(t) => {
                    painter.image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                None => {
                    painter.rect_filled(r, 0.0, Color32::from_gray(200));
                }
            }
            continue;
        }
        if let Some(f) = sh.fill {
            match sh.geom {
                Geom::Ellipse => {
                    painter.add(egui::Shape::ellipse_filled(r.center(), r.size() / 2.0, oc::c32(f)));
                }
                Geom::RoundRect => {
                    painter.rect_filled(r, 10.0 * k, oc::c32(f));
                }
                Geom::Rect => {
                    painter.rect_filled(r, 0.0, oc::c32(f));
                }
            }
        }
        if let Some(l) = sh.line {
            let s = Stroke::new((1.5 * k).max(0.5), oc::c32(l));
            match sh.geom {
                Geom::Ellipse => {
                    painter.add(egui::Shape::ellipse_stroke(r.center(), r.size() / 2.0, s));
                }
                g => {
                    painter.rect_stroke(r, if g == Geom::RoundRect { 10.0 * k } else { 0.0 }, s, egui::StrokeKind::Inside);
                }
            }
        }
        if Some(i) == skip {
            continue;
        }
        let pad = 7.2 * k;
        let inner = r.shrink2(Vec2::new(pad, 3.6 * k));
        let mut galleys = vec![];
        let mut total = 0.0;
        for p in &sh.paras {
            let col = p
                .color
                .map(oc::c32)
                .unwrap_or_else(|| oc::c32(if sh.role == Role::Title { th.title } else { th.text }));
            let (fam, fake_it) = oc::doc_family("Arial", p.bold, p.italic);
            let size = (p.size * k).max(1.0);
            let indent = p.level as f32 * 36.0 * k;
            let bullet = if p.bullet { "•  " } else { "" };
            let mut job = egui::text::LayoutJob::single_section(
                format!("{bullet}{}", if p.text.is_empty() { " " } else { &p.text }),
                egui::TextFormat {
                    font_id: FontId::new(size, fam),
                    color: col,
                    italics: fake_it,
                    underline: if p.underline {
                        Stroke::new((k).max(0.5), col)
                    } else {
                        Stroke::NONE
                    },
                    line_height: Some(size * 1.18),
                    ..Default::default()
                },
            );
            job.wrap.max_width = (inner.width() - indent).max(4.0);
            job.halign = match p.align {
                TAlign::Left => egui::Align::LEFT,
                TAlign::Center => egui::Align::Center,
                TAlign::Right => egui::Align::RIGHT,
            };
            let g = painter.ctx().fonts(|f| f.layout_job(job));
            total += g.size().y + size * 0.25;
            galleys.push((g, indent, p.align));
        }
        let mut y = if sh.v_center { inner.center().y - total / 2.0 } else { inner.top() };
        let clip = painter.clip_rect();
        let pt = painter.with_clip_rect(clip.intersect(r.expand(2.0)));
        for (g, indent, align) in galleys {
            let x = match align {
                TAlign::Left => inner.left() + indent,
                TAlign::Center => inner.center().x,
                TAlign::Right => inner.right(),
            };
            let h = g.size().y;
            let gap = g.rows.first().map(|r| r.height() * 0.2).unwrap_or(0.0);
            pt.galley(Pos2::new(x, y), g, Color32::BLACK);
            y += h + gap;
        }
    }
}

// ------------------------------------------------------------------ giao diện

pub fn ui(app: &mut App, ctx: &egui::Context) {
    if app.slides.presenting.is_some() {
        present(app, ctx);
        return;
    }
    let p = theme::palette(app.dark);
    thumbs(app, ctx, &p);
    if app.slides.show_ai {
        ai_panel(app, ctx, &p);
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::same(12)))
        .show(ctx, |ui| {
            toolbar(app, ui);
            ui.add_space(8.0);
            let notes_h = 70.0;
            let avail = ui.available_size() - Vec2::new(0.0, notes_h + 30.0);
            canvas(app, ui, avail);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(theme::muted(
                    ui,
                    &format!(
                        "Slide {}/{}  ·  {}{}",
                        app.slides.cur + 1,
                        app.slides.deck.slides.len(),
                        oc::file_name(&app.slides.path, "Trình chiếu mới"),
                        if app.slides.dirty { " •" } else { "" }
                    ),
                ));
                if app.slides.busy {
                    ui.spinner();
                }
                let n = &app.slides.note;
                if !n.is_empty() {
                    ui.label(
                        RichText::new(n)
                            .size(12.5)
                            .color(if n.starts_with('⚠') { p.danger } else { p.success }),
                    );
                }
            });
            let cur = app.slides.cur;
            let mut notes = app.slides.deck.slides[cur].notes.clone();
            if ui
                .add(
                    egui::TextEdit::multiline(&mut notes)
                        .hint_text("Ghi chú cho người trình bày…")
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                app.slides.deck.slides[cur].notes = notes;
                app.slides.dirty = true;
            }
        });
    keys(app, ctx);
}

fn toolbar(app: &mut App, ui: &mut egui::Ui) {
    let shape = app.slides.shape().cloned();
    let fp = shape.as_ref().and_then(|s| s.paras.first().cloned());
    oc::toolbar_frame(ui, |ui| {
        if oc::tool_btn(ui, ic::FILE_PLUS, "Bài trình chiếu mới", true) {
            let theme = app.slides.deck.theme;
            app.slides = SlideState::default();
            app.slides.deck.set_theme(theme);
        }
        if oc::tool_btn(ui, ic::FOLDER_OPEN, "Mở (.pptx, .ppt)", true) {
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("Trình chiếu", &["pptx", "ppt", "odp"])
                .pick_file()
            {
                open_path(app, p);
            }
        }
        if oc::tool_btn(ui, ic::FLOPPY_DISK, "Lưu (Ctrl+S)", true) {
            save(app, false);
        }
        if oc::tool_btn(ui, ic::EXPORT, "Lưu thành… (.pptx, .pdf)", true) {
            save(app, true);
        }
        oc::sep(ui);
        if oc::tool_btn(ui, ic::ARROW_COUNTER_CLOCKWISE, "Hoàn tác (Ctrl+Z)", !app.slides.undo.is_empty()) {
            app.slides.undo();
        }
        if oc::tool_btn(ui, ic::ARROW_CLOCKWISE, "Làm lại (Ctrl+Y)", !app.slides.redo.is_empty()) {
            app.slides.redo();
        }
        oc::sep(ui);
        ui.menu_button(RichText::new(format!("{}  Slide", ic::PLUS)).size(14.0), |ui| {
            for l in Layout::ALL {
                if ui.button(l.label()).clicked() {
                    let st = &mut app.slides;
                    st.snap();
                    let s = match l {
                        Layout::Title => st.deck.make(l, "Tiêu đề", &["Phụ đề"]),
                        Layout::Content => st.deck.make(l, "Tiêu đề slide", &["Ý thứ nhất", "Ý thứ hai"]),
                        Layout::TwoColumn => st.deck.make(l, "Tiêu đề slide", &["Cột trái", "Cột phải"]),
                        Layout::Section => st.deck.make(l, "Phần mới", &[]),
                        Layout::Blank => st.deck.make(l, "", &[]),
                    };
                    st.deck.slides.insert(st.cur + 1, s);
                    st.cur += 1;
                    st.sel = None;
                    ui.close_menu();
                }
            }
        })
        .response
        .on_hover_text("Thêm slide");
        if oc::tool_btn(ui, ic::TEXTBOX, "Thêm khung chữ", true) {
            let d = &app.slides.deck;
            let t = d.theme();
            let s = Shape::text_box(
                d.width * 0.3,
                d.height * 0.4,
                d.width * 0.4,
                d.height * 0.12,
                Role::Other,
                vec![SPara {
                    color: Some(t.text),
                    ..SPara::new("Nhập nội dung", 24.0)
                }],
            );
            app.slides.add_shape(s);
            let i = app.slides.sel.unwrap();
            app.slides.editing = Some((i, "Nhập nội dung".into()));
        }
        if oc::tool_btn(ui, ic::IMAGE, "Chèn ảnh", true) {
            if let Some(f) = rfd::FileDialog::new().add_filter("Ảnh", &["png", "jpg", "jpeg", "gif"]).pick_file() {
                if let Ok(b) = std::fs::read(f) {
                    let s = image_shape(b, &app.slides.deck);
                    app.slides.add_shape(s);
                }
            }
        }
        ui.menu_button(RichText::new(ic::SHAPES).size(17.0), |ui| {
            for (g, l) in [
                (Geom::Rect, "Hình chữ nhật"),
                (Geom::RoundRect, "Hình bo góc"),
                (Geom::Ellipse, "Hình tròn / elip"),
            ] {
                if ui.button(l).clicked() {
                    let d = &app.slides.deck;
                    let t = d.theme();
                    let mut s = Shape::text_box(
                        d.width * 0.35,
                        d.height * 0.35,
                        d.width * 0.3,
                        d.height * 0.25,
                        Role::Other,
                        vec![SPara {
                            color: Some([255, 255, 255]),
                            align: TAlign::Center,
                            ..SPara::new("", 20.0)
                        }],
                    );
                    s.geom = g;
                    s.fill = Some(t.accent);
                    s.v_center = true;
                    app.slides.add_shape(s);
                    ui.close_menu();
                }
            }
        })
        .response
        .on_hover_text("Chèn hình");
        oc::sep(ui);
        let has_text = shape.as_ref().map(|s| s.image.is_none()).unwrap_or(false);
        if let Some(fp) = fp.clone().filter(|_| has_text) {
            let mut size = fp.size;
            egui::ComboBox::from_id_salt("sl_size")
                .width(46.0)
                .selected_text(format!("{}", size.round()))
                .show_ui(ui, |ui| {
                    for s in [12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0, 40.0, 44.0, 54.0, 60.0, 72.0] {
                        ui.selectable_value(&mut size, s, format!("{s}"));
                    }
                });
            if (size - fp.size).abs() > 0.01 {
                app.slides.para_fmt(|p| p.size = size);
            }
            if oc::tool_btn(ui, ic::TEXT_AA, "Chữ to hơn", true) {
                app.slides.para_fmt(|p| p.size = (p.size + 2.0).min(120.0));
            }
            if oc::tool_toggle(ui, ic::TEXT_B, "Đậm", fp.bold) {
                app.slides.para_fmt(|p| p.bold = !fp.bold);
            }
            if oc::tool_toggle(ui, ic::TEXT_ITALIC, "Nghiêng", fp.italic) {
                app.slides.para_fmt(|p| p.italic = !fp.italic);
            }
            if oc::tool_toggle(ui, ic::TEXT_UNDERLINE, "Gạch chân", fp.underline) {
                app.slides.para_fmt(|p| p.underline = !fp.underline);
            }
            if let Some(c) = oc::color_button(ui, ic::TEXT_A_UNDERLINE, "Màu chữ", fp.color, "Theo chủ đề") {
                app.slides.para_fmt(|p| p.color = c);
            }
            for (a, icn, tip) in [
                (TAlign::Left, ic::TEXT_ALIGN_LEFT, "Căn trái"),
                (TAlign::Center, ic::TEXT_ALIGN_CENTER, "Căn giữa"),
                (TAlign::Right, ic::TEXT_ALIGN_RIGHT, "Căn phải"),
            ] {
                if oc::tool_toggle(ui, icn, tip, fp.align == a) {
                    app.slides.para_fmt(|p| p.align = a);
                }
            }
            if oc::tool_toggle(ui, ic::LIST_BULLETS, "Gạch đầu dòng", fp.bullet) {
                app.slides.para_fmt(|p| p.bullet = !fp.bullet);
            }
        }
        if let Some(sh) = shape.clone() {
            if let Some(c) = oc::color_button(ui, ic::PAINT_BUCKET, "Màu nền khung", sh.fill, "Không màu") {
                let i = app.slides.sel.unwrap();
                app.slides.snap();
                app.slides.slide_mut().shapes[i].fill = c;
            }
            if let Some(c) = oc::color_button(ui, ic::SQUARE, "Viền khung", sh.line, "Không viền") {
                let i = app.slides.sel.unwrap();
                app.slides.snap();
                app.slides.slide_mut().shapes[i].line = c;
            }
            if oc::tool_btn(ui, ic::STACK_PLUS, "Đưa lên trên cùng", true) {
                let i = app.slides.sel.unwrap();
                app.slides.snap();
                let s = app.slides.slide_mut().shapes.remove(i);
                app.slides.slide_mut().shapes.push(s);
                app.slides.sel = Some(app.slides.deck.slides[app.slides.cur].shapes.len() - 1);
            }
            if oc::tool_btn(ui, ic::STACK_MINUS, "Đưa xuống dưới cùng", true) {
                let i = app.slides.sel.unwrap();
                app.slides.snap();
                let s = app.slides.slide_mut().shapes.remove(i);
                app.slides.slide_mut().shapes.insert(0, s);
                app.slides.sel = Some(0);
            }
            if oc::tool_btn(ui, ic::TRASH, "Xóa khung (Delete)", true) {
                let i = app.slides.sel.unwrap();
                app.slides.snap();
                app.slides.slide_mut().shapes.remove(i);
                app.slides.sel = None;
            }
            oc::sep(ui);
        }
        ui.menu_button(RichText::new(ic::PALETTE).size(17.0), |ui| {
            ui.label(theme::muted(ui, "Chủ đề màu"));
            for (i, t) in THEMES.iter().enumerate() {
                ui.horizontal(|ui| {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(54.0, 30.0), Sense::click());
                    ui.painter().rect_filled(r, 4.0, oc::c32(t.bg));
                    ui.painter()
                        .rect_stroke(r, 4.0, Stroke::new(1.0_f32, Color32::from_gray(180)), egui::StrokeKind::Inside);
                    ui.painter().text(
                        r.left_center() + Vec2::new(6.0, -4.0),
                        egui::Align2::LEFT_CENTER,
                        "Aa",
                        FontId::proportional(12.0),
                        oc::c32(t.title),
                    );
                    ui.painter().rect_filled(
                        Rect::from_min_size(r.left_bottom() + Vec2::new(6.0, -8.0), Vec2::new(26.0, 3.0)),
                        1.0,
                        oc::c32(t.accent),
                    );
                    let l = ui.selectable_label(app.slides.deck.theme == i, t.name);
                    if resp.clicked() || l.clicked() {
                        app.slides.snap();
                        app.slides.deck.set_theme(i);
                        ui.close_menu();
                    }
                });
            }
            ui.separator();
            let cur_bg = app.slides.deck.slides[app.slides.cur].bg;
            if let Some(c) = oc::color_button(ui, ic::PAINT_ROLLER, "Màu nền slide này", cur_bg, "Theo chủ đề") {
                app.slides.snap();
                app.slides.slide_mut().bg = c;
            }
            ui.label(theme::muted(ui, "↑ màu nền riêng cho slide đang chọn"));
        })
        .response
        .on_hover_text("Chủ đề màu, nền slide");
        oc::sep(ui);
        ({
            if oc::tool_toggle(ui, ic::SPARKLE, "Trợ lý AI", app.slides.show_ai) {
                app.slides.show_ai = !app.slides.show_ai;
            }
            if theme::primary_button(ui, ic::PRESENTATION, "Trình chiếu", true)
                .on_hover_text("F5: từ đầu · Shift+F5: từ slide này")
                .clicked()
            {
                start_present(app, ui.ctx(), app.slides.cur);
            }
        });
    });
}

fn start_present(app: &mut App, ctx: &egui::Context, from: usize) {
    app.slides.editing = None;
    app.slides.presenting = Some(from.min(app.slides.deck.slides.len() - 1));
    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
}

fn thumbs(app: &mut App, ctx: &egui::Context, p: &theme::Palette) {
    egui::SidePanel::left("slide_thumbs")
        .resizable(false)
        .exact_width(196.0)
        .frame(
            egui::Frame::new()
                .fill(p.bg)
                .inner_margin(egui::Margin::same(10))
                .stroke(Stroke::new(1.0_f32, p.border)),
        )
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let w = 150.0;
                let h = w * app.slides.deck.height / app.slides.deck.width;
                let n = app.slides.deck.slides.len();
                let mut action: Option<(usize, u8)> = None;
                for i in 0..n {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [16.0, h],
                            egui::Label::new(RichText::new(format!("{}", i + 1)).size(11.5).color(p.muted)),
                        );
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
                        let painter = ui.painter_at(r);
                        let deck = app.slides.deck.clone();
                        render_slide(&painter, r, &deck, &deck.slides[i], &mut app.slides.tex, None);
                        let sel = i == app.slides.cur;
                        ui.painter().rect_stroke(
                            r,
                            3.0,
                            Stroke::new(if sel { 2.5_f32 } else { 1.0_f32 }, if sel { p.accent } else { p.border }),
                            egui::StrokeKind::Outside,
                        );
                        if resp.clicked() {
                            app.slides.cur = i;
                            app.slides.sel = None;
                            app.slides.editing = None;
                        }
                        resp.context_menu(|ui| {
                            for (k, l) in [(0u8, "Nhân bản"), (1, "Lên trên"), (2, "Xuống dưới"), (3, "Xóa slide")] {
                                if ui.button(l).clicked() {
                                    action = Some((i, k));
                                    ui.close_menu();
                                }
                            }
                        });
                    });
                    ui.add_space(8.0);
                }
                if let Some((i, k)) = action {
                    let st = &mut app.slides;
                    st.snap();
                    match k {
                        0 => {
                            let s = st.deck.slides[i].clone();
                            st.deck.slides.insert(i + 1, s);
                            st.cur = i + 1;
                        }
                        1 if i > 0 => {
                            st.deck.slides.swap(i, i - 1);
                            st.cur = i - 1;
                        }
                        2 if i + 1 < st.deck.slides.len() => {
                            st.deck.slides.swap(i, i + 1);
                            st.cur = i + 1;
                        }
                        3 => {
                            st.deck.slides.remove(i);
                            st.fix();
                        }
                        _ => {}
                    }
                    st.sel = None;
                }
                if ui
                    .add_sized([w + 20.0, 32.0], egui::Button::new(format!("{}  Thêm slide", ic::PLUS)))
                    .clicked()
                {
                    let st = &mut app.slides;
                    st.snap();
                    let s = st.deck.make(Layout::Content, "Tiêu đề slide", &["Nội dung"]);
                    st.deck.slides.insert(st.cur + 1, s);
                    st.cur += 1;
                }
            });
        });
}

fn hit(slide: &Slide, origin: Pos2, k: f32, pos: Pos2) -> Option<usize> {
    slide
        .shapes
        .iter()
        .enumerate()
        .rev()
        .find(|(_, s)| shape_rect(s, origin, k).expand(3.0).contains(pos))
        .map(|(i, _)| i)
}

fn canvas(app: &mut App, ui: &mut egui::Ui, avail: Vec2) {
    let st = &mut app.slides;
    let deck_w = st.deck.width;
    let deck_h = st.deck.height;
    let k = (avail.x / deck_w).min(avail.y / deck_h).max(0.2);
    let size = Vec2::new(deck_w * k, deck_h * k);
    let (outer, _) = ui.allocate_exact_size(Vec2::new(avail.x, size.y), Sense::hover());
    let rect = Rect::from_center_size(outer.center(), size);
    let resp = ui.interact(rect, egui::Id::new("slide_canvas"), Sense::click_and_drag());
    let painter = ui.painter_at(outer);
    painter.rect_filled(rect.translate(Vec2::new(0.0, 3.0)), 2.0, Color32::from_black_alpha(40));
    let deck = st.deck.clone();
    let slide = &deck.slides[st.cur];
    let editing_idx = st.editing.as_ref().map(|e| e.0);
    render_slide(&painter, rect, &deck, slide, &mut st.tex, editing_idx);
    // gợi ý khung trống
    for sh in &slide.shapes {
        if sh.image.is_none() && sh.fill.is_none() && sh.line.is_none() && sh.paras.iter().all(|p| p.text.is_empty()) {
            let r = shape_rect(sh, rect.min, k);
            painter.rect_stroke(r, 0.0, Stroke::new(1.0_f32, Color32::from_gray(170)), egui::StrokeKind::Inside);
            painter.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "Bấm đúp để nhập chữ",
                FontId::proportional(13.0),
                Color32::from_gray(150),
            );
        }
    }
    let accent = theme::pal(ui).accent;
    // khung đang chọn + tay nắm
    let handles = |r: Rect| [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()];
    if let Some(i) = st.sel {
        if let Some(sh) = slide.shapes.get(i) {
            let r = shape_rect(sh, rect.min, k);
            painter.rect_stroke(r, 0.0, Stroke::new(1.5_f32, accent), egui::StrokeKind::Outside);
            for h in handles(r) {
                painter.rect_filled(Rect::from_center_size(h, Vec2::splat(9.0)), 2.0, Color32::WHITE);
                painter.rect_stroke(
                    Rect::from_center_size(h, Vec2::splat(9.0)),
                    2.0,
                    Stroke::new(1.5_f32, accent),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
    let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
    // con trỏ chuột
    if let (Some(pos), Some(i)) = (resp.hover_pos(), st.sel) {
        if let Some(sh) = slide.shapes.get(i) {
            let r = shape_rect(sh, rect.min, k);
            if handles(r).iter().any(|h| h.distance(pos) < 8.0) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            } else if r.contains(pos) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            }
        }
    }
    if resp.drag_started() {
        if let Some(pos) = pointer {
            let mut kind = None;
            if let Some(i) = st.sel {
                if let Some(sh) = slide.shapes.get(i) {
                    let r = shape_rect(sh, rect.min, k);
                    if let Some(h) = handles(r).iter().position(|h| h.distance(pos) < 9.0) {
                        kind = Some(DragKind::Resize(h as u8));
                    } else if r.contains(pos) {
                        kind = Some(DragKind::Move);
                    }
                }
            }
            if kind.is_none() {
                st.sel = hit(slide, rect.min, k, pos);
                if st.sel.is_some() {
                    kind = Some(DragKind::Move);
                }
            }
            if let (Some(kd), Some(i)) = (kind, st.sel) {
                let sh = &slide.shapes[i];
                st.snap();
                st.drag = Some((kd, pos, (sh.x, sh.y, sh.w, sh.h)));
                st.editing = None;
            }
        }
    }
    if let (Some((kd, start, (x0, y0, w0, h0))), Some(pos), Some(i)) = (st.drag, pointer, st.sel) {
        let d = (pos - start) / k;
        let keep_ratio =
            ui.input(|inp| inp.modifiers.shift) || deck.slides[st.cur].shapes.get(i).map(|s| s.image.is_some()).unwrap_or(false);
        if let Some(sh) = st.deck.slides[st.cur].shapes.get_mut(i) {
            match kd {
                DragKind::Move => {
                    sh.x = (x0 + d.x).clamp(-w0 + 10.0, deck_w - 10.0);
                    sh.y = (y0 + d.y).clamp(-h0 + 10.0, deck_h - 10.0);
                }
                DragKind::Resize(h) => {
                    let (mut x, mut y) = (x0, y0);
                    let w = if h == 0 || h == 2 {
                        x = x0 + d.x;
                        w0 - d.x
                    } else {
                        w0 + d.x
                    };
                    let mut hh = if h == 0 || h == 1 {
                        y = y0 + d.y;
                        h0 - d.y
                    } else {
                        h0 + d.y
                    };
                    if keep_ratio && w0 > 0.0 {
                        let ratio = h0 / w0;
                        let nh = w * ratio;
                        if h == 0 || h == 1 {
                            y = y0 + h0 - nh;
                        }
                        hh = nh;
                    }
                    if w > 8.0 && hh > 4.0 {
                        sh.x = x;
                        sh.y = y;
                        sh.w = w;
                        sh.h = hh;
                    }
                }
            }
        }
        if resp.drag_stopped() {
            st.drag = None;
            // bỏ bản lưu hoàn tác nếu không thay đổi gì
            if let Some(last) = st.undo.last() {
                if *last == st.deck {
                    st.undo.pop();
                }
            }
        }
    }
    if resp.clicked() {
        if let Some(pos) = pointer {
            if let Some((i, text)) = st.editing.take() {
                commit_text(st, i, &text);
            }
            st.sel = hit(&st.deck.slides[st.cur], rect.min, k, pos);
        }
    }
    if resp.double_clicked() {
        if let Some(pos) = pointer {
            if let Some(i) = hit(&st.deck.slides[st.cur], rect.min, k, pos) {
                let sh = &st.deck.slides[st.cur].shapes[i];
                if sh.image.is_none() {
                    st.sel = Some(i);
                    st.editing = Some((i, sh.text()));
                }
            }
        }
    }
    // ô sửa chữ đặt đúng vị trí khung
    if let Some((i, mut text)) = st.editing.clone() {
        if let Some(sh) = st.deck.slides[st.cur].shapes.get(i).cloned() {
            let r = shape_rect(&sh, rect.min, k);
            let fp = sh.paras.first().cloned().unwrap_or_else(|| SPara::new("", 20.0));
            let th = st.deck.theme();
            let col = fp
                .color
                .map(oc::c32)
                .unwrap_or_else(|| oc::c32(if sh.role == Role::Title { th.title } else { th.text }));
            let (fam, _) = oc::doc_family("Arial", fp.bold, false);
            let id = egui::Id::new(("slide_edit", st.cur, i));
            let te = egui::TextEdit::multiline(&mut text)
                .id(id)
                .frame(false)
                .font(FontId::new((fp.size * k).max(8.0), fam))
                .text_color(col)
                .horizontal_align(match fp.align {
                    TAlign::Left => egui::Align::LEFT,
                    TAlign::Center => egui::Align::Center,
                    TAlign::Right => egui::Align::RIGHT,
                })
                .margin(egui::Margin::symmetric((7.2 * k) as i8, (3.6 * k) as i8))
                .desired_width(r.width())
                .background_color(Color32::from_rgba_unmultiplied(255, 255, 255, 12));
            let out = ui.put(r, te);
            if !out.has_focus() && !out.lost_focus() {
                out.request_focus();
            }
            painter.rect_stroke(r, 0.0, Stroke::new(1.5_f32, accent), egui::StrokeKind::Outside);
            if ui.input(|inp| inp.key_pressed(Key::Escape)) || (out.lost_focus() && !ui.input(|inp| inp.pointer.any_pressed())) {
                commit_text(st, i, &text);
                st.editing = None;
            } else {
                st.editing = Some((i, text));
            }
        } else {
            st.editing = None;
        }
    }
}

fn commit_text(st: &mut SlideState, i: usize, text: &str) {
    let cur = st.cur;
    if let Some(sh) = st.deck.slides[cur].shapes.get(i) {
        if sh.text() != text {
            st.snap();
            st.deck.slides[cur].shapes[i].set_text(text);
        }
    }
}

fn keys(app: &mut App, ctx: &egui::Context) {
    let (save_k, f5, sf5) = ctx.input(|i| {
        (
            i.modifiers.command && i.key_pressed(Key::S),
            i.key_pressed(Key::F5) && !i.modifiers.shift,
            i.key_pressed(Key::F5) && i.modifiers.shift,
        )
    });
    if save_k {
        save(app, false);
    }
    if f5 {
        start_present(app, ctx, 0);
        return;
    }
    if sf5 {
        start_present(app, ctx, app.slides.cur);
        return;
    }
    let st = &mut app.slides;
    let typing = ctx.memory(|m| m.focused().is_some()) || st.editing.is_some();
    if typing {
        return;
    }
    let events = ctx.input(|i| i.events.clone());
    for e in events {
        match e {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let cmd = modifiers.command;
                let step = if modifiers.shift { 10.0 } else { 2.0 };
                match (key, st.sel) {
                    (Key::Delete | Key::Backspace, Some(i)) => {
                        st.snap();
                        st.slide_mut().shapes.remove(i);
                        st.sel = None;
                    }
                    (Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown, Some(i)) => {
                        let (dx, dy) = match key {
                            Key::ArrowLeft => (-step, 0.0),
                            Key::ArrowRight => (step, 0.0),
                            Key::ArrowUp => (0.0, -step),
                            _ => (0.0, step),
                        };
                        let s = &mut st.slide_mut().shapes[i];
                        s.x += dx;
                        s.y += dy;
                        st.dirty = true;
                    }
                    (Key::PageDown, _) | (Key::ArrowDown, None) => {
                        st.cur = (st.cur + 1).min(st.deck.slides.len() - 1);
                        st.sel = None;
                    }
                    (Key::PageUp, _) | (Key::ArrowUp, None) => {
                        st.cur = st.cur.saturating_sub(1);
                        st.sel = None;
                    }
                    (Key::Enter | Key::F2, Some(i)) => {
                        let sh = &st.deck.slides[st.cur].shapes[i];
                        if sh.image.is_none() {
                            st.editing = Some((i, sh.text()));
                        }
                    }
                    (Key::Z, _) if cmd => st.undo(),
                    (Key::Y, _) if cmd => st.redo(),
                    (Key::D, Some(i)) if cmd => {
                        st.snap();
                        let mut s = st.deck.slides[st.cur].shapes[i].clone();
                        s.x += 12.0;
                        s.y += 12.0;
                        st.slide_mut().shapes.push(s);
                        st.sel = Some(st.deck.slides[st.cur].shapes.len() - 1);
                    }
                    (Key::Escape, _) => st.sel = None,
                    _ => {}
                }
            }
            egui::Event::Copy => {
                if let Some(s) = st.shape().cloned() {
                    st.clip = Some(s);
                }
            }
            egui::Event::Paste(_) => {
                if let Some(mut s) = st.clip.clone() {
                    s.x += 16.0;
                    s.y += 16.0;
                    st.add_shape(s);
                }
            }
            _ => {}
        }
    }
}

fn present(app: &mut App, ctx: &egui::Context) {
    let st = &mut app.slides;
    let n = st.deck.slides.len();
    let mut idx = st.presenting.unwrap_or(0).min(n - 1);
    let (next, prev, exit, click) = ctx.input(|i| {
        (
            i.key_pressed(Key::ArrowRight)
                || i.key_pressed(Key::Space)
                || i.key_pressed(Key::PageDown)
                || i.key_pressed(Key::ArrowDown)
                || i.key_pressed(Key::Enter),
            i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::PageUp) || i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::Backspace),
            i.key_pressed(Key::Escape),
            i.pointer.primary_clicked(),
        )
    });
    if exit || ((next || click) && idx + 1 >= n) {
        st.presenting = None;
        st.cur = idx;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        return;
    }
    if next || click {
        idx += 1;
    }
    if prev {
        idx = idx.saturating_sub(1);
    }
    st.presenting = Some(idx);
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(Color32::BLACK))
        .show(ctx, |ui| {
            let avail = ui.max_rect();
            let k = (avail.width() / st.deck.width).min(avail.height() / st.deck.height);
            let rect = Rect::from_center_size(avail.center(), Vec2::new(st.deck.width * k, st.deck.height * k));
            let deck = st.deck.clone();
            render_slide(ui.painter(), rect, &deck, &deck.slides[idx], &mut st.tex, None);
            ui.painter().text(
                avail.right_bottom() - Vec2::new(16.0, 12.0),
                egui::Align2::RIGHT_BOTTOM,
                format!("{}/{}  ·  Esc để thoát", idx + 1, n),
                FontId::proportional(12.0),
                Color32::from_gray(110),
            );
        });
}

// ------------------------------------------------------------------ AI

fn ai_panel(app: &mut App, ctx: &egui::Context, p: &theme::Palette) {
    egui::SidePanel::right("slide_ai")
        .resizable(false)
        .exact_width(290.0)
        .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::same(14)).stroke(Stroke::new(1.0_f32, p.border)))
        .show(ctx, |ui| {
            let ready = app.ai.connected && app.ai_cfg.enabled;
            oc::ai_panel_header(ui, ready);
            egui::ScrollArea::vertical().show(ui, |ui| {
                theme::card(ui, |ui| {
                    theme::section(ui, ic::MAGIC_WAND, "Tạo bài trình chiếu");
                    oc::prompt_box(ui, &mut app.slides.ai_text, "Chủ đề, VD: Báo cáo kết quả tuyển sinh 2026 của trường\n\nHoặc dán dàn ý:\nGiới thiệu\n- Mục tiêu\n- Phạm vi\nKết quả\n- …", 6);
                    ui.horizontal(|ui| {
                        ui.label(theme::muted(ui, "Số slide"));
                        ui.add(egui::Slider::new(&mut app.slides.ai_count, 3..=15));
                    });
                    let has = !app.slides.ai_text.trim().is_empty();
                    let busy = app.slides.busy;
                    ui.horizontal_wrapped(|ui| {
                        if theme::primary_button(ui, ic::SPARKLE, "AI soạn", has && ready && !busy).on_disabled_hover_text("Cần bật AI").clicked() {
                            let c = app.ai_ready().unwrap();
                            let topic = app.slides.ai_text.clone();
                            let n = app.slides.ai_count;
                            let theme = app.slides.deck.theme;
                            let replace = app.slides.deck.slides.len() <= 1 && !app.slides.dirty;
                            app.slides.busy = true;
                            app.jobs.spawn("AI đang soạn slide…", move |tx| {
                                match oai::generate_slides(&c, &topic, n) {
                                    Ok(plans) => tx.send(Msg::Office(OfficeMsg::Deck { deck: oai::build_deck(&plans, theme), append: !replace }))?,
                                    Err(e) => tx.send(Msg::Office(OfficeMsg::Error(format!("{e:#}"))))?,
                                }
                                Ok(())
                            });
                        }
                        if theme::button(ui, ic::LIST_BULLETS, "Từ dàn ý", has && !busy).on_hover_text("Mỗi dòng là một slide, dòng bắt đầu bằng - là ý con. Không cần AI.").clicked() {
                            let plans = oai::outline_to_slides(&app.slides.ai_text);
                            let replace = app.slides.deck.slides.len() <= 1 && !app.slides.dirty;
                            let d = oai::build_deck(&plans, app.slides.deck.theme);
                            on_msg(app, OfficeMsg::Deck { deck: d, append: !replace });
                        }
                    });
                });
                ui.add_space(10.0);
                theme::card(ui, |ui| {
                    theme::section(ui, ic::PEN_NIB, "Slide đang chọn");
                    let target = {
                        let st = &app.slides;
                        let s = &st.deck.slides[st.cur];
                        st.sel.filter(|i| s.shapes.get(*i).map(|x| x.image.is_none()).unwrap_or(false)).or_else(|| s.shapes.iter().position(|x| x.role == Role::Body)).or_else(|| s.shapes.iter().position(|x| x.image.is_none() && !x.text().trim().is_empty()))
                    };
                    if target.is_none() {
                        ui.label(theme::muted(ui, "Chọn một khung chữ"));
                    }
                    ui.horizontal_wrapped(|ui| {
                        for (label, how) in [
                            ("Viết gọn ý", "Viết lại thành các gạch đầu dòng ngắn gọn (dưới 12 từ mỗi ý), mỗi ý một dòng, không thêm ký hiệu đầu dòng."),
                            ("Thêm ý", "Giữ các ý hiện có và bổ sung 2 ý liên quan, mỗi ý một dòng, không thêm ký hiệu đầu dòng."),
                            ("Sửa chính tả", "Sửa chính tả, giữ nguyên số dòng."),
                            ("Dịch tiếng Anh", "Dịch sang tiếng Anh, giữ nguyên số dòng."),
                        ] {
                            if ui.add_enabled(target.is_some() && ready && !app.slides.busy, egui::Button::new(label)).clicked() {
                                let i = target.unwrap();
                                let slide = app.slides.cur;
                                let s = &app.slides.deck.slides[slide];
                                let title = s.shapes.iter().find(|x| x.role == Role::Title).map(|x| x.text()).unwrap_or_default();
                                let text = s.shapes[i].text();
                                let c = app.ai_ready().unwrap();
                                app.slides.busy = true;
                                app.jobs.spawn("AI đang viết…", move |tx| {
                                    let input = if title.is_empty() { text } else { format!("(Tiêu đề slide: {title})\n{text}") };
                                    match oai::rewrite(&c, &input, how) {
                                        Ok(t) => {
                                            let t = t.lines().filter(|l| !l.starts_with("(Tiêu đề")).map(|l| l.trim_start_matches(['-', '•', '*', ' '])).collect::<Vec<_>>().join("\n");
                                            tx.send(Msg::Office(OfficeMsg::SlideText { slide, shape: i, text: t }))?
                                        }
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
                        "Bấm đúp vào khung để sửa chữ",
                        "Kéo để di chuyển, kéo góc để đổi cỡ (Shift giữ tỉ lệ)",
                        "Phím mũi tên nhích khung, Delete xóa, Ctrl+D nhân bản",
                        "F5 trình chiếu, mũi tên/cách để chuyển, Esc thoát",
                        "Chuột phải vào slide bên trái để sắp xếp",
                    ] {
                        ui.label(theme::muted(ui, &format!("• {t}")));
                    }
                });
            });
        });
}
