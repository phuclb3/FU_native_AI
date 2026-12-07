//! Duyệt tuần tự mọi đoạn văn (kể cả trong bảng) theo cùng một thứ tự cho cả đọc và ghi.

use crate::docx::paragraph_text;
use crate::xml::{Element, Node};

#[derive(Debug, Clone, PartialEq)]
pub struct TableCtx {
    /// Thứ tự bảng (cấp ngoài cùng) trong tài liệu.
    pub table: usize,
    pub row: usize,
    pub col: usize,
    pub n_cols: usize,
    /// Độ rộng ô (twips) nếu xác định được.
    pub cell_width: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct ParaInfo {
    pub index: usize,
    pub text: String,
    pub table: Option<TableCtx>,
    pub has_drawing: bool,
    pub has_numbering: bool,
    pub style_id: Option<String>,
}

impl ParaInfo {
    pub fn trimmed(&self) -> String {
        self.text.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// Thu thập thông tin các đoạn.
pub fn collect(body: &Element) -> Vec<ParaInfo> {
    let mut out = Vec::new();
    let mut tcount = 0usize;
    walk_ref(body, None, &mut tcount, &mut |p, ctx| {
        let idx = out.len();
        out.push(ParaInfo {
            index: idx,
            text: paragraph_text(p),
            table: ctx.cloned(),
            has_drawing: p.contains_element("w:drawing") || p.contains_element("w:pict"),
            has_numbering: p.child("w:pPr").map(|pp| pp.has_child("w:numPr")).unwrap_or(false),
            style_id: p.child("w:pPr").and_then(|pp| pp.child("w:pStyle")).and_then(|s| s.attr("w:val")),
        });
    });
    out
}

fn grid_widths(tbl: &Element) -> Vec<i64> {
    tbl.child("w:tblGrid")
        .map(|g| {
            g.elements()
                .filter(|e| e.name == "w:gridCol")
                .map(|e| e.attr("w:w").and_then(|w| w.parse().ok()).unwrap_or(0))
                .collect()
        })
        .unwrap_or_default()
}

fn cell_width(tc: &Element, grid: &[i64], col: usize) -> Option<i64> {
    if let Some(w) = tc
        .child("w:tcPr")
        .and_then(|p| p.child("w:tcW"))
        .filter(|w| w.attr("w:type").as_deref() != Some("pct"))
        .and_then(|w| w.attr("w:w"))
        .and_then(|w| w.parse::<i64>().ok())
        .filter(|w| *w > 0)
    {
        return Some(w);
    }
    grid.get(col).copied().filter(|w| *w > 0)
}

fn walk_ref<'a>(el: &'a Element, ctx: Option<&TableCtx>, tcount: &mut usize, f: &mut dyn FnMut(&'a Element, Option<&TableCtx>)) {
    for c in el.elements() {
        match c.name.as_str() {
            "w:p" => f(c, ctx),
            "w:tbl" => {
                let tindex = if ctx.is_none() {
                    let t = *tcount;
                    *tcount += 1;
                    t
                } else {
                    ctx.unwrap().table
                };
                let grid = grid_widths(c);
                let rows: Vec<&Element> = c.elements().filter(|e| e.name == "w:tr").collect();
                for (ri, tr) in rows.iter().enumerate() {
                    let cells: Vec<&Element> = tr.elements().filter(|e| e.name == "w:tc").collect();
                    let n = cells.len();
                    for (ci, tc) in cells.iter().enumerate() {
                        let tctx = match ctx {
                            Some(outer) => outer.clone(),
                            None => TableCtx {
                                table: tindex,
                                row: ri,
                                col: ci,
                                n_cols: n,
                                cell_width: cell_width(tc, &grid, ci),
                            },
                        };
                        walk_ref(tc, Some(&tctx), tcount, f);
                    }
                }
            }
            "w:sdt" | "w:sdtContent" | "w:customXml" | "w:ins" | "w:smartTag" => walk_ref(c, ctx, tcount, f),
            _ => {}
        }
    }
}

/// Duyệt có thể sửa — cùng thứ tự với `collect`. Callback nhận chỉ số đoạn.
pub fn walk_mut(body: &mut Element, f: &mut dyn FnMut(usize, &mut Element)) {
    let mut i = 0usize;
    walk_mut_inner(body, &mut i, f);
}

fn walk_mut_inner(el: &mut Element, i: &mut usize, f: &mut dyn FnMut(usize, &mut Element)) {
    for c in el.children.iter_mut() {
        if let Node::Element(c) = c {
            match c.name.as_str() {
                "w:p" => {
                    f(*i, c);
                    *i += 1;
                }
                "w:tbl" => {
                    for tr in c.elements_mut().filter(|e| e.name == "w:tr") {
                        for tc in tr.elements_mut().filter(|e| e.name == "w:tc") {
                            walk_mut_inner(tc, i, f);
                        }
                    }
                }
                "w:sdt" | "w:sdtContent" | "w:customXml" | "w:ins" | "w:smartTag" => walk_mut_inner(c, i, f),
                _ => {}
            }
        }
    }
}
