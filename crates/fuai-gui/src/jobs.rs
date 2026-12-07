//! Chạy tác vụ nặng ở luồng nền, gửi kết quả về giao diện.

use fuai_core::ai::tasks::{Correction, PromptResult};
use fuai_core::nd30::{FormatReport, Issue, Role};
use std::sync::mpsc::{channel, Receiver, Sender};

pub enum Msg {
    Status(String),
    Error(String),
    Done(String),
    // Word
    Analyzed {
        texts: Vec<String>,
        in_table: Vec<bool>,
        roles: Vec<Role>,
    },
    AiRoles(Vec<Role>),
    PromptPatched(PromptResult),
    Formatted {
        report: FormatReport,
        issues: Vec<Issue>,
        output: std::path::PathBuf,
    },
    Proofread(Vec<Correction>),
    // PDF
    Thumb(fuai_core::pdf::render::Thumb),
    PdfLoaded {
        file: usize,
        pages: Vec<(f32, f32, i64)>,
    },
    Preview(fuai_core::pdf::render::Thumb),
    // AI
    Models(Vec<String>),
    Pull(f32, String),
    Answer(String),
    // Tự động hóa
    WfBuilt(Result<fuai_core::workflow::ai_build::BuildResult, String>),
    Plan(usize, Result<fuai_core::workflow::assistant::Plan, String>),
    // Văn phòng
    Office(crate::office_common::OfficeMsg),
    // Cập nhật
    Update(crate::updater::UpdMsg),
}

pub struct Jobs {
    pub tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    pub busy: usize,
    pub ctx: egui::Context,
}

impl Jobs {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        Jobs { tx, rx, busy: 0, ctx }
    }

    /// Chạy `f` ở luồng nền; lỗi được gửi về dạng Msg::Error.
    pub fn spawn(&mut self, label: &str, f: impl FnOnce(&Sender<Msg>) -> anyhow::Result<()> + Send + 'static) {
        self.busy += 1;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let _ = tx.send(Msg::Status(label.to_string()));
        std::thread::spawn(move || {
            let r = f(&tx);
            if let Err(e) = r {
                let _ = tx.send(Msg::Error(format!("{e:#}")));
            }
            let _ = tx.send(Msg::Done(String::new()));
            ctx.request_repaint();
        });
    }
}
