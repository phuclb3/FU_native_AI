//! Bước 3: trợ lý lệnh. Hiểu yêu cầu › lập kế hoạch các hành động trong ứng dụng › người dùng
//! xác nhận rồi mới thực hiện. Trợ lý chỉ gọi các công cụ của ứng dụng, không điều khiển máy.

use super::ai_build::{self, BuildResult};
use super::extract::fold;
use super::*;
use crate::ai::{AiClient, ChatMessage};
use anyhow::Result;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub enum AppTab {
    Word,
    Pdf,
    Ai,
    Flow,
    Settings,
}

#[derive(Debug, Clone)]
pub enum Action {
    /// Chạy workflow đã lưu
    RunWorkflow {
        id: String,
        name: String,
    },
    /// Bật / tắt chạy tự động
    SetEnabled {
        id: String,
        name: String,
        enabled: bool,
    },
    /// Xử lý ngay các tệp theo chuỗi bước (không lưu workflow)
    Process(BuildResult),
    /// Tạo workflow tự động mới (cần lưu + bật)
    Create(BuildResult),
    OpenTab(AppTab),
    Answer(String),
}

impl Action {
    pub fn title(&self) -> String {
        match self {
            Action::RunWorkflow { name, .. } => format!("Chạy workflow \"{name}\""),
            Action::SetEnabled { name, enabled: true, .. } => format!("Bật tự động \"{name}\""),
            Action::SetEnabled { name, .. } => format!("Tắt tự động \"{name}\""),
            Action::Process(b) => format!("Xử lý tệp: {} bước", b.steps.len().saturating_sub(1)),
            Action::Create(b) => format!("Tạo workflow \"{}\"", b.workflow.name),
            Action::OpenTab(t) => format!(
                "Mở {}",
                match t {
                    AppTab::Word => "Định dạng NĐ30",
                    AppTab::Pdf => "Công cụ PDF",
                    AppTab::Ai => "Trợ lý AI",
                    AppTab::Flow => "Tự động hóa",
                    AppTab::Settings => "Cài đặt",
                }
            ),
            Action::Answer(_) => "Trả lời".into(),
        }
    }

    /// Hành động cần người dùng bấm xác nhận.
    pub fn needs_confirm(&self) -> bool {
        !matches!(self, Action::OpenTab(_) | Action::Answer(_))
    }

    /// Cảnh báo cần đọc kỹ trước khi xác nhận.
    pub fn risks(&self) -> Vec<String> {
        let mut v: Vec<String> = match self {
            Action::Process(b) | Action::Create(b) => b.workflow.nodes.iter().filter_map(|n| n.kind.risk().map(String::from)).collect(),
            _ => vec![],
        };
        if let Action::Create(b) = self {
            if b.workflow.trigger().map(|t| !matches!(t.kind, NodeKind::Manual)).unwrap_or(false) {
                v.push("Workflow sẽ tự chạy nền khi được bật".into());
            }
        }
        if let Action::SetEnabled { enabled: true, .. } = self {
            v.push("Workflow sẽ tự chạy nền".into());
        }
        v.dedup();
        v
    }
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub request: String,
    pub actions: Vec<Action>,
    pub used_ai: bool,
    pub notes: Vec<String>,
}

fn find_wf<'a>(saved: &'a [Workflow], text: &str) -> Option<&'a Workflow> {
    let ft = fold(text);
    // tên dài nhất khớp trước
    let mut v: Vec<&Workflow> = saved
        .iter()
        .filter(|w| !w.name.trim().is_empty() && ft.contains(&fold(w.name.trim())))
        .collect();
    v.sort_by_key(|w| std::cmp::Reverse(w.name.len()));
    v.first().copied().or_else(|| {
        // khớp theo đa số từ
        saved
            .iter()
            .map(|w| {
                let words: Vec<String> = fold(&w.name).split_whitespace().filter(|x| x.len() > 2).map(String::from).collect();
                let hit = words.iter().filter(|x| ft.contains(x.as_str())).count();
                (w, hit, words.len())
            })
            .filter(|(_, hit, n)| *n > 0 && *hit * 2 > *n)
            .max_by_key(|(_, hit, _)| *hit)
            .map(|x| x.0)
    })
}

fn has(ft: &str, pats: &[&str]) -> bool {
    pats.iter().any(|p| ft.contains(&fold(p)))
}

/// Phân tích yêu cầu thành kế hoạch (chưa thực hiện gì).
pub fn plan(ai: Option<&AiClient>, text: &str, saved: &[Workflow], has_files: bool) -> Result<Plan> {
    let text = text.trim();
    let ft = fold(text);
    let mut p = Plan {
        request: text.to_string(),
        actions: vec![],
        used_ai: false,
        notes: vec![],
    };

    // 1. lệnh rõ ràng về workflow đã lưu
    if let Some(w) = find_wf(saved, text) {
        if has(&ft, &["tắt", "dừng", "ngừng", "tạm dừng", "vô hiệu"]) {
            p.actions.push(Action::SetEnabled {
                id: w.id.clone(),
                name: w.name.clone(),
                enabled: false,
            });
            return Ok(p);
        }
        if has(&ft, &["bật", "kích hoạt", "cho chạy tự động", "chạy nền"]) {
            p.actions.push(Action::SetEnabled {
                id: w.id.clone(),
                name: w.name.clone(),
                enabled: true,
            });
            return Ok(p);
        }
        if has(&ft, &["chạy", "thực hiện", "run", "xử lý"]) {
            p.actions.push(Action::RunWorkflow {
                id: w.id.clone(),
                name: w.name.clone(),
            });
            return Ok(p);
        }
    }
    // 2. mở màn hình
    if has(&ft, &["mở", "chuyển sang", "vào mục", "đi tới"]) && ft.split_whitespace().count() <= 7 {
        let tab = if has(&ft, &["pdf"]) {
            Some(AppTab::Pdf)
        } else if has(&ft, &["nđ30", "định dạng", "word"]) {
            Some(AppTab::Word)
        } else if has(&ft, &["tự động", "workflow", "quy trình"]) {
            Some(AppTab::Flow)
        } else if has(&ft, &["cài đặt", "cập nhật", "thiết lập"]) {
            Some(AppTab::Settings)
        } else if has(&ft, &["ai", "trợ lý", "model"]) {
            Some(AppTab::Ai)
        } else {
            None
        };
        if let Some(t) = tab {
            p.actions.push(Action::OpenTab(t));
            return Ok(p);
        }
    }
    // 3. tạo tự động hóa (có kích hoạt tự động) hoặc xử lý ngay
    let automation = has(
        &ft,
        &[
            "khi có",
            "mỗi khi",
            "hễ có",
            "theo dõi",
            "hằng ngày",
            "hàng ngày",
            "mỗi ngày",
            "định kỳ",
            "tạo workflow",
            "tạo quy trình",
            "tự động",
        ],
    ) || regex::Regex::new(r"\b(moi|cu)\s+\d+\s*(phut|gio|tieng)").unwrap().is_match(&ft);
    let processing = has(
        &ft,
        &[
            "ocr",
            "nhận dạng",
            "định dạng",
            "nđ30",
            "gộp",
            "ghép",
            "tách",
            "đánh số trang",
            "đóng dấu",
            "hình mờ",
            "ký số",
            "nén",
            "mật khẩu",
            "xóa thông tin",
            "bôi đen",
            "chuyển sang pdf",
            "sang pdf",
            "sang word",
            "trích",
            "phân loại",
            "tóm tắt",
            "đổi tên",
            "ghi sổ",
            "chèn",
        ],
    );
    if automation || processing {
        match ai_build::build(ai, text) {
            Ok(b) => {
                p.used_ai = b.used_ai;
                let manual = b.workflow.trigger().map(|t| matches!(t.kind, NodeKind::Manual)).unwrap_or(true);
                let lists = b.workflow.nodes.iter().any(|n| matches!(n.kind, NodeKind::ListFolder { .. }));
                if !automation && manual && !has_files && !lists {
                    p.notes.push("Hãy chọn hoặc kéo-thả tệp cần xử lý trước khi bấm Thực hiện".into());
                }
                p.actions
                    .push(if automation && (!manual || has(&ft, &["tạo workflow", "tạo quy trình"])) {
                        Action::Create(b)
                    } else {
                        Action::Process(b)
                    });
                return Ok(p);
            }
            Err(e) if ai.is_none() => {
                p.actions.push(Action::Answer(format!("{e:#}")));
                return Ok(p);
            }
            Err(_) => {}
        }
    }
    // 4. AI phân loại ý định / trả lời câu hỏi
    if let Some(ai) = ai {
        p.used_ai = true;
        let names: Vec<String> = saved.iter().map(|w| w.name.clone()).collect();
        let sys = format!(
            "Bạn là trợ lý của phần mềm FU Native AI (định dạng văn bản NĐ30, công cụ PDF, tự động hóa). \
Các workflow đã lưu: {:?}.\nChọn MỘT hành động, trả về JSON:\n\
{{\"action\":\"run_workflow\",\"name\":\"<tên>\"}} | {{\"action\":\"set_enabled\",\"name\":\"<tên>\",\"enabled\":true}} | \
{{\"action\":\"process\"}} (xử lý tệp ngay) | {{\"action\":\"create_workflow\"}} (tự động hóa lâu dài) | \
{{\"action\":\"open_tab\",\"tab\":\"word|pdf|ai|flow|settings\"}} | {{\"action\":\"answer\",\"text\":\"<trả lời ngắn tiếng Việt>\"}}",
            names
        );
        if let Ok(v) = ai.chat_json(&[ChatMessage::system(sys), ChatMessage::user(text.to_string())]) {
            let name = v["name"].as_str().unwrap_or("");
            let w = saved.iter().find(|w| fold(&w.name) == fold(name)).or_else(|| find_wf(saved, name));
            match v["action"].as_str().unwrap_or("") {
                "run_workflow" if w.is_some() => {
                    let w = w.unwrap();
                    p.actions.push(Action::RunWorkflow {
                        id: w.id.clone(),
                        name: w.name.clone(),
                    })
                }
                "set_enabled" if w.is_some() => {
                    let w = w.unwrap();
                    p.actions.push(Action::SetEnabled {
                        id: w.id.clone(),
                        name: w.name.clone(),
                        enabled: v["enabled"].as_bool().unwrap_or(true),
                    })
                }
                a @ ("process" | "create_workflow") => {
                    let b = ai_build::build(Some(ai), text)?;
                    p.actions.push(if a == "process" { Action::Process(b) } else { Action::Create(b) });
                }
                "open_tab" => {
                    let t = match v["tab"].as_str().unwrap_or("") {
                        "word" => AppTab::Word,
                        "pdf" => AppTab::Pdf,
                        "flow" => AppTab::Flow,
                        "settings" => AppTab::Settings,
                        _ => AppTab::Ai,
                    };
                    p.actions.push(Action::OpenTab(t));
                }
                _ => {
                    let a = v["text"].as_str().map(String::from).filter(|s| !s.trim().is_empty());
                    let a = match a {
                        Some(a) => a,
                        None => crate::ai::tasks::ask(ai, text)?,
                    };
                    p.actions.push(Action::Answer(a));
                }
            }
            return Ok(p);
        }
        p.actions.push(Action::Answer(crate::ai::tasks::ask(ai, text)?));
        return Ok(p);
    }
    p.actions.push(Action::Answer(
        "Chưa hiểu lệnh. Thử: \"gộp các file đã chọn rồi đánh số trang\", \"chạy workflow Số hóa văn bản đến\", \"mỗi khi có file mới trong thư mục Scan thì OCR rồi lưu vào thư mục Văn bản đến\". Bật AI để hỏi đáp tự do."
            .into(),
    ));
    Ok(p)
}

/// Workflow chạy-một-lần cho hành động Process: kích hoạt "chạy bằng tay" với các tệp đã chọn.
pub fn one_off(b: &BuildResult) -> Workflow {
    let mut wf = b.workflow.clone();
    if let Some(t) = wf.nodes.iter_mut().find(|n| n.kind.is_trigger()) {
        t.kind = NodeKind::Manual;
    }
    wf.id = format!("adhoc-{}", new_id());
    wf.name = format!("Trợ lý: {}", wf.name);
    wf
}

pub fn files_hint(files: &[PathBuf]) -> String {
    match files.len() {
        0 => String::new(),
        1 => files[0].file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        n => format!("{n} tệp"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_without_ai() {
        let saved = vec![presets::so_hoa_vb_den(), presets::gop_ho_so()];
        let p = plan(None, "chạy workflow số hóa văn bản đến", &saved, false).unwrap();
        assert!(matches!(&p.actions[0], Action::RunWorkflow { name, .. } if name == "Số hóa văn bản đến"));
        let p = plan(None, "tắt gộp hồ sơ cuối ngày", &saved, false).unwrap();
        assert!(matches!(&p.actions[0], Action::SetEnabled { enabled: false, .. }));
        let p = plan(None, "gộp các file này rồi đánh số trang và đặt mật khẩu 1234", &saved, true).unwrap();
        match &p.actions[0] {
            Action::Process(b) => {
                let wf = one_off(b);
                assert!(wf
                    .nodes
                    .iter()
                    .any(|n| matches!(&n.kind, NodeKind::Encrypt { password } if password == "1234")));
                assert!(p.actions[0].risks().iter().any(|r| r.contains("mật khẩu")));
            }
            a => panic!("{a:?}"),
        }
        let p = plan(
            None,
            "mỗi khi có file mới trong thư mục Scan thì OCR rồi lưu vào thư mục Đến",
            &saved,
            false,
        )
        .unwrap();
        assert!(matches!(&p.actions[0], Action::Create(_)));
        assert!(p.actions[0].risks().iter().any(|r| r.contains("tự chạy")));
        let p = plan(None, "mở công cụ pdf", &saved, false).unwrap();
        assert!(matches!(p.actions[0], Action::OpenTab(AppTab::Pdf)));
    }
}
