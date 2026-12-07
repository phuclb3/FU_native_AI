//! fuai-cli — dùng từ dòng lệnh / script hàng loạt.

use anyhow::Result;
use clap::{Parser, Subcommand};
use fuai_core::ai::{tasks, AiClient, AiConfig, Provider};
use fuai_core::docx::DocxPackage;
use fuai_core::nd30::{self, FormatSpec};
use fuai_core::pdf;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    name = "fuai-cli",
    version,
    about = "Định dạng văn bản theo NĐ30/2020/NĐ-CP, công cụ PDF, trợ lý AI local"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(clap::Args, Clone)]
struct AiArgs {
    /// Dùng AI local hỗ trợ (Ollama/llama-server)
    #[arg(long)]
    ai: bool,
    #[arg(long, default_value = "http://127.0.0.1:11434")]
    ai_url: String,
    #[arg(long, default_value = "qwen2.5:3b")]
    model: String,
    /// Máy chủ tương thích OpenAI (llama-server, LM Studio) thay vì Ollama
    #[arg(long)]
    openai: bool,
    /// Chạy model .gguf nhúng (không cần Ollama); --model là tên tệp trong thư mục model hoặc đường dẫn
    #[arg(long)]
    embedded: bool,
}

impl AiArgs {
    fn provider(&self) -> Provider {
        if self.embedded {
            Provider::Embedded
        } else if self.openai {
            Provider::OpenAiCompatible
        } else {
            Provider::Ollama
        }
    }
}

impl AiArgs {
    fn client(&self) -> Option<AiClient> {
        if !self.ai {
            return None;
        }
        Some(AiClient::new(AiConfig {
            provider: self.provider(),
            base_url: self.ai_url.clone(),
            model: self.model.clone(),
            ..Default::default()
        }))
    }
}

#[derive(Subcommand)]
enum Cmd {
    /// Định dạng tệp Word theo NĐ30
    Format {
        input: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Tệp thông số JSON (xuất mẫu bằng lệnh `spec`)
        #[arg(long)]
        spec: Option<PathBuf>,
        /// Yêu cầu định dạng bằng lời, VD: "cỡ chữ 13; lề trái 35mm"
        #[arg(short, long)]
        prompt: Option<String>,
        /// Dùng AI rà soát nhận diện cấu trúc
        #[arg(long)]
        ai_roles: bool,
        /// Xuất thêm PDF
        #[arg(long)]
        pdf: bool,
        #[command(flatten)]
        ai: AiArgs,
    },
    /// Xem các thành phần thể thức nhận diện được
    Analyze { input: PathBuf },
    /// Kiểm tra lỗi thể thức
    Check { input: PathBuf },
    /// Soát chính tả bằng AI
    Proofread {
        input: PathBuf,
        #[command(flatten)]
        ai: AiArgs,
    },
    /// In thông số NĐ30 mặc định (JSON)
    Spec,
    /// Word → PDF
    ToPdf {
        input: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Quản lý AI local
    Ai {
        #[command(subcommand)]
        cmd: AiCmd,
        #[command(flatten)]
        ai: AiArgs,
    },
    /// Nhận dạng chữ (OCR): PDF scan / ảnh → PDF tìm kiếm được (.pdf) hoặc Word (.docx) hoặc .txt
    Ocr {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value = "vie+eng")]
        lang: String,
        #[arg(long, default_value = "all")]
        pages: String,
        #[arg(long, default_value_t = 300.0)]
        dpi: f32,
        /// Dùng model AI có thị giác (Ollama: qwen2.5vl, gemma3) thay cho Tesseract
        #[arg(long)]
        vision: bool,
        #[arg(long)]
        force: bool,
        #[command(flatten)]
        ai: AiArgs,
    },
    /// Xuất trang PDF thành ảnh
    ToImages {
        input: PathBuf,
        #[arg(short, long)]
        output_dir: PathBuf,
        #[arg(long, default_value = "all")]
        pages: String,
        #[arg(long, default_value_t = 150.0)]
        dpi: f32,
        #[arg(long)]
        jpg: bool,
    },
    /// Kiểm tra / cài bản cập nhật
    Update {
        /// URL tệp latest.json (mặc định: kho phát hành gắn lúc build)
        #[arg(long)]
        url: Option<String>,
        /// Tải và cài luôn nếu có bản mới
        #[arg(long)]
        install: bool,
    },
    /// Công cụ PDF
    Pdf {
        #[command(subcommand)]
        cmd: PdfCmd,
    },
    /// Tự động hóa (workflow)
    Workflow {
        #[command(subcommand)]
        cmd: WfCmd,
    },
}

#[derive(Subcommand)]
enum WfCmd {
    /// Liệt kê workflow đã lưu và các mẫu
    List,
    /// Lưu một mẫu thành workflow (số thứ tự trong `list`)
    FromPreset { index: usize },
    /// Chạy workflow (id, tên hoặc tệp .json) với các tệp đầu vào
    Run {
        workflow: String,
        files: Vec<PathBuf>,
        #[command(flatten)]
        ai: AiArgs,
    },
    /// Kiểm tra workflow
    Validate { workflow: String },
    /// Dựng workflow từ mô tả tiếng Việt (AI hoặc bộ luật)
    Build {
        prompt: String,
        /// Lưu lại sau khi dựng
        #[arg(long)]
        save: bool,
        #[command(flatten)]
        ai: AiArgs,
    },
    /// Chạy nền: theo dõi thư mục và hẹn giờ cho các workflow đang bật
    Serve {
        #[command(flatten)]
        ai: AiArgs,
    },
}

fn find_workflow(key: &str) -> Result<fuai_core::workflow::Workflow> {
    use fuai_core::workflow::Workflow;
    let p = Path::new(key);
    if p.extension().map(|e| e == "json").unwrap_or(false) && p.exists() {
        return Ok(serde_json::from_str(&std::fs::read_to_string(p)?)?);
    }
    Workflow::load_all()
        .into_iter()
        .find(|w| w.id == key || w.name.eq_ignore_ascii_case(key))
        .ok_or_else(|| anyhow::anyhow!("Không thấy workflow \"{key}\""))
}

#[derive(Subcommand)]
enum AiCmd {
    /// Liệt kê model
    Models,
    /// Tải model (Ollama), VD: qwen2.5:3b, gemma3:4b, deepseek-r1:1.5b
    Pull { name: String },
    /// Hỏi đáp
    Ask { question: String },
}

#[derive(Subcommand)]
enum PdfCmd {
    Info {
        input: PathBuf,
        #[arg(long)]
        password: Option<String>,
    },
    /// Gộp: tệp có thể kèm trang sau dấu '@', VD a.pdf b.pdf@1-3
    Merge {
        inputs: Vec<String>,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Tách: --each | --every N | --parts N | --ranges "1-3,4-last"
    Split {
        input: PathBuf,
        #[arg(short, long)]
        output_dir: PathBuf,
        #[arg(long)]
        each: bool,
        #[arg(long)]
        every: Option<u32>,
        #[arg(long)]
        parts: Option<u32>,
        #[arg(long, value_delimiter = ',')]
        ranges: Vec<String>,
    },
    Extract {
        input: PathBuf,
        pages: String,
        #[arg(short, long)]
        output: PathBuf,
    },
    Delete {
        input: PathBuf,
        pages: String,
        #[arg(short, long)]
        output: PathBuf,
    },
    Rotate {
        input: PathBuf,
        #[arg(long, default_value = "all")]
        pages: String,
        #[arg(long, default_value_t = 90)]
        angle: i64,
        #[arg(short, long)]
        output: PathBuf,
    },
    Reorder {
        input: PathBuf,
        order: String,
        #[arg(short, long)]
        output: PathBuf,
    },
    Watermark {
        input: PathBuf,
        text: String,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value_t = 60.0)]
        size: f32,
        #[arg(long, default_value_t = 0.25)]
        opacity: f32,
        #[arg(long, default_value_t = 45.0)]
        angle: f32,
    },
    Number {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value = "{n}")]
        format: String,
        #[arg(long)]
        bottom: bool,
        #[arg(long)]
        include_first: bool,
    },
    Sign {
        input: PathBuf,
        image: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value = "last")]
        pages: String,
        #[arg(long, default_value_t = 40.0)]
        width_mm: f32,
    },
    Images {
        images: Vec<PathBuf>,
        #[arg(short, long)]
        output: PathBuf,
    },
    Compress {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    Meta {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        author: Option<String>,
        #[arg(long)]
        subject: Option<String>,
    },
    Encrypt {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value = "")]
        user: String,
        #[arg(long, default_value = "")]
        owner: String,
        #[arg(long)]
        no_print: bool,
        #[arg(long)]
        no_copy: bool,
    },
    Decrypt {
        input: PathBuf,
        password: String,
        #[arg(short, long)]
        output: PathBuf,
    },
    Text {
        input: PathBuf,
        #[arg(long, default_value = "all")]
        pages: String,
    },
    /// Liệt kê các dòng chữ của trang (để sửa)
    Lines { input: PathBuf, page: u32 },
    /// Sửa nội dung một dòng: pdf edit in.pdf 1 5 "Nội dung mới"
    Edit {
        input: PathBuf,
        page: u32,
        line: usize,
        text: String,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Tìm & thay chữ trong toàn bộ PDF
    Replace {
        input: PathBuf,
        find: String,
        replace: String,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        ignore_case: bool,
    },
    /// Tìm chữ
    Find { input: PathBuf, query: String },
    /// Thêm chữ mới: vị trí mm từ góc trên-trái
    AddText {
        input: PathBuf,
        page: u32,
        x_mm: f32,
        y_mm: f32,
        text: String,
        #[arg(long, default_value_t = 13.0)]
        size: f32,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Ký số PDF bằng tệp .pfx/.p12 hoặc chứng thư trong máy (USB token)
    DigitalSign {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        /// Tệp .pfx/.p12
        #[arg(long)]
        pfx: Option<PathBuf>,
        #[arg(long, default_value = "")]
        password: String,
        /// Thumbprint chứng thư trong kho Windows (xem lệnh `pdf certs`)
        #[arg(long)]
        thumbprint: Option<String>,
        /// Tên chứng thư trong Keychain macOS
        #[arg(long)]
        keychain: Option<String>,
        #[arg(long, default_value = "Phê duyệt văn bản")]
        reason: String,
        #[arg(long, default_value = "Việt Nam")]
        location: String,
        /// Trang (0 = trang cuối)
        #[arg(long, default_value_t = 0)]
        page: u32,
        /// Ô chữ ký "x,y,rộng,cao" (mm, từ góc trên-trái); bỏ trống = mặc định; "none" = ẩn
        #[arg(long)]
        rect: Option<String>,
        /// Ảnh chữ ký / con dấu hiện trong ô ký
        #[arg(long)]
        image: Option<PathBuf>,
        /// Máy chủ dấu thời gian RFC 3161
        #[arg(long)]
        tsa: Option<String>,
    },
    /// Kiểm tra chữ ký số trong PDF
    Verify { input: PathBuf },
    /// Liệt kê chứng thư số trong máy (Windows: gồm USB token)
    Certs,
    /// XÓA THẬT thông tin theo vùng: --area "trang,x,y,rộng,cao" (mm, từ góc trên-trái) và/hoặc --text "cụm từ"
    Redact {
        input: PathBuf,
        #[arg(long = "area")]
        areas: Vec<String>,
        #[arg(long = "text")]
        texts: Vec<String>,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        white: bool,
    },
}

fn main() -> Result<()> {
    #[cfg(unix)]
    unsafe {
        // cho phép `fuai-cli ... | head` mà không báo lỗi "Broken pipe"
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Format {
            input,
            output,
            spec,
            prompt,
            ai_roles,
            pdf: want_pdf,
            ai,
        } => {
            let mut sp = match spec {
                Some(p) => FormatSpec::load(&p)?,
                None => FormatSpec::default(),
            };
            let client = ai.client();
            if let Some(pr) = prompt {
                let r = tasks::prompt_to_patch(client.as_ref(), &sp, &pr)?;
                sp.apply_json_patch(&r.patch)?;
                println!("» Yêu cầu: {}{}", r.explanation, if r.used_ai { " (AI)" } else { "" });
            }
            let src = fuai_core::convert::ensure_docx(&input)?;
            let mut pkg = DocxPackage::open(&src)?;
            let roles = if ai_roles {
                let c = client.as_ref().ok_or_else(|| anyhow::anyhow!("--ai-roles cần --ai"))?;
                let (paras, roles) = nd30::analyze(&mut pkg)?;
                let texts: Vec<String> = paras.iter().map(|p| p.trimmed()).collect();
                Some(tasks::refine_roles(c, &texts, &roles)?)
            } else {
                None
            };
            let rep = nd30::format_document(&mut pkg, &sp, roles)?;
            let out = output.unwrap_or_else(|| input.with_file_name(format!("{}_ND30.docx", input.file_stem().unwrap().to_string_lossy())));
            pkg.save(&out)?;
            println!(
                "✔ Đã định dạng {} đoạn, {} đường kẻ, {} section → {}",
                rep.paragraphs.len(),
                rep.rules_inserted,
                rep.sections,
                out.display()
            );
            for n in rep.notes {
                println!("  • {n}");
            }
            let items: Vec<_> = rep.paragraphs.iter().map(|p| (p.index, p.text.clone(), p.role)).collect();
            for i in nd30::check(&items) {
                println!(
                    "  [{}] {}{}",
                    i.severity.label(),
                    i.paragraph.map(|p| format!("(đoạn {p}) ")).unwrap_or_default(),
                    i.message
                );
            }
            if want_pdf {
                let pdfp = out.with_extension("pdf");
                fuai_core::convert::docx_to_pdf(&out, &pdfp)?;
                println!("✔ PDF: {}", pdfp.display());
            }
        }
        Cmd::Analyze { input } => {
            let mut pkg = DocxPackage::open(&fuai_core::convert::ensure_docx(&input)?)?;
            let (paras, roles) = nd30::analyze(&mut pkg)?;
            for p in &paras {
                if p.trimmed().is_empty() {
                    continue;
                }
                let t: String = p.trimmed().chars().take(70).collect();
                println!(
                    "{:>4} {:<28} {}{}",
                    p.index,
                    roles[p.index].label(),
                    if p.table.is_some() { "▦ " } else { "" },
                    t
                );
            }
        }
        Cmd::Check { input } => {
            let mut pkg = DocxPackage::open(&fuai_core::convert::ensure_docx(&input)?)?;
            let (paras, roles) = nd30::analyze(&mut pkg)?;
            let items: Vec<_> = paras.iter().map(|p| (p.index, p.trimmed(), roles[p.index])).collect();
            let issues = nd30::check(&items);
            if issues.is_empty() {
                println!("✔ Không phát hiện lỗi thể thức.");
            }
            for i in issues {
                println!(
                    "[{}] {}{}",
                    i.severity.label(),
                    i.paragraph.map(|p| format!("(đoạn {p}) ")).unwrap_or_default(),
                    i.message
                );
            }
        }
        Cmd::Proofread { input, ai } => {
            let c = AiClient::new(AiConfig {
                provider: ai.provider(),
                base_url: ai.ai_url.clone(),
                model: ai.model.clone(),
                ..Default::default()
            });
            let mut pkg = DocxPackage::open(&fuai_core::convert::ensure_docx(&input)?)?;
            let (paras, _) = nd30::analyze(&mut pkg)?;
            let texts: Vec<String> = paras.iter().map(|p| p.trimmed()).collect();
            for c in tasks::proofread(&c, &texts, |f| eprint!("\r{:.0}%", f * 100.0))? {
                println!("(đoạn {}) \"{}\" → \"{}\" — {}", c.paragraph, c.original, c.suggestion, c.reason);
            }
        }
        Cmd::Spec => println!("{}", serde_json::to_string_pretty(&FormatSpec::default())?),
        Cmd::ToPdf { input, output } => {
            let out = output.unwrap_or_else(|| input.with_extension("pdf"));
            fuai_core::convert::docx_to_pdf(&input, &out)?;
            println!("✔ {}", out.display());
        }
        Cmd::Ai { cmd, ai } => {
            let c = AiClient::new(AiConfig {
                provider: ai.provider(),
                base_url: ai.ai_url.clone(),
                model: ai.model.clone(),
                ..Default::default()
            });
            match cmd {
                AiCmd::Models => {
                    for m in c.list_models()? {
                        println!("{m}");
                    }
                }
                AiCmd::Pull { name } => {
                    c.pull_model(&name, |f, s| {
                        if f >= 0.0 {
                            eprint!("\r{s}: {:.1}%   ", f * 100.0)
                        } else {
                            eprint!("\r{s}            ")
                        }
                    })?;
                    eprintln!("\n✔ Xong");
                }
                AiCmd::Ask { question } => println!("{}", tasks::ask(&c, &question)?),
            }
        }
        Cmd::Pdf { cmd } => run_pdf(cmd)?,
        Cmd::Workflow { cmd } => {
            use fuai_core::workflow::{exec, presets, scheduler, Workflow};
            match cmd {
                WfCmd::List => {
                    let all = Workflow::load_all();
                    println!("Workflow đã lưu ({}):", all.len());
                    for w in &all {
                        println!(
                            "  {} {}  [{}]  {}",
                            if w.enabled { "●" } else { "○" },
                            w.name,
                            w.id,
                            scheduler::next_run_text(w)
                        );
                    }
                    println!("\nMẫu có sẵn:");
                    for (i, p) in presets::all().iter().enumerate() {
                        println!("  {}. {} — {}", i + 1, p.title, p.summary);
                    }
                }
                WfCmd::FromPreset { index } => {
                    let p = presets::all()
                        .into_iter()
                        .nth(index.saturating_sub(1))
                        .ok_or_else(|| anyhow::anyhow!("Không có mẫu số {index}"))?;
                    let wf = (p.build)();
                    wf.save()?;
                    println!("✔ Đã tạo \"{}\" [{}] → {}", wf.name, wf.id, wf.path().display());
                }
                WfCmd::Build { prompt, save, ai } => {
                    let c = ai.client();
                    let r = fuai_core::workflow::ai_build::build(c.as_ref(), &prompt)?;
                    println!("{} ({})", r.workflow.name, if r.used_ai { "AI" } else { "bộ luật" });
                    for (i, s) in r.steps.iter().enumerate() {
                        println!("  {}. {s}", i + 1);
                    }
                    for w in &r.warnings {
                        println!("  ⚠ {w}");
                    }
                    if save {
                        r.workflow.save()?;
                        println!("✔ Đã lưu [{}] (đang tắt — bật trong ứng dụng hoặc sửa \"enabled\")", r.workflow.id);
                    } else {
                        println!("{}", serde_json::to_string_pretty(&r.workflow)?);
                    }
                }
                WfCmd::Validate { workflow } => {
                    let wf = find_workflow(&workflow)?;
                    let errs = wf.validate();
                    if errs.is_empty() {
                        println!("✔ Hợp lệ ({} khối, {} dây nối)", wf.nodes.len(), wf.edges.len());
                    } else {
                        for e in errs {
                            println!("✘ {e}");
                        }
                        std::process::exit(1);
                    }
                }
                WfCmd::Run { workflow, files, ai } => {
                    let wf = find_workflow(&workflow)?;
                    let opts = exec::RunOptions {
                        ai: ai.client(),
                        ..Default::default()
                    };
                    let rec = exec::run(&wf, files, &opts, |l| eprintln!("  {l}"));
                    exec::append_history(&rec);
                    for o in &rec.outputs {
                        println!("→ {o}");
                    }
                    for e in &rec.errors {
                        eprintln!("✘ {e}");
                    }
                    if !rec.ok {
                        std::process::exit(1);
                    }
                    println!("✔ Xong");
                }
                WfCmd::Serve { ai } => {
                    let wfs = Workflow::load_all();
                    let on = wfs.iter().filter(|w| w.enabled).count();
                    println!("Đang chạy nền {on}/{} workflow (Ctrl+C để dừng)", wfs.len());
                    let cfg = ai.ai.then(|| AiConfig {
                        provider: ai.provider(),
                        base_url: ai.ai_url.clone(),
                        model: ai.model.clone(),
                        ..Default::default()
                    });
                    let (tx, rx) = std::sync::mpsc::channel();
                    let _h = scheduler::start(wfs, cfg, tx, || {});
                    for ev in rx {
                        match ev {
                            scheduler::SchedEvent::Started { name, files, .. } => println!("▶ {name} ({files} tệp)"),
                            scheduler::SchedEvent::Log { line, .. } => println!("  {line}"),
                            scheduler::SchedEvent::Finished(r) => {
                                for o in &r.outputs {
                                    println!("  → {o}");
                                }
                                for e in &r.errors {
                                    println!("  ✘ {e}");
                                }
                                println!("{} {} — {}", if r.ok { "✔" } else { "⚠" }, r.workflow_name, r.finished);
                            }
                        }
                    }
                }
            }
        }
        Cmd::Update { url, install } => {
            use fuai_core::update;
            let url = url
                .or_else(update::default_manifest_url)
                .ok_or_else(|| anyhow::anyhow!("Bản build này chưa gắn địa chỉ cập nhật — dùng --url"))?;
            println!("Phiên bản hiện tại: {}", update::CURRENT_VERSION);
            match update::check(&url)? {
                None => println!("✔ Đang dùng bản mới nhất"),
                Some(info) => {
                    println!(
                        "Có bản mới {} ({}){}",
                        info.version,
                        info.pub_date,
                        if info.signed { " — chữ ký hợp lệ" } else { "" }
                    );
                    if !info.notes.is_empty() {
                        println!("{}", info.notes);
                    }
                    if install {
                        let p = update::download(&info, |f| eprint!("\rĐang tải {:.0}%  ", f * 100.0))?;
                        eprintln!();
                        update::install_and_restart(&p)?;
                        println!("✔ Đang cài bản {} — ứng dụng sẽ tự mở lại", info.version);
                    }
                }
            }
        }
        Cmd::Ocr {
            input,
            output,
            lang,
            pages,
            dpi,
            vision,
            force,
            ai,
        } => {
            use fuai_core::ocr::*;
            let opts = OcrOptions {
                engine: if vision { OcrEngine::AiVision } else { OcrEngine::Tesseract },
                lang,
                dpi,
                pages,
                force,
            };
            let prog = |a: u32, b: u32| eprint!("\rOCR trang {a}/{b}   ");
            let ext = output.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            match ext.as_str() {
                "pdf" => {
                    let st = ocr_pdf_searchable(&input, &output, &opts, prog)?;
                    eprintln!();
                    println!(
                        "✔ OCR {} trang ({} từ), bỏ qua {} trang đã có chữ → {}",
                        st.pages_ocr,
                        st.words,
                        st.pages_skipped,
                        output.display()
                    );
                }
                "docx" => {
                    let c = ai.client();
                    let n = ocr_to_docx(&input, &output, &opts, c.as_ref(), prog)?;
                    eprintln!();
                    println!("✔ {n} đoạn → {}", output.display());
                }
                _ => {
                    let c = ai.client();
                    let pages = ocr_paragraphs(&input, &opts, c.as_ref(), prog)?;
                    eprintln!();
                    let txt: Vec<String> = pages.iter().map(|p| p.join("\n\n")).collect();
                    std::fs::write(&output, txt.join("\n\n\u{c}\n\n"))?;
                    println!("✔ {}", output.display());
                }
            }
        }
        Cmd::ToImages {
            input,
            output_dir,
            pages,
            dpi,
            jpg,
        } => {
            let doc = pdf::open(&input, None)?;
            let sel = pdf::parse_ranges(&pages, doc.get_pages().len() as u32)?;
            for p in pdf::render::export_images(&input, &sel, dpi, &output_dir, jpg)? {
                println!("✔ {}", p.display());
            }
        }
    }
    Ok(())
}

fn run_pdf(cmd: PdfCmd) -> Result<()> {
    match cmd {
        PdfCmd::Info { input, password } => println!("{}", serde_json::to_string_pretty(&pdf::info(&input, password.as_deref())?)?),
        PdfCmd::Merge { inputs, output } => {
            let list: Vec<(PathBuf, Option<String>)> = inputs
                .iter()
                .map(|s| match s.rsplit_once('@') {
                    Some((p, r)) => (PathBuf::from(p), Some(r.to_string())),
                    None => (PathBuf::from(s), None),
                })
                .collect();
            let n = pdf::merge(&list, &output)?;
            println!("✔ Gộp {n} trang → {}", output.display());
        }
        PdfCmd::Split {
            input,
            output_dir,
            each,
            every,
            parts,
            ranges,
        } => {
            let mode = if let Some(n) = every {
                pdf::SplitMode::Every(n)
            } else if let Some(n) = parts {
                pdf::SplitMode::Parts(n)
            } else if !ranges.is_empty() {
                pdf::SplitMode::Ranges(ranges)
            } else {
                let _ = each;
                pdf::SplitMode::EachPage
            };
            for p in pdf::split(&input, &mode, &output_dir, None)? {
                println!("✔ {}", p.display());
            }
        }
        PdfCmd::Extract { input, pages, output } => println!("✔ {} trang", pdf::extract(&input, &pages, &output, None)?),
        PdfCmd::Delete { input, pages, output } => println!("✔ Còn {} trang", pdf::delete_pages(&input, &pages, &output, None)?),
        PdfCmd::Rotate {
            input,
            pages,
            angle,
            output,
        } => pdf::rotate(&input, &pages, angle, &output, None)?,
        PdfCmd::Reorder { input, order, output } => pdf::reorder(&input, &order, &output, None)?,
        PdfCmd::Watermark {
            input,
            text,
            output,
            size,
            opacity,
            angle,
        } => {
            let st = pdf::TextStamp {
                text,
                size,
                opacity,
                angle,
                ..Default::default()
            };
            println!("✔ {} trang", pdf::stamp_text(&input, &st, &output, None)?);
        }
        PdfCmd::Number {
            input,
            output,
            format,
            bottom,
            include_first,
        } => {
            let pn = pdf::PageNumbering {
                format,
                anchor: if bottom {
                    pdf::Anchor::BottomCenter
                } else {
                    pdf::Anchor::TopCenter
                },
                skip_first: !include_first,
                ..Default::default()
            };
            println!("✔ Đánh số {} trang", pdf::number_pages(&input, &pn, &output, None)?);
        }
        PdfCmd::Sign {
            input,
            image,
            output,
            pages,
            width_mm,
        } => {
            let st = pdf::ImageStamp {
                image,
                width_mm,
                anchor: pdf::Anchor::BottomRight,
                offset_mm: (0.0, 0.0),
                margin_mm: 20.0,
                opacity: 1.0,
                pages,
            };
            println!("✔ {} trang", pdf::stamp_image(&input, &st, &output, None)?);
        }
        PdfCmd::Images { images, output } => println!("✔ {} trang", pdf::images_to_pdf(&images, &output, 10.0, false)?),
        PdfCmd::Compress { input, output } => {
            let (a, b) = pdf::compress(&input, &output, None)?;
            println!("✔ {} KB → {} KB", a / 1024, b / 1024);
        }
        PdfCmd::Meta {
            input,
            output,
            title,
            author,
            subject,
        } => pdf::set_metadata(
            &input,
            &pdf::Metadata {
                title,
                author,
                subject,
                keywords: None,
            },
            &output,
            None,
        )?,
        PdfCmd::Encrypt {
            input,
            output,
            user,
            owner,
            no_print,
            no_copy,
        } => {
            pdf::encrypt(&input, &output, &user, &owner, !no_print, !no_copy, false)?;
            println!("✔ Đã đặt mật khẩu");
        }
        PdfCmd::Decrypt { input, password, output } => pdf::decrypt(&input, &password, &output)?,
        PdfCmd::Text { input, pages } => print!("{}", pdf::extract_text(&input, &pages, None)?),
        PdfCmd::DigitalSign {
            input,
            output,
            pfx,
            password,
            thumbprint,
            keychain,
            reason,
            location,
            page,
            rect,
            image,
            tsa,
        } => {
            let signer = if let Some(p) = pfx {
                pdf::sign::Signer::Pfx { path: p, password }
            } else if let Some(t) = thumbprint {
                pdf::sign::Signer::WindowsStore { thumbprint: t }
            } else if let Some(k) = keychain {
                pdf::sign::Signer::MacKeychain { name: k }
            } else {
                anyhow::bail!("Cần --pfx, --thumbprint hoặc --keychain");
            };
            let mut o = pdf::sign::SignOptions {
                reason,
                location,
                page,
                image,
                tsa_url: tsa,
                ..Default::default()
            };
            if let Some(r) = rect {
                if r == "none" {
                    o.rect_mm = None;
                } else {
                    let v: Vec<f32> = r.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    anyhow::ensure!(v.len() == 4, "--rect phải có dạng x,y,rộng,cao");
                    o.rect_mm = Some((v[0], v[1], v[2], v[3]));
                }
            }
            pdf::sign::sign_pdf(&input, &output, &signer, &o)?;
            println!("✔ Đã ký số → {}", output.display());
        }
        PdfCmd::Verify { input } => {
            let v = pdf::sign::verify(&input)?;
            if v.is_empty() {
                println!("Tệp không có chữ ký số.");
            }
            for s in v {
                println!(
                    "{} | {} | {} | toàn vẹn: {} | không sửa sau khi ký: {}",
                    s.name,
                    s.date,
                    s.reason,
                    if s.intact { "CÓ" } else { "KHÔNG" },
                    if s.covers_whole_file { "CÓ" } else { "có cập nhật sau" }
                );
            }
        }
        PdfCmd::Certs => {
            for c in pdf::sign::list_system_certs()? {
                println!("{} | {} | hết hạn {}", c.id, c.subject, c.not_after);
            }
        }
        PdfCmd::Lines { input, page } => {
            let doc = pdf::open(&input, None)?;
            for (i, l) in pdf::text::page_lines(&doc, page)?.iter().enumerate() {
                println!(
                    "{i:>3} [{:.1}pt{}{}] {}",
                    l.size,
                    if l.bold { " đậm" } else { "" },
                    if l.italic { " nghiêng" } else { "" },
                    l.text
                );
            }
        }
        PdfCmd::Edit {
            input,
            page,
            line,
            text,
            output,
        } => {
            let e = pdf::edit::LineEdit {
                page,
                line,
                text,
                size: None,
                color: None,
            };
            pdf::edit::edit_lines(&input, &[e], &output, None)?;
            println!("✔ Đã sửa");
        }
        PdfCmd::Replace {
            input,
            find,
            replace,
            output,
            ignore_case,
        } => {
            println!(
                "✔ Đã thay {} chỗ",
                pdf::edit::replace_text(&input, &find, &replace, ignore_case, &output, None)?
            )
        }
        PdfCmd::Find { input, query } => {
            let doc = pdf::open(&input, None)?;
            for f in pdf::edit::find_text(&doc, &query, true)? {
                println!("trang {} dòng {}: {}", f.page, f.line, f.line_text);
            }
        }
        PdfCmd::AddText {
            input,
            page,
            x_mm,
            y_mm,
            text,
            size,
            output,
        } => pdf::edit::add_text(&input, page, x_mm, y_mm, &text, size, [0.0, 0.0, 0.0], false, &output, None)?,
        PdfCmd::Redact {
            input,
            areas,
            texts,
            output,
            white,
        } => {
            let mut doc = pdf::open(&input, None)?;
            pdf::flatten_inherited(&mut doc);
            let mut parsed = vec![];
            for a in &areas {
                let v: Vec<f32> = a.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                anyhow::ensure!(v.len() == 5, "Vùng phải có dạng trang,x,y,rộng,cao");
                parsed.push(pdf::edit::RedactArea {
                    page: v[0] as u32,
                    x_mm: v[1],
                    y_mm: v[2],
                    w_mm: v[3],
                    h_mm: v[4],
                });
            }
            let mut rep = pdf::edit::redact_areas_doc(&mut doc, &parsed, !white)?;
            if !texts.is_empty() {
                let r2 = pdf::edit::redact_text_doc(&mut doc, &texts, true, !white)?;
                rep.glyphs_removed += r2.glyphs_removed;
            }
            doc.prune_objects();
            doc.compress();
            pdf::save(&mut doc, &output)?;
            println!(
                "✔ Đã xóa {} ký tự, sửa {} ảnh, bỏ {} ảnh, {} form, {} chú thích",
                rep.glyphs_removed, rep.images_modified, rep.images_removed, rep.forms_modified, rep.annotations_removed
            );
        }
    }
    Ok(())
}
