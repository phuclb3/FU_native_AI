//! Thể thức và kỹ thuật trình bày văn bản hành chính — Nghị định 30/2020/NĐ-CP.

pub mod check;
pub mod classify;
pub mod format;
pub mod prompt;
pub mod spec;
pub mod walk;

pub use check::{check, Issue, Severity};
pub use format::{analyze, format_document, FormatReport, ParaRole};
pub use spec::{Align, FormatSpec, LineSpacing, ParagraphOverride, Role, RoleStyle};

use crate::docx::DocxPackage;
use anyhow::Result;
use std::path::Path;

/// Tiện ích một bước: đọc → định dạng → ghi.
pub fn format_file(input: &Path, output: &Path, spec: &FormatSpec) -> Result<(FormatReport, Vec<Issue>)> {
    let mut pkg = DocxPackage::open(input)?;
    let rep = format_document(&mut pkg, spec, None)?;
    pkg.save(output)?;
    let items: Vec<(usize, String, Role)> = rep.paragraphs.iter().map(|p| (p.index, p.text.clone(), p.role)).collect();
    let issues = check(&items);
    Ok((rep, issues))
}
