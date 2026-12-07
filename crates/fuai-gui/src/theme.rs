//! Hệ thống giao diện: bảng màu, phông, icon và các thành phần dùng chung.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Stroke, Vec2};
pub use egui_phosphor::regular as ic;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub subtle: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub nav_bg: Color32,
    pub nav_text: Color32,
    pub nav_active: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub brand: Color32,
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: Color32::from_rgb(0x12, 0x15, 0x1B),
            panel: Color32::from_rgb(0x1B, 0x1F, 0x27),
            subtle: Color32::from_rgb(0x23, 0x28, 0x32),
            border: Color32::from_rgb(0x2E, 0x34, 0x40),
            text: Color32::from_rgb(0xE7, 0xEA, 0xF0),
            muted: Color32::from_rgb(0x8B, 0x93, 0xA3),
            accent: Color32::from_rgb(0x5B, 0x8D, 0xF6),
            accent_soft: Color32::from_rgb(0x22, 0x33, 0x55),
            nav_bg: Color32::from_rgb(0x0D, 0x10, 0x15),
            nav_text: Color32::from_rgb(0xB8, 0xC0, 0xCE),
            nav_active: Color32::from_rgb(0x22, 0x2B, 0x3D),
            success: Color32::from_rgb(0x3C, 0xB3, 0x71),
            warning: Color32::from_rgb(0xE8, 0xA3, 0x3A),
            danger: Color32::from_rgb(0xEF, 0x5B, 0x5B),
            brand: Color32::from_rgb(0xE0, 0x3C, 0x3C),
        }
    } else {
        Palette {
            bg: Color32::from_rgb(0xF3, 0xF5, 0xF9),
            panel: Color32::WHITE,
            subtle: Color32::from_rgb(0xF6, 0xF8, 0xFB),
            border: Color32::from_rgb(0xE2, 0xE6, 0xEE),
            text: Color32::from_rgb(0x1C, 0x23, 0x33),
            muted: Color32::from_rgb(0x6B, 0x75, 0x88),
            accent: Color32::from_rgb(0x1F, 0x5F, 0xD6),
            accent_soft: Color32::from_rgb(0xE8, 0xEF, 0xFC),
            nav_bg: Color32::from_rgb(0x10, 0x23, 0x45),
            nav_text: Color32::from_rgb(0xC5, 0xD0, 0xE4),
            nav_active: Color32::from_rgb(0x1E, 0x3A, 0x6E),
            success: Color32::from_rgb(0x1E, 0x9E, 0x5A),
            warning: Color32::from_rgb(0xD9, 0x8B, 0x16),
            danger: Color32::from_rgb(0xD6, 0x3B, 0x3B),
            brand: Color32::from_rgb(0xC8, 0x1E, 0x2B),
        }
    }
}

pub fn pal(ui: &egui::Ui) -> Palette {
    palette(ui.visuals().dark_mode)
}

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "bvp".into(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../../../assets/fonts/BeVietnamPro-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "bvp-semibold".into(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../../../assets/fonts/BeVietnamPro-SemiBold.ttf"
        ))),
    );
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "bvp".into());
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    let mut sb = vec!["bvp-semibold".to_string(), "phosphor".to_string()];
    sb.extend(
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|f| f != "bvp"),
    );
    fonts.families.insert(semibold(), sb);
    crate::office_common::add_doc_fonts(&mut fonts);
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context, dark: bool) {
    let p = palette(dark);
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.panel;
    v.extreme_bg_color = p.subtle;
    v.faint_bg_color = p.subtle;
    v.window_stroke = Stroke::new(1.0_f32, p.border);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0_f32, p.accent);
    v.hyperlink_color = p.accent;
    v.override_text_color = Some(p.text);
    let r = CornerRadius::same(8);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    v.widgets.inactive.weak_bg_fill = p.subtle;
    v.widgets.inactive.bg_fill = p.subtle;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text);
    v.widgets.hovered.weak_bg_fill = p.accent_soft;
    v.widgets.hovered.bg_fill = p.accent_soft;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text);
    v.widgets.active.weak_bg_fill = p.accent_soft;
    v.widgets.active.bg_fill = p.accent;
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text);
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 90 } else { 35 }),
    };
    v.window_shadow = v.popup_shadow;
    ctx.set_visuals(v);

    let mut s = (*ctx.style()).clone();
    s.spacing.item_spacing = Vec2::new(8.0, 8.0);
    s.spacing.button_padding = Vec2::new(12.0, 6.0);
    s.spacing.interact_size.y = 30.0;
    s.spacing.combo_width = 120.0;
    s.text_styles = [
        (egui::TextStyle::Heading, FontId::new(20.0, semibold())),
        (egui::TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (egui::TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
        (egui::TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
        (egui::TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
    ]
    .into();
    ctx.set_style(s);
}

// ---------------------------------------------------------------- thành phần

/// Khối dạng thẻ.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = pal(ui);
    egui::Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Tiêu đề trang: icon + tên + phụ đề ngắn.
pub fn page_title(ui: &mut egui::Ui, icon: &str, title: &str, subtitle: &str) {
    let p = pal(ui);
    let w = (ui.available_width() * 0.42).max(220.0);
    ui.allocate_ui_with_layout(egui::vec2(w, 44.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 10.0, p.accent_soft);
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            icon,
            FontId::new(22.0, FontFamily::Proportional),
            p.accent,
        );
        ui.vertical(|ui| {
            ui.add_space(1.0);
            ui.label(RichText::new(title).font(FontId::new(19.0, semibold())));
            if !subtitle.is_empty() {
                ui.add(egui::Label::new(RichText::new(subtitle).color(p.muted).size(12.5)).truncate());
            }
        });
    });
}

pub fn section(ui: &mut egui::Ui, icon: &str, title: &str) {
    let p = pal(ui);
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon).size(16.0).color(p.accent));
        ui.label(RichText::new(title).font(FontId::new(14.5, semibold())));
    });
    ui.add_space(2.0);
}

pub fn primary_button(ui: &mut egui::Ui, icon: &str, text: &str, enabled: bool) -> egui::Response {
    let p = pal(ui);
    let b = egui::Button::new(
        RichText::new(format!("{icon}  {text}"))
            .color(Color32::WHITE)
            .font(FontId::new(14.0, semibold())),
    )
    .fill(if enabled { p.accent } else { p.muted })
    .stroke(Stroke::NONE)
    .corner_radius(8)
    .min_size(Vec2::new(0.0, 34.0));
    ui.add_enabled(enabled, b)
}

pub fn button(ui: &mut egui::Ui, icon: &str, text: &str, enabled: bool) -> egui::Response {
    let b = egui::Button::new(format!("{icon}  {text}")).min_size(Vec2::new(0.0, 34.0));
    ui.add_enabled(enabled, b)
}

/// Nút chỉ có icon, kèm chú thích khi rê chuột.
pub fn icon_button(ui: &mut egui::Ui, icon: &str, tip: &str, enabled: bool) -> egui::Response {
    let b = egui::Button::new(RichText::new(icon).size(17.0)).min_size(Vec2::new(34.0, 34.0));
    ui.add_enabled(enabled, b).on_hover_text(tip).on_disabled_hover_text(tip)
}

pub fn pill(ui: &mut egui::Ui, text: &str, color: Color32) -> egui::Response {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30);
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| ui.label(RichText::new(text).color(color).size(12.0)))
        .response
}

pub fn muted(ui: &egui::Ui, text: &str) -> RichText {
    RichText::new(text).color(pal(ui).muted).size(12.5)
}

/// Mục trên thanh điều hướng trái.
pub fn nav_item(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool) -> egui::Response {
    let p = pal(ui);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), egui::Sense::click());
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 10.0, p.nav_active);
        let bar = egui::Rect::from_min_size(rect.min + Vec2::new(0.0, 10.0), Vec2::new(3.0, 22.0));
        painter.rect_filled(bar, 2.0, p.brand);
    } else if resp.hovered() {
        painter.rect_filled(rect, 10.0, Color32::from_white_alpha(10));
    }
    let col = if selected { Color32::WHITE } else { p.nav_text };
    painter.text(
        rect.min + Vec2::new(18.0, 21.0),
        egui::Align2::LEFT_CENTER,
        icon,
        FontId::new(19.0, FontFamily::Proportional),
        col,
    );
    painter.text(
        rect.min + Vec2::new(48.0, 21.0),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::new(14.0, if selected { semibold() } else { FontFamily::Proportional }),
        col,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Ô công cụ (icon lớn + nhãn ngắn) trong lưới công cụ.
pub fn tool_tile(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool, width: f32) -> egui::Response {
    let p = pal(ui);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 68.0), egui::Sense::click());
    let painter = ui.painter();
    let (fill, stroke, fg) = if selected {
        (p.accent_soft, Stroke::new(1.5_f32, p.accent), p.accent)
    } else if resp.hovered() {
        (p.subtle, Stroke::new(1.0_f32, p.accent), p.text)
    } else {
        (p.panel, Stroke::new(1.0_f32, p.border), p.text)
    };
    painter.rect(rect, 10.0, fill, stroke, egui::StrokeKind::Inside);
    painter.text(
        rect.center_top() + Vec2::new(0.0, 22.0),
        egui::Align2::CENTER_CENTER,
        icon,
        FontId::new(22.0, FontFamily::Proportional),
        if selected { p.accent } else { p.muted },
    );
    painter.text(
        rect.center_top() + Vec2::new(0.0, 50.0),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::new(12.0, if selected { semibold() } else { FontFamily::Proportional }),
        fg,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Trạng thái trống lớn ở giữa màn hình (vùng kéo-thả).
pub fn empty_state(ui: &mut egui::Ui, icon: &str, title: &str, subtitle: &str) -> bool {
    let p = pal(ui);
    let mut clicked = false;
    ui.add_space(30.0);
    ui.vertical_centered(|ui| {
        let w = ui.available_width().min(560.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 240.0), egui::Sense::click());
        let hovering_files = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let stroke_col = if resp.hovered() || hovering_files { p.accent } else { p.border };
        ui.painter()
            .rect(rect, 16.0, p.panel, Stroke::new(1.5_f32, stroke_col), egui::StrokeKind::Inside);
        // viền nét đứt giả: chấm nhỏ
        let c = rect.center();
        let circle = egui::Rect::from_center_size(c - Vec2::new(0.0, 46.0), Vec2::splat(72.0));
        ui.painter().rect_filled(circle, 36.0, p.accent_soft);
        ui.painter().text(
            circle.center(),
            egui::Align2::CENTER_CENTER,
            icon,
            FontId::new(34.0, FontFamily::Proportional),
            p.accent,
        );
        ui.painter().text(
            c + Vec2::new(0.0, 22.0),
            egui::Align2::CENTER_CENTER,
            title,
            FontId::new(16.0, semibold()),
            p.text,
        );
        ui.painter().text(
            c + Vec2::new(0.0, 48.0),
            egui::Align2::CENTER_CENTER,
            subtitle,
            FontId::new(12.5, FontFamily::Proportional),
            p.muted,
        );
        clicked = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    });
    clicked
}

/// Nhóm lựa chọn dạng "segmented control".
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let p = pal(ui);
    let mut changed = false;
    egui::Frame::new()
        .fill(p.subtle)
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (v, label) in options {
                    let sel = *value == *v;
                    let b = egui::Button::new(RichText::new(*label).color(if sel { p.accent } else { p.muted }).size(13.0))
                        .fill(if sel { p.panel } else { Color32::TRANSPARENT })
                        .stroke(if sel { Stroke::new(1.0_f32, p.border) } else { Stroke::NONE })
                        .corner_radius(7);
                    if ui.add(b).clicked() && !sel {
                        *value = *v;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Dòng nhãn — giá trị trong biểu mẫu cài đặt.
pub fn field_row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let col = pal(ui).muted;
        ui.allocate_ui_with_layout(Vec2::new(118.0, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(118.0);
            ui.label(RichText::new(label).color(col));
        });
        add(ui);
    });
}
