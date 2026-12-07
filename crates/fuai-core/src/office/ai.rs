//! AI hỗ trợ soạn thảo: viết nội dung, định dạng bằng lời, tạo dữ liệu bảng tính, viết công thức,
//! tạo bài trình chiếu. Các lệnh định dạng/công thức thông dụng chạy được cả khi không có AI (bộ luật).

use super::doc::{Align, Block, Document, ListKind, Para, ParaStyle, FONTS};
use super::formula::{cell_name, col_name};
use crate::ai::{AiClient, ChatMessage};
use crate::workflow::extract::fold;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value as J;

// ================================================================== Word

/// Phạm vi áp dụng định dạng.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Target {
    All,
    Body,
    Headings,
    Title,
    Index(usize),
    Contains(String),
    Selection,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FormatSet {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub size: Option<f32>,
    pub font: Option<String>,
    pub color: Option<[u8; 3]>,
    pub align: Option<Align>,
    pub line_spacing: Option<f32>,
    pub first_line_cm: Option<f32>,
    pub space_after: Option<f32>,
    pub style: Option<ParaStyle>,
    pub upper: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormatOp {
    pub target: Target,
    pub set: FormatSet,
}

pub struct FormatResult {
    pub ops: Vec<FormatOp>,
    pub understood: Vec<String>,
    pub used_ai: bool,
}

fn num_in(s: &str) -> Option<f32> {
    let re = regex::Regex::new(r"(\d+(?:[.,]\d+)?)").unwrap();
    re.captures(s).and_then(|c| c[1].replace(',', ".").parse().ok())
}

/// Bộ luật hiểu lệnh định dạng thông dụng (không cần AI).
pub fn parse_format_rules(cmd: &str, has_selection: bool) -> (Vec<FormatOp>, Vec<String>, Vec<String>) {
    let mut ops = vec![];
    let mut ok = vec![];
    let mut left = vec![];
    let cmd = regex::Regex::new(r"(\d),(\d)").unwrap().replace_all(cmd, "$1.$2").to_string();
    for clause in regex::Regex::new(r"[;,\n]|\bvà\b|\bva\b").unwrap().split(&cmd) {
        let c = clause.trim();
        if c.is_empty() {
            continue;
        }
        let f = fold(c);
        let target = if f.contains("tieu de lon") || f.contains("ten van ban") {
            Target::Title
        } else if f.contains("tieu de") || f.contains("de muc") || f.contains("heading") {
            Target::Headings
        } else if f.contains("noi dung") || f.contains("than van ban") || f.contains("doan van") {
            Target::Body
        } else if f.contains("toan bo") || f.contains("ca van ban") || f.contains("tat ca") {
            Target::All
        } else if has_selection && (f.contains("doan nay") || f.contains("chu nay") || f.contains("dang chon") || f.contains("vung chon")) {
            Target::Selection
        } else if has_selection {
            Target::Selection
        } else {
            Target::All
        };
        let mut set = FormatSet::default();
        let mut hit = true;
        if f.contains("co chu") || f.contains("size") || f.contains("font size") {
            set.size = num_in(c);
        } else if f.contains("gian dong") || f.contains("khoang cach dong") {
            set.line_spacing = num_in(c).or(Some(1.5));
        } else if f.contains("thut dau dong") || f.contains("thut dong") || f.contains("lui dau dong") {
            set.first_line_cm = Some(num_in(c).map(|v| if f.contains("mm") { v / 10.0 } else { v }).unwrap_or(1.0));
        } else if f.contains("can deu") || f.contains("deu hai ben") || f.contains("justify") {
            set.align = Some(Align::Justify);
        } else if f.contains("can giua") || f.contains("canh giua") {
            set.align = Some(Align::Center);
        } else if f.contains("can phai") || f.contains("canh phai") {
            set.align = Some(Align::Right);
        } else if f.contains("can trai") || f.contains("canh trai") {
            set.align = Some(Align::Left);
        } else if f.contains("bo dam") || f.contains("khong dam") {
            set.bold = Some(false);
        } else if f.contains("dam") || f.contains("bold") {
            set.bold = Some(true);
        } else if f.contains("bo nghieng") {
            set.italic = Some(false);
        } else if f.contains("nghieng") || f.contains("italic") {
            set.italic = Some(true);
        } else if f.contains("gach chan") {
            set.underline = Some(true);
        } else if f.contains("in hoa") || f.contains("chu hoa") || f.contains("viet hoa") {
            set.upper = Some(true);
        } else if f.contains("phong") || f.contains("font") {
            set.font = FONTS.iter().find(|n| f.contains(&fold(n))).map(|s| s.to_string()).or_else(|| {
                if f.contains("times") {
                    Some("Times New Roman".into())
                } else if f.contains("arial") {
                    Some("Arial".into())
                } else {
                    None
                }
            });
            hit = set.font.is_some();
        } else if f.contains("mau do") || f.contains("chu do") {
            set.color = Some([200, 0, 0]);
        } else if f.contains("mau xanh") {
            set.color = Some([0, 70, 180]);
        } else if f.contains("mau den") {
            set.color = Some([0, 0, 0]);
        } else if f.contains("cach doan") || f.contains("khoang cach doan") {
            set.space_after = num_in(c);
        } else if f.contains("nd30") || f.contains("nghi dinh 30") || f.contains("the thuc") {
            // trọn bộ thông số NĐ30 cho nội dung
            ops.push(FormatOp {
                target: Target::Body,
                set: FormatSet {
                    size: Some(14.0),
                    font: Some("Times New Roman".into()),
                    align: Some(Align::Justify),
                    line_spacing: Some(1.15),
                    first_line_cm: Some(1.0),
                    space_after: Some(6.0),
                    ..Default::default()
                },
            });
            ok.push("Áp thể thức NĐ30: Times New Roman 14, căn đều, thụt 1cm".into());
            continue;
        } else {
            hit = false;
        }
        if hit && set != FormatSet::default() {
            ok.push(c.to_string());
            ops.push(FormatOp { target, set });
        } else {
            left.push(c.to_string());
        }
    }
    (ops, ok, left)
}

pub fn doc_summary(d: &Document) -> String {
    let mut s = String::new();
    let mut i = 0;
    for b in &d.blocks {
        if let Block::Para(p) = b {
            if !p.text.trim().is_empty() {
                let t: String = p.text.chars().take(60).collect();
                s.push_str(&format!("[{i}] ({}) {t}\n", p.style.label()));
            }
        }
        i += 1;
        if s.len() > 3500 {
            break;
        }
    }
    s
}

fn parse_target(v: &J) -> Target {
    match v {
        J::Number(n) => Target::Index(n.as_u64().unwrap_or(0) as usize),
        J::String(s) => {
            let l = s.to_lowercase();
            if let Some(i) = l.strip_prefix("para:").and_then(|x| x.trim().parse().ok()) {
                Target::Index(i)
            } else if let Some(t) = s.strip_prefix("contains:") {
                Target::Contains(t.trim().to_string())
            } else {
                match l.as_str() {
                    "title" => Target::Title,
                    "headings" | "heading" => Target::Headings,
                    "body" => Target::Body,
                    "selection" => Target::Selection,
                    _ => Target::All,
                }
            }
        }
        _ => Target::All,
    }
}

fn parse_set(v: &J) -> FormatSet {
    let b = |k: &str| v.get(k).and_then(|x| x.as_bool());
    let f = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.replace(',', ".").parse().ok())))
            .map(|x| x as f32)
    };
    FormatSet {
        bold: b("bold"),
        italic: b("italic"),
        underline: b("underline"),
        size: f("size"),
        font: v.get("font").and_then(|x| x.as_str()).map(String::from),
        color: v.get("color").and_then(|x| x.as_str()).and_then(super::pkg::parse_hex),
        align: v.get("align").and_then(|x| x.as_str()).and_then(|a| match a {
            "left" => Some(Align::Left),
            "center" => Some(Align::Center),
            "right" => Some(Align::Right),
            "justify" | "both" => Some(Align::Justify),
            _ => None,
        }),
        line_spacing: f("line_spacing"),
        first_line_cm: f("first_line_cm"),
        space_after: f("space_after"),
        style: v.get("style").and_then(|x| x.as_str()).and_then(|s| match s {
            "title" => Some(ParaStyle::Title),
            "h1" => Some(ParaStyle::H1),
            "h2" => Some(ParaStyle::H2),
            "h3" => Some(ParaStyle::H3),
            "normal" => Some(ParaStyle::Normal),
            _ => None,
        }),
        upper: b("uppercase"),
    }
}

/// Hiểu lệnh định dạng: luật trước, phần chưa hiểu gửi AI.
pub fn format_command(ai: Option<&AiClient>, d: &Document, cmd: &str, has_selection: bool) -> Result<FormatResult> {
    let (mut ops, understood, left) = parse_format_rules(cmd, has_selection);
    if left.is_empty() {
        return Ok(FormatResult {
            ops,
            understood,
            used_ai: false,
        });
    }
    let Some(ai) = ai else {
        if ops.is_empty() {
            bail!("Chưa hiểu \"{}\". Thử: \"cỡ chữ 14\", \"căn đều\", \"giãn dòng 1,5\", \"in đậm tiêu đề\", \"thụt đầu dòng 1cm\" — hoặc bật AI.", left.join("; "));
        }
        return Ok(FormatResult {
            ops,
            understood,
            used_ai: false,
        });
    };
    let sys = "Bạn chuyển yêu cầu định dạng văn bản tiếng Việt thành JSON. Trả về {\"ops\":[{\"target\":\"all|body|headings|title|selection|para:<số>|contains:<chữ>\",\"set\":{\"bold\":bool,\"italic\":bool,\"underline\":bool,\"size\":số_pt,\"font\":\"tên\",\"color\":\"#RRGGBB\",\"align\":\"left|center|right|justify\",\"line_spacing\":số,\"first_line_cm\":số,\"space_after\":số_pt,\"style\":\"title|h1|h2|h3|normal\",\"uppercase\":bool}}]}. Chỉ ghi khóa cần đổi.";
    let user = format!("Các đoạn của văn bản:\n{}\nYêu cầu: {}", doc_summary(d), left.join("; "));
    let v = ai.chat_json(&[ChatMessage::system(sys), ChatMessage::user(user)])?;
    for o in v.get("ops").and_then(|o| o.as_array()).cloned().unwrap_or_default() {
        let set = parse_set(o.get("set").unwrap_or(&J::Null));
        if set != FormatSet::default() {
            ops.push(FormatOp {
                target: parse_target(o.get("target").unwrap_or(&J::Null)),
                set,
            });
        }
    }
    let mut understood = understood;
    understood.extend(left);
    Ok(FormatResult {
        ops,
        understood,
        used_ai: true,
    })
}

/// Áp các lệnh định dạng. `sel` = các đoạn đang chọn (chỉ số block).
pub fn apply_ops(d: &mut Document, ops: &[FormatOp], sel: &[usize]) -> usize {
    let mut n = 0;
    let first_title = d
        .blocks
        .iter()
        .position(|b| matches!(b, Block::Para(p) if !p.text.trim().is_empty()));
    let has_headings = d.blocks.iter().any(|b| matches!(b, Block::Para(p) if p.style != ParaStyle::Normal));
    // đoạn ngắn viết hoa toàn bộ (VD "BÁO CÁO TỔNG KẾT") coi như tiêu đề
    let looks_heading = |p: &Para| {
        let t = p.text.trim();
        !t.is_empty() && t.chars().count() < 120 && t.chars().any(|c| c.is_alphabetic()) && t.to_uppercase() == t
    };
    for op in ops {
        for (i, b) in d.blocks.iter_mut().enumerate() {
            let Block::Para(p) = b else { continue };
            let hit = match &op.target {
                Target::All => true,
                Target::Body => {
                    p.style == ParaStyle::Normal
                        && p.list == ListKind::None
                        && !(looks_heading(p) && !has_headings && Some(i) == first_title)
                }
                Target::Headings => p.style != ParaStyle::Normal || (!has_headings && (looks_heading(p) || Some(i) == first_title)),
                Target::Title => p.style == ParaStyle::Title || (Some(i) == first_title && !d_has_title_style(p)),
                Target::Index(k) => *k == i,
                Target::Contains(t) => fold(&p.text).contains(&fold(t)),
                Target::Selection => sel.contains(&i),
            };
            if !hit {
                continue;
            }
            n += 1;
            let s = &op.set;
            if let Some(st) = s.style {
                p.style = st;
            }
            if let Some(a) = s.align {
                p.align = a;
            }
            if let Some(l) = s.line_spacing {
                p.line_spacing = l.clamp(0.8, 3.0);
            }
            if let Some(f) = s.first_line_cm {
                p.first_line_cm = f.clamp(-3.0, 5.0);
            }
            if let Some(a) = s.space_after {
                p.space_after = a.clamp(0.0, 72.0);
            }
            if s.upper == Some(true) {
                let up = p.text.to_uppercase();
                if up.chars().count() == p.fmts.len() {
                    p.text = up;
                }
            }
            let font = s
                .font
                .as_ref()
                .and_then(|f| FONTS.iter().position(|x| x.eq_ignore_ascii_case(f)).map(|i| i as u8));
            p.apply_all(|r| {
                if let Some(b) = s.bold {
                    r.bold = b;
                }
                if let Some(b) = s.italic {
                    r.italic = b;
                }
                if let Some(b) = s.underline {
                    r.underline = b;
                }
                if let Some(z) = s.size {
                    r.size = Some(z.clamp(6.0, 96.0));
                }
                if let Some(c) = s.color {
                    r.color = if c == [0, 0, 0] { None } else { Some(c) };
                }
                if font.is_some() {
                    r.font = font;
                }
            });
        }
        // phông cho toàn văn bản → đổi phông mặc định
        if let (Some(f), Target::All | Target::Body) = (&op.set.font, &op.target) {
            if let Some(n) = FONTS.iter().find(|x| x.eq_ignore_ascii_case(f)) {
                d.font = n.to_string();
            }
        }
    }
    n
}

fn d_has_title_style(p: &Para) -> bool {
    p.style == ParaStyle::Title
}

/// AI viết nội dung mới → các đoạn.
pub fn write_content(ai: &AiClient, request: &str, context: &str) -> Result<Vec<Para>> {
    let sys = "Bạn là trợ lý soạn thảo văn bản tiếng Việt. Viết nội dung theo yêu cầu, rõ ràng, đúng chính tả. \
Trả về JSON {\"paragraphs\":[{\"style\":\"title|h1|h2|normal|bullet|number\",\"text\":\"...\"}]}. Không dùng markdown.";
    let user = if context.trim().is_empty() {
        request.to_string()
    } else {
        format!("Văn bản hiện có (tham khảo):\n{context}\n\nYêu cầu: {request}")
    };
    let v = ai.chat_json(&[ChatMessage::system(sys), ChatMessage::user(user)])?;
    let mut out = vec![];
    for p in v.get("paragraphs").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        let text = p.get("text").and_then(|t| t.as_str()).unwrap_or("").trim().to_string();
        if text.is_empty() {
            continue;
        }
        let mut para = Para::new(&text.trim_start_matches(['#', '*', '-', ' ']).to_string());
        match p.get("style").and_then(|s| s.as_str()).unwrap_or("normal") {
            "title" => para = para.with_style(ParaStyle::Title),
            "h1" => para.style = ParaStyle::H1,
            "h2" => para.style = ParaStyle::H2,
            "bullet" => para.list = ListKind::Bullet,
            "number" => para.list = ListKind::Number,
            _ => {
                para.align = Align::Justify;
                para.first_line_cm = 1.0;
            }
        }
        out.push(para);
    }
    if out.is_empty() {
        // model trả về văn bản thường
        let raw = ai.chat(
            &[
                ChatMessage::system("Viết bằng tiếng Việt, không dùng markdown."),
                ChatMessage::user(request.to_string()),
            ],
            false,
        )?;
        for l in raw.lines().filter(|l| !l.trim().is_empty()) {
            out.push(Para::new(l.trim()));
        }
    }
    Ok(out)
}

pub const REWRITE_MODES: [(&str, &str); 5] = [
    ("Sửa chính tả", "Sửa lỗi chính tả, dấu câu, giữ nguyên ý và văn phong."),
    ("Trang trọng hơn", "Viết lại theo văn phong hành chính, trang trọng."),
    ("Rút gọn", "Viết lại ngắn gọn hơn khoảng một nửa, giữ ý chính."),
    ("Mở rộng", "Viết thêm chi tiết, dài hơn khoảng gấp rưỡi."),
    ("Dịch sang tiếng Anh", "Dịch sang tiếng Anh tự nhiên."),
];

pub fn rewrite(ai: &AiClient, text: &str, how: &str) -> Result<String> {
    let r = ai.chat(
        &[
            ChatMessage::system(format!("{how} Chỉ trả về đoạn văn kết quả, không giải thích, không dùng markdown.")),
            ChatMessage::user(text.to_string()),
        ],
        false,
    )?;
    Ok(r.trim().trim_matches('"').to_string())
}

// ================================================================== Excel

/// AI tạo bảng dữ liệu (hàng đầu là tiêu đề).
pub fn generate_table(ai: &AiClient, request: &str) -> Result<Vec<Vec<String>>> {
    let sys = "Bạn tạo dữ liệu bảng tính theo yêu cầu (tiếng Việt). Trả về JSON {\"rows\":[[\"Tiêu đề 1\",\"Tiêu đề 2\"],[\"giá trị\",...]]}. \
Hàng đầu là tiêu đề. Số viết dạng 1234.5 (không dấu ngăn nghìn). Có thể dùng công thức Excel bắt đầu bằng = (tham chiếu ô tính từ A1 là ô tiêu đề đầu tiên).";
    let v = ai.chat_json(&[ChatMessage::system(sys), ChatMessage::user(request.to_string())])?;
    let rows: Vec<Vec<String>> = v
        .get("rows")
        .or_else(|| v.get("data"))
        .and_then(|r| r.as_array())
        .map(|rows| {
            rows.iter()
                .filter_map(|r| r.as_array())
                .map(|r| {
                    r.iter()
                        .map(|c| {
                            c.as_str()
                                .map(String::from)
                                .unwrap_or_else(|| if c.is_null() { String::new() } else { c.to_string() })
                        })
                        .collect()
                })
                .collect()
        })
        .unwrap_or_default();
    if rows.is_empty() {
        bail!("AI không trả về dữ liệu");
    }
    Ok(rows)
}

/// Công thức từ mô tả. `sel` = (r1,c1,r2,c2) vùng đang chọn; `headers` = tiêu đề cột hàng 1.
pub fn formula_for(ai: Option<&AiClient>, desc: &str, sel: (u32, u32, u32, u32), target: (u32, u32), headers: &[String]) -> Result<String> {
    let f = fold(desc);
    let (r1, c1, r2, c2) = sel;
    let range = format!("{}:{}", cell_name(r1, c1), cell_name(r2, c2));
    let rule = |name: &str| Some(format!("={name}({range})"));
    let r = if f.contains("trung binh") || f.contains("average") {
        rule("AVERAGE")
    } else if f.contains("lon nhat") || f.contains("max") || f.contains("cao nhat") {
        rule("MAX")
    } else if f.contains("nho nhat") || f.contains("min") || f.contains("thap nhat") {
        rule("MIN")
    } else if f.contains("dem") || f.contains("count") || f.contains("bao nhieu") {
        rule("COUNTA")
    } else if f.contains("tong") || f.contains("sum") || f.contains("cong") {
        rule("SUM")
    } else {
        None
    };
    // chỉ dùng luật khi mô tả ngắn gọn (VD "tổng", "trung bình cột này")
    if let Some(r) = r.clone().filter(|_| desc.split_whitespace().count() <= 5) {
        return Ok(r);
    }
    let Some(ai) = ai else {
        if let Some(r) = r {
            return Ok(r);
        }
        bail!("Chưa hiểu. Thử: \"tổng\", \"trung bình\", \"lớn nhất\", \"đếm\" — hoặc bật AI để viết công thức phức tạp.");
    };
    let cols: Vec<String> = headers
        .iter()
        .enumerate()
        .filter(|(_, h)| !h.is_empty())
        .map(|(i, h)| format!("{}={h}", col_name(i as u32)))
        .collect();
    let sys = "Bạn viết MỘT công thức Excel (tên hàm tiếng Anh, phân cách đối số bằng dấu phẩy). Trả về JSON {\"formula\":\"=...\",\"explain\":\"giải thích ngắn tiếng Việt\"}.";
    let user = format!(
        "Cột (hàng 1 là tiêu đề): {}\nVùng đang chọn: {range}\nÔ đặt công thức: {}\nYêu cầu: {desc}",
        cols.join(", "),
        cell_name(target.0, target.1)
    );
    let v = ai.chat_json(&[ChatMessage::system(sys), ChatMessage::user(user)])?;
    let fm = v.get("formula").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    if !fm.starts_with('=') {
        bail!("AI không trả về công thức hợp lệ");
    }
    Ok(fm.replace(';', ","))
}

pub fn ask_data(ai: &AiClient, question: &str, csv: &str) -> Result<String> {
    let data: String = csv.chars().take(6000).collect();
    ai.chat(
        &[
            ChatMessage::system("Bạn phân tích dữ liệu bảng tính, trả lời ngắn gọn bằng tiếng Việt, có số liệu cụ thể. Không bịa số."),
            ChatMessage::user(format!("Dữ liệu (CSV):\n{data}\n\nCâu hỏi: {question}")),
        ],
        false,
    )
}

// ================================================================== PowerPoint

#[derive(Debug, Clone, PartialEq)]
pub struct SlidePlan {
    pub title: String,
    pub bullets: Vec<String>,
}

/// Dàn ý → slide. Không có AI: mỗi dòng "# Tiêu đề" hoặc dòng không gạch đầu là một slide; "- ý" là ý con.
pub fn outline_to_slides(text: &str) -> Vec<SlidePlan> {
    let mut v: Vec<SlidePlan> = vec![];
    for l in text.lines() {
        let t = l.trim();
        if t.is_empty() {
            continue;
        }
        let is_bullet = t.starts_with(['-', '*', '•', '+']) || l.starts_with([' ', '\t']);
        let clean = t.trim_start_matches(['#', '-', '*', '•', '+', ' ']).trim().to_string();
        if is_bullet {
            if let Some(last) = v.last_mut() {
                last.bullets.push(clean);
                continue;
            }
        }
        v.push(SlidePlan {
            title: clean,
            bullets: vec![],
        });
    }
    v
}

pub fn generate_slides(ai: &AiClient, topic: &str, count: usize) -> Result<Vec<SlidePlan>> {
    let sys = format!(
        "Bạn soạn dàn ý bài trình chiếu tiếng Việt khoảng {count} slide: slide đầu là trang bìa (bullets = [phụ đề]), mỗi slide 3–5 ý ngắn (dưới 15 từ). \
Trả về JSON {{\"slides\":[{{\"title\":\"...\",\"bullets\":[\"...\"]}}]}}."
    );
    let v = ai.chat_json(&[ChatMessage::system(sys), ChatMessage::user(topic.to_string())])?;
    let s: Vec<SlidePlan> = v
        .get("slides")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .map(|s| SlidePlan {
                    title: s.get("title").and_then(|t| t.as_str()).unwrap_or("").to_string(),
                    bullets: s
                        .get("bullets")
                        .and_then(|b| b.as_array())
                        .map(|b| b.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                        .unwrap_or_default(),
                })
                .filter(|s| !s.title.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if s.is_empty() {
        bail!("AI không trả về dàn ý");
    }
    Ok(s)
}

/// Dựng bộ slide từ dàn ý.
pub fn build_deck(plans: &[SlidePlan], theme: usize) -> super::slides::Deck {
    use super::slides::{Deck, Layout};
    let mut d = Deck {
        slides: vec![],
        theme,
        ..Deck::default()
    };
    for (i, p) in plans.iter().enumerate() {
        let b: Vec<&str> = p.bullets.iter().map(|s| s.as_str()).collect();
        let layout = if i == 0 {
            Layout::Title
        } else if b.is_empty() {
            Layout::Section
        } else if b.len() >= 6 {
            Layout::TwoColumn
        } else {
            Layout::Content
        };
        d.slides.push(d.make(layout, &p.title, &b));
    }
    if d.slides.is_empty() {
        d.slides.push(d.make(Layout::Title, "Bài trình chiếu", &[]));
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_format() {
        let mut d = Document {
            blocks: vec![],
            ..Default::default()
        };
        d.blocks.push(Block::Para(Para::new("BÁO CÁO").with_style(ParaStyle::Title)));
        d.blocks.push(Block::Para(Para::new("Nội dung một.")));
        let r = format_command(None, &d, "cỡ chữ 13, căn đều, giãn dòng 1,5 và in đậm tiêu đề", false).unwrap();
        assert_eq!(r.ops.len(), 4, "{:?}", r.understood);
        apply_ops(&mut d, &r.ops, &[]);
        let Block::Para(p) = &d.blocks[1] else { panic!() };
        assert_eq!(p.fmts[0].size, Some(13.0));
        assert_eq!(p.align, Align::Justify);
        assert!((p.line_spacing - 1.5).abs() < 0.01);
        let Block::Para(t) = &d.blocks[0] else { panic!() };
        assert!(t.fmts[0].bold);
        assert!(format_command(None, &d, "làm cho đẹp hơn", false).is_err());
    }

    #[test]
    fn formula_rules_and_outline() {
        assert_eq!(formula_for(None, "tổng", (1, 1, 5, 1), (6, 1), &[]).unwrap(), "=SUM(B2:B6)");
        assert_eq!(
            formula_for(None, "trung bình", (1, 2, 3, 2), (4, 2), &[]).unwrap(),
            "=AVERAGE(C2:C4)"
        );
        let s = outline_to_slides("Giới thiệu\n- Mục tiêu\n- Phạm vi\n# Kết luận");
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].bullets, vec!["Mục tiêu", "Phạm vi"]);
        let d = build_deck(&s, 1);
        assert_eq!(d.slides.len(), 2);
    }
}
