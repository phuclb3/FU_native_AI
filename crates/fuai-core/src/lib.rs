//! FU Native AI — lõi xử lý: định dạng Word theo NĐ30, công cụ PDF, trợ lý AI local.

pub mod ai;
pub mod convert;
pub mod docx;
pub mod nd30;
pub mod ocr;
pub mod office;
pub mod pdf;
pub mod update;
pub mod workflow;
pub mod xml;

/// Thư mục cấu hình của ứng dụng (~/.config/fuai hoặc %APPDATA%\fuai).
pub fn config_dir() -> std::path::PathBuf {
    let d = dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("fuai");
    let _ = std::fs::create_dir_all(&d);
    d
}
