//! Kết nối model AI chạy local: Ollama (mặc định) hoặc máy chủ tương thích OpenAI
//! (llama.cpp `llama-server`, LM Studio, Jan, vLLM…). Không gửi dữ liệu ra Internet.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    /// Chạy ngay trong ứng dụng (llama.cpp nhúng, tệp .gguf)
    Embedded,
    Ollama,
    OpenAiCompatible,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    pub enabled: bool,
    pub provider: Provider,
    /// VD: http://127.0.0.1:11434 (Ollama) hoặc http://127.0.0.1:8080 (llama-server)
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub temperature: f32,
    pub timeout_secs: u64,
    pub num_ctx: u32,
}

impl Default for AiConfig {
    fn default() -> Self {
        AiConfig {
            enabled: true,
            provider: if super::embedded::available() {
                Provider::Embedded
            } else {
                Provider::Ollama
            },
            base_url: "http://127.0.0.1:11434".into(),
            model: if super::embedded::available() {
                "qwen2.5-3b-instruct-q4_k_m.gguf".into()
            } else {
                "qwen2.5:3b".into()
            },
            api_key: String::new(),
            temperature: 0.1,
            timeout_secs: 180,
            num_ctx: 8192,
        }
    }
}

/// Các model nhỏ gợi ý (chạy tốt trên máy 8–16 GB RAM).
pub const SUGGESTED_MODELS: &[(&str, &str)] = &[
    ("qwen2.5:3b", "Qwen 2.5 3B — tiếng Việt tốt, nhanh (~2 GB). Khuyên dùng"),
    ("qwen2.5:7b", "Qwen 2.5 7B — chính xác hơn (~4.7 GB)"),
    ("qwen3:4b", "Qwen 3 4B — mới, có chế độ suy luận (~2.6 GB)"),
    ("gemma3:4b", "Gemma 3 4B của Google (~3.3 GB)"),
    ("gemma3:1b", "Gemma 3 1B — rất nhẹ, máy yếu (~0.8 GB)"),
    ("deepseek-r1:1.5b", "DeepSeek R1 1.5B — suy luận, nhẹ (~1.1 GB)"),
    ("deepseek-r1:7b", "DeepSeek R1 7B (~4.7 GB)"),
    ("llama3.2:3b", "Llama 3.2 3B (~2 GB)"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn system(s: impl Into<String>) -> Self {
        ChatMessage {
            role: "system".into(),
            content: s.into(),
        }
    }
    pub fn user(s: impl Into<String>) -> Self {
        ChatMessage {
            role: "user".into(),
            content: s.into(),
        }
    }
}

#[derive(Clone)]
pub struct AiClient {
    pub cfg: AiConfig,
    agent: ureq::Agent,
}

impl AiClient {
    pub fn new(cfg: AiConfig) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout_read(Duration::from_secs(cfg.timeout_secs.max(10)))
            .build();
        AiClient { cfg, agent }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.cfg.base_url.trim_end_matches('/'), path)
    }

    fn post(&self, path: &str, body: &Value) -> Result<ureq::Response> {
        let mut req = self.agent.post(&self.url(path)).set("Content-Type", "application/json");
        if !self.cfg.api_key.is_empty() {
            req = req.set("Authorization", &format!("Bearer {}", self.cfg.api_key));
        }
        req.send_json(body.clone()).map_err(|e| match e {
            ureq::Error::Status(code, r) => {
                let txt = r.into_string().unwrap_or_default();
                anyhow!("Máy chủ AI trả lỗi {code}: {txt}")
            }
            ureq::Error::Transport(t) => anyhow!(
                "Không kết nối được máy chủ AI tại {} ({t}). Hãy chắc chắn Ollama/llama-server đang chạy.",
                self.cfg.base_url
            ),
        })
    }

    /// Kiểm tra kết nối; trả về danh sách model có sẵn.
    pub fn list_models(&self) -> Result<Vec<String>> {
        let path = match self.cfg.provider {
            Provider::Embedded => {
                if !super::embedded::available() {
                    bail!("Bản build không có AI nhúng");
                }
                return Ok(super::embedded::local_models());
            }
            Provider::Ollama => "/api/tags",
            Provider::OpenAiCompatible => "/v1/models",
        };
        let mut req = self.agent.get(&self.url(path));
        if !self.cfg.api_key.is_empty() {
            req = req.set("Authorization", &format!("Bearer {}", self.cfg.api_key));
        }
        let v: Value = req
            .call()
            .map_err(|e| anyhow!("Không kết nối được {}: {e}", self.cfg.base_url))?
            .into_json()?;
        let list = match self.cfg.provider {
            Provider::Ollama => v["models"]
                .as_array()
                .map(|a| a.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect())
                .unwrap_or_default(),
            Provider::OpenAiCompatible => v["data"]
                .as_array()
                .map(|a| a.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect())
                .unwrap_or_default(),
            Provider::Embedded => vec![],
        };
        Ok(list)
    }

    /// Tải model qua Ollama (`/api/pull`), báo tiến độ (0..1) qua callback.
    pub fn pull_model(&self, name: &str, mut progress: impl FnMut(f32, &str)) -> Result<()> {
        if self.cfg.provider == Provider::Embedded {
            super::embedded::download(name, progress)?;
            return Ok(());
        }
        if self.cfg.provider != Provider::Ollama {
            bail!("Chỉ Ollama hỗ trợ tải model tự động. Với llama-server hãy tải tệp .gguf thủ công.");
        }
        let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(5)).build();
        let resp = agent
            .post(&self.url("/api/pull"))
            .send_json(json!({"name": name, "stream": true}))
            .map_err(|e| anyhow!("Không tải được model: {e}"))?;
        let reader = BufReader::new(resp.into_reader());
        for line in reader.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
            if let Some(err) = v["error"].as_str() {
                bail!("Ollama: {err}");
            }
            let status = v["status"].as_str().unwrap_or("");
            let frac = match (v["completed"].as_f64(), v["total"].as_f64()) {
                (Some(c), Some(t)) if t > 0.0 => (c / t) as f32,
                _ => -1.0,
            };
            progress(frac, status);
            if status == "success" {
                break;
            }
        }
        Ok(())
    }

    /// Gửi hội thoại, nhận văn bản trả lời (đã bỏ phần <think>…</think> của model suy luận).
    pub fn chat(&self, messages: &[ChatMessage], json_mode: bool) -> Result<String> {
        if !self.cfg.enabled {
            bail!("Trợ lý AI đang tắt trong Cài đặt.");
        }
        let text = match self.cfg.provider {
            Provider::Embedded => super::embedded::generate(&self.cfg.model, messages, json_mode, self.cfg.temperature, self.cfg.num_ctx)?,
            Provider::Ollama => {
                let mut body = json!({
                    "model": self.cfg.model,
                    "messages": messages,
                    "stream": false,
                    "options": {"temperature": self.cfg.temperature, "num_ctx": self.cfg.num_ctx},
                });
                if json_mode {
                    body["format"] = json!("json");
                }
                let v: Value = self.post("/api/chat", &body)?.into_json().context("Phản hồi Ollama không hợp lệ")?;
                v["message"]["content"].as_str().unwrap_or_default().to_string()
            }
            Provider::OpenAiCompatible => {
                let mut body = json!({
                    "model": self.cfg.model,
                    "messages": messages,
                    "temperature": self.cfg.temperature,
                    "stream": false,
                });
                if json_mode {
                    body["response_format"] = json!({"type": "json_object"});
                }
                let res = self.post("/v1/chat/completions", &body);
                let res = match res {
                    Err(e) if json_mode && e.to_string().contains("response_format") => {
                        body.as_object_mut().unwrap().remove("response_format");
                        self.post("/v1/chat/completions", &body)
                    }
                    r => r,
                }?;
                let v: Value = res.into_json().context("Phản hồi máy chủ AI không hợp lệ")?;
                v["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_string()
            }
        };
        Ok(strip_think(&text))
    }

    /// Gửi ảnh kèm câu hỏi (model có thị giác: qwen2.5vl, gemma3, minicpm-v, llava…).
    pub fn chat_image(&self, prompt: &str, png: &[u8]) -> Result<String> {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(png);
        let text = match self.cfg.provider {
            Provider::Ollama => {
                let body = json!({
                    "model": self.cfg.model,
                    "messages": [{"role": "user", "content": prompt, "images": [b64]}],
                    "stream": false,
                    "options": {"temperature": 0.0, "num_ctx": self.cfg.num_ctx.max(8192)},
                });
                let v: Value = self.post("/api/chat", &body)?.into_json()?;
                v["message"]["content"].as_str().unwrap_or_default().to_string()
            }
            Provider::OpenAiCompatible => {
                let body = json!({
                    "model": self.cfg.model,
                    "messages": [{"role": "user", "content": [
                        {"type": "text", "text": prompt},
                        {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{b64}")}}
                    ]}],
                    "temperature": 0.0,
                });
                let v: Value = self.post("/v1/chat/completions", &body)?.into_json()?;
                v["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_string()
            }
            Provider::Embedded => bail!("Model nhúng chưa hỗ trợ đọc ảnh — hãy dùng Ollama với model có thị giác (qwen2.5vl, gemma3)"),
        };
        Ok(strip_think(&text))
    }

    /// Hỏi và nhận JSON (tự trích khối JSON nếu model trả kèm chữ).
    pub fn chat_json(&self, messages: &[ChatMessage]) -> Result<Value> {
        let txt = self.chat(messages, true)?;
        extract_json(&txt).ok_or_else(|| anyhow!("Model không trả về JSON hợp lệ:\n{txt}"))
    }
}

pub fn strip_think(s: &str) -> String {
    let mut out = s.to_string();
    while let (Some(a), Some(b)) = (out.find("<think>"), out.find("</think>")) {
        if b < a {
            break;
        }
        out.replace_range(a..b + "</think>".len(), "");
    }
    out.trim().to_string()
}

pub fn extract_json(s: &str) -> Option<Value> {
    let s = strip_think(s);
    if let Ok(v) = serde_json::from_str::<Value>(&s) {
        return Some(v);
    }
    // bỏ rào ```json
    let cleaned = s.replace("```json", "").replace("```", "");
    if let Ok(v) = serde_json::from_str::<Value>(cleaned.trim()) {
        return Some(v);
    }
    let start = cleaned.find(['{', '['])?;
    let open = cleaned.as_bytes()[start];
    let close = if open == b'{' { '}' } else { ']' };
    let end = cleaned.rfind(close)?;
    serde_json::from_str(&cleaned[start..=end]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn json_extract() {
        let v = extract_json("<think>hmm {x}</think>Đây: ```json\n{\"a\": 1}\n```").unwrap();
        assert_eq!(v["a"], 1);
    }
}
