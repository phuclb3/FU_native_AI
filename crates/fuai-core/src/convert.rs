//! Chuyển Word → PDF bằng phần mềm có sẵn trên máy: Microsoft Word (Windows/macOS) hoặc LibreOffice.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

pub fn find_libreoffice() -> Option<PathBuf> {
    let candidates: Vec<PathBuf> = if cfg!(windows) {
        vec![
            r"C:\Program Files\LibreOffice\program\soffice.exe".into(),
            r"C:\Program Files (x86)\LibreOffice\program\soffice.exe".into(),
        ]
    } else if cfg!(target_os = "macos") {
        vec!["/Applications/LibreOffice.app/Contents/MacOS/soffice".into()]
    } else {
        vec![
            "/usr/bin/soffice".into(),
            "/usr/bin/libreoffice".into(),
            "/usr/local/bin/soffice".into(),
        ]
    };
    candidates.into_iter().find(|p| p.exists())
}

fn has_ms_word() -> bool {
    if cfg!(windows) {
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-Command", "[type]::GetTypeFromProgID('Word.Application') -ne $null"]);
        hidden(&mut c)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "True")
            .unwrap_or(false)
    } else if cfg!(target_os = "macos") {
        Path::new("/Applications/Microsoft Word.app").exists()
    } else {
        false
    }
}

/// Mô tả công cụ chuyển đổi khả dụng.
pub fn available_converter() -> Option<String> {
    if has_ms_word() {
        return Some("Microsoft Word".into());
    }
    find_libreoffice().map(|p| format!("LibreOffice ({})", p.display()))
}

/// Chuyển .docx → .pdf. Trả về đường dẫn PDF.
pub fn docx_to_pdf(input: &Path, output: &Path) -> Result<PathBuf> {
    let input = input.canonicalize().context("Không tìm thấy tệp Word")?;
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    // 1) Microsoft Word
    if cfg!(windows) && has_ms_word() {
        let out_abs = std::path::absolute(output).unwrap_or(output.to_path_buf());
        let script = format!(
            "$w = New-Object -ComObject Word.Application; $w.Visible = $false; \
             $d = $w.Documents.Open('{}', $false, $true); $d.SaveAs([ref]'{}', [ref]17); $d.Close($false); $w.Quit()",
            input.display().to_string().replace('\'', "''"),
            out_abs.display().to_string().replace('\'', "''")
        );
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script]);
        let st = hidden(&mut c).status()?;
        if st.success() && out_abs.exists() {
            return Ok(out_abs);
        }
    }
    if cfg!(target_os = "macos") && has_ms_word() {
        let out_abs = std::path::absolute(output).unwrap_or(output.to_path_buf());
        let script = format!(
            "tell application \"Microsoft Word\"\n open POSIX file \"{}\"\n set d to active document\n save as d file name (POSIX file \"{}\" as string) file format format PDF\n close d saving no\nend tell",
            input.display(),
            out_abs.display()
        );
        let st = Command::new("osascript").arg("-e").arg(&script).status()?;
        if st.success() && out_abs.exists() {
            return Ok(out_abs);
        }
    }
    // 2) LibreOffice
    let Some(so) = find_libreoffice() else {
        bail!("Không tìm thấy Microsoft Word hoặc LibreOffice để chuyển sang PDF. Hãy cài LibreOffice (miễn phí).");
    };
    let tmp = std::env::temp_dir().join(format!("fuai-conv-{}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let mut c = Command::new(so);
    c.args(["--headless", "--convert-to", "pdf", "--outdir"]).arg(&tmp).arg(&input);
    let o = hidden(&mut c).output()?;
    let produced = tmp.join(input.file_stem().unwrap()).with_extension("pdf");
    if !produced.exists() {
        bail!("LibreOffice chuyển đổi thất bại: {}", String::from_utf8_lossy(&o.stderr));
    }
    std::fs::copy(&produced, output)?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(output.to_path_buf())
}

/// Chuyển .doc / .rtf / .odt → .docx (Microsoft Word hoặc LibreOffice).
pub fn to_docx(input: &Path, output: &Path) -> Result<PathBuf> {
    let input = input.canonicalize().context("Không tìm thấy tệp")?;
    let out_abs = std::path::absolute(output).unwrap_or(output.to_path_buf());
    if cfg!(windows) && has_ms_word() {
        let script = format!(
            "$w = New-Object -ComObject Word.Application; $w.Visible = $false; \
             $d = $w.Documents.Open('{}', $false, $true); $d.SaveAs2([ref]'{}', [ref]16); $d.Close($false); $w.Quit()",
            input.display().to_string().replace('\'', "''"),
            out_abs.display().to_string().replace('\'', "''")
        );
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script]);
        if hidden(&mut c).status().map(|s| s.success()).unwrap_or(false) && out_abs.exists() {
            return Ok(out_abs);
        }
    }
    if cfg!(target_os = "macos") && has_ms_word() {
        let script = format!(
            "tell application \"Microsoft Word\"\n open POSIX file \"{}\"\n set d to active document\n save as d file name (POSIX file \"{}\" as string) file format format document\n close d saving no\nend tell",
            input.display(),
            out_abs.display()
        );
        if Command::new("osascript")
            .arg("-e")
            .arg(&script)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && out_abs.exists()
        {
            return Ok(out_abs);
        }
    }
    let Some(so) = find_libreoffice() else {
        bail!("Cần Microsoft Word hoặc LibreOffice để mở tệp .doc cũ. Hoặc mở bằng Word và lưu lại thành .docx.");
    };
    let tmp = std::env::temp_dir().join(format!("fuai-doc-{}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let mut c = Command::new(so);
    c.args(["--headless", "--convert-to", "docx", "--outdir"]).arg(&tmp).arg(&input);
    let o = hidden(&mut c).output()?;
    let produced = tmp.join(input.file_stem().unwrap()).with_extension("docx");
    if !produced.exists() {
        bail!("Chuyển đổi thất bại: {}", String::from_utf8_lossy(&o.stderr));
    }
    std::fs::copy(&produced, &out_abs)?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(out_abs)
}

/// Mở bất kỳ tệp văn bản Word: trả về đường dẫn .docx (chuyển đổi nếu cần).
pub fn ensure_docx(input: &Path) -> Result<PathBuf> {
    let e = input.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if e == "docx" {
        return Ok(input.to_path_buf());
    }
    let out = std::env::temp_dir().join(format!(
        "fuai-{}-{}.docx",
        std::process::id(),
        input.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
    ));
    to_docx(input, &out)
}

/// Chuyển định dạng bất kỳ bằng LibreOffice (VD .xlsx → pdf, .xls → xlsx, .ppt → pptx).
pub fn convert_with_office(input: &Path, output: &Path, to: &str) -> Result<PathBuf> {
    let input = input.canonicalize().context("Không tìm thấy tệp")?;
    if to == "pdf" && input.extension().map(|e| e == "docx").unwrap_or(false) {
        return docx_to_pdf(&input, output);
    }
    let Some(so) = find_libreoffice() else {
        bail!("Cần cài LibreOffice (miễn phí) để chuyển sang .{to}");
    };
    let tmp = std::env::temp_dir().join(format!("fuai-cv-{}-{}", std::process::id(), to));
    std::fs::create_dir_all(&tmp)?;
    let mut c = Command::new(so);
    c.args(["--headless", "--convert-to", to, "--outdir"]).arg(&tmp).arg(&input);
    let o = hidden(&mut c).output()?;
    let produced = tmp.join(input.file_stem().unwrap()).with_extension(to);
    if !produced.exists() {
        bail!("Chuyển đổi thất bại: {}", String::from_utf8_lossy(&o.stderr));
    }
    if let Some(p) = output.parent() {
        std::fs::create_dir_all(p).ok();
    }
    std::fs::copy(&produced, output)?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(output.to_path_buf())
}
