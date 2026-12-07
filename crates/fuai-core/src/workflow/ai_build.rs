//! Bước 2: dựng workflow từ câu lệnh tiếng Việt.
//! Có AI: model trả về JSON theo danh mục khối, được kiểm tra và sửa lỗi trước khi dùng.
//! Không có AI (hoặc AI trả sai): bộ luật nhận diện từ khóa theo thứ tự trong câu.

use super::extract::fold;
use super::*;
use crate::ai::{AiClient, ChatMessage};
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct BuildResult {
    pub workflow: Workflow,
    /// Các bước đã hiểu (để hiển thị cho người dùng duyệt)
    pub steps: Vec<String>,
    pub warnings: Vec<String>,
    pub used_ai: bool,
}

/// Dựng workflow từ mô tả. Ưu tiên AI (nếu có), dự phòng bằng luật.
pub fn build(ai: Option<&AiClient>, prompt: &str) -> Result<BuildResult> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        bail!("Hãy mô tả việc cần tự động hóa");
    }
    let mut ai_err = None;
    if let Some(ai) = ai {
        match build_ai(ai, prompt) {
            Ok(wf) if wf.nodes.len() >= 2 => return Ok(finish(wf, true, vec![])),
            Ok(_) => ai_err = Some("AI trả về workflow quá ngắn".to_string()),
            Err(e) => ai_err = Some(format!("{e:#}")),
        }
    }
    let wf = build_rules(prompt);
    if wf.nodes.len() < 2 {
        bail!(
            "Chưa hiểu yêu cầu. Hãy nêu rõ các bước, VD: \"Khi có file mới trong thư mục Scan thì OCR, trích số ký hiệu, đổi tên rồi lưu vào thư mục Văn bản đến\"{}",
            ai_err.map(|e| format!(" (AI: {e})")).unwrap_or_default()
        );
    }
    let warn = ai_err
        .map(|e| vec![format!("AI không dựng được ({e}) — đã dùng bộ luật")])
        .unwrap_or_default();
    Ok(finish(wf, false, warn))
}

fn finish(mut wf: Workflow, used_ai: bool, mut warnings: Vec<String>) -> BuildResult {
    normalize(&mut wf, &mut warnings);
    layout(&mut wf);
    warnings.extend(wf.validate());
    let steps = describe(&wf);
    BuildResult {
        workflow: wf,
        steps,
        warnings,
        used_ai,
    }
}

/// Mô tả từng bước bằng lời (theo thứ tự chạy).
pub fn describe(wf: &Workflow) -> Vec<String> {
    let order = exec::topo_order(wf).unwrap_or_else(|| wf.nodes.iter().map(|n| n.id).collect());
    order
        .iter()
        .filter_map(|id| wf.nodes.iter().find(|n| n.id == *id))
        .map(|n| {
            let s = n.kind.summary();
            if s.is_empty() {
                n.kind.label().to_string()
            } else {
                format!("{} — {s}", n.kind.label())
            }
        })
        .collect()
}

// ------------------------------------------------------------------ AI

fn catalog_text() -> String {
    let mut s = String::new();
    for k in NodeKind::catalog() {
        let v = serde_json::to_value(&k).unwrap_or(Value::Null);
        s.push_str(&format!("- {} ({}): {}\n", k.type_key(), k.label(), v));
    }
    s
}

fn build_ai(ai: &AiClient, prompt: &str) -> Result<Workflow> {
    let docs = dirs::document_dir().unwrap_or_default().join("FU Native AI").display().to_string();
    let sys = format!(
        "Bạn thiết kế workflow tự động xử lý văn bản cho phần mềm FU Native AI.\n\
Các loại khối (type) và tham số mặc định:\n{cat}\n\
Quy tắc:\n\
- Đúng MỘT khối kích hoạt ở đầu: manual (người dùng chọn tệp), watch_folder (khi có tệp mới trong thư mục) hoặc schedule (hẹn giờ; kind = daily kèm at \"HH:MM\", hoặc interval kèm every_minutes).\n\
- Hẹn giờ mà cần tệp thì thêm list_folder ngay sau.\n\
- condition có 2 cổng ra: from_port 0 = đúng, 1 = sai.\n\
- Mẫu tên/thư mục dùng biến: {{ten}} {{ngay}} {{nam}} {{thang}} và trường từ extract_info: {{so_ky_hieu}} {{ngay_van_ban}} {{co_quan}} {{loai}} {{trich_yeu}}; ai_classify ghi vào {{<key>}}.\n\
- Muốn dùng các trường đó thì phải có extract_info trước.\n\
- Thư mục người dùng chỉ nói tên (VD \"Scan\") thì đặt trong {docs}.\n\
- Kết thúc bằng save_to nếu có tạo tệp mới.\n\
Trả về DUY NHẤT JSON: {{\"name\": \"tên ngắn\", \"nodes\": [{{\"id\": 0, \"kind\": {{\"type\": \"...\", ...}}}}], \"edges\": [{{\"from\": 0, \"from_port\": 0, \"to\": 1}}]}}",
        cat = catalog_text()
    );
    let v = ai.chat_json(&[ChatMessage::system(sys), ChatMessage::user(prompt.to_string())])?;
    from_ai_json(&v, prompt)
}

fn coerce(v: &Value, like: &Value) -> Option<Value> {
    match (v, like) {
        (Value::String(s), Value::Number(_)) => {
            s.trim()
                .replace(',', ".")
                .parse::<f64>()
                .ok()
                .map(|f| if like.is_u64() { json!(f.max(0.0) as u64) } else { json!(f) })
        }
        (Value::String(s), Value::Bool(_)) => Some(json!(matches!(fold(s.trim()).as_str(), "true" | "co" | "yes" | "1"))),
        (Value::Number(n), Value::String(_)) => Some(json!(n.to_string())),
        (Value::Bool(b), Value::String(_)) => Some(json!(b.to_string())),
        (Value::Array(a), Value::String(_)) => Some(json!(a
            .iter()
            .map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string()))
            .collect::<Vec<_>>()
            .join("; "))),
        _ => None,
    }
}

/// Đọc một khối từ JSON của model một cách khoan dung: thiếu trường thì lấy mặc định, sai kiểu thì ép kiểu.
pub fn parse_kind(v: &Value) -> Option<NodeKind> {
    let ty = v
        .get("type")
        .or_else(|| v.get("kind"))
        .and_then(|t| t.as_str())?
        .trim()
        .to_lowercase()
        .replace(['-', ' '], "_");
    let def = NodeKind::from_type_key(&ty)?;
    let mut obj = serde_json::to_value(&def).ok()?;
    if let Some(m) = v.as_object() {
        for (k, val) in m {
            if k == "type" {
                continue;
            }
            let Some(old) = obj.get(k).cloned() else { continue };
            for cand in [Some(val.clone()), coerce(val, &old)].into_iter().flatten() {
                let mut o = obj.clone();
                o[k] = cand;
                if serde_json::from_value::<NodeKind>(o.clone()).is_ok() {
                    obj = o;
                    break;
                }
            }
        }
    }
    serde_json::from_value(obj).ok()
}

pub fn from_ai_json(v: &Value, prompt: &str) -> Result<Workflow> {
    let mut wf = Workflow::new(v["name"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(&default_name(prompt)));
    wf.description = prompt.to_string();
    // chấp nhận cả {"nodes": [...]} lẫn {"steps": [...]} (chuỗi thẳng)
    let list = v
        .get("nodes")
        .or_else(|| v.get("steps"))
        .and_then(|n| n.as_array())
        .cloned()
        .unwrap_or_default();
    let mut idmap: HashMap<i64, usize> = HashMap::new();
    for (i, n) in list.iter().enumerate() {
        let kv = n.get("kind").filter(|k| k.is_object()).unwrap_or(n);
        if let Some(k) = parse_kind(kv) {
            let id = wf.add_node(k, (0.0, 0.0));
            idmap.insert(n.get("id").and_then(|x| x.as_i64()).unwrap_or(i as i64), id);
        }
    }
    if wf.nodes.is_empty() {
        bail!("AI không trả về khối hợp lệ");
    }
    for e in v.get("edges").and_then(|e| e.as_array()).cloned().unwrap_or_default() {
        let get = |k: &str| {
            e.get(k)
                .and_then(|x| x.as_i64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
        };
        if let (Some(a), Some(b)) = (
            get("from").and_then(|a| idmap.get(&a).copied()),
            get("to").and_then(|b| idmap.get(&b).copied()),
        ) {
            wf.connect(a, get("from_port").unwrap_or(0).max(0) as usize, b);
        }
    }
    Ok(wf)
}

fn default_name(prompt: &str) -> String {
    let w: Vec<&str> = prompt.split_whitespace().take(7).collect();
    let mut s = w.join(" ");
    if prompt.split_whitespace().count() > 7 {
        s.push('…');
    }
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_else(|| "Workflow mới".into())
}

// ------------------------------------------------------------------ sửa lỗi cấu trúc

fn normalize(wf: &mut Workflow, warnings: &mut Vec<String>) {
    // bỏ dây sai
    let nodes = wf.nodes.clone();
    wf.edges.retain(|e| {
        let a = nodes.iter().find(|n| n.id == e.from);
        let b = nodes.iter().find(|n| n.id == e.to);
        matches!((a, b), (Some(a), Some(b)) if e.from != e.to && e.from_port < a.kind.outputs() && b.kind.inputs() > 0)
    });
    // chỉ giữ một khối kích hoạt
    let triggers: Vec<usize> = wf.nodes.iter().filter(|n| n.kind.is_trigger()).map(|n| n.id).collect();
    for extra in triggers.iter().skip(1) {
        wf.nodes.retain(|n| n.id != *extra);
        wf.edges.retain(|e| e.from != *extra && e.to != *extra);
        warnings.push("Đã bỏ bớt khối kích hoạt thừa".into());
    }
    if triggers.is_empty() {
        let id = wf.add_node(NodeKind::Manual, (0.0, 0.0));
        let n = wf.nodes.len();
        wf.nodes.rotate_right(1);
        debug_assert_eq!(wf.nodes[0].id, id);
        let _ = n;
    }
    // chưa có dây nào › nối thành chuỗi theo thứ tự
    if wf.edges.is_empty() && wf.nodes.len() > 1 {
        let ids: Vec<usize> = wf.nodes.iter().map(|n| n.id).collect();
        for w in ids.windows(2) {
            wf.connect(w[0], 0, w[1]);
        }
    }
    // khối chưa có đầu vào › nối từ khối đứng trước nó
    let trig = wf.trigger().map(|t| t.id);
    let ids: Vec<usize> = wf.nodes.iter().map(|n| n.id).collect();
    for (i, id) in ids.iter().enumerate() {
        let n = wf.nodes.iter().find(|n| n.id == *id).unwrap();
        if n.kind.is_trigger() || wf.edges.iter().any(|e| e.to == *id) {
            continue;
        }
        let prev = if i > 0 { ids[i - 1] } else { trig.unwrap_or(ids[0]) };
        if prev != *id {
            wf.connect(prev, 0, *id);
        }
    }
    // vòng lặp › bỏ hết dây, nối lại chuỗi
    if exec::topo_order(wf).is_none() {
        wf.edges.clear();
        let ids: Vec<usize> = wf.nodes.iter().map(|n| n.id).collect();
        for w in ids.windows(2) {
            wf.connect(w[0], 0, w[1]);
        }
        warnings.push("Đã sắp lại thứ tự các khối thành một chuỗi".into());
    }
    // hẹn giờ không có nguồn tệp
    if let Some(t) = wf.trigger().cloned() {
        if matches!(t.kind, NodeKind::Schedule { .. }) && !wf.nodes.iter().any(|n| matches!(n.kind, NodeKind::ListFolder { .. })) {
            warnings.push("Hẹn giờ chưa có khối \"Lấy tệp trong thư mục\" — hãy thêm để có tệp xử lý".into());
        }
    }
    // dùng trường trích xuất mà thiếu khối trích thông tin › chèn sau kích hoạt
    let needs_info = wf.nodes.iter().any(|n| {
        let s = serde_json::to_string(&n.kind).unwrap_or_default();
        ["{so_ky_hieu}", "{ngay_van_ban}", "{trich_yeu}", "{co_quan}", "{loai}"]
            .iter()
            .any(|f| s.contains(f))
    });
    if needs_info && !wf.nodes.iter().any(|n| matches!(n.kind, NodeKind::ExtractInfo { .. })) {
        insert_after_source(
            wf,
            NodeKind::ExtractInfo {
                use_ai: false,
                extra_fields: String::new(),
            },
        );
        warnings.push("Đã thêm khối \"Trích thông tin VB\" vì mẫu tên dùng số/ngày/trích yếu".into());
    }
}

/// Chèn khối ngay sau kích hoạt (và sau "Lấy tệp"/OCR nếu có).
fn insert_after_source(wf: &mut Workflow, kind: NodeKind) {
    let order = exec::topo_order(wf).unwrap_or_default();
    let anchor = order
        .iter()
        .copied()
        .filter(|id| {
            wf.nodes
                .iter()
                .find(|n| n.id == *id)
                .map(|n| {
                    n.kind.is_trigger()
                        || matches!(
                            n.kind,
                            NodeKind::ListFolder { .. } | NodeKind::Ocr { .. } | NodeKind::ToDocx | NodeKind::ExtractText
                        )
                })
                .unwrap_or(false)
        })
        .take_while(|_| true)
        .last();
    let Some(anchor) = anchor else { return };
    let id = wf.add_node(kind, (0.0, 0.0));
    for e in wf.edges.iter_mut().filter(|e| e.from == anchor) {
        e.from = id;
        e.from_port = 0;
    }
    wf.connect(anchor, 0, id);
}

/// Xếp vị trí khối theo tầng, xuống hàng sau mỗi 2 cột (khung soạn thường hẹp và cao).
pub fn layout(wf: &mut Workflow) {
    const COLS: usize = 2;
    let order = exec::topo_order(wf).unwrap_or_else(|| wf.nodes.iter().map(|n| n.id).collect());
    let mut layer: HashMap<usize, usize> = HashMap::new();
    for id in &order {
        let l = wf
            .edges
            .iter()
            .filter(|e| e.to == *id)
            .filter_map(|e| layer.get(&e.from))
            .map(|l| l + 1)
            .max()
            .unwrap_or(0);
        layer.insert(*id, l);
    }
    let max_layer = layer.values().copied().max().unwrap_or(0);
    // số khối trong mỗi tầng → chiều cao mỗi hàng
    let mut count: HashMap<usize, usize> = HashMap::new();
    for l in layer.values() {
        *count.entry(*l).or_insert(0) += 1;
    }
    let rows = max_layer / COLS + 1;
    let mut row_y = vec![0.0_f32; rows + 1];
    for r in 0..rows {
        let tallest = (0..COLS).filter_map(|c| count.get(&(r * COLS + c))).copied().max().unwrap_or(1);
        row_y[r + 1] = row_y[r] + 60.0 + 100.0 * tallest as f32;
    }
    let mut idx: HashMap<usize, usize> = HashMap::new();
    for id in &order {
        let l = layer[id];
        let i = idx.entry(l).or_insert(0);
        let (r, c) = (l / COLS, l % COLS);
        if let Some(n) = wf.nodes.iter_mut().find(|n| n.id == *id) {
            n.pos = (40.0 + 290.0 * c as f32, 40.0 + row_y[r] + 100.0 * *i as f32);
        }
        *i += 1;
    }
}

// ------------------------------------------------------------------ bộ luật

struct Text {
    orig: String,
    lc: String,
    fd: String,
    /// người dùng gõ không dấu
    ascii: bool,
}

impl Text {
    fn new(s: &str) -> Self {
        let lc = s.to_lowercase();
        let fd = fold(s);
        Text {
            ascii: fd == lc,
            orig: s.to_string(),
            lc,
            fd,
        }
    }
    /// Vị trí (theo ký tự) của mẫu đầu tiên tìm thấy.
    fn find(&self, pats: &[&str]) -> Option<usize> {
        pats.iter()
            .filter_map(|p| {
                let byte = self.lc.find(p).map(|b| (b, &self.lc)).or_else(|| {
                    if self.ascii {
                        self.fd.find(&fold(p)).map(|b| (b, &self.fd))
                    } else {
                        None
                    }
                })?;
                Some(byte.1[..byte.0].chars().count())
            })
            .min()
    }
    fn has(&self, pats: &[&str]) -> bool {
        self.find(pats).is_some()
    }
    /// Lấy chuỗi gốc (giữ hoa thường) từ vị trí ký tự.
    fn orig_from(&self, char_pos: usize) -> String {
        self.orig.chars().skip(char_pos).collect()
    }
}

fn docs(sub: &str) -> String {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("FU Native AI")
        .join(sub)
        .display()
        .to_string()
}

const STOP: &[&str] = &[
    "rồi", "roi", "và", "va", "sau", "thì", "thi", "để", "de", "mỗi", "moi", "lúc", "luc", "khi", "theo", "với", "voi", "nếu", "neu",
    "then", "còn", "con", "đặt", "dat", "đổi", "doi", "ghi", "lưu", "luu", "cho",
];

/// Thư mục được nhắc tới: "…" hoặc đường dẫn, hoặc vài từ sau "thư mục".
fn folder_in(t: &Text) -> Option<String> {
    for q in ['"', '“', '\'', '«'] {
        let close = match q {
            '“' => '”',
            '«' => '»',
            c => c,
        };
        if let Some(a) = t.orig.find(q) {
            let rest = &t.orig[a + q.len_utf8()..];
            if let Some(b) = rest.find(close) {
                let s = rest[..b].trim();
                if !s.is_empty() && (s.contains(['/', '\\']) || t.lc.contains("thư mục") || t.fd.contains("thu muc")) {
                    return Some(if s.contains(['/', '\\']) || s.starts_with('~') {
                        s.into()
                    } else {
                        docs(s)
                    });
                }
            }
        }
    }
    if let Some(w) = t
        .orig
        .split_whitespace()
        .find(|w| (w.contains('/') || w.contains('\\') || w.starts_with('~')) && w.len() > 2)
    {
        return Some(w.trim_matches([',', '.', ';', ')', '(']).to_string());
    }
    let pos = t.find(&["thư mục", "folder"])?;
    let after = t.orig_from(pos);
    let words: Vec<&str> = after
        .split_whitespace()
        .skip(if fold(&after).starts_with("folder") { 1 } else { 2 })
        .collect();
    let mut name = vec![];
    for w in words.iter().take(4) {
        let clean = w.trim_matches([',', '.', ';', ':']);
        if clean.is_empty() || STOP.contains(&fold(clean).as_str()) || STOP.contains(&clean.to_lowercase().as_str()) {
            break;
        }
        name.push(clean);
        if w.ends_with([',', '.', ';']) {
            break;
        }
    }
    (!name.is_empty()).then(|| docs(&name.join(" ")))
}

fn quoted(t: &Text) -> Option<String> {
    let re = regex::Regex::new(r#"["“«']([^"”»']{1,80})["”»']"#).ok()?;
    re.captures(&t.orig).map(|c| c[1].trim().to_string())
}

fn number_after(t: &Text, pats: &[&str]) -> Option<u32> {
    let p = t.find(pats)?;
    let rest = t.orig_from(p);
    regex::Regex::new(r"\d+").ok()?.find(&rest).and_then(|m| m.as_str().parse().ok())
}

fn split_clauses(s: &str) -> Vec<String> {
    let re = regex::Regex::new(
        r"(?i)\s*(?:,|;|\.\s|→|›|->|=>|\n|\brồi\b|\broi\b|\bsau đó\b|\bsau do\b|\btiếp theo\b|\btiep theo\b|\bthen\b|\bxong\b)\s*",
    )
    .unwrap();
    re.split(s).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

fn detect_trigger(t: &Text) -> (NodeKind, bool) {
    // hẹn giờ
    if let Some(m) = number_after(t, &["mỗi", "cứ"]).filter(|_| t.has(&["phút", "tiếng", "giờ một lần", "giờ/lần"])) {
        let every = if t.has(&["phút"]) { m } else { m * 60 };
        if t.has(&["mỗi", "cứ"]) && !t.has(&["mỗi ngày", "mỗi sáng", "mỗi chiều", "mỗi tối"]) {
            return (
                NodeKind::Schedule {
                    kind: ScheduleKind::Interval,
                    every_minutes: every.max(1),
                    at: "17:00".into(),
                    weekdays_only: false,
                },
                true,
            );
        }
    }
    let re_time = regex::Regex::new(r"(?i)\b(\d{1,2})\s*(?:h|giờ|gio|:)\s*(\d{2})?\b").unwrap();
    let daily = t.has(&[
        "hằng ngày",
        "hàng ngày",
        "mỗi ngày",
        "mỗi sáng",
        "mỗi chiều",
        "mỗi tối",
        "cuối ngày",
        "cuối giờ",
        "ngày làm việc",
        "định kỳ",
    ]);
    let timed = re_time.is_match(&t.orig) && t.has(&["lúc", "vào", "sáng", "chiều", "tối", "thứ", "ngày"]);
    if daily || timed {
        let at = re_time
            .captures(&t.orig)
            .and_then(|c| {
                let mut h: u32 = c[1].parse().ok()?;
                let m: u32 = c.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
                if (t.has(&["chiều", "tối"])) && h < 12 {
                    h += 12;
                }
                (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"))
            })
            .unwrap_or_else(|| if t.has(&["sáng"]) { "08:00".into() } else { "17:00".into() });
        let weekdays = t.has(&["ngày làm việc", "thứ 2", "thứ hai", "trừ cuối tuần", "trừ thứ 7", "cuối giờ"]);
        return (
            NodeKind::Schedule {
                kind: ScheduleKind::Daily,
                every_minutes: 60,
                at,
                weekdays_only: weekdays,
            },
            true,
        );
    }
    // theo dõi thư mục
    if t.has(&[
        "khi có",
        "mỗi khi",
        "hễ có",
        "có file mới",
        "có tệp mới",
        "có văn bản mới",
        "theo dõi",
        "giám sát",
        "được thêm vào",
        "bỏ vào",
        "chép vào thư mục",
    ]) {
        let clause = split_clauses(&t.orig)
            .into_iter()
            .find(|c| {
                Text::new(c).has(&[
                    "khi có",
                    "mỗi khi",
                    "hễ có",
                    "có file mới",
                    "có tệp mới",
                    "có văn bản mới",
                    "theo dõi",
                    "giám sát",
                    "thư mục",
                ])
            })
            .unwrap_or_else(|| t.orig.clone());
        let ct = Text::new(&clause);
        let folder = folder_in(&ct).or_else(|| folder_in(t)).unwrap_or_default();
        let patterns = patterns_in(&ct).unwrap_or_else(|| "*.pdf;*.docx;*.doc;*.jpg;*.png".into());
        return (
            NodeKind::WatchFolder {
                folder,
                patterns,
                recursive: t.has(&["thư mục con"]),
                process_existing: t.has(&["cả file cũ", "cả tệp cũ", "có sẵn"]),
            },
            true,
        );
    }
    (NodeKind::Manual, false)
}

fn patterns_in(t: &Text) -> Option<String> {
    // bỏ các cụm chỉ định dạng ĐẦU RA (VD "chuyển sang pdf") trước khi đoán loại tệp đầu vào
    let mut s = t.orig.to_lowercase();
    for p in [
        "sang pdf",
        "ra pdf",
        "thành pdf",
        "xuất pdf",
        "sang word",
        "ra word",
        "thành word",
        "sang docx",
    ] {
        s = s.replace(p, " ");
        s = s.replace(&fold(p), " ");
    }
    let t = Text::new(&s);
    let mut v = vec![];
    if t.has(&["pdf"]) {
        v.push("*.pdf");
    }
    if t.has(&["word", "docx", ".doc"]) {
        v.push("*.docx;*.doc");
    }
    if t.has(&["ảnh", "scan", "jpg", "png", "hình"]) {
        v.push("*.jpg;*.jpeg;*.png");
        if !v.contains(&"*.pdf") {
            v.push("*.pdf");
        }
    }
    (!v.is_empty()).then(|| v.join(";"))
}

/// Các bước xử lý trong một mệnh đề, theo thứ tự xuất hiện.
fn steps_in(t: &Text, saw_ocr: &mut bool) -> Vec<(usize, NodeKind)> {
    let mut v: Vec<(usize, NodeKind)> = vec![];
    let mut add = |pats: &[&str], f: &mut dyn FnMut() -> NodeKind| {
        if let Some(p) = t.find(pats) {
            v.push((p, f()));
        }
    };
    add(
        &["ocr", "nhận dạng chữ", "nhận diện chữ", "số hóa", "chuyển ảnh thành chữ"],
        &mut || {
            let to_word = t.has(&["sang word", "ra word", "thành word", "docx"]);
            NodeKind::Ocr {
                output: if to_word { OcrOut::Docx } else { OcrOut::Pdf },
                lang: "vie+eng".into(),
            }
        },
    );
    if t.has(&["ocr", "nhận dạng", "số hóa"]) {
        *saw_ocr = true;
    }
    add(
        &[
            "định dạng",
            "nđ30",
            "nđ 30",
            "nghị định 30",
            "chuẩn hóa",
            "thể thức",
            "căn chỉnh văn bản",
        ],
        &mut || {
            let p = t
                .find(&["cỡ chữ", "lề", "font", "phông", "giãn dòng"])
                .map(|p| t.orig_from(p))
                .unwrap_or_default();
            NodeKind::FormatNd30 {
                prompt: p,
                spec_file: String::new(),
            }
        },
    );
    if !*saw_ocr {
        add(
            &["sang pdf", "ra pdf", "thành pdf", "xuất pdf", "in ra pdf", "chuyển pdf", "to pdf"],
            &mut || NodeKind::ToPdf,
        );
        add(&["sang word", "ra word", "thành word", "sang docx", "chuyển .doc"], &mut || {
            NodeKind::ToDocx
        });
    }
    add(&["gộp", "ghép", "nối các", "merge"], &mut || NodeKind::MergePdf {
        name: if t.has(&["hồ sơ"]) {
            "ho_so_{ngay}".into()
        } else {
            "gop_{ngay}".into()
        },
    });
    add(&["tách", "chia nhỏ", "split"], &mut || NodeKind::SplitPdf {
        every: number_after(t, &["mỗi", "từng"]).unwrap_or(1).max(1),
    });
    add(&["đánh số trang", "số trang", "đánh trang"], &mut || {
        NodeKind::PageNumbers {
            format: if t.has(&["trang x/y", "/tổng"]) {
                "Trang {n}/{total}".into()
            } else {
                "{n}".into()
            },
            skip_first: !t.has(&["cả trang đầu", "từ trang 1"]),
        }
    });
    add(
        &["đóng dấu chữ", "đóng chữ", "hình mờ", "watermark", "bản sao", "mật"],
        &mut || {
            let text = quoted(t).unwrap_or_else(|| {
                if t.has(&["mật"]) && !t.has(&["mật khẩu"]) {
                    "MẬT".into()
                } else {
                    "BẢN SAO".into()
                }
            });
            NodeKind::Watermark { text, opacity: 0.25 }
        },
    );
    // "mật" trùng "mật khẩu" › bỏ dấu chữ nếu chỉ là mật khẩu
    if t.has(&["mật khẩu"]) && !t.has(&["đóng dấu", "hình mờ", "bản sao", "watermark"]) {
        v.retain(|(_, k)| !matches!(k, NodeKind::Watermark { .. }));
    }
    let mut add = |pats: &[&str], f: &mut dyn FnMut() -> NodeKind| {
        if let Some(p) = t.find(pats) {
            v.push((p, f()));
        }
    };
    add(
        &["chèn ảnh", "chèn con dấu", "đóng con dấu", "chèn chữ ký", "dán chữ ký", "chèn logo"],
        &mut || NodeKind::StampImage {
            image: folder_in(t).filter(|p| p.contains('.')).unwrap_or_default(),
            width_mm: 40.0,
            pages: "last".into(),
        },
    );
    add(
        &["ký số", "chữ ký số", "ký điện tử", "chứng thư", "usb token", "ký duyệt"],
        &mut || NodeKind::DigitalSign {
            pfx: String::new(),
            password: String::new(),
            thumbprint: String::new(),
            reason: "Phê duyệt văn bản".into(),
            visible: !t.has(&["ẩn", "không hiển thị"]),
        },
    );
    add(&["nén", "giảm dung lượng", "compress", "cho nhẹ"], &mut || {
        NodeKind::Compress
    });
    add(&["mật khẩu", "khóa file", "mã hóa", "password"], &mut || {
        // lấy từ ngay sau "mật khẩu" (bỏ "là", ":"), có thể nằm trong ngoặc kép
        let pw = t
            .find(&["mật khẩu", "password"])
            .map(|p| {
                let rest = t.orig_from(p);
                let rest: String = rest
                    .split_whitespace()
                    .skip(if fold(&rest).starts_with("password") { 1 } else { 2 })
                    .collect::<Vec<_>>()
                    .join(" ");
                let rest = rest.trim_start_matches([':', ' ']);
                let rest = rest
                    .strip_prefix("là ")
                    .or_else(|| rest.strip_prefix("la "))
                    .unwrap_or(rest)
                    .trim_start();
                let rt = Text::new(rest);
                match rest.chars().next() {
                    Some('"' | '“' | '\'' | '«') => quoted(&rt).unwrap_or_default(),
                    _ => rest
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .trim_end_matches([',', '.', ';'])
                        .to_string(),
                }
            })
            .filter(|p| !["và", "va", "rồi", "roi", "để", "de"].contains(&p.as_str()))
            .unwrap_or_default();
        NodeKind::Encrypt { password: pw }
    });
    add(
        &[
            "xóa thông tin",
            "che thông tin",
            "bôi đen",
            "ẩn thông tin",
            "che số",
            "xóa số điện thoại",
            "redact",
        ],
        &mut || NodeKind::Redact {
            terms: quoted(t).unwrap_or_default(),
        },
    );
    add(
        &[
            "trích xuất thông tin",
            "trích thông tin",
            "lấy thông tin",
            "đọc số ký hiệu",
            "lấy số ký hiệu",
            "trích số",
            "trích yếu",
            "lấy số, ngày",
        ],
        &mut || NodeKind::ExtractInfo {
            use_ai: false,
            extra_fields: String::new(),
        },
    );
    add(
        &["phân loại", "xếp loại", "sắp xếp theo loại", "chia theo loại"],
        &mut || NodeKind::AiClassify {
            categories: "Quyết định; Công văn; Kế hoạch; Báo cáo; Thông báo; Tờ trình; Giấy mời; Khác".into(),
            key: "nhom".into(),
        },
    );
    add(&["tóm tắt", "tóm lược"], &mut || NodeKind::AiSummarize {
        max_words: number_after(t, &["tóm tắt"]).filter(|n| *n >= 10).unwrap_or(60),
    });
    add(&["đổi tên", "đặt tên", "rename"], &mut || {
        let template = quoted(t).filter(|q| q.contains('{')).unwrap_or_else(|| {
            if t.has(&["số ký hiệu", "theo số", "số văn bản", "số và ngày", "ký hiệu"]) {
                "{ngay_van_ban}_{so_ky_hieu}_{trich_yeu}".into()
            } else {
                "{ngay}_{ten}".into()
            }
        });
        NodeKind::Rename { template }
    });
    add(
        &[
            "ghi sổ",
            "vào sổ",
            "sổ văn bản",
            "ghi log",
            "excel",
            "csv",
            "thống kê",
            "lập danh sách",
        ],
        &mut || {
            NodeKind::WriteLog {
        file: docs(if t.has(&["đi"]) && !t.has(&["đến"]) { "so_van_ban_di.csv" } else { "so_van_ban.csv" }),
        columns: "Ngày xử lý={ngay}; Số ký hiệu={so_ky_hieu}; Ngày VB={ngay_van_ban}; Cơ quan={co_quan}; Loại={loai}; Trích yếu={trich_yeu}; Tệp={tep}".into(),
    }
        },
    );
    const MOVE: &[&str] = &[
        "chuyển file gốc",
        "chuyển tệp gốc",
        "di chuyển file gốc",
        "di chuyển tệp gốc",
        "dọn file gốc",
        "chuyển bản gốc",
        "cất file gốc",
    ];
    const SAVE: &[&str] = &[
        "lưu vào",
        "lưu sang",
        "lưu tại",
        "lưu ở",
        "chép vào",
        "copy vào",
        "chép sang",
        "xuất vào",
        "đưa vào thư mục",
        "lưu kết quả",
        "lưu lại",
    ];
    // thư mục nằm sau từ khóa (tới từ khóa kế tiếp)
    let folder_after = |pats: &[&str], others: &[&str]| -> Option<String> {
        let p = t.find(pats)?;
        let rest = t.orig_from(p);
        let rt = Text::new(&rest);
        let end = rt.find(others).filter(|e| *e > 0).unwrap_or(rest.chars().count());
        folder_in(&Text::new(&rest.chars().take(end).collect::<String>()))
    };
    add(MOVE, &mut || NodeKind::MoveSource {
        folder: folder_after(MOVE, SAVE).unwrap_or_else(|| docs("Đã xử lý")),
    });
    add(SAVE, &mut || {
        let mut folder = folder_after(SAVE, MOVE).unwrap_or_else(|| docs("Kết quả"));
        if t.has(&["theo loại", "theo nhóm", "từng loại"]) && !folder.contains('{') {
            folder = format!("{folder}/{{nhom}}");
        }
        NodeKind::SaveTo {
            folder,
            overwrite: t.has(&["ghi đè", "thay thế"]),
        }
    });
    add(&["thông báo", "báo cho", "nhắc"], &mut || NodeKind::Notify {
        message: quoted(t).unwrap_or_else(|| "Đã xử lý {tep}".into()),
    });
    v.sort_by_key(|x| x.0);
    // cùng loại lặp lại trong một mệnh đề › giữ cái đầu
    let mut seen = std::collections::HashSet::new();
    v.retain(|(_, k)| seen.insert(k.type_key()));
    v
}

pub fn build_rules(prompt: &str) -> Workflow {
    let whole = Text::new(prompt);
    let (trigger, explicit) = detect_trigger(&whole);
    let mut wf = Workflow::new(&default_name(prompt));
    wf.description = prompt.to_string();
    let is_sched = matches!(trigger, NodeKind::Schedule { .. });
    let is_watch = matches!(trigger, NodeKind::WatchFolder { .. });
    let mut kinds: Vec<NodeKind> = vec![trigger];
    // nguồn tệp: "các file trong thư mục X" khi chạy tay / hẹn giờ
    if !is_watch {
        let src = whole.find(&[
            "trong thư mục",
            "ở thư mục",
            "tại thư mục",
            "từ thư mục",
            "của thư mục",
            "cả thư mục",
            "toàn bộ thư mục",
        ]);
        let save = whole.find(&["lưu vào", "lưu sang", "lưu tại", "chép vào", "lưu ở"]);
        if let Some(p) = src.filter(|p| save.map(|s| *p < s).unwrap_or(true)) {
            let t = Text::new(&whole.orig_from(p));
            let first = split_clauses(&t.orig).into_iter().next().unwrap_or_default();
            let ft = Text::new(&first);
            if let Some(folder) = folder_in(&ft) {
                kinds.push(NodeKind::ListFolder {
                    folder,
                    patterns: patterns_in(&whole).unwrap_or_else(|| "*.pdf;*.docx".into()),
                    recursive: whole.has(&["thư mục con"]),
                });
            }
        } else if is_sched {
            kinds.push(NodeKind::ListFolder {
                folder: docs("Hồ sơ trong ngày"),
                patterns: patterns_in(&whole).unwrap_or_else(|| "*.pdf".into()),
                recursive: false,
            });
        }
    }
    let mut saw_ocr = false;
    for c in split_clauses(prompt) {
        let t = Text::new(&c);
        // mệnh đề chỉ mô tả kích hoạt (VD "khi có file mới trong thư mục Scan") không sinh bước "lưu"
        let mut steps = steps_in(&t, &mut saw_ocr);
        if explicit && t.has(&["khi có", "mỗi khi", "hễ có", "theo dõi"]) {
            steps.retain(|(_, k)| !matches!(k, NodeKind::SaveTo { .. } | NodeKind::MoveSource { .. }));
        }
        for (_, k) in steps {
            if !kinds
                .iter()
                .any(|x| x.type_key() == k.type_key() && !matches!(k, NodeKind::SaveTo { .. }))
            {
                kinds.push(k);
            }
        }
    }
    // phân loại › cần thông tin trước, lưu theo {nhom}
    if kinds.iter().any(|k| matches!(k, NodeKind::AiClassify { .. })) {
        if !kinds.iter().any(|k| matches!(k, NodeKind::ExtractInfo { .. })) {
            let at = kinds.iter().position(|k| matches!(k, NodeKind::AiClassify { .. })).unwrap();
            kinds.insert(
                at,
                NodeKind::ExtractInfo {
                    use_ai: false,
                    extra_fields: String::new(),
                },
            );
        }
        for k in kinds.iter_mut() {
            if let NodeKind::SaveTo { folder, .. } = k {
                if !folder.contains('{') {
                    folder.push_str("/{nhom}");
                }
            }
        }
    }
    // ghi sổ/đổi tên theo số › cần trích thông tin trước
    let produces_file = kinds.iter().any(|k| {
        !k.is_trigger()
            && !matches!(
                k,
                NodeKind::ListFolder { .. }
                    | NodeKind::Notify { .. }
                    | NodeKind::WriteLog { .. }
                    | NodeKind::MoveSource { .. }
                    | NodeKind::ExtractInfo { .. }
                    | NodeKind::ExtractText
            )
    });
    let has_save = kinds.iter().any(|k| matches!(k, NodeKind::SaveTo { .. }));
    if produces_file && !has_save {
        let at = kinds
            .iter()
            .position(|k| matches!(k, NodeKind::WriteLog { .. } | NodeKind::MoveSource { .. } | NodeKind::Notify { .. }))
            .unwrap_or(kinds.len());
        kinds.insert(
            at,
            NodeKind::SaveTo {
                folder: docs("Kết quả"),
                overwrite: false,
            },
        );
    }
    // chuyển tệp gốc nên chạy cuối cùng
    if let Some(i) = kinds.iter().position(|k| matches!(k, NodeKind::MoveSource { .. })) {
        let k = kinds.remove(i);
        kinds.push(k);
    }
    let mut prev = None;
    for (i, k) in kinds.into_iter().enumerate() {
        let id = wf.add_node(k, (40.0 + 250.0 * i as f32, 80.0));
        if let Some(p) = prev {
            wf.connect(p, 0, id);
        }
        prev = Some(id);
    }
    wf
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types(wf: &Workflow) -> Vec<&'static str> {
        let order = exec::topo_order(wf).unwrap();
        order
            .iter()
            .map(|id| wf.nodes.iter().find(|n| n.id == *id).unwrap().kind.type_key())
            .collect()
    }

    #[test]
    fn rules_watch_folder() {
        let r = build(None, "Khi có file mới trong thư mục Scan thì OCR, trích số ký hiệu, đổi tên theo số và ngày rồi lưu vào thư mục Văn bản đến và ghi sổ").unwrap();
        assert_eq!(
            types(&r.workflow),
            ["watch_folder", "ocr", "extract_info", "rename", "save_to", "write_log"],
            "{:?}",
            r.steps
        );
        match &r.workflow.nodes[0].kind {
            NodeKind::WatchFolder { folder, .. } => assert!(folder.ends_with("Scan"), "{folder}"),
            k => panic!("{k:?}"),
        }
        let save = r.workflow.nodes.iter().find(|n| matches!(n.kind, NodeKind::SaveTo { .. })).unwrap();
        assert!(matches!(&save.kind, NodeKind::SaveTo { folder, .. } if folder.ends_with("Văn bản đến")));
    }

    #[test]
    fn rules_schedule_merge() {
        let r = build(
            None,
            "17h hằng ngày gộp các file pdf trong thư mục Hồ sơ, đánh số trang, nén rồi lưu vào \"/tmp/luu tru\"",
        )
        .unwrap();
        assert_eq!(
            types(&r.workflow),
            ["schedule", "list_folder", "merge_pdf", "page_numbers", "compress", "save_to"]
        );
        assert!(matches!(&r.workflow.nodes[0].kind, NodeKind::Schedule { at, .. } if at == "17:00"));
    }

    #[test]
    fn rules_ascii_and_classify() {
        let r = build(None, "phan loai van ban roi luu vao thu muc Phan loai").unwrap();
        assert_eq!(types(&r.workflow), ["manual", "extract_info", "ai_classify", "save_to"]);
        assert!(
            matches!(&r.workflow.nodes.iter().find(|n| n.kind.type_key() == "save_to").unwrap().kind, NodeKind::SaveTo { folder, .. } if folder.ends_with("{nhom}"))
        );
    }

    #[test]
    fn ai_json_is_repaired() {
        let v = serde_json::json!({
            "name": "Thử",
            "nodes": [
                {"id": 1, "kind": {"type": "ocr", "output": "docx"}},
                {"id": 2, "kind": {"type": "split_pdf", "every": "3"}},
                {"id": 3, "kind": {"type": "khong_co"}},
                {"id": 4, "type": "rename", "template": "{so_ky_hieu}"}
            ],
            "edges": [{"from": 1, "to": 2}, {"from": 2, "to": 4}, {"from": 4, "to": 1}]
        });
        let wf = from_ai_json(&v, "x").unwrap();
        let r = finish(wf, true, vec![]);
        assert!(r.workflow.trigger().is_some());
        assert!(exec::topo_order(&r.workflow).is_some());
        assert!(r.workflow.nodes.iter().any(|n| matches!(n.kind, NodeKind::SplitPdf { every: 3 })));
        assert!(
            r.workflow.nodes.iter().any(|n| matches!(n.kind, NodeKind::ExtractInfo { .. })),
            "{:?}",
            r.steps
        );
        assert!(r.workflow.validate().is_empty(), "{:?}", r.workflow.validate());
    }
}
