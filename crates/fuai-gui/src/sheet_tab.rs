//! Bảng tính (kiểu Excel): lưới ô, công thức, định dạng, nhiều trang, AI tạo dữ liệu & viết công thức.

use crate::app::App;
use crate::jobs::Msg;
use crate::office_common::{self as oc, OfficeMsg};
use crate::theme::{self, ic};
use egui::{Color32, FontId, Key, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use fuai_core::office::ai as oai;
use fuai_core::office::formula::{self, cell_name, col_name, Value};
use fuai_core::office::sheet::*;
use std::path::PathBuf;

const ROW_H: f32 = 24.0;
const HDR_W: f32 = 46.0;
const HDR_H: f32 = 24.0;

pub struct SheetState {
    pub wb: Workbook,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub cur: usize,
    /// ô neo và ô cuối của vùng chọn
    pub anchor: (u32, u32),
    pub end: (u32, u32),
    /// đang sửa trực tiếp trong ô
    pub editing: Option<String>,
    edit_from_bar: bool,
    pub bar: String,
    bar_cell: (u32, u32, usize),
    undo: Vec<Workbook>,
    redo: Vec<Workbook>,
    clip: Option<(u32, u32, Vec<Vec<Cell>>)>,
    drag_sel: bool,
    resize_col: Option<(u32, f32, f32)>,
    renaming: Option<(usize, String)>,
    pub show_ai: bool,
    pub ai_text: String,
    pub busy: bool,
    pub answer: String,
    pub note: String,
    scroll_to: Option<(u32, u32)>,
}

impl Default for SheetState {
    fn default() -> Self {
        let mut wb = Workbook::default();
        wb.recalc();
        SheetState {
            wb,
            path: None,
            dirty: false,
            cur: 0,
            anchor: (0, 0),
            end: (0, 0),
            editing: None,
            edit_from_bar: false,
            bar: String::new(),
            bar_cell: (u32::MAX, u32::MAX, 0),
            undo: vec![],
            redo: vec![],
            clip: None,
            drag_sel: false,
            resize_col: None,
            renaming: None,
            show_ai: true,
            ai_text: String::new(),
            busy: false,
            answer: String::new(),
            note: String::new(),
            scroll_to: None,
        }
    }
}

impl SheetState {
    fn sh(&self) -> &Sheet {
        &self.wb.sheets[self.cur.min(self.wb.sheets.len() - 1)]
    }
    fn sh_mut(&mut self) -> &mut Sheet {
        let i = self.cur.min(self.wb.sheets.len() - 1);
        &mut self.wb.sheets[i]
    }
    fn sel(&self) -> (u32, u32, u32, u32) {
        (
            self.anchor.0.min(self.end.0),
            self.anchor.1.min(self.end.1),
            self.anchor.0.max(self.end.0),
            self.anchor.1.max(self.end.1),
        )
    }
    fn in_sel(&self, r: u32, c: u32) -> bool {
        let (r1, c1, r2, c2) = self.sel();
        r >= r1 && r <= r2 && c >= c1 && c <= c2
    }
    fn snap(&mut self) {
        self.undo.push(self.wb.clone());
        if self.undo.len() > 60 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }
    fn undo(&mut self) {
        if let Some(w) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.wb, w));
            self.wb.recalc();
            self.cur = self.cur.min(self.wb.sheets.len() - 1);
        }
    }
    fn redo(&mut self) {
        if let Some(w) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.wb, w));
            self.wb.recalc();
        }
    }
    fn select(&mut self, r: u32, c: u32, extend: bool) {
        self.end = (r, c);
        if !extend {
            self.anchor = (r, c);
        }
        self.scroll_to = Some((r, c));
    }
    fn commit(&mut self, text: String) {
        let (r, c) = self.anchor;
        if self.sh().input(r, c) != text {
            self.snap();
            self.sh_mut().set(r, c, &text);
            self.wb.recalc();
        }
        self.editing = None;
    }
    fn style_sel(&mut self, f: impl Fn(&mut CellStyle)) {
        self.snap();
        let (r1, c1, r2, c2) = self.sel();
        for r in r1..=r2.min(r1 + 5000) {
            for c in c1..=c2.min(c1 + 500) {
                f(self.sh_mut().style_mut(r, c));
            }
        }
        self.wb.recalc();
    }
    fn active_style(&self) -> CellStyle {
        self.sh().style(self.anchor.0, self.anchor.1)
    }
    fn clear_sel(&mut self) {
        self.snap();
        let (r1, c1, r2, c2) = self.sel();
        for r in r1..=r2 {
            for c in c1..=c2 {
                self.sh_mut().set(r, c, "");
            }
        }
        self.wb.recalc();
    }
    fn copy(&mut self, ctx: &egui::Context, cut: bool) {
        let (r1, c1, r2, c2) = self.sel();
        let mut grid = vec![];
        let mut tsv = String::new();
        for r in r1..=r2 {
            let mut row = vec![];
            let mut line = vec![];
            for c in c1..=c2 {
                row.push(self.sh().cells.get(&(r, c)).cloned().unwrap_or_default());
                line.push(self.sh().display(r, c));
            }
            grid.push(row);
            tsv.push_str(&line.join("\t"));
            tsv.push('\n');
        }
        self.clip = Some((r1, c1, grid));
        ctx.copy_text(tsv);
        if cut {
            self.clear_sel();
        }
        self.note = format!("Đã chép {} ô", (r2 - r1 + 1) * (c2 - c1 + 1));
    }
    fn paste_text(&mut self, text: &str) {
        let (r0, c0) = self.anchor;
        // nếu khớp nội dung đã chép trong ứng dụng → dán kèm định dạng & công thức
        if let Some((sr, sc, grid)) = self.clip.clone() {
            let mine: String = grid
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    row.iter()
                        .enumerate()
                        .map(|(j, _)| self.sh().display(sr + i as u32, sc + j as u32))
                        .collect::<Vec<_>>()
                        .join("\t")
                })
                .collect::<Vec<_>>()
                .join("\n");
            if mine.trim_end() == text.trim_end().replace("\r\n", "\n") || text.is_empty() {
                self.snap();
                for (i, row) in grid.iter().enumerate() {
                    for (j, cell) in row.iter().enumerate() {
                        let (r, c) = (r0 + i as u32, c0 + j as u32);
                        let mut cell = cell.clone();
                        if cell.is_formula() {
                            cell.input =
                                formula::shift_formula(&cell.input, r as i64 - (sr + i as u32) as i64, c as i64 - (sc + j as u32) as i64);
                        }
                        self.sh_mut().cells.insert((r, c), cell);
                    }
                }
                self.end = (
                    r0 + grid.len() as u32 - 1,
                    c0 + grid.first().map(|g| g.len()).unwrap_or(1) as u32 - 1,
                );
                self.wb.recalc();
                return;
            }
        }
        self.snap();
        let rows = parse_csv(text, '\t');
        for (i, row) in rows.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                self.sh_mut().set(r0 + i as u32, c0 + j as u32, v.trim());
            }
        }
        if !rows.is_empty() {
            self.end = (
                r0 + rows.len() as u32 - 1,
                c0 + rows.iter().map(|r| r.len()).max().unwrap_or(1) as u32 - 1,
            );
        }
        self.wb.recalc();
    }
    fn fill_down(&mut self) {
        let (r1, c1, r2, c2) = self.sel();
        if r2 <= r1 {
            return;
        }
        self.snap();
        for c in c1..=c2 {
            for r in r1 + 1..=r2 {
                self.sh_mut().copy_cell((r1, c), (r, c));
            }
        }
        self.wb.recalc();
    }
    fn autosum(&mut self, func: &str) {
        let (r1, c1, r2, c2) = self.sel();
        self.snap();
        if r1 == r2 && c1 == c2 {
            // một ô: cộng các ô số phía trên
            let (r, c) = (r1, c1);
            let mut top = r;
            while top > 0 && matches!(self.sh().value(top - 1, c), Value::Num(_)) {
                top -= 1;
            }
            if top < r {
                self.sh_mut()
                    .set(r, c, &format!("={func}({}:{})", cell_name(top, c), cell_name(r - 1, c)));
            }
        } else {
            // vùng: ghi kết quả ở hàng ngay dưới mỗi cột
            for c in c1..=c2 {
                self.sh_mut()
                    .set(r2 + 1, c, &format!("={func}({}:{})", cell_name(r1, c), cell_name(r2, c)));
                self.sh_mut().style_mut(r2 + 1, c).bold = true;
            }
            self.anchor = (r2 + 1, c1);
            self.end = (r2 + 1, c2);
        }
        self.wb.recalc();
    }
}

// ------------------------------------------------------------------ tệp

pub fn open_path(app: &mut App, p: PathBuf) {
    match Workbook::open(&p) {
        Ok(w) => {
            app.sheet = SheetState {
                wb: w,
                path: Some(p.clone()),
                ..Default::default()
            };
            app.tab = crate::app::Tab::Sheet;
            app.info(format!(
                "✔ Đã mở {}",
                p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
            ));
        }
        Err(e) => app.error(format!("Không mở được: {e:#}")),
    }
}

fn save(app: &mut App, as_new: bool) {
    let path = match (&app.sheet.path, as_new) {
        (Some(p), false) if p.extension().map(|e| e == "xlsx").unwrap_or(false) => p.clone(),
        _ => {
            let name = oc::file_name(&app.sheet.path, "Bảng tính mới.xlsx");
            let stem = name.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or(name);
            let Some(p) = rfd::FileDialog::new()
                .set_file_name(format!("{stem}.xlsx"))
                .add_filter("Excel (.xlsx)", &["xlsx"])
                .add_filter("CSV", &["csv"])
                .add_filter("PDF", &["pdf"])
                .save_file()
            else {
                return;
            };
            p
        }
    };
    match app.sheet.wb.save(&path) {
        Ok(()) => {
            if path.extension().map(|e| e == "xlsx").unwrap_or(false) {
                app.sheet.path = Some(path.clone());
                app.sheet.dirty = false;
            }
            app.info(format!("✔ Đã lưu {}", path.display()));
        }
        Err(e) => app.error(format!("Không lưu được: {e:#}")),
    }
}

pub fn on_msg(app: &mut App, m: OfficeMsg) {
    let st = &mut app.sheet;
    st.busy = false;
    match m {
        OfficeMsg::SheetTable { at, rows } => {
            st.snap();
            let w = rows.iter().map(|r| r.len()).max().unwrap_or(0) as u32;
            for (i, row) in rows.iter().enumerate() {
                for (j, v) in row.iter().enumerate() {
                    let (r, c) = (at.0 + i as u32, at.1 + j as u32);
                    st.sh_mut().set(r, c, v);
                    if i == 0 {
                        let s = st.sh_mut().style_mut(r, c);
                        s.bold = true;
                        s.fill = Some([221, 235, 247]);
                        s.border = true;
                    } else {
                        st.sh_mut().style_mut(r, c).border = true;
                    }
                }
            }
            for j in 0..w {
                let longest = rows
                    .iter()
                    .map(|r| r.get(j as usize).map(|s| s.chars().count()).unwrap_or(0))
                    .max()
                    .unwrap_or(0);
                st.sh_mut().col_w.insert(at.1 + j, (longest as f32 * 7.5 + 18.0).clamp(60.0, 320.0));
            }
            st.anchor = at;
            st.end = (at.0 + rows.len() as u32 - 1, at.1 + w.saturating_sub(1));
            st.wb.recalc();
            st.note = format!("✔ AI đã tạo {} hàng dữ liệu", rows.len().saturating_sub(1));
        }
        OfficeMsg::SheetFormula { at, f } => {
            st.snap();
            st.sh_mut().set(at.0, at.1, &f);
            st.wb.recalc();
            st.anchor = at;
            st.end = at;
            st.note = format!("✔ {} = {}", cell_name(at.0, at.1), f);
        }
        OfficeMsg::SheetAnswer(a) => st.answer = a,
        OfficeMsg::Error(e) => st.note = format!("⚠ {e}"),
        _ => {}
    }
}

// ------------------------------------------------------------------ giao diện

pub fn ui(app: &mut App, ctx: &egui::Context) {
    let p = theme::palette(app.dark);
    let was_editing = app.sheet.editing.is_some();
    if app.sheet.show_ai {
        ai_panel(app, ctx, &p);
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::same(12)))
        .show(ctx, |ui| {
            toolbar(app, ui);
            ui.add_space(6.0);
            formula_bar(app, ui, &p);
            ui.add_space(6.0);
            let h = ui.available_height() - 64.0;
            egui::Frame::new()
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(6)
                .show(ui, |ui| {
                    ui.set_height(h);
                    grid(app, ui, &p);
                });
            ui.add_space(4.0);
            sheet_tabs(app, ui, &p);
            status(app, ui, &p);
        });
    if !was_editing {
        keys(app, ctx);
    } else if app.sheet.editing.is_some() {
        keys(app, ctx);
    }
}

fn toolbar(app: &mut App, ui: &mut egui::Ui) {
    let st = app.sheet.active_style();
    oc::toolbar_frame(ui, |ui| {
        if oc::tool_btn(ui, ic::FILE_PLUS, "Bảng tính mới", true) {
            app.sheet = SheetState::default();
        }
        if oc::tool_btn(ui, ic::FOLDER_OPEN, "Mở (.xlsx, .xls, .csv)", true) {
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("Bảng tính", &["xlsx", "xls", "ods", "csv"])
                .pick_file()
            {
                open_path(app, p);
            }
        }
        if oc::tool_btn(ui, ic::FLOPPY_DISK, "Lưu (Ctrl+S)", true) {
            save(app, false);
        }
        if oc::tool_btn(ui, ic::EXPORT, "Lưu thành… (.xlsx, .csv, .pdf)", true) {
            save(app, true);
        }
        oc::sep(ui);
        if oc::tool_btn(ui, ic::ARROW_COUNTER_CLOCKWISE, "Hoàn tác (Ctrl+Z)", !app.sheet.undo.is_empty()) {
            app.sheet.undo();
        }
        if oc::tool_btn(ui, ic::ARROW_CLOCKWISE, "Làm lại (Ctrl+Y)", !app.sheet.redo.is_empty()) {
            app.sheet.redo();
        }
        oc::sep(ui);
        if oc::tool_toggle(ui, ic::TEXT_B, "Đậm (Ctrl+B)", st.bold) {
            app.sheet.style_sel(|s| s.bold = !st.bold);
        }
        if oc::tool_toggle(ui, ic::TEXT_ITALIC, "Nghiêng (Ctrl+I)", st.italic) {
            app.sheet.style_sel(|s| s.italic = !st.italic);
        }
        if oc::tool_toggle(ui, ic::TEXT_UNDERLINE, "Gạch chân", st.underline) {
            app.sheet.style_sel(|s| s.underline = !st.underline);
        }
        if let Some(c) = oc::color_button(ui, ic::TEXT_A_UNDERLINE, "Màu chữ", st.color.or(Some([0, 0, 0])), "Tự động") {
            app.sheet.style_sel(|s| s.color = c.filter(|c| *c != [0, 0, 0]));
        }
        if let Some(c) = oc::color_button(ui, ic::PAINT_BUCKET, "Màu nền ô", st.fill, "Không màu") {
            app.sheet.style_sel(|s| s.fill = c);
        }
        if oc::tool_toggle(ui, ic::GRID_FOUR, "Kẻ viền", st.border) {
            app.sheet.style_sel(|s| s.border = !st.border);
        }
        oc::sep(ui);
        for (a, icon, tip) in [
            (HAlign::Left, ic::TEXT_ALIGN_LEFT, "Căn trái"),
            (HAlign::Center, ic::TEXT_ALIGN_CENTER, "Căn giữa"),
            (HAlign::Right, ic::TEXT_ALIGN_RIGHT, "Căn phải"),
        ] {
            if oc::tool_toggle(ui, icon, tip, st.align == a) {
                let v = if st.align == a { HAlign::Auto } else { a };
                app.sheet.style_sel(|s| s.align = v);
            }
        }
        if oc::tool_toggle(ui, ic::TEXT_COLUMNS, "Xuống dòng trong ô", st.wrap) {
            app.sheet.style_sel(|s| s.wrap = !st.wrap);
        }
        ui.end_row();
        let mut f = st.fmt;
        egui::ComboBox::from_id_salt("numfmt")
            .width(150.0)
            .selected_text(f.label())
            .show_ui(ui, |ui| {
                for x in NumFmt::ALL {
                    ui.selectable_value(&mut f, x, x.label());
                }
            });
        if f != st.fmt {
            app.sheet.style_sel(|s| s.fmt = f);
        }
        oc::sep(ui);
        ui.menu_button(RichText::new(format!("{} Σ", ic::FUNCTION)).size(15.0), |ui| {
            for (f, l) in [
                ("SUM", "Tổng"),
                ("AVERAGE", "Trung bình"),
                ("COUNT", "Đếm số"),
                ("MAX", "Lớn nhất"),
                ("MIN", "Nhỏ nhất"),
            ] {
                if ui.button(format!("{l}  ({f})")).clicked() {
                    app.sheet.autosum(f);
                    ui.close_menu();
                }
            }
            ui.separator();
            ui.label(theme::muted(ui, "Chèn hàm vào ô"));
            for (f, l) in [
                ("=IF(A1>=5,\"Đạt\",\"Không đạt\")", "IF — nếu… thì…"),
                ("=VLOOKUP(A2,A:B,2,FALSE)", "VLOOKUP — tra cứu"),
                ("=COUNTIF(A:A,\">0\")", "COUNTIF — đếm có điều kiện"),
                ("=SUMIF(A:A,\"x\",B:B)", "SUMIF — tổng có điều kiện"),
                ("=ROUND(A1,0)", "ROUND — làm tròn"),
                ("=TODAY()", "TODAY — ngày hôm nay"),
                ("=CONCAT(A1,\" \",B1)", "CONCAT — nối chữ"),
            ] {
                if ui.button(l).clicked() {
                    app.sheet.editing = Some(f.to_string());
                    ui.close_menu();
                }
            }
        })
        .response
        .on_hover_text("Tự động tính / chèn hàm");
        if oc::tool_btn(
            ui,
            ic::ARROW_FAT_LINES_DOWN,
            "Điền xuống (Ctrl+D) — chép ô đầu xuống cả vùng chọn",
            true,
        ) {
            app.sheet.fill_down();
        }
        if oc::tool_btn(ui, ic::SORT_ASCENDING, "Sắp xếp tăng dần theo cột đang chọn", true) {
            sort(app, true);
        }
        if oc::tool_btn(ui, ic::SORT_DESCENDING, "Sắp xếp giảm dần", true) {
            sort(app, false);
        }
        ui.menu_button(RichText::new(ic::ROWS).size(17.0), |ui| {
            let (r, c) = app.sheet.anchor;
            if ui.button(format!("Chèn hàng trên hàng {}", r + 1)).clicked() {
                app.sheet.snap();
                app.sheet.sh_mut().insert_row(r);
                app.sheet.wb.recalc();
                ui.close_menu();
            }
            if ui.button(format!("Xóa hàng {}", r + 1)).clicked() {
                app.sheet.snap();
                app.sheet.sh_mut().delete_row(r);
                app.sheet.wb.recalc();
                ui.close_menu();
            }
            ui.separator();
            if ui.button(format!("Chèn cột trước cột {}", col_name(c))).clicked() {
                app.sheet.snap();
                app.sheet.sh_mut().insert_col(c);
                app.sheet.wb.recalc();
                ui.close_menu();
            }
            if ui.button(format!("Xóa cột {}", col_name(c))).clicked() {
                app.sheet.snap();
                app.sheet.sh_mut().delete_col(c);
                app.sheet.wb.recalc();
                ui.close_menu();
            }
            ui.separator();
            if ui.button("Tự chỉnh độ rộng cột theo nội dung").clicked() {
                autofit(app);
                ui.close_menu();
            }
        })
        .response
        .on_hover_text("Chèn / xóa hàng, cột");
        oc::sep(ui);
        ({
            if oc::tool_toggle(ui, ic::SPARKLE, "Trợ lý AI", app.sheet.show_ai) {
                app.sheet.show_ai = !app.sheet.show_ai;
            }
        });
    });
}

fn autofit(app: &mut App) {
    let (r1, c1, _, c2) = app.sheet.sel();
    let (mr, _) = app.sheet.sh().used();
    for c in c1..=c2 {
        let w = (0..=mr.max(r1))
            .map(|r| app.sheet.sh().display(r, c).chars().count())
            .max()
            .unwrap_or(0);
        app.sheet.sh_mut().col_w.insert(c, (w as f32 * 7.6 + 16.0).clamp(40.0, 420.0));
    }
}

fn sort(app: &mut App, asc: bool) {
    let st = &mut app.sheet;
    let (r1, c1, r2, c2) = st.sel();
    let key = st.anchor.1;
    let (mr, mc) = st.sh().used();
    // chọn một ô → sắp xếp cả bảng (bỏ hàng tiêu đề 1)
    let (r1, c1, r2, c2) = if r1 == r2 && c1 == c2 { (1, 0, mr, mc) } else { (r1, c1, r2, c2) };
    if r2 <= r1 {
        return;
    }
    st.snap();
    st.sh_mut().sort_rows(r1, r2, c1, c2, key, asc);
    st.wb.recalc();
    st.note = format!("✔ Đã sắp xếp hàng {}–{} theo cột {}", r1 + 1, r2 + 1, col_name(key));
}

fn formula_bar(app: &mut App, ui: &mut egui::Ui, p: &theme::Palette) {
    let st = &mut app.sheet;
    let (r, c) = st.anchor;
    // nạp lại nội dung ô khi đổi ô
    if st.bar_cell != (r, c, st.cur) && !st.edit_from_bar {
        st.bar = st.editing.clone().unwrap_or_else(|| st.sh().input(r, c).to_string());
        st.bar_cell = (r, c, st.cur);
    }
    if let Some(e) = &st.editing {
        if !st.edit_from_bar {
            st.bar = e.clone();
        }
    }
    egui::Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r1, c1, r2, c2) = st.sel();
                let addr = if (r1, c1) == (r2, c2) {
                    cell_name(r, c)
                } else {
                    format!("{}:{}", cell_name(r1, c1), cell_name(r2, c2))
                };
                ui.add_sized([86.0, 22.0], egui::Label::new(RichText::new(addr).strong()));
                ui.label(RichText::new(ic::FUNCTION).color(p.muted).size(16.0));
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut st.bar)
                        .id(egui::Id::new("fbar"))
                        .desired_width(f32::INFINITY)
                        .hint_text("Nhập giá trị hoặc công thức, VD: =SUM(B2:B10)"),
                );
                if resp.gained_focus() {
                    st.edit_from_bar = true;
                    st.editing = Some(st.bar.clone());
                }
                if resp.changed() {
                    st.editing = Some(st.bar.clone());
                }
                if resp.lost_focus() && st.edit_from_bar {
                    st.edit_from_bar = false;
                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                        st.editing = None;
                    } else {
                        let t = st.bar.clone();
                        st.commit(t);
                        if ui.input(|i| i.key_pressed(Key::Enter)) {
                            let (r, c) = st.anchor;
                            st.select(r + 1, c, false);
                        }
                    }
                    st.bar_cell = (u32::MAX, 0, 0);
                }
            });
        });
}

fn col_x(sh: &Sheet, c: u32) -> f32 {
    (0..c).map(|k| sh.col_width(k)).sum()
}

fn col_at(sh: &Sheet, x: f32) -> u32 {
    let mut acc = 0.0;
    let mut c = 0;
    loop {
        let w = sh.col_width(c);
        if x < acc + w || c > 16000 {
            return c;
        }
        acc += w;
        c += 1;
    }
}

fn grid(app: &mut App, ui: &mut egui::Ui, p: &theme::Palette) {
    let (ur, uc) = app.sheet.sh().used();
    let rows = (ur + 60).max(200);
    let cols = (uc + 12).max(26);
    let total_w = HDR_W + col_x(app.sheet.sh(), cols);
    let total_h = HDR_H + rows as f32 * ROW_H;
    let mut sa = egui::ScrollArea::both()
        .auto_shrink([false, false])
        .id_salt(("grid", app.sheet.cur));
    // cuộn tới ô đang chọn
    if let Some((r, c)) = app.sheet.scroll_to.take() {
        let x = HDR_W + col_x(app.sheet.sh(), c);
        let y = HDR_H + r as f32 * ROW_H;
        let st = egui::scroll_area::State::load(ui.ctx(), ui.id().with(("grid", app.sheet.cur)));
        let _ = st;
        let view = ui.available_size();
        let off = ui
            .ctx()
            .data(|d| d.get_temp::<Vec2>(egui::Id::new(("grid_off", app.sheet.cur))))
            .unwrap_or_default();
        let mut nx = off.x;
        let mut ny = off.y;
        if x - HDR_W < off.x {
            nx = x - HDR_W;
        } else if x + app.sheet.sh().col_width(c) > off.x + view.x - 16.0 {
            nx = x + app.sheet.sh().col_width(c) - view.x + 16.0;
        }
        if y - HDR_H < off.y {
            ny = y - HDR_H;
        } else if y + ROW_H > off.y + view.y - 16.0 {
            ny = y + ROW_H - view.y + 16.0;
        }
        if (nx, ny) != (off.x, off.y) {
            sa = sa.scroll_offset(Vec2::new(nx.max(0.0), ny.max(0.0)));
        }
    }
    let out = sa.show_viewport(ui, |ui, vp| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::hover());
        let resp = ui.interact(rect, egui::Id::new("grid_focus"), Sense::click_and_drag());
        let o = rect.min;
        let painter = ui.painter_at(Rect::from_min_size(o + vp.min.to_vec2(), vp.size()));
        let st = &mut app.sheet;
        let sh = &st.wb.sheets[st.cur];
        let to_screen = |x: f32, y: f32| o + Vec2::new(x, y);
        // các hàng/cột hiển thị
        let r_first = ((vp.min.y - HDR_H).max(0.0) / ROW_H) as u32;
        let r_last = (((vp.max.y - HDR_H) / ROW_H) as u32 + 1).min(rows);
        let c_first = col_at(sh, (vp.min.x - HDR_W).max(0.0));
        let c_last = col_at(sh, vp.max.x - HDR_W).min(cols);
        let grid_c = Color32::from_gray(if p.bg.r() < 100 { 60 } else { 226 });
        let cell_bg = if p.bg.r() < 100 {
            Color32::from_rgb(28, 31, 38)
        } else {
            Color32::WHITE
        };
        let text_c = p.text;
        painter.rect_filled(Rect::from_min_size(o + vp.min.to_vec2(), vp.size()), 0.0, cell_bg);
        let font = FontId::proportional(13.0);
        // ô
        for r in r_first..=r_last {
            let y = HDR_H + r as f32 * ROW_H;
            let mut x = HDR_W + col_x(sh, c_first);
            for c in c_first..=c_last {
                let w = sh.col_width(c);
                let cr = Rect::from_min_size(to_screen(x, y), Vec2::new(w, ROW_H));
                let style = sh.style(r, c);
                if let Some(f) = style.fill {
                    painter.rect_filled(cr, 0.0, oc::c32(f));
                }
                if st.in_sel(r, c) && st.sel() != (r, c, r, c) {
                    painter.rect_filled(
                        cr,
                        0.0,
                        Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 34),
                    );
                }
                painter.rect_stroke(cr, 0.0, Stroke::new(0.5_f32, grid_c), egui::StrokeKind::Inside);
                if style.border {
                    painter.rect_stroke(cr, 0.0, Stroke::new(1.0_f32, Color32::from_gray(110)), egui::StrokeKind::Inside);
                }
                let editing_here = st.editing.is_some() && !st.edit_from_bar && st.anchor == (r, c);
                if !editing_here {
                    let v = sh.value(r, c);
                    let s = sh.display(r, c);
                    if !s.is_empty() {
                        let numeric = matches!(v, Value::Num(_) | Value::Bool(_));
                        let align = match style.align {
                            HAlign::Left => egui::Align2::LEFT_CENTER,
                            HAlign::Center => egui::Align2::CENTER_CENTER,
                            HAlign::Right => egui::Align2::RIGHT_CENTER,
                            HAlign::Auto if numeric => egui::Align2::RIGHT_CENTER,
                            HAlign::Auto => egui::Align2::LEFT_CENTER,
                        };
                        let fam = if style.bold {
                            theme::semibold()
                        } else {
                            egui::FontFamily::Proportional
                        };
                        let col = if v.is_err() {
                            p.danger
                        } else {
                            style.color.map(oc::c32).unwrap_or(if style.fill.is_some() {
                                Color32::from_rgb(20, 20, 20)
                            } else {
                                text_c
                            })
                        };
                        let mut job = egui::text::LayoutJob::single_section(
                            s.clone(),
                            egui::TextFormat {
                                font_id: FontId::new(13.0, fam),
                                color: col,
                                italics: style.italic,
                                underline: if style.underline { Stroke::new(1.0_f32, col) } else { Stroke::NONE },
                                ..Default::default()
                            },
                        );
                        job.wrap.max_width = if style.wrap { w - 8.0 } else { f32::INFINITY };
                        job.wrap.max_rows = if style.wrap { 1 } else { 1 };
                        let g = ui.fonts(|f| f.layout_job(job));
                        // số không vừa ô → ###
                        let (g, clip_w) = if numeric && g.size().x > w - 6.0 {
                            (ui.fonts(|f| f.layout_no_wrap("###".into(), font.clone(), col)), w)
                        } else {
                            // chữ tràn sang ô trống bên phải
                            let mut span = w;
                            let mut k = c + 1;
                            while !numeric
                                && style.align == HAlign::Auto
                                && g.size().x > span - 6.0
                                && sh.input(r, k).is_empty()
                                && k < c + 20
                            {
                                span += sh.col_width(k);
                                k += 1;
                            }
                            (g, span)
                        };
                        let pos = match align {
                            egui::Align2::RIGHT_CENTER => egui::pos2(cr.right() - 4.0 - g.size().x, cr.center().y - g.size().y / 2.0),
                            egui::Align2::CENTER_CENTER => egui::pos2(cr.center().x - g.size().x / 2.0, cr.center().y - g.size().y / 2.0),
                            _ => egui::pos2(cr.left() + 4.0, cr.center().y - g.size().y / 2.0),
                        };
                        let clip = Rect::from_min_size(cr.min, Vec2::new(clip_w, ROW_H)).intersect(painter.clip_rect());
                        painter.with_clip_rect(clip).galley(pos, g, col);
                    }
                }
                x += w;
            }
        }
        // khung ô đang chọn
        let (r1, c1, r2, c2) = st.sel();
        let sel_rect = Rect::from_min_max(
            to_screen(HDR_W + col_x(sh, c1), HDR_H + r1 as f32 * ROW_H),
            to_screen(HDR_W + col_x(sh, c2 + 1), HDR_H + (r2 + 1) as f32 * ROW_H),
        );
        painter.rect_stroke(sel_rect, 0.0, Stroke::new(2.0_f32, p.accent), egui::StrokeKind::Inside);
        let handle = Rect::from_center_size(sel_rect.right_bottom() - Vec2::splat(1.0), Vec2::splat(6.0));
        painter.rect_filled(handle, 0.0, p.accent);
        // tiêu đề cột (dính trên cùng)
        let hdr_bg = p.subtle;
        let hy = vp.min.y;
        painter.rect_filled(
            Rect::from_min_size(to_screen(vp.min.x, hy), Vec2::new(vp.width(), HDR_H)),
            0.0,
            hdr_bg,
        );
        let mut x = HDR_W + col_x(sh, c_first);
        for c in c_first..=c_last {
            let w = sh.col_width(c);
            let hr = Rect::from_min_size(to_screen(x, hy), Vec2::new(w, HDR_H));
            let active = c >= c1 && c <= c2;
            if active {
                painter.rect_filled(hr, 0.0, p.accent_soft);
            }
            painter.rect_stroke(hr, 0.0, Stroke::new(0.5_f32, p.border), egui::StrokeKind::Inside);
            painter.text(
                hr.center(),
                egui::Align2::CENTER_CENTER,
                col_name(c),
                FontId::proportional(12.0),
                if active { p.accent } else { p.muted },
            );
            x += w;
        }
        // tiêu đề hàng (dính bên trái)
        let hx = vp.min.x;
        painter.rect_filled(
            Rect::from_min_size(to_screen(hx, vp.min.y), Vec2::new(HDR_W, vp.height())),
            0.0,
            hdr_bg,
        );
        for r in r_first..=r_last {
            let y = HDR_H + r as f32 * ROW_H;
            if y < vp.min.y + HDR_H - ROW_H {
                continue;
            }
            let hr = Rect::from_min_size(to_screen(hx, y), Vec2::new(HDR_W, ROW_H));
            let active = r >= r1 && r <= r2;
            if active {
                painter.rect_filled(hr, 0.0, p.accent_soft);
            }
            painter.rect_stroke(hr, 0.0, Stroke::new(0.5_f32, p.border), egui::StrokeKind::Inside);
            painter.text(
                hr.center(),
                egui::Align2::CENTER_CENTER,
                format!("{}", r + 1),
                FontId::proportional(12.0),
                if active { p.accent } else { p.muted },
            );
        }
        painter.rect_filled(Rect::from_min_size(to_screen(hx, hy), Vec2::new(HDR_W, HDR_H)), 0.0, hdr_bg);
        // ---------------- tương tác
        let geo = Sheet {
            col_w: sh.col_w.clone(),
            ..Sheet::new("")
        };
        let sh = &geo;
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        let to_cell = |pos: Pos2| -> (Option<u32>, Option<u32>, f32, f32) {
            let lx = pos.x - o.x;
            let ly = pos.y - o.y;
            let in_col_hdr = ly < vp.min.y + HDR_H;
            let in_row_hdr = lx < vp.min.x + HDR_W;
            let c = if in_row_hdr { None } else { Some(col_at(sh, lx - HDR_W)) };
            let r = if in_col_hdr {
                None
            } else {
                Some(((ly - HDR_H).max(0.0) / ROW_H) as u32)
            };
            (r, c, lx, ly)
        };
        // kéo mép tiêu đề cột để đổi độ rộng
        if let Some(pos) = resp.hover_pos() {
            let (r, c, lx, _) = to_cell(pos);
            if r.is_none() {
                if let Some(c) = c {
                    let edge = HDR_W + col_x(sh, c + 1);
                    let edge_prev = HDR_W + col_x(sh, c);
                    if (lx - edge).abs() < 5.0 || (lx - edge_prev).abs() < 5.0 && c > 0 {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    }
                }
            }
        }
        if resp.drag_started() {
            if let Some(pos) = pointer {
                let (r, c, lx, _) = to_cell(pos);
                if r.is_none() {
                    if let Some(c) = c {
                        let edge = HDR_W + col_x(sh, c + 1);
                        let edge_prev = HDR_W + col_x(sh, c);
                        let target = if (lx - edge).abs() < 5.0 {
                            Some(c)
                        } else if (lx - edge_prev).abs() < 5.0 && c > 0 {
                            Some(c - 1)
                        } else {
                            None
                        };
                        if let Some(t) = target {
                            st.resize_col = Some((t, lx, sh.col_width(t)));
                        }
                    }
                }
                if st.resize_col.is_none() {
                    st.drag_sel = true;
                }
            }
        }
        let shift = ui.input(|i| i.modifiers.shift);
        if let Some((c, x0, w0)) = st.resize_col {
            if let Some(pos) = pointer {
                let nw = (w0 + pos.x - o.x - x0).clamp(24.0, 800.0);
                st.wb.sheets[st.cur].col_w.insert(c, nw);
            }
            if resp.drag_stopped() {
                st.resize_col = None;
                st.dirty = true;
            }
            return;
        }
        if resp.clicked() || (resp.drag_started() && st.drag_sel) {
            if let Some(pos) = pointer {
                if st.editing.is_some() && !st.edit_from_bar {
                    let t = st.editing.clone().unwrap();
                    // đang gõ công thức: bấm ô khác để chèn tham chiếu
                    if t.starts_with('=') && !t.ends_with(')') && t.len() > 1 && t.ends_with(['(', ',', ';', '+', '-', '*', '/', '=', ':'])
                    {
                        let (r, c, _, _) = to_cell(pos);
                        if let (Some(r), Some(c)) = (r, c) {
                            st.editing = Some(format!("{t}{}", cell_name(r, c)));
                            return;
                        }
                    }
                    st.commit(t);
                }
                let (r, c, _, _) = to_cell(pos);
                match (r, c) {
                    (Some(r), Some(c)) => st.select(r, c, shift),
                    (None, Some(c)) => {
                        st.anchor = (0, c);
                        st.end = (ur.max(50), c);
                    }
                    (Some(r), None) => {
                        st.anchor = (r, 0);
                        st.end = (r, uc.max(10));
                    }
                    _ => {
                        st.anchor = (0, 0);
                        st.end = (ur.max(50), uc.max(10));
                    }
                }
                ui.memory_mut(|m| m.request_focus(egui::Id::new("grid_focus")));
            }
        }
        if st.drag_sel && resp.dragged() {
            if let Some(pos) = pointer {
                if let (Some(r), Some(c), _, _) = to_cell(pos) {
                    st.end = (r, c);
                }
            }
        }
        if resp.drag_stopped() {
            st.drag_sel = false;
        }
        if resp.double_clicked() {
            let (r, c) = st.anchor;
            st.editing = Some(st.wb.sheets[st.cur].input(r, c).to_string());
            st.edit_from_bar = false;
        }
        // Enter/Tab trong lúc sửa: chốt ô ngay, chữ gõ sau phím thuộc về ô kế tiếp
        if let (Some(text), false) = (st.editing.clone(), st.edit_from_bar) {
            let evs = ui.input(|i| i.events.clone());
            let key_at = evs.iter().position(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: Key::Tab | Key::Enter,
                        pressed: true,
                        ..
                    }
                )
            });
            if let Some(k) = key_at {
                let txt = |es: &[egui::Event]| {
                    es.iter()
                        .filter_map(|e| if let egui::Event::Text(t) = e { Some(t.clone()) } else { None })
                        .collect::<String>()
                };
                let id = egui::Id::new("cell_edit");
                let focused = ui.memory(|m| m.has_focus(id));
                // nếu ô nhập đang focus thì chữ trước phím đã được TextEdit nhận ở khung trước — chỉ cộng phần chưa nhận
                let before = if focused { txt(&evs[..k]) } else { String::new() };
                let after = txt(&evs[k + 1..]);
                let is_tab = matches!(evs[k], egui::Event::Key { key: Key::Tab, .. });
                let (r, c) = st.anchor;
                st.commit(format!("{text}{before}"));
                if is_tab {
                    st.select(r, c + 1, false);
                } else {
                    st.select(r + 1, c, false);
                }
                if !after.is_empty() {
                    st.editing = Some(after);
                }
                ui.memory_mut(|m| m.request_focus(egui::Id::new("grid_focus")));
                return;
            }
        }
        // ô đang sửa trực tiếp
        if let (Some(text), false) = (st.editing.clone(), st.edit_from_bar) {
            let (r, c) = st.anchor;
            let sh = &st.wb.sheets[st.cur];
            let cr = Rect::from_min_size(
                to_screen(HDR_W + col_x(sh, c), HDR_H + r as f32 * ROW_H),
                Vec2::new(sh.col_width(c).max(120.0), ROW_H),
            );
            let mut t = text;
            let id = egui::Id::new("cell_edit");
            let r_ = ui.put(
                cr,
                egui::TextEdit::singleline(&mut t)
                    .id(id)
                    .lock_focus(true)
                    .frame(true)
                    .margin(egui::Margin::symmetric(3, 3))
                    .font(FontId::proportional(13.0))
                    .background_color(cell_bg),
            );
            if !r_.has_focus() && !r_.lost_focus() {
                r_.request_focus();
                // đặt con trỏ cuối
                if let Some(mut s) = egui::text_edit::TextEditState::load(ui.ctx(), id) {
                    let n = t.chars().count();
                    s.cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(n))));
                    s.store(ui.ctx(), id);
                }
            }
            st.editing = Some(t.clone());
            let (enter, tab, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Tab), i.key_pressed(Key::Escape)));
            if esc {
                st.editing = None;
            } else if enter || tab || r_.lost_focus() && !ui.input(|i| i.pointer.any_pressed()) {
                st.commit(t);
                if enter {
                    st.select(r + 1, c, false);
                } else if tab {
                    st.select(r, c + 1, false);
                }
                ui.memory_mut(|m| m.request_focus(egui::Id::new("grid_focus")));
            }
        }
    });
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(("grid_off", app.sheet.cur)), out.state.offset));
}

fn keys(app: &mut App, ctx: &egui::Context) {
    if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::S)) {
        save(app, false);
        return;
    }
    let st = &mut app.sheet;
    // bàn phím chỉ khi không gõ ở ô nhập nào khác
    let typing_elsewhere = ctx.memory(|m| m.focused().is_some_and(|f| f != egui::Id::new("grid_focus")));
    if st.editing.is_some() {
        // ô vừa bắt đầu sửa nhưng ô nhập chưa nhận focus: giữ lại các phím gõ kịp
        if !st.edit_from_bar && !ctx.memory(|m| m.has_focus(egui::Id::new("cell_edit"))) {
            let typed: String = ctx.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| if let egui::Event::Text(t) = e { Some(t.clone()) } else { None })
                    .collect()
            });
            if let Some(e) = st.editing.as_mut() {
                e.push_str(&typed);
            }
        }
        return;
    }
    if typing_elsewhere {
        return;
    }
    let events = ctx.input(|i| i.events.clone());
    let (r, c) = st.end;
    for e in events {
        match e {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let ext = modifiers.shift;
                let cmd = modifiers.command;
                match key {
                    Key::ArrowDown => st.select(r + 1, c, ext),
                    Key::ArrowUp => st.select(r.saturating_sub(1), c, ext),
                    Key::ArrowRight => st.select(r, c + 1, ext),
                    Key::ArrowLeft => st.select(r, c.saturating_sub(1), ext),
                    Key::Enter => st.select(r + 1, st.anchor.1, false),
                    Key::Tab => st.select(r, c + 1, false),
                    Key::PageDown => st.select(r + 20, c, ext),
                    Key::PageUp => st.select(r.saturating_sub(20), c, ext),
                    Key::Home if cmd => st.select(0, 0, false),
                    Key::Home => st.select(r, 0, ext),
                    Key::Delete | Key::Backspace => st.clear_sel(),
                    Key::F2 => {
                        let (r, c) = st.anchor;
                        st.editing = Some(st.sh().input(r, c).to_string());
                    }
                    Key::Z if cmd => st.undo(),
                    Key::Y if cmd => st.redo(),
                    Key::B if cmd => {
                        let b = st.active_style().bold;
                        st.style_sel(|s| s.bold = !b);
                    }
                    Key::I if cmd => {
                        let b = st.active_style().italic;
                        st.style_sel(|s| s.italic = !b);
                    }
                    Key::D if cmd => st.fill_down(),
                    Key::A if cmd => {
                        let (mr, mc) = st.sh().used();
                        st.anchor = (0, 0);
                        st.end = (mr, mc);
                    }
                    _ => {}
                }
            }
            egui::Event::Copy => st.copy(ctx, false),
            egui::Event::Cut => st.copy(ctx, true),
            egui::Event::Paste(t) => st.paste_text(&t),
            egui::Event::Text(t) => {
                if !ctx.input(|i| i.modifiers.command) {
                    st.edit_from_bar = false;
                    st.editing = Some(t);
                }
            }
            _ => {}
        }
    }
}

fn sheet_tabs(app: &mut App, ui: &mut egui::Ui, p: &theme::Palette) {
    ui.horizontal(|ui| {
        let n = app.sheet.wb.sheets.len();
        let mut switch = None;
        let mut delete = None;
        for i in 0..n {
            let name = app.sheet.wb.sheets[i].name.clone();
            if let Some((ri, buf)) = &mut app.sheet.renaming {
                if *ri == i {
                    let r = ui.add(egui::TextEdit::singleline(buf).desired_width(100.0));
                    r.request_focus();
                    if r.lost_focus() {
                        let nn = buf.trim().to_string();
                        if !nn.is_empty() && !app.sheet.wb.sheets.iter().any(|s| s.name == nn) {
                            app.sheet.snap();
                            app.sheet.wb.sheets[i].name = nn;
                        }
                        app.sheet.renaming = None;
                    }
                    continue;
                }
            }
            let sel = i == app.sheet.cur;
            let b = egui::Button::new(RichText::new(&name).color(if sel { p.accent } else { p.text }))
                .fill(if sel { p.panel } else { Color32::TRANSPARENT })
                .stroke(if sel { Stroke::new(1.0_f32, p.border) } else { Stroke::NONE });
            let r = ui.add(b);
            if r.clicked() {
                switch = Some(i);
            }
            if r.double_clicked() {
                app.sheet.renaming = Some((i, name.clone()));
            }
            r.context_menu(|ui| {
                if ui.button("Đổi tên").clicked() {
                    app.sheet.renaming = Some((i, name.clone()));
                    ui.close_menu();
                }
                if ui.add_enabled(n > 1, egui::Button::new("Xóa trang")).clicked() {
                    delete = Some(i);
                    ui.close_menu();
                }
            });
        }
        if oc::tool_btn(ui, ic::PLUS, "Thêm trang", true) {
            app.sheet.snap();
            let name = app.sheet.wb.unique_name("Trang");
            app.sheet.wb.sheets.push(Sheet::new(&name));
            app.sheet.cur = app.sheet.wb.sheets.len() - 1;
            app.sheet.anchor = (0, 0);
            app.sheet.end = (0, 0);
        }
        if let Some(i) = switch {
            app.sheet.cur = i;
            app.sheet.anchor = (0, 0);
            app.sheet.end = (0, 0);
        }
        if let Some(i) = delete {
            app.sheet.snap();
            app.sheet.wb.sheets.remove(i);
            app.sheet.cur = app.sheet.cur.min(app.sheet.wb.sheets.len() - 1);
            app.sheet.wb.recalc();
        }
    });
}

fn status(app: &mut App, ui: &mut egui::Ui, p: &theme::Palette) {
    let st = &app.sheet;
    let (r1, c1, r2, c2) = st.sel();
    let mut nums = vec![];
    let mut count = 0;
    if (r2 - r1 + 1) * (c2 - c1 + 1) <= 200_000 {
        for r in r1..=r2 {
            for c in c1..=c2 {
                match st.sh().value(r, c) {
                    Value::Num(n) => {
                        nums.push(n);
                        count += 1;
                    }
                    Value::Empty => {}
                    _ => count += 1,
                }
            }
        }
    }
    ui.horizontal(|ui| {
        ui.label(theme::muted(
            ui,
            &format!("{}{}", oc::file_name(&st.path, "Bảng tính mới"), if st.dirty { " •" } else { "" }),
        ));
        if st.busy {
            ui.spinner();
        }
        if !st.note.is_empty() {
            ui.label(
                RichText::new(&st.note)
                    .size(12.5)
                    .color(if st.note.starts_with('⚠') { p.danger } else { p.success }),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if nums.len() > 1 || (count > 1) {
                let sum: f64 = nums.iter().sum();
                let f = NumFmt::General;
                ui.label(theme::muted(ui, &format!("Đếm: {count}")));
                if !nums.is_empty() {
                    ui.label(theme::muted(ui, &format!("Trung bình: {}", f.format(sum / nums.len() as f64))));
                    ui.label(
                        RichText::new(format!("Tổng: {}", NumFmt::Decimal2.format(sum).trim_end_matches(",00")))
                            .strong()
                            .size(12.5),
                    );
                }
            }
        });
    });
}

// ------------------------------------------------------------------ AI

fn ai_panel(app: &mut App, ctx: &egui::Context, p: &theme::Palette) {
    egui::SidePanel::right("sheet_ai")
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
                    theme::section(ui, ic::CHAT_TEXT, "Bạn cần gì?");
                    oc::prompt_box(
                        ui,
                        &mut app.sheet.ai_text,
                        "VD: bảng lương 10 nhân viên có cột thưởng 10%\nhoặc: tổng cột lương của phòng Kế toán",
                        4,
                    );
                    ui.add_space(4.0);
                    let has = !app.sheet.ai_text.trim().is_empty();
                    let busy = app.sheet.busy;
                    ui.horizontal_wrapped(|ui| {
                        if theme::primary_button(ui, ic::TABLE, "Tạo dữ liệu", has && ready && !busy)
                            .on_disabled_hover_text("Cần bật AI")
                            .clicked()
                        {
                            let c = app.ai_ready().unwrap();
                            let req = app.sheet.ai_text.clone();
                            let at = app.sheet.anchor;
                            app.sheet.busy = true;
                            app.jobs.spawn("AI đang tạo dữ liệu…", move |tx| {
                                match oai::generate_table(&c, &req) {
                                    Ok(rows) => tx.send(Msg::Office(OfficeMsg::SheetTable { at, rows }))?,
                                    Err(e) => tx.send(Msg::Office(OfficeMsg::Error(format!("{e:#}"))))?,
                                }
                                Ok(())
                            });
                        }
                        if theme::button(ui, ic::FUNCTION, "Viết công thức", has && !busy)
                            .on_hover_text("Đặt công thức vào ô đang chọn. Chọn vùng dữ liệu trước nếu muốn")
                            .clicked()
                        {
                            formula_job(app);
                        }
                        if theme::button(ui, ic::QUESTION, "Hỏi dữ liệu", has && ready && !busy).clicked() {
                            let c = app.ai_ready().unwrap();
                            let q = app.sheet.ai_text.clone();
                            let csv = to_csv(app.sheet.sh());
                            app.sheet.busy = true;
                            app.sheet.answer.clear();
                            app.jobs.spawn("AI đang phân tích…", move |tx| {
                                match oai::ask_data(&c, &q, &csv) {
                                    Ok(a) => tx.send(Msg::Office(OfficeMsg::SheetAnswer(a)))?,
                                    Err(e) => tx.send(Msg::Office(OfficeMsg::Error(format!("{e:#}"))))?,
                                }
                                Ok(())
                            });
                        }
                    });
                    if !app.sheet.answer.is_empty() {
                        ui.add_space(6.0);
                        egui::Frame::new().fill(p.subtle).corner_radius(8).inner_margin(8).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(&app.sheet.answer);
                        });
                    }
                    ui.add_space(6.0);
                    ui.label(theme::muted(ui, "Công thức nhanh cho vùng chọn (không cần AI):"));
                    if let Some(c) = oc::chips(ui, &["Tổng", "Trung bình", "Lớn nhất", "Nhỏ nhất", "Đếm"]) {
                        app.sheet.ai_text = c;
                        formula_job(app);
                    }
                    if ready {
                        ui.add_space(6.0);
                        ui.label(theme::muted(ui, "Mẫu dữ liệu:"));
                        if let Some(c) = oc::chips(
                            ui,
                            &[
                                "Bảng lương nhân viên",
                                "Danh sách học sinh và điểm",
                                "Theo dõi chi tiêu tháng",
                                "Kế hoạch công việc tuần",
                            ],
                        ) {
                            app.sheet.ai_text = format!("Tạo {} (khoảng 10 hàng, có cột tổng bằng công thức)", c.to_lowercase());
                        }
                    }
                });
                ui.add_space(10.0);
                theme::card(ui, |ui| {
                    theme::section(ui, ic::INFO, "Mẹo");
                    for t in [
                        "Gõ thẳng vào ô; Enter xuống, Tab sang phải",
                        "Công thức bắt đầu bằng =, VD =B2*C2",
                        "Đang gõ công thức, bấm vào ô khác để chèn địa chỉ",
                        "Ctrl+D điền xuống, Ctrl+C/V chép dán (cả từ Excel)",
                        "Kéo mép tiêu đề cột để đổi độ rộng",
                        "Số kiểu Việt: 1.234,5 hoặc 1234.5 đều được",
                    ] {
                        ui.label(theme::muted(ui, &format!("• {t}")));
                    }
                });
            });
        });
}

fn to_csv(sh: &Sheet) -> String {
    let (mr, mc) = sh.used();
    let mut s = String::new();
    for r in 0..=mr.min(300) {
        let row: Vec<String> = (0..=mc.min(30)).map(|c| sh.value(r, c).text()).collect();
        s.push_str(&row.join(","));
        s.push('\n');
    }
    s
}

fn formula_job(app: &mut App) {
    let st = &app.sheet;
    let desc = st.ai_text.trim().to_string();
    let (r1, c1, r2, c2) = st.sel();
    // đích: ô ngay dưới vùng chọn (nếu chọn nhiều ô), ngược lại ô đang chọn
    let target = if r2 > r1 || c2 > c1 { (r2 + 1, c1) } else { (r1, c1) };
    let sel = if r2 > r1 || c2 > c1 {
        (r1, c1, r2, c2)
    } else {
        // một ô: lấy các ô số phía trên làm vùng
        let mut top = r1;
        while top > 0 && matches!(st.sh().value(top - 1, c1), Value::Num(_)) {
            top -= 1;
        }
        (top, c1, r1.saturating_sub(1), c1)
    };
    let headers: Vec<String> = (0..=st.sh().used().1).map(|c| st.sh().display(0, c)).collect();
    let ai = app.ai_ready();
    match oai::formula_for(None, &desc, sel, target, &headers) {
        Ok(f) if desc.split_whitespace().count() <= 5 || ai.is_none() => {
            on_msg(app, OfficeMsg::SheetFormula { at: target, f });
            return;
        }
        Err(e) if ai.is_none() => {
            app.sheet.note = format!("⚠ {e}");
            return;
        }
        _ => {}
    }
    app.sheet.busy = true;
    app.jobs.spawn("AI đang viết công thức…", move |tx| {
        match oai::formula_for(ai.as_ref(), &desc, sel, target, &headers) {
            Ok(f) => tx.send(Msg::Office(OfficeMsg::SheetFormula { at: target, f }))?,
            Err(e) => tx.send(Msg::Office(OfficeMsg::Error(format!("{e:#}"))))?,
        }
        Ok(())
    });
}
