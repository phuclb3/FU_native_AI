//! AI chạy NHÚNG ngay trong ứng dụng bằng llama.cpp: nạp tệp model .gguf, không cần cài Ollama.

use super::client::ChatMessage;
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};

/// Model GGUF gợi ý: (tên hiển thị, tên tệp, URL tải, dung lượng)
pub const GGUF_MODELS: &[(&str, &str, &str, &str)] = &[
    (
        "Qwen 2.5 3B Instruct (khuyên dùng, tiếng Việt tốt)",
        "qwen2.5-3b-instruct-q4_k_m.gguf",
        "https://huggingface.co/Qwen/Qwen2.5-3B-Instruct-GGUF/resolve/main/qwen2.5-3b-instruct-q4_k_m.gguf",
        "2.1 GB",
    ),
    (
        "Qwen 2.5 1.5B Instruct (máy yếu)",
        "qwen2.5-1.5b-instruct-q4_k_m.gguf",
        "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/main/qwen2.5-1.5b-instruct-q4_k_m.gguf",
        "1.1 GB",
    ),
    (
        "Gemma 3 4B Instruct (Google)",
        "gemma-3-4b-it-Q4_K_M.gguf",
        "https://huggingface.co/ggml-org/gemma-3-4b-it-GGUF/resolve/main/gemma-3-4b-it-Q4_K_M.gguf",
        "2.5 GB",
    ),
    (
        "Gemma 3 1B Instruct (rất nhẹ)",
        "gemma-3-1b-it-Q4_K_M.gguf",
        "https://huggingface.co/ggml-org/gemma-3-1b-it-GGUF/resolve/main/gemma-3-1b-it-Q4_K_M.gguf",
        "0.8 GB",
    ),
    (
        "DeepSeek R1 Distill Qwen 1.5B (suy luận)",
        "DeepSeek-R1-Distill-Qwen-1.5B-Q4_K_M.gguf",
        "https://huggingface.co/bartowski/DeepSeek-R1-Distill-Qwen-1.5B-GGUF/resolve/main/DeepSeek-R1-Distill-Qwen-1.5B-Q4_K_M.gguf",
        "1.1 GB",
    ),
    (
        "Qwen 3 4B",
        "Qwen3-4B-Q4_K_M.gguf",
        "https://huggingface.co/Qwen/Qwen3-4B-GGUF/resolve/main/Qwen3-4B-Q4_K_M.gguf",
        "2.5 GB",
    ),
];

pub fn models_dir() -> PathBuf {
    let d = crate::config_dir().join("models");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Các tệp .gguf đã có trong thư mục model.
pub fn local_models() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(models_dir())
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.file_name().to_str().map(String::from))
                .filter(|n| n.to_lowercase().ends_with(".gguf") && !n.starts_with("mmproj"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Đường dẫn đầy đủ của model (tên tệp trong thư mục model hoặc đường dẫn tuyệt đối).
pub fn resolve(model: &str) -> PathBuf {
    let p = PathBuf::from(model);
    if p.is_absolute() {
        p
    } else {
        models_dir().join(model)
    }
}

/// Tải tệp GGUF (theo tên trong danh sách gợi ý hoặc URL đầy đủ), báo tiến độ.
pub fn download(name_or_url: &str, mut progress: impl FnMut(f32, &str)) -> Result<PathBuf> {
    let (file, url) = match GGUF_MODELS.iter().find(|m| m.1 == name_or_url || m.0 == name_or_url) {
        Some(m) => (m.1.to_string(), m.2.to_string()),
        None if name_or_url.starts_with("http") => (
            name_or_url
                .rsplit('/')
                .next()
                .unwrap_or("model.gguf")
                .split('?')
                .next()
                .unwrap_or("model.gguf")
                .to_string(),
            name_or_url.to_string(),
        ),
        None => bail!("Không biết model \"{name_or_url}\" — hãy nhập URL tệp .gguf"),
    };
    let dest = models_dir().join(&file);
    let tmp = dest.with_extension("gguf.part");
    let resp = ureq::get(&url).call().map_err(|e| anyhow!("Không tải được {url}: {e}"))?;
    let total: f64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let mut r = resp.into_reader();
    let mut f = std::fs::File::create(&tmp)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0f64;
    let mut last = 0f64;
    loop {
        let n = std::io::Read::read(&mut r, &mut buf)?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut f, &buf[..n])?;
        done += n as f64;
        if done - last > 4.0 * 1048576.0 {
            last = done;
            progress(
                if total > 0.0 { (done / total) as f32 } else { -1.0 },
                &format!("{:.0} MB", done / 1048576.0),
            );
        }
    }
    drop(f);
    std::fs::rename(&tmp, &dest)?;
    progress(1.0, "success");
    Ok(dest)
}

const JSON_GBNF: &str = r#"
root   ::= object
value  ::= object | array | string | number | ("true" | "false" | "null") ws
object ::= "{" ws ( string ":" ws value ("," ws string ":" ws value)* )? "}" ws
array  ::= "[" ws ( value ("," ws value)* )? "]" ws
string ::= "\"" ( [^"\\\x7F\x00-\x1F] | "\\" (["\\/bfnrt] | "u" [0-9a-fA-F] [0-9a-fA-F] [0-9a-fA-F] [0-9a-fA-F]) )* "\"" ws
number ::= ("-"? ([0-9] | [1-9] [0-9]*)) ("." [0-9]+)? ([eE] [-+]? [0-9]+)? ws
ws ::= ([ \t\n] ws)?
"#;

/// Định dạng hội thoại kiểu ChatML (dự phòng khi model không có chat template).
fn chatml(messages: &[ChatMessage]) -> String {
    let mut s = String::new();
    for m in messages {
        s.push_str(&format!("<|im_start|>{}\n{}<|im_end|>\n", m.role, m.content));
    }
    s.push_str("<|im_start|>assistant\n");
    s
}

#[cfg(feature = "llama")]
mod imp {
    use super::*;
    use llama_cpp_2::context::params::LlamaContextParams;
    use llama_cpp_2::llama_backend::LlamaBackend;
    use llama_cpp_2::llama_batch::LlamaBatch;
    use llama_cpp_2::model::params::LlamaModelParams;
    use llama_cpp_2::model::{LlamaChatMessage, LlamaModel};
    use llama_cpp_2::sampling::LlamaSampler;
    use std::num::NonZeroU32;
    use std::sync::{Arc, Mutex, OnceLock};

    static BACKEND: OnceLock<std::result::Result<LlamaBackend, String>> = OnceLock::new();
    static MODEL: Mutex<Option<(PathBuf, Arc<LlamaModel>)>> = Mutex::new(None);

    fn backend() -> Result<&'static LlamaBackend> {
        BACKEND
            .get_or_init(|| {
                LlamaBackend::init()
                    .map(|mut b| {
                        b.void_logs();
                        b
                    })
                    .map_err(|e| e.to_string())
            })
            .as_ref()
            .map_err(|e| anyhow!("Không khởi tạo được llama.cpp: {e}"))
    }

    fn model(path: &Path) -> Result<Arc<LlamaModel>> {
        let mut g = MODEL.lock().unwrap();
        if let Some((p, m)) = g.as_ref() {
            if p == path {
                return Ok(m.clone());
            }
        }
        if !path.exists() {
            bail!("Không tìm thấy tệp model {} — hãy tải model ở thẻ Trợ lý AI", path.display());
        }
        let params = LlamaModelParams::default().with_n_gpu_layers(999);
        let m = Arc::new(LlamaModel::load_from_file(backend()?, path, &params).map_err(|e| anyhow!("Không nạp được model: {e}"))?);
        *g = Some((path.to_path_buf(), m.clone()));
        Ok(m)
    }

    pub fn generate(path: &Path, messages: &[ChatMessage], json: bool, temperature: f32, n_ctx: u32, max_tokens: usize) -> Result<String> {
        let be = backend()?;
        let model = model(path)?;
        let prompt = match model.chat_template(None) {
            Ok(t) => {
                let msgs: Vec<LlamaChatMessage> = messages
                    .iter()
                    .filter_map(|m| LlamaChatMessage::new(m.role.clone(), m.content.clone()).ok())
                    .collect();
                model.apply_chat_template(&t, &msgs, true).unwrap_or_else(|_| chatml(messages))
            }
            Err(_) => chatml(messages),
        };
        let vocab = model.vocab();
        let tokens = vocab.tokenize(prompt.as_bytes(), false, true);
        if tokens.is_empty() {
            bail!("Prompt rỗng");
        }
        let ctx_size = ((tokens.len() + max_tokens + 64) as u32)
            .max(2048)
            .min(n_ctx.max(2048).max(tokens.len() as u32 + 256));
        let threads = std::thread::available_parallelism().map(|n| n.get() as i32).unwrap_or(4).min(8);
        let cparams = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(ctx_size))
            .with_n_batch(512)
            .with_n_threads(threads)
            .with_n_threads_batch(threads);
        let mut ctx = model
            .new_context(be, cparams)
            .map_err(|e| anyhow!("Không tạo được ngữ cảnh: {e}"))?;
        let mut batch = LlamaBatch::new(512, 1);
        let last = tokens.len() - 1;
        for (chunk_i, chunk) in tokens.chunks(512).enumerate() {
            batch.clear();
            for (k, t) in chunk.iter().enumerate() {
                let pos = chunk_i * 512 + k;
                batch.add(*t, pos as i32, &[0], pos == last).map_err(|e| anyhow!("{e}"))?;
            }
            ctx.decode(&mut batch).map_err(|e| anyhow!("Lỗi suy luận: {e}"))?;
        }
        let mut samplers = vec![];
        if json {
            if let Ok(g) = LlamaSampler::grammar(&model, JSON_GBNF, "root") {
                samplers.push(g);
            }
        }
        if temperature <= 0.05 {
            samplers.push(LlamaSampler::greedy());
        } else {
            samplers.push(LlamaSampler::top_k(40));
            samplers.push(LlamaSampler::top_p(0.95, 1));
            samplers.push(LlamaSampler::temp(temperature));
            samplers.push(LlamaSampler::dist(1234));
        }
        let mut sampler = LlamaSampler::chain_simple(samplers);
        let mut out: Vec<u8> = vec![];
        let mut n_cur = tokens.len() as i32;
        for _ in 0..max_tokens {
            let tok = sampler.sample(&ctx, batch.n_tokens() - 1);
            if vocab.is_eog(tok) {
                break;
            }
            out.extend(vocab.token_to_piece(tok, false, None));
            batch.clear();
            batch.add(tok, n_cur, &[0], true).map_err(|e| anyhow!("{e}"))?;
            n_cur += 1;
            if n_cur as u32 >= ctx_size {
                break;
            }
            ctx.decode(&mut batch).map_err(|e| anyhow!("Lỗi suy luận: {e}"))?;
        }
        Ok(String::from_utf8_lossy(&out).to_string())
    }
}

/// Sinh câu trả lời bằng model nhúng.
pub fn generate(model: &str, messages: &[ChatMessage], json: bool, temperature: f32, n_ctx: u32) -> Result<String> {
    #[cfg(feature = "llama")]
    {
        imp::generate(&resolve(model), messages, json, temperature, n_ctx, 1024)
    }
    #[cfg(not(feature = "llama"))]
    {
        let _ = (model, messages, json, temperature, n_ctx);
        bail!("Bản build này không có AI nhúng (thiếu tính năng `llama`)")
    }
}

pub fn available() -> bool {
    cfg!(feature = "llama")
}
