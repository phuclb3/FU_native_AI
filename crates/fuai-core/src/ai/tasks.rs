//! Các tác vụ AI: định dạng bằng prompt, nhận diện cấu trúc, soát lỗi chính tả.

use super::client::{AiClient, ChatMessage};
use crate::nd30::prompt::parse_rules;
use crate::nd30::{FormatSpec, Role};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

fn role_list() -> String {
    Role::ALL
        .iter()
        .map(|r| format!("{} ({})", r.key(), r.label()))
        .collect::<Vec<_>>()
        .join(", ")
}

const SCHEMA_HINT: &str = r#"Định dạng JSON của bản vá (chỉ ghi trường cần đổi):
{
  "font_family": "Times New Roman",
  "body_size": 14,                       // cỡ chữ nội dung (pt)
  "line_spacing": {"mode": "multiple"|"exact"|"at_least", "value": 1.2},
  "space_before_pt": 0, "space_after_pt": 6,
  "first_line_indent_cm": 1.27,
  "page": {"width_mm":210,"height_mm":297,"margin_top_mm":20,"margin_bottom_mm":20,"margin_left_mm":30,"margin_right_mm":15},
  "page_numbers": {"enabled": true, "position": "header"|"footer", "align": "center"|"right"|"left", "size": 14, "hide_first_page": true},
  "draw_rules": true,
  "roles": { "<role_key>": {"size":13,"bold":true,"italic":false,"underline":false,"uppercase":true,
             "align":"left"|"center"|"right"|"justify","first_line_indent_cm":1.27,"left_indent_cm":0,
             "space_before_pt":6,"space_after_pt":0,"line_spacing":{"mode":"multiple","value":1.0}} },
  "overrides": [ {"contains":"chuỗi","starts_with":null,"role":null,"index":null,"set_role":null,
                  "style": {"bold":true}} ]
}"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptResult {
    pub patch: Value,
    pub explanation: String,
    pub used_ai: bool,
}

/// Chuyển yêu cầu bằng lời thành bản vá thông số. Thử bộ luật trước, phần còn lại gửi AI (nếu có).
pub fn prompt_to_patch(client: Option<&AiClient>, spec: &FormatSpec, prompt: &str) -> Result<PromptResult> {
    let rp = parse_rules(prompt);
    let mut patch = rp.patch.clone();
    let mut explanation = rp.understood.join("; ");
    let mut used_ai = false;

    if !rp.leftover.is_empty() {
        let Some(client) = client else {
            if rp.understood.is_empty() {
                anyhow::bail!(
                    "Chưa hiểu yêu cầu: \"{}\". Hãy bật trợ lý AI local hoặc diễn đạt cụ thể hơn (VD: \"cỡ chữ 13\", \"lề trái 35mm\").",
                    rp.leftover.join("; ")
                );
            }
            explanation.push_str(&format!(" | Bỏ qua (chưa hiểu, cần AI): {}", rp.leftover.join("; ")));
            return Ok(PromptResult {
                patch,
                explanation,
                used_ai,
            });
        };
        let current = json!({
            "font_family": spec.font_family, "body_size": spec.body_size, "line_spacing": spec.line_spacing,
            "space_after_pt": spec.space_after_pt, "first_line_indent_cm": spec.first_line_indent_cm,
            "page": spec.page, "page_numbers": spec.page_numbers,
        });
        let sys = format!(
            "Bạn là trợ lý định dạng văn bản hành chính Việt Nam theo Nghị định 30/2020/NĐ-CP. \
Nhiệm vụ: chuyển yêu cầu của người dùng thành bản vá JSON để chương trình áp dụng. \
Chỉ trả về MỘT đối tượng JSON dạng {{\"patch\": {{...}}, \"explanation\": \"giải thích ngắn bằng tiếng Việt\"}}. \
Không bịa trường ngoài lược đồ.\n\n{SCHEMA_HINT}\n\nCác role_key hợp lệ: {}\n\nThông số hiện tại: {}",
            role_list(),
            current
        );
        let examples = vec![
            ChatMessage::user("Yêu cầu: tên loại văn bản cỡ 15 và chữ ký bên dưới cách 3 dòng"),
            ChatMessage {
                role: "assistant".into(),
                content: r#"{"patch":{"roles":{"ten_loai":{"size":15},"ho_ten":{"space_before_pt":54}}},"explanation":"Tên loại cỡ 15; họ tên người ký cách trên 54pt (~3 dòng)"}"#.into(),
            },
            ChatMessage::user("Yêu cầu: in đậm các đoạn có chữ \"chịu trách nhiệm thi hành\""),
            ChatMessage {
                role: "assistant".into(),
                content: r#"{"patch":{"overrides":[{"contains":"chịu trách nhiệm thi hành","style":{"bold":true}}]},"explanation":"In đậm đoạn chứa cụm từ đã nêu"}"#.into(),
            },
        ];
        let mut msgs = vec![ChatMessage::system(sys)];
        msgs.extend(examples);
        msgs.push(ChatMessage::user(format!("Yêu cầu: {}", rp.leftover.join("; "))));
        let v = client.chat_json(&msgs)?;
        let ai_patch = if v.get("patch").is_some() { v["patch"].clone() } else { v.clone() };
        sanitize_patch(&ai_patch)?;
        // gộp (overrides nối thêm)
        let mut base_over = patch.get("overrides").and_then(|o| o.as_array().cloned()).unwrap_or_default();
        if let Some(o) = ai_patch.get("overrides").and_then(|o| o.as_array()) {
            base_over.extend(o.iter().cloned());
        }
        crate::nd30::spec::merge_json(&mut patch, &ai_patch);
        if !base_over.is_empty() {
            patch["overrides"] = Value::Array(base_over);
        }
        let ex = v["explanation"].as_str().unwrap_or("Đã áp dụng theo AI").to_string();
        if explanation.is_empty() {
            explanation = ex;
        } else {
            explanation = format!("{explanation}; {ex}");
        }
        used_ai = true;
    }
    Ok(PromptResult {
        patch,
        explanation,
        used_ai,
    })
}

/// Kiểm tra bản vá có thể áp dụng (không làm hỏng thông số).
fn sanitize_patch(p: &Value) -> Result<()> {
    let mut s = FormatSpec::default();
    s.apply_json_patch(p)
        .map_err(|e| anyhow::anyhow!("Bản vá AI không hợp lệ: {e}\n{p}"))?;
    Ok(())
}

/// AI rà soát vai trò ở vùng đầu và cuối văn bản (nơi luật dễ nhầm). Trả về vai trò mới.
pub fn refine_roles(client: &AiClient, texts: &[String], roles: &[Role]) -> Result<Vec<Role>> {
    let n = texts.len();
    let mut pick: Vec<usize> = vec![];
    let non_empty: Vec<usize> = (0..n).filter(|&i| !texts[i].trim().is_empty()).collect();
    pick.extend(non_empty.iter().take(22));
    pick.extend(non_empty.iter().rev().take(18));
    pick.sort();
    pick.dedup();
    let lines: Vec<String> = pick
        .iter()
        .map(|&i| {
            let t: String = texts[i].chars().take(140).collect();
            format!("{i}\t{}\t{}", roles[i].key(), t)
        })
        .collect();
    let sys = format!(
        "Bạn là chuyên gia văn thư theo Nghị định 30/2020/NĐ-CP. Cho danh sách đoạn văn (chỉ số, vai trò dự đoán, nội dung). \
Hãy sửa vai trò dự đoán SAI. Chỉ trả về JSON {{\"changes\": {{\"<chỉ số>\": \"<role_key>\"}}}} cho các đoạn cần đổi; nếu tất cả đúng trả {{\"changes\":{{}}}}. \
role_key hợp lệ: {}",
        role_list()
    );
    let v = client.chat_json(&[ChatMessage::system(sys), ChatMessage::user(lines.join("\n"))])?;
    let mut out = roles.to_vec();
    if let Some(obj) = v["changes"].as_object() {
        for (k, val) in obj {
            if let (Ok(i), Some(r)) = (k.trim().parse::<usize>(), val.as_str().and_then(Role::from_key)) {
                if i < n {
                    out[i] = r;
                }
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Correction {
    pub paragraph: usize,
    pub original: String,
    pub suggestion: String,
    pub reason: String,
}

/// Soát lỗi chính tả, dấu câu, viết hoa theo NĐ30 (chỉ gợi ý, không tự sửa).
pub fn proofread(client: &AiClient, texts: &[String], mut progress: impl FnMut(f32)) -> Result<Vec<Correction>> {
    let mut out = vec![];
    let mut chunk: Vec<(usize, &String)> = vec![];
    let mut size = 0;
    let idx: Vec<usize> = (0..texts.len()).filter(|&i| texts[i].trim().chars().count() > 3).collect();
    let total = idx.len().max(1);
    let mut done = 0usize;
    let flush = |chunk: &mut Vec<(usize, &String)>, out: &mut Vec<Correction>| -> Result<()> {
        if chunk.is_empty() {
            return Ok(());
        }
        let body: String = chunk.iter().map(|(i, t)| format!("[{i}] {t}\n")).collect();
        let sys = "Bạn là biên tập viên văn bản hành chính tiếng Việt. Tìm lỗi chính tả, lỗi đánh máy, dấu câu, \
viết hoa sai quy định (Phụ lục II NĐ30), lặp từ. KHÔNG sửa văn phong hay nội dung. Trả về JSON \
{\"items\":[{\"paragraph\":số,\"original\":\"cụm sai (ngắn)\",\"suggestion\":\"cụm đúng\",\"reason\":\"lý do ngắn\"}]}. Không có lỗi thì {\"items\":[]}.";
        let v = client.chat_json(&[ChatMessage::system(sys), ChatMessage::user(body)])?;
        if let Some(items) = v["items"].as_array() {
            for it in items {
                if let Ok(c) = serde_json::from_value::<Correction>(it.clone()) {
                    if c.original != c.suggestion && !c.original.is_empty() {
                        out.push(c);
                    }
                }
            }
        }
        chunk.clear();
        Ok(())
    };
    for i in idx {
        size += texts[i].len();
        chunk.push((i, &texts[i]));
        done += 1;
        if size > 2500 {
            flush(&mut chunk, &mut out)?;
            size = 0;
            progress(done as f32 / total as f32);
        }
    }
    flush(&mut chunk, &mut out)?;
    let mut seen = std::collections::HashSet::new();
    out.retain(|c| seen.insert((c.paragraph, c.original.clone(), c.suggestion.clone())));
    progress(1.0);
    Ok(out)
}

/// Hỏi đáp tự do về thể thức văn bản.
pub fn ask(client: &AiClient, question: &str) -> Result<String> {
    client.chat(
        &[
            ChatMessage::system(
                "Bạn là trợ lý văn thư am hiểu Nghị định 30/2020/NĐ-CP về công tác văn thư. Trả lời ngắn gọn, chính xác bằng tiếng Việt. \
Nếu không chắc, nói rõ là không chắc.",
            ),
            ChatMessage::user(question),
        ],
        false,
    )
}
