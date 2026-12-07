//! Chạy workflow: duyệt các khối theo thứ tự tô-pô, chuyển danh sách tệp giữa các khối.

use super::extract::{extract_info, lines_of, slug, text_of};
use super::*;
use crate::ai::{AiClient, ChatMessage};
use crate::pdf;
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Một tệp đang được xử lý cùng dữ liệu đi kèm.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkItem {
    pub path: PathBuf,
    /// Tệp gốc đã kích hoạt workflow
    pub source: PathBuf,
    pub meta: BTreeMap<String, String>,
}

impl WorkItem {
    pub fn new(p: PathBuf) -> Self {
        WorkItem {
            path: p.clone(),
            source: p,
            meta: BTreeMap::new(),
        }
    }
    fn ext(&self) -> String {
        self.path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    }
    fn stem(&self) -> String {
        self.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
    }
}

#[derive(Clone, Default)]
pub struct RunOptions {
    pub ai: Option<AiClient>,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunRecord {
    pub workflow_id: String,
    pub workflow_name: String,
    pub started: String,
    pub finished: String,
    pub ok: bool,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub errors: Vec<String>,
    pub log: Vec<String>,
}

/// Thứ tự tô-pô các khối (None nếu có vòng lặp).
pub fn topo_order(wf: &Workflow) -> Option<Vec<usize>> {
    let ids: Vec<usize> = wf.nodes.iter().map(|n| n.id).collect();
    let mut indeg: HashMap<usize, usize> = ids.iter().map(|i| (*i, 0)).collect();
    for e in &wf.edges {
        if let Some(d) = indeg.get_mut(&e.to) {
            *d += 1;
        }
    }
    let mut q: Vec<usize> = ids.iter().copied().filter(|i| indeg[i] == 0).collect();
    q.sort();
    let mut out = vec![];
    while let Some(n) = q.first().copied() {
        q.remove(0);
        out.push(n);
        for e in wf.edges.iter().filter(|e| e.from == n) {
            if let Some(d) = indeg.get_mut(&e.to) {
                *d -= 1;
                if *d == 0 {
                    q.push(e.to);
                }
            }
        }
    }
    (out.len() == ids.len()).then_some(out)
}

// ------------------------------------------------------------------ mẫu tên

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| if "/\\:*?\"<>|\n\r\t".contains(c) { '-' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Thay {trường} trong mẫu. Có sẵn: ten, ten_goc, duoi, tep, ngay, gio, nam, thang, ngay_trong_thang + các trường đã trích.
pub fn render(template: &str, it: &WorkItem, for_path: bool) -> String {
    let now = chrono::Local::now();
    let mut vars: BTreeMap<String, String> = BTreeMap::new();
    vars.insert("ten".into(), it.stem());
    vars.insert(
        "ten_goc".into(),
        it.source.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
    );
    vars.insert("duoi".into(), it.ext());
    vars.insert(
        "tep".into(),
        it.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
    );
    vars.insert(
        "ngay".into(),
        now.format(if for_path { "%Y-%m-%d" } else { "%d/%m/%Y" }).to_string(),
    );
    vars.insert("gio".into(), now.format(if for_path { "%H-%M" } else { "%H:%M" }).to_string());
    vars.insert("nam".into(), now.format("%Y").to_string());
    vars.insert("thang".into(), now.format("%m").to_string());
    vars.insert("ngay_trong_thang".into(), now.format("%d").to_string());
    for (k, v) in &it.meta {
        if k != "text" {
            vars.insert(k.clone(), v.clone());
        }
    }
    let mut out = String::new();
    let mut rest = template;
    while let Some(a) = rest.find('{') {
        out.push_str(&rest[..a]);
        match rest[a..].find('}') {
            Some(b) => {
                let key = slug(&rest[a + 1..a + b]);
                let v = vars.get(&key).cloned().unwrap_or_default();
                out.push_str(&if for_path { sanitize(&v) } else { v });
                rest = &rest[a + b + 1..];
            }
            None => {
                out.push_str(&rest[a..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.to_string(), String::new()),
    };
    for i in 2..10000 {
        let c = dir.join(format!("{stem} ({i}){ext}"));
        if !c.exists() {
            return c;
        }
    }
    p
}

pub fn expand_home(s: &str) -> PathBuf {
    if let Some(r) = s.strip_prefix("~/") {
        if let Some(h) = dirs::home_dir() {
            return h.join(r);
        }
    }
    PathBuf::from(s)
}

/// Các tệp khớp mẫu (VD "*.pdf;*.docx") trong thư mục.
pub fn list_files(folder: &Path, patterns: &str, recursive: bool) -> Vec<PathBuf> {
    let pats: Vec<String> = patterns
        .split([';', ',', ' '])
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    let matches = |name: &str| {
        let n = name.to_lowercase();
        if n.starts_with("~$") || n.starts_with('.') || n.ends_with(".part") || n.ends_with(".tmp") {
            return false;
        }
        pats.is_empty()
            || pats.iter().any(|p| {
                if p == "*" || p == "*.*" {
                    true
                } else if let Some(ext) = p.strip_prefix("*.") {
                    n.ends_with(&format!(".{ext}"))
                } else if let Some(sub) = p.strip_prefix('*') {
                    n.ends_with(sub)
                } else {
                    n.contains(p.as_str())
                }
            })
    };
    let mut out = vec![];
    fn walk(d: &Path, rec: bool, m: &dyn Fn(&str) -> bool, out: &mut Vec<PathBuf>, depth: u32) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if rec && depth < 8 {
                    walk(&p, rec, m, out, depth + 1);
                }
            } else if m(&e.file_name().to_string_lossy()) {
                out.push(p);
            }
        }
    }
    walk(folder, recursive, &matches, &mut out, 0);
    out.sort();
    out
}

// ------------------------------------------------------------------ AI

fn ai_json(ai: &AiClient, system: &str, user: &str) -> Result<serde_json::Value> {
    ai.chat_json(&[ChatMessage::system(system), ChatMessage::user(user)])
}

fn short_text(it: &WorkItem, max: usize) -> String {
    let t = it.meta.get("text").cloned().unwrap_or_else(|| text_of(&it.path));
    t.chars().take(max).collect()
}

// ------------------------------------------------------------------ chạy

struct Ctx<'a> {
    work: PathBuf,
    opts: &'a RunOptions,
    rec: RunRecord,
    moved: HashSet<PathBuf>,
}

impl Ctx<'_> {
    fn out_dir(&self, node: usize) -> PathBuf {
        let d = self.work.join(format!("n{node}"));
        let _ = std::fs::create_dir_all(&d);
        d
    }
    fn log(&mut self, s: String, cb: &mut dyn FnMut(&str)) {
        cb(&s);
        self.rec.log.push(s);
    }
}

fn ensure_docx(it: &mut WorkItem, dir: &Path) -> Result<()> {
    match it.ext().as_str() {
        "docx" => Ok(()),
        "doc" | "rtf" | "odt" => {
            let out = dir.join(format!("{}.docx", it.stem()));
            it.path = crate::convert::to_docx(&it.path, &out)?;
            Ok(())
        }
        e => bail!("Khối này cần tệp Word, nhận được .{e}"),
    }
}

fn ensure_pdf(it: &mut WorkItem, dir: &Path) -> Result<()> {
    match it.ext().as_str() {
        "pdf" => Ok(()),
        "docx" | "doc" | "rtf" | "odt" => {
            let out = dir.join(format!("{}.pdf", it.stem()));
            crate::convert::docx_to_pdf(&it.path, &out)?;
            it.path = out;
            Ok(())
        }
        "png" | "jpg" | "jpeg" => {
            let out = dir.join(format!("{}.pdf", it.stem()));
            pdf::images_to_pdf(std::slice::from_ref(&it.path), &out, 10.0, false)?;
            it.path = out;
            Ok(())
        }
        e => bail!("Khối này cần tệp PDF, nhận được .{e}"),
    }
}

fn cond_ok(it: &WorkItem, field: CondField, key: &str, op: CondOp, value: &str) -> bool {
    let subject: String = match field {
        CondField::Ext => it.ext(),
        CondField::Name => it.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        CondField::Text => it.meta.get("text").cloned().unwrap_or_else(|| text_of(&it.path)),
        CondField::Field => it.meta.get(&slug(key)).cloned().unwrap_or_default(),
        CondField::Pages => pdf::open(&it.path, None)
            .map(|d| d.get_pages().len().to_string())
            .unwrap_or_default(),
    };
    let (s, v) = (subject.to_lowercase(), value.trim().trim_start_matches('.').to_lowercase());
    match op {
        CondOp::Equals => s.trim() == v,
        CondOp::Contains => v.split(['|', ';']).any(|x| !x.trim().is_empty() && s.contains(x.trim())),
        CondOp::StartsWith => s.trim_start().starts_with(&v),
        CondOp::Regex => regex::Regex::new(value).map(|r| r.is_match(&subject)).unwrap_or(false),
        CondOp::Greater => s
            .trim()
            .parse::<f64>()
            .ok()
            .zip(v.parse::<f64>().ok())
            .map(|(a, b)| a > b)
            .unwrap_or(false),
        CondOp::Less => s
            .trim()
            .parse::<f64>()
            .ok()
            .zip(v.parse::<f64>().ok())
            .map(|(a, b)| a < b)
            .unwrap_or(false),
        CondOp::NotEmpty => !s.trim().is_empty(),
    }
}

/// Xử lý một khối cho một tệp (đa số khối). Trả về các tệp ra.
fn run_item(kind: &NodeKind, mut it: WorkItem, dir: &Path, cx: &mut Ctx) -> Result<Vec<WorkItem>> {
    let ai = cx.opts.ai.clone();
    match kind {
        NodeKind::ToDocx => ensure_docx(&mut it, dir)?,
        NodeKind::FormatNd30 { prompt, spec_file } => {
            ensure_docx(&mut it, dir)?;
            let mut spec = if spec_file.trim().is_empty() {
                crate::nd30::FormatSpec::default()
            } else {
                crate::nd30::FormatSpec::load(&expand_home(spec_file))?
            };
            if !prompt.trim().is_empty() {
                let r = crate::ai::tasks::prompt_to_patch(ai.as_ref(), &spec, prompt)?;
                spec.apply_json_patch(&r.patch)?;
            }
            let out = dir.join(format!("{}.docx", it.stem()));
            let (_rep, issues) = crate::nd30::format_file(&it.path, &out, &spec)?;
            it.meta.insert(
                "loi_the_thuc".into(),
                issues
                    .iter()
                    .filter(|i| i.severity == crate::nd30::Severity::Loi)
                    .count()
                    .to_string(),
            );
            it.path = out;
        }
        NodeKind::ToPdf => ensure_pdf(&mut it, dir)?,
        NodeKind::Ocr { output, lang } => {
            let opts = crate::ocr::OcrOptions {
                lang: if lang.trim().is_empty() { "vie+eng".into() } else { lang.clone() },
                ..Default::default()
            };
            match output {
                OcrOut::Pdf => {
                    ensure_pdf(&mut it, dir)?;
                    let out = dir.join(format!("{}.pdf", it.stem()));
                    crate::ocr::ocr_pdf_searchable(&it.path, &out, &opts, |_, _| {})?;
                    it.path = out;
                }
                OcrOut::Docx => {
                    let out = dir.join(format!("{}.docx", it.stem()));
                    crate::ocr::ocr_to_docx(&it.path, &out, &opts, None, |_, _| {})?;
                    it.path = out;
                }
            }
        }
        NodeKind::SplitPdf { every } => {
            ensure_pdf(&mut it, dir)?;
            let parts = pdf::split(&it.path, &pdf::SplitMode::Every((*every).max(1)), dir, None)?;
            return Ok(parts
                .into_iter()
                .map(|p| WorkItem {
                    path: p,
                    source: it.source.clone(),
                    meta: it.meta.clone(),
                })
                .collect());
        }
        NodeKind::Watermark { text, opacity } => {
            ensure_pdf(&mut it, dir)?;
            let out = dir.join(format!("{}.pdf", it.stem()));
            let st = pdf::TextStamp {
                text: render(text, &it, false),
                opacity: *opacity,
                ..Default::default()
            };
            pdf::stamp_text(&it.path, &st, &out, None)?;
            it.path = out;
        }
        NodeKind::PageNumbers { format, skip_first } => {
            ensure_pdf(&mut it, dir)?;
            let out = dir.join(format!("{}.pdf", it.stem()));
            pdf::number_pages(
                &it.path,
                &pdf::PageNumbering {
                    format: format.clone(),
                    skip_first: *skip_first,
                    ..Default::default()
                },
                &out,
                None,
            )?;
            it.path = out;
        }
        NodeKind::StampImage { image, width_mm, pages } => {
            ensure_pdf(&mut it, dir)?;
            let out = dir.join(format!("{}.pdf", it.stem()));
            let st = pdf::ImageStamp {
                image: expand_home(image),
                width_mm: *width_mm,
                anchor: pdf::Anchor::BottomRight,
                offset_mm: (0.0, 0.0),
                margin_mm: 20.0,
                opacity: 1.0,
                pages: pages.clone(),
            };
            pdf::stamp_image(&it.path, &st, &out, None)?;
            it.path = out;
        }
        NodeKind::DigitalSign {
            pfx,
            password,
            thumbprint,
            reason,
            visible,
        } => {
            ensure_pdf(&mut it, dir)?;
            let out = dir.join(format!("{}.pdf", it.stem()));
            let signer = if !pfx.trim().is_empty() {
                pdf::sign::Signer::Pfx {
                    path: expand_home(pfx),
                    password: password.clone(),
                }
            } else if cfg!(windows) {
                pdf::sign::Signer::WindowsStore {
                    thumbprint: thumbprint.clone(),
                }
            } else {
                pdf::sign::Signer::MacKeychain { name: thumbprint.clone() }
            };
            let mut o = pdf::sign::SignOptions {
                reason: reason.clone(),
                ..Default::default()
            };
            if !visible {
                o.rect_mm = None;
            }
            pdf::sign::sign_pdf(&it.path, &out, &signer, &o)?;
            it.path = out;
        }
        NodeKind::Compress => {
            ensure_pdf(&mut it, dir)?;
            let out = dir.join(format!("{}.pdf", it.stem()));
            pdf::compress(&it.path, &out, None)?;
            it.path = out;
        }
        NodeKind::Encrypt { password } => {
            ensure_pdf(&mut it, dir)?;
            let out = dir.join(format!("{}.pdf", it.stem()));
            pdf::encrypt(&it.path, &out, password, "", true, false, false)?;
            it.path = out;
        }
        NodeKind::Redact { terms } => {
            ensure_pdf(&mut it, dir)?;
            let out = dir.join(format!("{}.pdf", it.stem()));
            let t: Vec<String> = terms
                .split(['\n', ';'])
                .map(|s| render(s.trim(), &it, false))
                .filter(|s| !s.is_empty())
                .collect();
            if t.is_empty() {
                return Ok(vec![it]);
            }
            pdf::edit::redact_text(&it.path, &t, true, true, &out, None)?;
            it.path = out;
        }
        NodeKind::ExtractText => {
            let t = text_of(&it.path);
            it.meta.insert("text".into(), t.chars().take(30000).collect());
        }
        NodeKind::ExtractInfo { use_ai, extra_fields } => {
            let lines = lines_of(&it.path);
            for (k, v) in extract_info(&lines) {
                it.meta.entry(k).or_insert(v);
            }
            let extra: Vec<String> = extra_fields
                .split([';', ','])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if *use_ai || !extra.is_empty() {
                if let Some(ai) = &ai {
                    let mut fields = vec![
                        "so_ky_hieu (số, ký hiệu)",
                        "ngay_van_ban (dd/mm/yyyy)",
                        "co_quan (cơ quan ban hành)",
                        "loai (tên loại văn bản)",
                        "trich_yeu",
                    ]
                    .into_iter()
                    .map(String::from)
                    .collect::<Vec<_>>();
                    fields.extend(extra.iter().map(|f| format!("{} ({f})", slug(f))));
                    let sys = format!(
                        "Trích thông tin từ văn bản hành chính Việt Nam. Trả về JSON phẳng với các khóa: {}. Không biết thì để chuỗi rỗng. Không bịa.",
                        fields.join(", ")
                    );
                    let text: String = lines.join("\n").chars().take(4000).collect();
                    if let Ok(v) = ai_json(ai, &sys, &text) {
                        if let Some(o) = v.as_object() {
                            for (k, val) in o {
                                let s = val.as_str().map(String::from).unwrap_or_else(|| val.to_string());
                                if !s.trim().is_empty() && s != "null" {
                                    it.meta.entry(slug(k)).or_insert(s);
                                }
                            }
                        }
                    }
                }
            }
        }
        NodeKind::AiClassify { categories, key } => {
            let cats: Vec<String> = categories
                .split([';', ',', '\n'])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let key = if key.trim().is_empty() { "loai".to_string() } else { slug(key) };
            let mut result = String::new();
            if let Some(ai) = &ai {
                let sys = format!(
                    "Phân loại văn bản vào ĐÚNG MỘT nhóm trong danh sách: {}. Trả về JSON {{\"nhom\": \"<tên nhóm>\"}}.",
                    cats.join(" | ")
                );
                if let Ok(v) = ai_json(ai, &sys, &short_text(&it, 3000)) {
                    let got = v["nhom"].as_str().unwrap_or("").trim().to_string();
                    result = cats.iter().find(|c| c.eq_ignore_ascii_case(&got)).cloned().unwrap_or_default();
                }
            }
            if result.is_empty() {
                // dự phòng không có AI: khớp theo tên loại / nội dung
                let loai = it
                    .meta
                    .get("loai")
                    .cloned()
                    .unwrap_or_else(|| extract_info(&lines_of(&it.path)).get("loai").cloned().unwrap_or_default())
                    .to_lowercase();
                let text = short_text(&it, 1500).to_lowercase();
                result = cats
                    .iter()
                    .find(|c| !loai.is_empty() && (loai.contains(&c.to_lowercase()) || c.to_lowercase().contains(&loai)))
                    .or_else(|| cats.iter().find(|c| text.contains(&c.to_lowercase())))
                    .or_else(|| cats.iter().find(|c| c.to_lowercase() == "khác"))
                    .cloned()
                    .unwrap_or_default();
            }
            it.meta.insert(key, result);
        }
        NodeKind::AiSummarize { max_words } => {
            let text = short_text(&it, 5000);
            let summary = match &ai {
                Some(ai) => ai
                    .chat(
                        &[
                            ChatMessage::system(format!(
                                "Tóm tắt văn bản hành chính sau trong tối đa {max_words} từ, tiếng Việt, một đoạn, không thêm lời dẫn."
                            )),
                            ChatMessage::user(text.clone()),
                        ],
                        false,
                    )
                    .unwrap_or_default(),
                None => String::new(),
            };
            let summary = if summary.trim().is_empty() {
                text.split_whitespace().take(*max_words as usize).collect::<Vec<_>>().join(" ")
            } else {
                summary
            };
            it.meta.insert("tom_tat".into(), summary.trim().to_string());
        }
        NodeKind::Rename { template } => {
            let name = render(template, &it, true);
            let name = if name.trim().is_empty() { it.stem() } else { name };
            let out = unique_path(dir, &format!("{name}.{}", it.ext()));
            std::fs::copy(&it.path, &out)?;
            it.path = out;
        }
        NodeKind::SaveTo { folder, overwrite } => {
            let d = expand_home(&render(folder, &it, true));
            std::fs::create_dir_all(&d).map_err(|e| anyhow!("Không tạo được thư mục {}: {e}", d.display()))?;
            let name = it.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let out = if *overwrite { d.join(&name) } else { unique_path(&d, &name) };
            std::fs::copy(&it.path, &out)?;
            cx.rec.outputs.push(out.display().to_string());
            it.path = out;
        }
        NodeKind::MoveSource { folder } => {
            if cx.moved.insert(it.source.clone()) && it.source.exists() {
                let d = expand_home(&render(folder, &it, true));
                std::fs::create_dir_all(&d)?;
                let name = it.source.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let to = unique_path(&d, &name);
                if std::fs::rename(&it.source, &to).is_err() {
                    std::fs::copy(&it.source, &to)?;
                    std::fs::remove_file(&it.source)?;
                }
                if it.path == it.source {
                    it.path = to.clone();
                }
                it.source = to;
            }
        }
        NodeKind::WriteLog { file, columns } => {
            let mut path = expand_home(&render(file, &it, true));
            if path.is_relative() {
                path = dirs::document_dir()
                    .unwrap_or_else(std::env::temp_dir)
                    .join("FU Native AI")
                    .join(path);
            }
            if let Some(p) = path.parent() {
                std::fs::create_dir_all(p)?;
            }
            let cols: Vec<(String, String)> = columns
                .split(';')
                .filter_map(|c| c.split_once('=').map(|(h, t)| (h.trim().to_string(), t.trim().to_string())))
                .collect();
            let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\"").replace('\n', " "));
            let mut content = String::new();
            if !path.exists() {
                content.push('\u{feff}');
                content.push_str(&format!("STT,{}\r\n", cols.iter().map(|c| q(&c.0)).collect::<Vec<_>>().join(",")));
            }
            let n = std::fs::read_to_string(&path).map(|s| s.lines().count()).unwrap_or(1).max(1);
            content.push_str(&format!(
                "{},{}\r\n",
                n,
                cols.iter().map(|c| q(&render(&c.1, &it, false))).collect::<Vec<_>>().join(",")
            ));
            use std::io::Write;
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)?
                .write_all(content.as_bytes())?;
            if !cx.rec.outputs.contains(&path.display().to_string()) {
                cx.rec.outputs.push(path.display().to_string());
            }
        }
        NodeKind::Notify { .. }
        | NodeKind::Manual
        | NodeKind::WatchFolder { .. }
        | NodeKind::Schedule { .. }
        | NodeKind::ListFolder { .. }
        | NodeKind::Condition { .. }
        | NodeKind::MergePdf { .. } => {}
    }
    Ok(vec![it])
}

/// Chạy workflow với các tệp đầu vào (bỏ trống với workflow hẹn giờ + "Lấy tệp trong thư mục").
pub fn run(wf: &Workflow, inputs: Vec<PathBuf>, opts: &RunOptions, mut cb: impl FnMut(&str)) -> RunRecord {
    let started = chrono::Local::now();
    let work = std::env::temp_dir().join(format!(
        "fuai-wf-{}-{}",
        std::process::id(),
        started.timestamp_nanos_opt().unwrap_or(0)
    ));
    let mut cx = Ctx {
        work: work.clone(),
        opts,
        rec: RunRecord {
            workflow_id: wf.id.clone(),
            workflow_name: wf.name.clone(),
            started: started.format("%d/%m/%Y %H:%M:%S").to_string(),
            inputs: inputs.iter().map(|p| p.display().to_string()).collect(),
            ..Default::default()
        },
        moved: HashSet::new(),
    };
    let errs = wf.validate();
    if !errs.is_empty() {
        cx.rec.errors = errs;
        cx.rec.finished = chrono::Local::now().format("%d/%m/%Y %H:%M:%S").to_string();
        return cx.rec;
    }
    let order = topo_order(wf).unwrap_or_default();
    let mut buffers: HashMap<usize, Vec<WorkItem>> = HashMap::new();
    for id in order {
        if opts.cancel.load(Ordering::Relaxed) {
            cx.rec.errors.push("Đã dừng theo yêu cầu".into());
            break;
        }
        let node = wf.nodes.iter().find(|n| n.id == id).unwrap();
        let input: Vec<WorkItem> = if node.kind.is_trigger() {
            inputs.iter().cloned().map(WorkItem::new).collect()
        } else {
            buffers.remove(&id).unwrap_or_default()
        };
        let has_incoming = wf.edges.iter().any(|e| e.to == id);
        if !node.kind.is_trigger() && !has_incoming {
            continue; // khối lẻ chưa nối
        }
        let dir = cx.out_dir(id);
        let mut outs: Vec<Vec<WorkItem>> = vec![vec![]; node.kind.outputs()];
        match &node.kind {
            NodeKind::ListFolder {
                folder,
                patterns,
                recursive,
            } => {
                let files = list_files(&expand_home(folder), patterns, *recursive);
                cx.log(format!("{}: {} tệp", node.kind.label(), files.len()), &mut cb);
                outs[0] = input;
                outs[0].extend(files.into_iter().map(WorkItem::new));
            }
            NodeKind::Condition { field, key, op, value } => {
                for it in input {
                    let ok = cond_ok(&it, *field, key, *op, value);
                    outs[if ok { 0 } else { 1 }].push(it);
                }
                cx.log(
                    format!("{}: {} đúng, {} sai", node.kind.label(), outs[0].len(), outs[1].len()),
                    &mut cb,
                );
            }
            NodeKind::MergePdf { name } if !input.is_empty() => {
                let mut items = input;
                let mut ok_items = vec![];
                for mut it in items.drain(..) {
                    match ensure_pdf(&mut it, &dir) {
                        Ok(()) => ok_items.push(it),
                        Err(e) => cx.rec.errors.push(format!("{}: {}: {e:#}", node.kind.label(), it.path.display())),
                    }
                }
                if !ok_items.is_empty() {
                    let first = ok_items[0].clone();
                    let fname = render(name, &first, true);
                    let out = dir.join(format!("{}.pdf", if fname.trim().is_empty() { "gop".into() } else { fname }));
                    let list: Vec<(PathBuf, Option<String>)> = ok_items.iter().map(|i| (i.path.clone(), None)).collect();
                    match pdf::merge(&list, &out) {
                        Ok(n) => {
                            cx.log(format!("{}: {} tệp › {} trang", node.kind.label(), list.len(), n), &mut cb);
                            outs[0].push(WorkItem {
                                path: out,
                                source: first.source.clone(),
                                meta: first.meta.clone(),
                            });
                        }
                        Err(e) => cx.rec.errors.push(format!("{}: {e:#}", node.kind.label())),
                    }
                }
            }
            NodeKind::Notify { message } => {
                for it in &input {
                    let m = render(message, it, false);
                    cx.log(format!("🔔 {m}"), &mut cb);
                }
                outs[0] = input;
            }
            k if k.is_trigger() => {
                cx.log(format!("{}: {} tệp", k.label(), input.len()), &mut cb);
                outs[0] = input;
            }
            k => {
                let n = input.len();
                let mut done = 0;
                for it in input {
                    let name = it.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    match run_item(k, it, &dir, &mut cx) {
                        Ok(v) => {
                            done += 1;
                            outs[0].extend(v);
                        }
                        Err(e) => {
                            let msg = format!("{}: {name}: {e:#}", k.label());
                            cb(&format!("⚠ {msg}"));
                            cx.rec.errors.push(msg);
                        }
                    }
                }
                if n > 0 {
                    cx.log(format!("{}: {done}/{n} tệp", k.label()), &mut cb);
                }
            }
        }
        for e in wf.edges.iter().filter(|e| e.from == id) {
            if let Some(items) = outs.get(e.from_port) {
                buffers.entry(e.to).or_default().extend(items.iter().cloned());
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    cx.rec.ok = cx.rec.errors.is_empty();
    cx.rec.finished = chrono::Local::now().format("%d/%m/%Y %H:%M:%S").to_string();
    cx.rec
}

/// Lưu lịch sử chạy (giữ 300 lần gần nhất).
pub fn append_history(r: &RunRecord) {
    let p = Workflow::dir().join("history.jsonl");
    let mut lines: Vec<String> = std::fs::read_to_string(&p)
        .map(|s| s.lines().map(String::from).collect())
        .unwrap_or_default();
    if let Ok(j) = serde_json::to_string(r) {
        lines.push(j);
    }
    let start = lines.len().saturating_sub(300);
    let _ = std::fs::write(&p, lines[start..].join("\n") + "\n");
}

pub fn load_history() -> Vec<RunRecord> {
    let p = Workflow::dir().join("history.jsonl");
    let mut v: Vec<RunRecord> = std::fs::read_to_string(&p)
        .map(|s| s.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
        .unwrap_or_default();
    v.reverse();
    v
}
