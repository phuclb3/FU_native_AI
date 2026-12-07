//! Kết xuất trang PDF thành ảnh bằng PDFium (thư viện nạp động lúc chạy: pdfium.dll / libpdfium.dylib / libpdfium.so
//! đặt cạnh tệp chạy, trong thư mục cấu hình, hoặc cài trong hệ thống).

use pdfium_render::prelude::*;
use std::path::{Path, PathBuf};

pub struct Thumb {
    pub file: usize,
    pub page: u32,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

fn library_dirs() -> Vec<PathBuf> {
    let mut v = vec![];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            v.push(d.to_path_buf());
            // macOS .app: Contents/MacOS → Contents/Frameworks, Contents/Resources
            v.push(d.join("../Frameworks"));
            v.push(d.join("../Resources"));
            v.push(d.join("lib"));
        }
    }
    v.push(crate::config_dir());
    v.push(PathBuf::from("."));
    v
}

pub fn bind() -> Option<Pdfium> {
    for d in library_dirs() {
        let p = Pdfium::pdfium_platform_library_name_at_path(&d);
        if let Ok(b) = Pdfium::bind_to_library(&p) {
            return Some(Pdfium::new(b));
        }
    }
    Pdfium::bind_to_system_library().ok().map(Pdfium::new)
}

pub fn available() -> bool {
    bind().is_some()
}

/// Kết xuất ảnh thu nhỏ của các trang (rộng `width` px).
pub fn render(file_idx: usize, path: &Path, password: Option<&str>, width: i32, mut out: impl FnMut(Thumb)) -> anyhow::Result<()> {
    let Some(pdfium) = bind() else { anyhow::bail!("Không có PDFium") };
    let doc = pdfium
        .load_pdf_from_file(path, password)
        .map_err(|e| anyhow::anyhow!("PDFium: {e:?}"))?;
    let cfg = PdfRenderConfig::new().set_target_width(width).render_form_data(true);
    for (i, page) in doc.pages().iter().enumerate() {
        let bmp = page.render_with_config(&cfg).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        let img = bmp.as_image().to_rgba8();
        out(Thumb {
            file: file_idx,
            page: i as u32 + 1,
            width: img.width() as usize,
            height: img.height() as usize,
            rgba: img.into_raw(),
        });
    }
    Ok(())
}

/// Kết xuất một trang lớn để xem trước.
pub fn render_page(path: &Path, page: u32, width: i32) -> anyhow::Result<Thumb> {
    let Some(pdfium) = bind() else { anyhow::bail!("Không có PDFium") };
    let doc = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|e| anyhow::anyhow!("PDFium: {e:?}"))?;
    let p = doc.pages().get((page - 1) as u16).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let bmp = p
        .render_with_config(&PdfRenderConfig::new().set_target_width(width).render_form_data(true))
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let img = bmp.as_image().to_rgba8();
    Ok(Thumb {
        file: 0,
        page,
        width: img.width() as usize,
        height: img.height() as usize,
        rgba: img.into_raw(),
    })
}

/// Kết xuất trang theo độ phân giải (dpi) — dùng cho OCR / xuất ảnh.
pub fn render_page_dpi(path: &Path, page: u32, dpi: f32, password: Option<&str>) -> anyhow::Result<image::RgbaImage> {
    let Some(pdfium) = bind() else {
        anyhow::bail!("Chưa có thư viện PDFium (pdfium.dll / libpdfium.dylib) để kết xuất trang PDF thành ảnh")
    };
    let doc = pdfium
        .load_pdf_from_file(path, password)
        .map_err(|e| anyhow::anyhow!("PDFium: {e:?}"))?;
    let p = doc.pages().get((page - 1) as u16).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let w = (p.width().value * dpi / 72.0) as i32;
    let bmp = p
        .render_with_config(&PdfRenderConfig::new().set_target_width(w).render_form_data(true))
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    Ok(bmp.as_image().to_rgba8())
}

/// Xuất các trang thành ảnh PNG/JPG.
pub fn export_images(path: &Path, pages: &[u32], dpi: f32, out_dir: &Path, jpg: bool) -> anyhow::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(out_dir)?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut outs = vec![];
    for p in pages {
        let img = render_page_dpi(path, *p, dpi, None)?;
        let out = out_dir.join(format!("{stem}_trang_{p:03}.{}", if jpg { "jpg" } else { "png" }));
        if jpg {
            image::DynamicImage::ImageRgba8(img).to_rgb8().save(&out)?;
        } else {
            img.save(&out)?;
        }
        outs.push(out);
    }
    Ok(outs)
}
