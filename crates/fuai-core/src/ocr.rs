//! Nhận dạng chữ (OCR) cho PDF scan và ảnh:
//! - Tesseract (miễn phí, rất tốt với tiếng Việt, cho tọa độ từng chữ → PDF tìm kiếm/chép được).
//! - Model AI có thị giác chạy local (Ollama: qwen2.5vl, gemma3…) → văn bản / Word.

use crate::ai::AiClient;
use crate::pdf::font::UniFont;
use crate::pdf::ops::{add_overlay_pub, flatten_inherited, geom, open, save};
use anyhow::{anyhow, bail, Context, Result};
use lopdf::Object;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OcrEngine {
    Tesseract,
    AiVision,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrOptions {
    pub engine: OcrEngine,
    /// Ngôn ngữ Tesseract, VD "vie+eng"
    pub lang: String,
    pub dpi: f32,
    pub pages: String,
    /// OCR cả trang đã có chữ
    pub force: bool,
}

impl Default for OcrOptions {
    fn default() -> Self {
        OcrOptions {
            engine: OcrEngine::Tesseract,
            lang: "vie+eng".into(),
            dpi: 300.0,
            pages: "all".into(),
            force: false,
        }
    }
}

fn hidden(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

/// Tìm chương trình tesseract (PATH, thư mục cài đặt mặc định, hoặc đi kèm ứng dụng).
pub fn find_tesseract() -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = vec![];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            cands.push(d.join("tesseract").join(if cfg!(windows) { "tesseract.exe" } else { "tesseract" }));
            cands.push(d.join("../Resources/tesseract/tesseract"));
        }
    }
    if cfg!(windows) {
        cands.push(r"C:\Program Files\Tesseract-OCR\tesseract.exe".into());
        cands.push(r"C:\Program Files (x86)\Tesseract-OCR\tesseract.exe".into());
        if let Ok(l) = std::env::var("LOCALAPPDATA") {
            cands.push(PathBuf::from(l).join(r"Programs\Tesseract-OCR\tesseract.exe"));
        }
    } else {
        cands.extend(
            [
                "/opt/homebrew/bin/tesseract",
                "/usr/local/bin/tesseract",
                "/usr/bin/tesseract",
                "/opt/local/bin/tesseract",
            ]
            .map(PathBuf::from),
        );
    }
    if let Some(p) = cands.into_iter().find(|p| p.exists()) {
        return Some(p);
    }
    let mut c = Command::new("tesseract");
    c.arg("--version");
    hidden(&mut c)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|_| PathBuf::from("tesseract"))
}

pub fn tessdata_dir() -> PathBuf {
    crate::config_dir().join("tessdata")
}

/// Các ngôn ngữ tesseract đang có (hệ thống + thư mục riêng của ứng dụng).
pub fn installed_langs(tess: &Path) -> Vec<String> {
    let mut out = vec![];
    let mut c = Command::new(tess);
    c.arg("--list-langs");
    if let Ok(o) = hidden(&mut c).output() {
        let s = String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr);
        out.extend(
            s.lines()
                .skip(1)
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty() && !l.contains(' ')),
        );
    }
    if let Ok(rd) = std::fs::read_dir(tessdata_dir()) {
        for e in rd.flatten() {
            if let Some(n) = e.file_name().to_str().and_then(|n| n.strip_suffix(".traineddata")) {
                out.push(n.to_string());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Tải dữ liệu ngôn ngữ (VD "vie") về thư mục riêng của ứng dụng.
pub fn download_lang(lang: &str) -> Result<PathBuf> {
    let dir = tessdata_dir();
    std::fs::create_dir_all(&dir)?;
    let url = format!("https://github.com/tesseract-ocr/tessdata_fast/raw/main/{lang}.traineddata");
    let resp = ureq::get(&url).call().map_err(|e| anyhow!("Không tải được {url}: {e}"))?;
    let mut data = vec![];
    std::io::Read::read_to_end(&mut resp.into_reader(), &mut data)?;
    let p = dir.join(format!("{lang}.traineddata"));
    std::fs::write(&p, data)?;
    // tesseract cần cả osd/eng khi dùng thư mục riêng
    Ok(p)
}

#[derive(Debug, Clone)]
pub struct OcrWord {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub conf: f32,
    pub block: u32,
    pub par: u32,
    pub line: u32,
}

/// Chạy tesseract trên một ảnh, trả về các từ kèm tọa độ (pixel).
pub fn tesseract_words(tess: &Path, image: &Path, lang: &str) -> Result<Vec<OcrWord>> {
    let mut c = Command::new(tess);
    c.arg(image).arg("stdout").args(["-l", lang, "--psm", "3"]);
    let own = tessdata_dir();
    let own_has = lang.split('+').all(|l| own.join(format!("{l}.traineddata")).exists());
    if own_has {
        c.arg("--tessdata-dir").arg(&own);
    }
    c.arg("tsv");
    let o = hidden(&mut c).output().context("Không chạy được tesseract")?;
    if !o.status.success() {
        bail!("Tesseract lỗi: {}", String::from_utf8_lossy(&o.stderr));
    }
    let s = String::from_utf8_lossy(&o.stdout);
    let mut words = vec![];
    for line in s.lines().skip(1) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 12 || f[0] != "5" {
            continue;
        }
        let text = f[11].trim();
        if text.is_empty() {
            continue;
        }
        let n = |i: usize| f[i].parse::<f32>().unwrap_or(0.0);
        words.push(OcrWord {
            text: text.to_string(),
            x: n(6),
            y: n(7),
            w: n(8),
            h: n(9),
            conf: n(10),
            block: n(2) as u32,
            par: n(3) as u32,
            line: n(4) as u32,
        });
    }
    Ok(words)
}

/// Ghép từ thành đoạn văn: dòng ngắn (kết thúc sớm) hoặc dòng bắt đầu bằng dấu liệt kê sẽ mở đoạn mới.
pub fn words_to_paragraphs(words: &[OcrWord]) -> Vec<String> {
    let mut pars: BTreeMap<(u32, u32), BTreeMap<u32, Vec<&OcrWord>>> = BTreeMap::new();
    for w in words {
        pars.entry((w.block, w.par)).or_default().entry(w.line).or_default().push(w);
    }
    let marker = regex::Regex::new(r"^(-|\+|•|\d+[.)]|[a-zđ]\)|Điều\s+\d+|Chương|Mục|Nơi nhận|[IVX]+\.)").unwrap();
    let mut out = vec![];
    for lines in pars.values() {
        // tách cột: khoảng trống lớn giữa hai từ trên cùng một dòng (VD tiêu đề 2 cột)
        let mut ls: Vec<(String, f32, f32)> = vec![];
        let mut column_split = false;
        for ws in lines.values() {
            let h = ws.iter().map(|w| w.h).sum::<f32>() / ws.len().max(1) as f32;
            let mut seg: Vec<&OcrWord> = vec![];
            let mut segs: Vec<Vec<&OcrWord>> = vec![];
            for w in ws {
                if let Some(last) = seg.last() {
                    if w.x - (last.x + last.w) > h * 3.0 {
                        segs.push(std::mem::take(&mut seg));
                    }
                }
                seg.push(w);
            }
            segs.push(seg);
            if segs.len() > 1 {
                column_split = true;
            }
            for sg in segs {
                let t = sg.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
                let x0 = sg.iter().map(|w| w.x).fold(f32::MAX, f32::min);
                let x1 = sg.iter().map(|w| w.x + w.w).fold(0.0, f32::max);
                ls.push((t, x0, x1));
            }
        }
        if column_split {
            // khối nhiều cột: mỗi đoạn cột là một đoạn văn riêng
            out.extend(ls.into_iter().map(|l| l.0).filter(|t| !t.trim().is_empty()));
            continue;
        }
        let max_x1 = ls.iter().map(|l| l.2).fold(0.0, f32::max);
        let min_x0 = ls.iter().map(|l| l.1).fold(f32::MAX, f32::min);
        let width = (max_x1 - min_x0).max(1.0);
        let mut cur = String::new();
        let mut prev_short = true;
        for (t, x0, x1) in &ls {
            let starts_new = prev_short || marker.is_match(t) || crate::nd30::classify::is_upper(t);
            if starts_new && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(t);
            prev_short = (max_x1 - x1) > width * 0.15
                || crate::nd30::classify::is_upper(t)
                || (*x0 - min_x0) > width * 0.25 && (max_x1 - x1) > width * 0.05;
        }
        if !cur.trim().is_empty() {
            out.push(cur);
        }
    }
    out
}

const AI_OCR_PROMPT: &str =
    "Đây là ảnh chụp một trang văn bản tiếng Việt. Hãy chép lại CHÍNH XÁC toàn bộ chữ trong ảnh, đúng dấu tiếng Việt, \
giữ nguyên thứ tự và cách xuống dòng giữa các đoạn (mỗi đoạn cách nhau một dòng trống). Không thêm lời bình, không dịch, không tóm tắt.";

fn tmp_dir() -> Result<PathBuf> {
    let d = std::env::temp_dir().join(format!("fuai-ocr-{}", std::process::id()));
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

fn page_has_text(doc: &lopdf::Document, pid: lopdf::ObjectId) -> bool {
    crate::pdf::text::scan_page(doc, pid)
        .map(|s| s.glyphs.iter().filter(|g| g.render_mode != 3 && !g.text.trim().is_empty()).count() > 20)
        .unwrap_or(false)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OcrStats {
    pub pages_ocr: u32,
    pub pages_skipped: u32,
    pub words: usize,
}

/// Biến PDF scan thành PDF tìm kiếm & chép chữ được (thêm lớp chữ ẩn đúng vị trí, giữ nguyên hình gốc).
pub fn ocr_pdf_searchable(input: &Path, output: &Path, opts: &OcrOptions, mut progress: impl FnMut(u32, u32)) -> Result<OcrStats> {
    let tess = find_tesseract().ok_or_else(|| anyhow!("Chưa cài Tesseract OCR. Windows: tải bộ cài tại github.com/UB-Mannheim/tesseract/wiki (chọn thêm Vietnamese); macOS: brew install tesseract tesseract-lang"))?;
    let mut doc = open(input, None)?;
    flatten_inherited(&mut doc);
    let pages = doc.get_pages();
    let sel = crate::pdf::parse_ranges(&opts.pages, pages.len() as u32)?;
    let dir = tmp_dir()?;
    let mut stats = OcrStats::default();
    let mut all_words: Vec<(u32, Vec<OcrWord>, u32, u32)> = vec![];
    for (k, p) in sel.iter().enumerate() {
        progress(k as u32, sel.len() as u32);
        let pid = pages[p];
        if !opts.force && page_has_text(&doc, pid) {
            stats.pages_skipped += 1;
            continue;
        }
        let img = crate::pdf::render::render_page_dpi(input, *p, opts.dpi, None)?;
        let (iw, ih) = (img.width(), img.height());
        let ip = dir.join(format!("p{p}.png"));
        image::DynamicImage::ImageRgba8(img).to_luma8().save(&ip)?;
        let words = tesseract_words(&tess, &ip, &opts.lang)?;
        stats.words += words.len();
        stats.pages_ocr += 1;
        all_words.push((*p, words, iw, ih));
    }
    let used: String = all_words
        .iter()
        .flat_map(|(_, w, _, _)| w.iter().map(|x| x.text.as_str()))
        .collect::<Vec<_>>()
        .join(" ");
    if !used.is_empty() {
        let font = UniFont::styled(false, false, false)?;
        let emb = font.embed(&mut doc, &used)?;
        for (p, words, iw, ih) in &all_words {
            let pid = pages[p];
            let g = geom(&doc, pid);
            let (sx, sy) = (g.w / *iw as f32, g.h / *ih as f32);
            let mut ops = format!(
                "{} cm\nBT\n3 Tr\n",
                g.cm.iter().map(|v| format!("{v:.4}")).collect::<Vec<_>>().join(" ")
            );
            for w in words {
                let fs = (w.h * sy).max(2.0);
                let natural = font.width(&w.text, fs).max(0.1);
                let target = w.w * sx;
                let tz = (target / natural * 100.0).clamp(10.0, 500.0);
                let x = w.x * sx;
                let y = g.h - (w.y + w.h) * sy + fs * 0.2;
                ops.push_str(&format!(
                    "/FOcr {fs:.2} Tf {tz:.1} Tz 1 0 0 1 {x:.2} {y:.2} Tm <{}> Tj\n",
                    emb.hex(&w.text)
                ));
            }
            ops.push_str("ET");
            crate::pdf::ops::add_resource_pub(&mut doc, pid, b"Font", "FOcr", Object::Reference(emb.id))?;
            add_overlay_pub(&mut doc, pid, ops, false)?;
        }
    }
    progress(sel.len() as u32, sel.len() as u32);
    let _ = std::fs::remove_dir_all(&dir);
    doc.compress();
    save(&mut doc, output)?;
    Ok(stats)
}

/// OCR ra danh sách đoạn văn (từ PDF hoặc ảnh), mỗi trang một nhóm.
pub fn ocr_paragraphs(
    input: &Path,
    opts: &OcrOptions,
    ai: Option<&AiClient>,
    mut progress: impl FnMut(u32, u32),
) -> Result<Vec<Vec<String>>> {
    let e = input.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let dir = tmp_dir()?;
    let mut images: Vec<PathBuf> = vec![];
    if matches!(e.as_str(), "png" | "jpg" | "jpeg" | "tif" | "tiff" | "bmp") {
        images.push(input.to_path_buf());
    } else {
        let doc = open(input, None)?;
        let n = doc.get_pages().len() as u32;
        for p in crate::pdf::parse_ranges(&opts.pages, n)? {
            let img = crate::pdf::render::render_page_dpi(input, p, opts.dpi, None)?;
            let ip = dir.join(format!("p{p}.png"));
            image::DynamicImage::ImageRgba8(img).to_luma8().save(&ip)?;
            images.push(ip);
        }
    }
    let mut out = vec![];
    for (k, img) in images.iter().enumerate() {
        progress(k as u32, images.len() as u32);
        match opts.engine {
            OcrEngine::Tesseract => {
                let tess = find_tesseract().ok_or_else(|| anyhow!("Chưa cài Tesseract OCR"))?;
                out.push(words_to_paragraphs(&tesseract_words(&tess, img, &opts.lang)?));
            }
            OcrEngine::AiVision => {
                let c = ai.ok_or_else(|| anyhow!("Cần kết nối trợ lý AI có thị giác (VD qwen2.5vl, gemma3)"))?;
                // giảm kích thước ảnh cho model nhỏ
                let im = image::open(img)?;
                let im = if im.width() > 1600 {
                    im.resize(1600, 1600 * im.height() / im.width(), image::imageops::FilterType::Triangle)
                } else {
                    im
                };
                let mut png = std::io::Cursor::new(vec![]);
                im.write_to(&mut png, image::ImageFormat::Png)?;
                let text = c.chat_image(AI_OCR_PROMPT, png.get_ref())?;
                out.push(
                    text.split("\n\n")
                        .map(|p| p.trim().replace('\n', " "))
                        .filter(|p| !p.is_empty())
                        .collect(),
                );
            }
        }
    }
    progress(images.len() as u32, images.len() as u32);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(out)
}

/// OCR → tệp Word (.docx) để chỉnh sửa và định dạng NĐ30 tiếp.
pub fn ocr_to_docx(input: &Path, output: &Path, opts: &OcrOptions, ai: Option<&AiClient>, progress: impl FnMut(u32, u32)) -> Result<usize> {
    let pages = ocr_paragraphs(input, opts, ai, progress)?;
    let paras: Vec<String> = pages.into_iter().flatten().collect();
    crate::docx::create_simple_docx(&paras, output)?;
    Ok(paras.len())
}
