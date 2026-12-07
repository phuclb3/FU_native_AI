//! Dùng chung cho Soạn thảo / Bảng tính / Trình chiếu: phông chữ tài liệu, bảng màu, thông điệp nền.

use crate::theme::{self, ic};
use egui::{Color32, FontFamily, RichText, Vec2};
use fuai_core::office::ai::FormatOp;
use fuai_core::office::doc::{Document, Para, FONTS};
use fuai_core::office::slides::Deck;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

pub enum OfficeMsg {
    DocInsert {
        at: usize,
        paras: Vec<Para>,
    },
    DocFormat {
        ops: Vec<FormatOp>,
        understood: Vec<String>,
        sel: Vec<usize>,
        used_ai: bool,
    },
    DocRewrite {
        block: usize,
        text: String,
    },
    DocReplaced {
        doc: Document,
        note: String,
    },
    SheetTable {
        at: (u32, u32),
        rows: Vec<Vec<String>>,
    },
    SheetFormula {
        at: (u32, u32),
        f: String,
    },
    SheetAnswer(String),
    Deck {
        deck: Deck,
        append: bool,
    },
    SlideText {
        slide: usize,
        shape: usize,
        text: String,
    },
    Error(String),
}

// ------------------------------------------------------------------ phông chữ tài liệu

static AVAILABLE: OnceLock<HashSet<String>> = OnceLock::new();

fn candidates(name: &str) -> [Vec<String>; 4] {
    // [thường, đậm, nghiêng, đậm nghiêng] — tên tệp Windows, macOS, Linux (bản thay thế metric tương đương)
    let (win, mac, lin): ([&str; 4], [&str; 4], [&str; 4]) = match name {
        "Times New Roman" => (
            ["times.ttf", "timesbd.ttf", "timesi.ttf", "timesbi.ttf"],
            [
                "Times New Roman.ttf",
                "Times New Roman Bold.ttf",
                "Times New Roman Italic.ttf",
                "Times New Roman Bold Italic.ttf",
            ],
            [
                "LiberationSerif-Regular.ttf",
                "LiberationSerif-Bold.ttf",
                "LiberationSerif-Italic.ttf",
                "LiberationSerif-BoldItalic.ttf",
            ],
        ),
        "Arial" => (
            ["arial.ttf", "arialbd.ttf", "ariali.ttf", "arialbi.ttf"],
            ["Arial.ttf", "Arial Bold.ttf", "Arial Italic.ttf", "Arial Bold Italic.ttf"],
            [
                "LiberationSans-Regular.ttf",
                "LiberationSans-Bold.ttf",
                "LiberationSans-Italic.ttf",
                "LiberationSans-BoldItalic.ttf",
            ],
        ),
        "Calibri" => (
            ["calibri.ttf", "calibrib.ttf", "calibrii.ttf", "calibriz.ttf"],
            ["Calibri.ttf", "Calibri Bold.ttf", "Calibri Italic.ttf", "Calibri Bold Italic.ttf"],
            [
                "Carlito-Regular.ttf",
                "Carlito-Bold.ttf",
                "Carlito-Italic.ttf",
                "Carlito-BoldItalic.ttf",
            ],
        ),
        "Cambria" => (
            ["cambria.ttc", "cambriab.ttf", "cambriai.ttf", "cambriaz.ttf"],
            ["Cambria.ttf", "Cambria Bold.ttf", "Cambria Italic.ttf", "Cambria Bold Italic.ttf"],
            [
                "Caladea-Regular.ttf",
                "Caladea-Bold.ttf",
                "Caladea-Italic.ttf",
                "Caladea-BoldItalic.ttf",
            ],
        ),
        "Tahoma" => (
            ["tahoma.ttf", "tahomabd.ttf", "", ""],
            ["Tahoma.ttf", "Tahoma Bold.ttf", "", ""],
            ["", "", "", ""],
        ),
        "Verdana" => (
            ["verdana.ttf", "verdanab.ttf", "verdanai.ttf", "verdanaz.ttf"],
            ["Verdana.ttf", "Verdana Bold.ttf", "Verdana Italic.ttf", "Verdana Bold Italic.ttf"],
            ["", "", "", ""],
        ),
        "Segoe UI" => (
            ["segoeui.ttf", "segoeuib.ttf", "segoeuii.ttf", "segoeuiz.ttf"],
            ["", "", "", ""],
            ["", "", "", ""],
        ),
        _ => (
            ["cour.ttf", "courbd.ttf", "couri.ttf", "courbi.ttf"],
            [
                "Courier New.ttf",
                "Courier New Bold.ttf",
                "Courier New Italic.ttf",
                "Courier New Bold Italic.ttf",
            ],
            [
                "LiberationMono-Regular.ttf",
                "LiberationMono-Bold.ttf",
                "LiberationMono-Italic.ttf",
                "LiberationMono-BoldItalic.ttf",
            ],
        ),
    };
    let mut dirs: Vec<PathBuf> = vec![];
    if cfg!(windows) {
        let w = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        dirs.push(PathBuf::from(w).join("Fonts"));
        if let Some(l) = dirs::data_local_dir() {
            dirs.push(l.join("Microsoft").join("Windows").join("Fonts"));
        }
    } else if cfg!(target_os = "macos") {
        dirs.push("/System/Library/Fonts/Supplemental".into());
        dirs.push("/Library/Fonts".into());
        dirs.push("/Applications/Microsoft Word.app/Contents/Resources/DFonts".into());
        if let Some(h) = dirs::home_dir() {
            dirs.push(h.join("Library/Fonts"));
        }
    } else {
        for d in [
            "/usr/share/fonts/truetype/msttcorefonts",
            "/usr/share/fonts/truetype/liberation",
            "/usr/share/fonts/truetype/crosextra",
            "/usr/share/fonts/liberation",
            "/usr/share/fonts/truetype",
        ] {
            dirs.push(d.into());
        }
    }
    let mut out: [Vec<String>; 4] = Default::default();
    for (k, slot) in out.iter_mut().enumerate() {
        for d in &dirs {
            for f in [win[k], mac[k], lin[k]] {
                if !f.is_empty() {
                    slot.push(d.join(f).display().to_string());
                    slot.push(d.join(f.to_lowercase()).display().to_string());
                }
            }
        }
    }
    out
}

fn fam(name: &str, v: usize) -> String {
    format!("doc:{name}:{v}")
}

/// Nạp phông của hệ điều hành (Times New Roman, Arial…) để trang soạn thảo hiển thị gần đúng bản in.
pub fn add_doc_fonts(fonts: &mut egui::FontDefinitions) {
    let mut avail = HashSet::new();
    let fallback: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for name in FONTS {
        let c = candidates(name);
        for (v, files) in c.iter().enumerate() {
            let key = fam(name, v);
            let found = files.iter().find(|p| std::path::Path::new(p).exists());
            let mut list = vec![];
            if let Some(p) = found {
                if let Ok(bytes) = std::fs::read(p) {
                    fonts.font_data.insert(key.clone(), Arc::new(egui::FontData::from_owned(bytes)));
                    list.push(key.clone());
                    avail.insert(key.clone());
                }
            }
            // thiếu bản đậm → dùng phông đậm của giao diện
            if list.is_empty() && (v == 1 || v == 3) {
                list.push("bvp-semibold".into());
            }
            list.extend(fallback.iter().cloned());
            fonts.families.insert(FontFamily::Name(key.into()), list);
        }
    }
    let _ = AVAILABLE.set(avail);
}

/// Họ phông để vẽ chữ; trả về thêm cờ "cần nghiêng giả" khi không có bản nghiêng thật.
pub fn doc_family(font: &str, bold: bool, italic: bool) -> (FontFamily, bool) {
    let name = FONTS
        .iter()
        .find(|f| f.eq_ignore_ascii_case(font))
        .copied()
        .unwrap_or("Times New Roman");
    let avail = AVAILABLE.get();
    let v = match (bold, italic) {
        (false, false) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (true, true) => 3,
    };
    let has = |k: usize| avail.map(|a| a.contains(&fam(name, k))).unwrap_or(false);
    if italic && !has(v) {
        // không có bản nghiêng → dùng bản thường/đậm + nghiêng giả
        let b = if bold { 1 } else { 0 };
        return (FontFamily::Name(fam(name, b).into()), true);
    }
    (FontFamily::Name(fam(name, v).into()), false)
}

// ------------------------------------------------------------------ màu

pub const SWATCHES: [[u8; 3]; 20] = [
    [0, 0, 0],
    [64, 64, 64],
    [128, 128, 128],
    [191, 191, 191],
    [255, 255, 255],
    [192, 0, 0],
    [255, 0, 0],
    [255, 192, 0],
    [255, 255, 0],
    [146, 208, 80],
    [0, 176, 80],
    [0, 176, 240],
    [0, 112, 192],
    [0, 32, 96],
    [112, 48, 160],
    [255, 235, 156],
    [226, 239, 218],
    [221, 235, 247],
    [252, 228, 214],
    [237, 237, 237],
];

pub fn c32(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Nút chọn màu (icon có vạch màu bên dưới). Trả về Some(Some(màu)) / Some(None = tự động) khi chọn.
pub fn color_button(ui: &mut egui::Ui, icon: &str, tip: &str, current: Option<[u8; 3]>, auto_label: &str) -> Option<Option<[u8; 3]>> {
    let mut pick = None;
    let r = ui.menu_button(RichText::new(icon).size(17.0), |ui| {
        ui.set_min_width(176.0);
        if ui.button(auto_label).clicked() {
            pick = Some(None);
            ui.close_menu();
        }
        ui.add_space(4.0);
        egui::Grid::new(("sw", tip)).spacing([4.0, 4.0]).show(ui, |ui| {
            for (i, c) in SWATCHES.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), egui::Sense::click());
                ui.painter().rect_filled(rect, 4.0, c32(*c));
                ui.painter().rect_stroke(
                    rect,
                    4.0,
                    egui::Stroke::new(1.0_f32, Color32::from_gray(180)),
                    egui::StrokeKind::Inside,
                );
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    pick = Some(Some(*c));
                    ui.close_menu();
                }
                if i % 5 == 4 {
                    ui.end_row();
                }
            }
        });
    });
    // vạch màu dưới icon
    let rr = r.response.rect;
    let bar = egui::Rect::from_min_size(egui::pos2(rr.center().x - 8.0, rr.bottom() - 6.0), Vec2::new(16.0, 3.0));
    ui.painter().rect_filled(bar, 1.0, current.map(c32).unwrap_or(Color32::TRANSPARENT));
    r.response.on_hover_text(tip);
    pick
}

/// Nút bật/tắt trên thanh công cụ.
pub fn tool_toggle(ui: &mut egui::Ui, icon: &str, tip: &str, on: bool) -> bool {
    let p = theme::pal(ui);
    let b = egui::Button::new(RichText::new(icon).size(17.0).color(if on { p.accent } else { p.text }))
        .fill(if on { p.accent_soft } else { Color32::TRANSPARENT })
        .min_size(Vec2::new(30.0, 30.0));
    ui.add(b).on_hover_text(tip).clicked()
}

pub fn tool_btn(ui: &mut egui::Ui, icon: &str, tip: &str, enabled: bool) -> bool {
    let b = egui::Button::new(RichText::new(icon).size(17.0))
        .fill(Color32::TRANSPARENT)
        .min_size(Vec2::new(30.0, 30.0));
    ui.add_enabled(enabled, b).on_hover_text(tip).on_disabled_hover_text(tip).clicked()
}

pub fn sep(ui: &mut egui::Ui) {
    let p = theme::pal(ui);
    let (r, _) = ui.allocate_exact_size(Vec2::new(9.0, 26.0), egui::Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), egui::Stroke::new(1.0_f32, p.border));
}

/// Thanh công cụ dạng dải (ribbon) một hàng.
pub fn toolbar_frame<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = theme::pal(ui);
    egui::Frame::new()
        .fill(p.panel)
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                add(ui)
            })
            .inner
        })
        .inner
}

/// Khung trợ lý AI bên phải (chung giao diện cho 3 ứng dụng).
pub fn ai_panel_header(ui: &mut egui::Ui, ready: bool) {
    let p = theme::pal(ui);
    ui.horizontal(|ui| {
        ui.label(RichText::new(ic::SPARKLE).size(18.0).color(p.accent));
        ui.label(RichText::new("Trợ lý AI").font(egui::FontId::new(15.0, theme::semibold())));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ready {
                theme::pill(ui, "sẵn sàng", p.success);
            } else {
                theme::pill(ui, "chưa có AI", p.muted)
                    .on_hover_text("Lệnh định dạng/công thức thông dụng vẫn chạy được. Tải model ở thẻ Trợ lý AI để viết nội dung.");
            }
        });
    });
    ui.add_space(6.0);
}

pub fn prompt_box(ui: &mut egui::Ui, text: &mut String, hint: &str, rows: usize) -> bool {
    let r = ui.add(
        egui::TextEdit::multiline(text)
            .hint_text(hint)
            .desired_rows(rows)
            .desired_width(f32::INFINITY),
    );
    r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command)
}

pub fn chips(ui: &mut egui::Ui, items: &[&str]) -> Option<String> {
    let mut out = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for c in items {
            if ui.small_button(*c).clicked() {
                out = Some(c.to_string());
            }
        }
    });
    out
}

pub fn file_name(p: &Option<PathBuf>, def: &str) -> String {
    p.as_ref()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| def.to_string())
}

/// Bộ nhớ đệm ảnh → texture.
#[derive(Default)]
pub struct TexCache {
    map: std::collections::HashMap<u64, Option<egui::TextureHandle>>,
}

impl TexCache {
    pub fn get(&mut self, ctx: &egui::Context, bytes: &[u8]) -> Option<egui::TextureHandle> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.len().hash(&mut h);
        bytes[..bytes.len().min(4096)].hash(&mut h);
        bytes[bytes.len().saturating_sub(4096)..].hash(&mut h);
        let k = h.finish();
        self.map
            .entry(k)
            .or_insert_with(|| {
                let img = image::load_from_memory(bytes).ok()?;
                let img = if img.width() > 1600 || img.height() > 1600 {
                    img.thumbnail(1600, 1600)
                } else {
                    img
                };
                let rgba = img.to_rgba8();
                Some(ctx.load_texture(
                    format!("img{k}"),
                    egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], &rgba),
                    egui::TextureOptions::LINEAR,
                ))
            })
            .clone()
    }
}
