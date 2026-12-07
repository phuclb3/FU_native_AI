//! Áp dụng định dạng NĐ30 lên gói DOCX.

use super::classify::classify;
use super::spec::*;
use super::walk::{self, ParaInfo};
use crate::docx::{DocxPackage, CT_HEADER, NS_R, NS_W, REL_HEADER};
use crate::xml::{Element, Node};
use anyhow::Result;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const RULE_RSID: &str = "00DD3030";
const REL_FOOTER: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer";
const CT_FOOTER: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml";

const PPR_ORDER: &[&str] = &[
    "w:pStyle",
    "w:keepNext",
    "w:keepLines",
    "w:pageBreakBefore",
    "w:framePr",
    "w:widowControl",
    "w:numPr",
    "w:suppressLineNumbers",
    "w:pBdr",
    "w:shd",
    "w:tabs",
    "w:suppressAutoHyphens",
    "w:kinsoku",
    "w:wordWrap",
    "w:overflowPunct",
    "w:topLinePunct",
    "w:autoSpaceDE",
    "w:autoSpaceDN",
    "w:bidi",
    "w:adjustRightInd",
    "w:snapToGrid",
    "w:spacing",
    "w:ind",
    "w:contextualSpacing",
    "w:mirrorIndents",
    "w:suppressOverlap",
    "w:jc",
    "w:textDirection",
    "w:textAlignment",
    "w:textboxTightWrap",
    "w:outlineLvl",
    "w:divId",
    "w:cnfStyle",
    "w:rPr",
    "w:sectPr",
    "w:pPrChange",
];
const RPR_ORDER: &[&str] = &[
    "w:rStyle",
    "w:rFonts",
    "w:b",
    "w:bCs",
    "w:i",
    "w:iCs",
    "w:caps",
    "w:smallCaps",
    "w:strike",
    "w:dstrike",
    "w:outline",
    "w:shadow",
    "w:emboss",
    "w:imprint",
    "w:noProof",
    "w:snapToGrid",
    "w:vanish",
    "w:webHidden",
    "w:color",
    "w:spacing",
    "w:w",
    "w:kern",
    "w:position",
    "w:sz",
    "w:szCs",
    "w:highlight",
    "w:u",
    "w:effect",
    "w:bdr",
    "w:shd",
    "w:fitText",
    "w:vertAlign",
    "w:rtl",
    "w:cs",
    "w:em",
    "w:lang",
    "w:eastAsianLayout",
    "w:specVanish",
    "w:oMath",
];
const SECT_ORDER: &[&str] = &[
    "w:headerReference",
    "w:footerReference",
    "w:footnotePr",
    "w:endnotePr",
    "w:type",
    "w:pgSz",
    "w:pgMar",
    "w:paperSrc",
    "w:pgBorders",
    "w:lnNumType",
    "w:pgNumType",
    "w:cols",
    "w:formProt",
    "w:vAlign",
    "w:noEndnote",
    "w:titlePg",
    "w:textDirection",
    "w:bidi",
    "w:rtlGutter",
    "w:docGrid",
    "w:printerSettings",
    "w:sectPrChange",
];

static RE_DIEU_PREFIX: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^\s*điều\s+\d+[a-zđ]?\s*[.:]").unwrap());

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParaRole {
    pub index: usize,
    pub text: String,
    pub role: Role,
    pub in_table: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FormatReport {
    pub paragraphs: Vec<ParaRole>,
    pub rules_inserted: usize,
    pub sections: usize,
    pub notes: Vec<String>,
}

/// Bỏ các đường kẻ do chương trình chèn ở lần chạy trước (để chạy lại không bị nhân đôi).
fn remove_old_rules(el: &mut Element) {
    el.children.retain(|n| match n {
        Node::Element(e) if e.name == "w:p" => {
            !(e.attr("w:rsidR").as_deref() == Some(RULE_RSID) && crate::docx::paragraph_text(e).trim().is_empty())
        }
        _ => true,
    });
    for c in el.elements_mut() {
        if matches!(c.name.as_str(), "w:tbl" | "w:tr" | "w:tc" | "w:sdt" | "w:sdtContent") {
            remove_old_rules(c);
        }
    }
}

/// Phân tích tài liệu: trả về thông tin đoạn + vai trò đoán được.
pub fn analyze(pkg: &mut DocxPackage) -> Result<(Vec<ParaInfo>, Vec<Role>)> {
    remove_old_rules(pkg.body_mut()?);
    let paras = walk::collect(pkg.body()?);
    let roles = classify(&paras);
    Ok((paras, roles))
}

fn on_off(name: &str, v: bool) -> Element {
    let e = Element::new(name);
    if v {
        e
    } else {
        e.with_attr("w:val", "0")
    }
}

fn half_points(pt: f32) -> String {
    ((pt * 2.0).round() as i64).to_string()
}

fn apply_rpr(rpr: &mut Element, spec: &FormatSpec, st: &RoleStyle, bold_override: Option<bool>) {
    let f = &spec.font_family;
    let fonts = Element::new("w:rFonts")
        .with_attr("w:ascii", f)
        .with_attr("w:hAnsi", f)
        .with_attr("w:cs", f)
        .with_attr("w:eastAsia", f);
    rpr.set_ordered_child(fonts, RPR_ORDER);
    if let Some(sz) = st.size {
        rpr.set_ordered_child(Element::new("w:sz").with_attr("w:val", &half_points(sz)), RPR_ORDER);
        rpr.set_ordered_child(Element::new("w:szCs").with_attr("w:val", &half_points(sz)), RPR_ORDER);
    }
    if let Some(b) = bold_override.or(st.bold) {
        rpr.set_ordered_child(on_off("w:b", b), RPR_ORDER);
        rpr.set_ordered_child(on_off("w:bCs", b), RPR_ORDER);
    }
    if let Some(i) = st.italic {
        rpr.set_ordered_child(on_off("w:i", i), RPR_ORDER);
        rpr.set_ordered_child(on_off("w:iCs", i), RPR_ORDER);
    }
    if let Some(u) = st.underline {
        rpr.set_ordered_child(Element::new("w:u").with_attr("w:val", if u { "single" } else { "none" }), RPR_ORDER);
    }
    if st.uppercase == Some(true) {
        rpr.remove_children("w:smallCaps");
    }
    if spec.black_text {
        rpr.set_ordered_child(Element::new("w:color").with_attr("w:val", "000000"), RPR_ORDER);
    }
    if spec.clean_direct_format {
        rpr.remove_children("w:highlight");
        rpr.remove_children("w:shd");
    }
    // Bỏ co giãn/khoảng cách ký tự lạ
    rpr.remove_children("w:w");
    rpr.remove_children("w:kern");
}

fn run_is_hyperlink_style(r: &Element) -> bool {
    r.child("w:rPr")
        .and_then(|p| p.child("w:rStyle"))
        .and_then(|s| s.attr("w:val"))
        .map(|v| v.to_lowercase().contains("hyperlink"))
        .unwrap_or(false)
}

/// Gọi `f` cho mọi w:r trong đoạn (kể cả trong hyperlink, ins, smartTag, fldSimple, sdt).
fn for_each_run(el: &mut Element, f: &mut dyn FnMut(&mut Element)) {
    for c in el.elements_mut() {
        match c.name.as_str() {
            "w:r" => f(c),
            "w:hyperlink" | "w:ins" | "w:smartTag" | "w:fldSimple" | "w:sdt" | "w:sdtContent" | "w:customXml" => for_each_run(c, f),
            _ => {}
        }
    }
}

fn uppercase_run_text(r: &mut Element) {
    for t in r.elements_mut().filter(|e| e.name == "w:t") {
        for n in t.children.iter_mut() {
            if let Node::Text(s) = n {
                *s = s.to_uppercase();
            }
        }
    }
}

/// Tách các run trực tiếp của đoạn tại vị trí ký tự `at`; trả về true nếu thành công.
fn split_runs_at(p: &mut Element, at: usize) -> bool {
    let mut pos = 0usize;
    let mut idx = 0usize;
    while idx < p.children.len() {
        let (is_run, len, single_t) = match &p.children[idx] {
            Node::Element(e) if e.name == "w:r" => {
                let ts: Vec<&Element> = e.elements().filter(|x| x.name == "w:t").collect();
                let others = e
                    .elements()
                    .any(|x| matches!(x.name.as_str(), "w:tab" | "w:br" | "w:drawing" | "w:fldChar"));
                let len: usize = ts.iter().map(|t| t.text().chars().count()).sum();
                (true, len, ts.len() == 1 && !others)
            }
            _ => (false, 0, false),
        };
        if is_run {
            if pos + len > at && pos < at {
                if !single_t {
                    return false;
                }
                let cut = at - pos;
                let Node::Element(run) = &p.children[idx] else { unreachable!() };
                let text = run.child("w:t").unwrap().text();
                let (a, b): (String, String) = (text.chars().take(cut).collect(), text.chars().skip(cut).collect());
                let mut r1 = run.clone();
                let mut r2 = run.clone();
                set_run_text(&mut r1, &a);
                set_run_text(&mut r2, &b);
                p.children[idx] = Node::Element(r1);
                p.children.insert(idx + 1, Node::Element(r2));
                return true;
            }
            pos += len;
            if pos == at {
                return true;
            }
        }
        idx += 1;
    }
    pos <= at
}

fn set_run_text(r: &mut Element, s: &str) {
    if let Some(t) = r.child_mut("w:t") {
        t.children = vec![Node::Text(s.to_string())];
        t.set_attr("xml:space", "preserve");
    }
}

fn line_attrs(ls: LineSpacing) -> (String, &'static str) {
    match ls {
        LineSpacing::Multiple(m) => (((m * 240.0).round() as i64).to_string(), "auto"),
        LineSpacing::Exact(pt) => (((pt * 20.0).round() as i64).to_string(), "exact"),
        LineSpacing::AtLeast(pt) => (((pt * 20.0).round() as i64).to_string(), "atLeast"),
    }
}

fn apply_paragraph(p: &mut Element, info: &ParaInfo, role: Role, st: &RoleStyle, spec: &FormatSpec) {
    // --- pPr ---
    {
        let ppr = p.ensure_first_child("w:pPr");
        if let Some(a) = st.align.and_then(|a| a.ooxml()) {
            ppr.set_ordered_child(Element::new("w:jc").with_attr("w:val", a), PPR_ORDER);
        }
        let mut sp = Element::new("w:spacing");
        sp.set_attr("w:before", &((st.space_before_pt.unwrap_or(0.0) * 20.0).round() as i64).to_string());
        sp.set_attr("w:after", &((st.space_after_pt.unwrap_or(0.0) * 20.0).round() as i64).to_string());
        if let Some(ls) = st.line_spacing {
            let (l, rule) = line_attrs(ls);
            sp.set_attr("w:line", &l);
            sp.set_attr("w:lineRule", rule);
        }
        ppr.set_ordered_child(sp, PPR_ORDER);
        ppr.remove_children("w:contextualSpacing");

        let keep_indent = info.has_numbering && matches!(role, Role::NoiDung | Role::Khoan | Role::Diem | Role::BangBieu);
        if !keep_indent {
            let mut ind = Element::new("w:ind");
            ind.set_attr("w:left", &cm_to_twips(st.left_indent_cm.unwrap_or(0.0)).to_string());
            ind.set_attr("w:right", "0");
            let fl = st.first_line_indent_cm.unwrap_or(0.0);
            ind.set_attr("w:firstLine", &cm_to_twips(fl).to_string());
            ppr.set_ordered_child(ind, PPR_ORDER);
        }
        // dấu đoạn
        let mut mark = ppr.child("w:rPr").cloned().unwrap_or_else(|| Element::new("w:rPr"));
        apply_rpr(&mut mark, spec, st, None);
        ppr.set_ordered_child(mark, PPR_ORDER);
    }

    // --- in đậm phần đầu "Điều N." ---
    let mut prefix_bold = false;
    if st.bold_prefix_only == Some(true) && st.bold == Some(true) {
        let text = crate::docx::paragraph_text(p);
        let words = text.split_whitespace().count();
        if words > 16 {
            if let Some(m) = RE_DIEU_PREFIX.find(&text) {
                let n_chars = text[..m.end()].chars().count();
                if split_runs_at(p, n_chars) {
                    prefix_bold = true;
                    let mut pos = 0usize;
                    let upper = st.uppercase == Some(true) && spec.force_uppercase;
                    for c in p.elements_mut().filter(|e| e.name == "w:r") {
                        let len: usize = c.elements().filter(|x| x.name == "w:t").map(|t| t.text().chars().count()).sum();
                        let rpr = c.ensure_first_child("w:rPr");
                        apply_rpr(rpr, spec, st, Some(pos < n_chars));
                        if upper {
                            uppercase_run_text(c);
                        }
                        pos += len;
                    }
                    // run lồng trong hyperlink… vẫn định dạng font, không đậm
                    for c in p.elements_mut().filter(|e| e.name != "w:r" && e.name != "w:pPr") {
                        for_each_run(c, &mut |r| {
                            let rpr = r.ensure_first_child("w:rPr");
                            apply_rpr(rpr, spec, st, Some(false));
                        });
                    }
                }
            }
        }
    }
    if !prefix_bold {
        let upper = st.uppercase == Some(true) && spec.force_uppercase;
        for_each_run(p, &mut |r| {
            let link = run_is_hyperlink_style(r);
            let rpr = r.ensure_first_child("w:rPr");
            let mut s = st.clone();
            if link {
                s.underline = None;
            }
            apply_rpr(rpr, spec, &s, None);
            if link && spec.black_text {
                // giữ màu hyperlink
                rpr.remove_children("w:color");
            }
            if upper {
                uppercase_run_text(r);
            }
        });
    }
}

/// Ước lượng độ rộng chữ Times New Roman (twips).
pub fn estimate_text_width(text: &str, size_pt: f32, bold: bool) -> f32 {
    let mut em = 0.0f32;
    for c in text.chars() {
        em += if c == ' ' {
            0.25
        } else if c.is_ascii_digit() {
            0.5
        } else if c.is_uppercase() {
            if "MW".contains(c) {
                0.89
            } else if "IJ".contains(c) {
                0.36
            } else {
                0.66
            }
        } else if c.is_lowercase() {
            if "mw".contains(c) {
                0.74
            } else if "iljft".contains(c) {
                0.30
            } else {
                0.48
            }
        } else {
            0.33
        };
    }
    em * size_pt * 20.0 * if bold { 1.05 } else { 1.0 }
}

fn rule_paragraph(indent: i64) -> Element {
    let ppr = Element::new("w:pPr")
        .with_child(
            Element::new("w:pBdr").with_child(
                Element::new("w:top")
                    .with_attr("w:val", "single")
                    .with_attr("w:sz", "6")
                    .with_attr("w:space", "1")
                    .with_attr("w:color", "000000"),
            ),
        )
        .with_child(
            Element::new("w:spacing")
                .with_attr("w:before", "70")
                .with_attr("w:after", "0")
                .with_attr("w:line", "120")
                .with_attr("w:lineRule", "exact"),
        )
        .with_child(
            Element::new("w:ind")
                .with_attr("w:left", &indent.max(0).to_string())
                .with_attr("w:right", &indent.max(0).to_string())
                .with_attr("w:firstLine", "0"),
        )
        .with_child(Element::new("w:jc").with_attr("w:val", "center"))
        .with_child(Element::new("w:rPr").with_child(Element::new("w:sz").with_attr("w:val", "4")));
    Element::new("w:p").with_attr("w:rsidR", RULE_RSID).with_child(ppr)
}

fn insert_rules(el: &mut Element, idx: &mut usize, rules: &HashMap<usize, i64>, count: &mut usize) {
    let old = std::mem::take(&mut el.children);
    for n in old {
        match n {
            Node::Element(mut e) => match e.name.as_str() {
                "w:p" => {
                    let my = *idx;
                    *idx += 1;
                    el.children.push(Node::Element(e));
                    if let Some(ind) = rules.get(&my) {
                        el.children.push(Node::Element(rule_paragraph(*ind)));
                        *count += 1;
                    }
                }
                "w:tbl" => {
                    for tr in e.elements_mut().filter(|x| x.name == "w:tr") {
                        for tc in tr.elements_mut().filter(|x| x.name == "w:tc") {
                            insert_rules(tc, idx, rules, count);
                        }
                    }
                    el.children.push(Node::Element(e));
                }
                "w:sdt" | "w:sdtContent" | "w:customXml" | "w:ins" | "w:smartTag" => {
                    insert_rules(&mut e, idx, rules, count);
                    el.children.push(Node::Element(e));
                }
                _ => el.children.push(Node::Element(e)),
            },
            other => el.children.push(other),
        }
    }
}

fn override_matches(o: &ParagraphOverride, i: usize, text: &str, role: Role) -> bool {
    if let Some(ix) = o.index {
        if ix != i {
            return false;
        }
    }
    if let Some(r) = o.role {
        if r != role {
            return false;
        }
    }
    let low = text.to_lowercase();
    if let Some(c) = &o.contains {
        if !low.contains(&c.to_lowercase()) {
            return false;
        }
    }
    if let Some(s) = &o.starts_with {
        if !low.trim_start().starts_with(&s.to_lowercase()) {
            return false;
        }
    }
    o.index.is_some() || o.role.is_some() || o.contains.is_some() || o.starts_with.is_some()
}

/// Định dạng toàn bộ tài liệu. `roles`: vai trò do người dùng/AI chỉnh (None = tự nhận diện).
pub fn format_document(pkg: &mut DocxPackage, spec: &FormatSpec, roles: Option<Vec<Role>>) -> Result<FormatReport> {
    let (mut paras0, auto_roles) = analyze(pkg)?;
    let mut roles = match roles {
        Some(r) if r.len() == paras0.len() => r,
        _ => auto_roles,
    };
    if spec.signature_table && build_signature_table(pkg, spec, &paras0, &mut roles)? {
        paras0 = walk::collect(pkg.body()?);
    }
    if spec.adjust_tables {
        adjust_tables(pkg, spec, &paras0, &roles)?;
    }
    let paras = walk::collect(pkg.body()?);
    // Ghi đè vai trò
    for o in &spec.overrides {
        if let Some(sr) = o.set_role {
            for p in &paras {
                if override_matches(o, p.index, &p.text, roles[p.index]) {
                    roles[p.index] = sr;
                }
            }
        }
    }
    let styles: Vec<RoleStyle> = paras
        .iter()
        .map(|p| {
            let mut st = spec.effective(roles[p.index]);
            for o in &spec.overrides {
                if override_matches(o, p.index, &p.text, roles[p.index]) {
                    st = st.merged(&o.style);
                }
            }
            st
        })
        .collect();

    let mut styles = styles;
    let page_text_cm = (spec.page.width_mm - spec.page.margin_left_mm - spec.page.margin_right_mm) / 10.0;
    for i in 0..paras.len() {
        let r = roles[i];
        if r == Role::HoTen {
            // chừa chỗ ký: nếu giữa chức vụ và họ tên có ít hơn 2 dòng trống thì thêm khoảng cách
            let mut blanks = 0;
            let mut j = i;
            while j > 0 {
                j -= 1;
                if roles[j] == Role::DongTrong {
                    blanks += 1;
                } else {
                    break;
                }
            }
            if blanks < 2 && styles[i].space_before_pt.unwrap_or(0.0) < 1.0 {
                styles[i].space_before_pt = Some(spec.signature_space_pt);
            }
        }
        if matches!(r, Role::QuyenHanChucVu | Role::HoTen) && paras[i].table.is_none() {
            // chữ ký không nằm trong bảng: đặt ở nửa phải trang
            styles[i].left_indent_cm = Some(page_text_cm * 0.45);
            styles[i].first_line_indent_cm = Some(0.0);
        }
    }
    walk::walk_mut(pkg.body_mut()?, &mut |i, p| {
        if let (Some(info), Some(st)) = (paras.get(i), styles.get(i)) {
            apply_paragraph(p, info, roles[i], st, spec);
        }
    });

    // --- Đường kẻ ngang ---
    let page_text_w = mm_to_twips(spec.page.width_mm - spec.page.margin_left_mm - spec.page.margin_right_mm);
    let mut rules: HashMap<usize, i64> = HashMap::new();
    if spec.draw_rules {
        let n = paras.len();
        let mut i = 0;
        while i < n {
            let st = &styles[i];
            let ratio = match st.rule_below {
                Some(r) if r > 0.0 => r,
                _ => {
                    i += 1;
                    continue;
                }
            };
            // nhóm các đoạn liên tiếp cùng vai trò và cùng ô
            let key = paras[i].table.as_ref().map(|c| (c.table, c.row, c.col));
            let mut j = i;
            while j + 1 < n && roles[j + 1] == roles[i] && paras[j + 1].table.as_ref().map(|c| (c.table, c.row, c.col)) == key {
                j += 1;
            }
            let container = paras[i]
                .table
                .as_ref()
                .and_then(|c| c.cell_width)
                .map(|w| w - 216)
                .unwrap_or(page_text_w);
            let mut widest = 0.0f32;
            for k in i..=j {
                let t = paras[k].trimmed();
                let t = if styles[k].uppercase == Some(true) && spec.force_uppercase {
                    t.to_uppercase()
                } else {
                    t
                };
                let w = estimate_text_width(&t, styles[k].size.unwrap_or(spec.body_size), styles[k].bold == Some(true));
                widest = widest.max(w);
            }
            let line_w = (widest.min(container as f32 * 0.98) * ratio).max(600.0);
            // đã có đường kẻ vẽ tay (shape) ngay sau? bỏ qua
            let has_shape = paras[i..=j].iter().any(|p| p.has_drawing)
                || paras.get(j + 1).map(|p| p.trimmed().is_empty() && p.has_drawing).unwrap_or(false);
            if !has_shape {
                let indent = ((container as f32 - line_w) / 2.0).round() as i64;
                rules.insert(j, indent);
            }
            i = j + 1;
        }
    }
    let mut inserted = 0;
    let mut idx = 0;
    insert_rules(pkg.body_mut()?, &mut idx, &rules, &mut inserted);

    // --- Trang, lề, số trang ---
    let sections = apply_sections(pkg, spec)?;
    apply_doc_defaults(pkg, spec);

    let mut notes = vec![];
    if spec.page_numbers.enabled {
        notes.push(format!(
            "Đánh số trang {} {}, cỡ {}{}",
            if spec.page_numbers.position == PageNumberPos::Header {
                "ở đầu trang"
            } else {
                "ở cuối trang"
            },
            match spec.page_numbers.align {
                Align::Right => "bên phải",
                Align::Left => "bên trái",
                _ => "chính giữa",
            },
            spec.page_numbers.size,
            if spec.page_numbers.hide_first_page {
                ", ẩn số trang thứ nhất"
            } else {
                ""
            }
        ));
    }
    Ok(FormatReport {
        paragraphs: paras
            .iter()
            .map(|p| ParaRole {
                index: p.index,
                text: p.trimmed(),
                role: roles[p.index],
                in_table: p.table.is_some(),
            })
            .collect(),
        rules_inserted: inserted,
        sections,
        notes,
    })
}

/// Đếm số đoạn trong một nút theo đúng thứ tự duyệt của `walk`.
fn count_paras(e: &Element) -> usize {
    match e.name.as_str() {
        "w:p" => 1,
        "w:tbl" => e
            .elements()
            .filter(|x| x.name == "w:tr")
            .flat_map(|tr| tr.elements().filter(|x| x.name == "w:tc"))
            .map(|tc| tc.elements().map(count_paras).sum::<usize>())
            .sum(),
        "w:sdt" | "w:sdtContent" | "w:customXml" | "w:ins" | "w:smartTag" => e.elements().map(count_paras).sum(),
        _ => 0,
    }
}

/// Văn bản trình bày Nơi nhận và chữ ký bằng các đoạn liền nhau (không dùng bảng):
/// chuyển thành bảng 2 cột không viền — Nơi nhận bên trái, chữ ký bên phải (đúng vị trí NĐ30).
fn build_signature_table(pkg: &mut DocxPackage, spec: &FormatSpec, paras: &[ParaInfo], roles: &mut Vec<Role>) -> Result<bool> {
    let n = paras.len();
    let top = |i: usize| paras[i].table.is_none();
    // khối nơi nhận
    let Some(a0) = (0..n).find(|&i| roles[i] == Role::NoiNhan && top(i)) else {
        return Ok(false);
    };
    let mut a1 = a0;
    while a1 + 1 < n && roles[a1 + 1] == Role::NoiNhanMuc && top(a1 + 1) {
        a1 += 1;
    }
    // khối chữ ký: chức vụ … họ tên (gồm dòng trống xen giữa)
    let is_sig = |r: Role| matches!(r, Role::QuyenHanChucVu | Role::HoTen | Role::DongTrong);
    let find_block = |from: usize, to: usize| -> Option<(usize, usize)> {
        let s = (from..to).find(|&i| roles[i] == Role::QuyenHanChucVu && top(i))?;
        let mut e = s;
        while e + 1 < n && is_sig(roles[e + 1]) && top(e + 1) {
            e += 1;
        }
        while e > s && roles[e] == Role::DongTrong {
            e -= 1;
        }
        Some((s, e))
    };
    // ưu tiên chữ ký ngay sau nơi nhận, nếu không thì ngay trước
    let (b0, b1) = match find_block(a1 + 1, n) {
        Some((s, e)) if (a1 + 1..s).all(|i| roles[i] == Role::DongTrong) => (s, e),
        _ => {
            let mut s = a0;
            while s > 0 && roles[s - 1] == Role::DongTrong {
                s -= 1;
            }
            let mut e = s;
            if e == 0 || !matches!(roles[e - 1], Role::HoTen | Role::QuyenHanChucVu) {
                return Ok(false);
            }
            e -= 1;
            let mut st = e;
            while st > 0 && is_sig(roles[st - 1]) && top(st - 1) {
                st -= 1;
            }
            while roles[st] == Role::DongTrong && st < e {
                st += 1;
            }
            if roles[st] != Role::QuyenHanChucVu {
                return Ok(false);
            }
            (st, e)
        }
    };
    let lo = a0.min(b0);
    let hi = a1.max(b1);
    // mọi đoạn giữa hai khối phải là dòng trống
    for i in lo..=hi {
        if !(a0..=a1).contains(&i) && !(b0..=b1).contains(&i) && roles[i] != Role::DongTrong {
            return Ok(false);
        }
    }
    // tìm vị trí các đoạn trong body.children (chỉ các w:p cấp ngoài cùng)
    let body = pkg.body_mut()?;
    let mut idx = 0usize;
    let mut child_of: std::collections::HashMap<usize, usize> = Default::default();
    for (ci, c) in body.children.iter().enumerate() {
        if let Node::Element(e) = c {
            if e.name == "w:p" {
                child_of.insert(idx, ci);
            }
            idx += count_paras(e);
        }
    }
    if (lo..=hi).any(|i| !child_of.contains_key(&i)) {
        return Ok(false);
    }
    let take = |range: std::ops::RangeInclusive<usize>, body: &Element| -> Vec<Node> {
        range.map(|i| body.children[child_of[&i]].clone()).collect()
    };
    let left: Vec<Node> = take(a0..=a1, body);
    let right: Vec<Node> = take(b0..=b1, body);
    let text_w = mm_to_twips(spec.page.width_mm - spec.page.margin_left_mm - spec.page.margin_right_mm);
    let lw = (text_w as f32 * 0.45) as i64;
    let rw = text_w - lw;
    let cell = |w: i64, content: Vec<Node>| {
        let mut tc = Element::new("w:tc").with_child(
            Element::new("w:tcPr").with_child(Element::new("w:tcW").with_attr("w:w", &w.to_string()).with_attr("w:type", "dxa")),
        );
        tc.children.extend(content);
        tc
    };
    let mut borders = Element::new("w:tblBorders");
    for side in ["w:top", "w:left", "w:bottom", "w:right", "w:insideH", "w:insideV"] {
        borders.children.push(Node::Element(Element::new(side).with_attr("w:val", "nil")));
    }
    let tbl = Element::new("w:tbl")
        .with_child(
            Element::new("w:tblPr")
                .with_child(
                    Element::new("w:tblW")
                        .with_attr("w:w", &text_w.to_string())
                        .with_attr("w:type", "dxa"),
                )
                .with_child(borders)
                .with_child(Element::new("w:tblLayout").with_attr("w:type", "fixed"))
                .with_child(Element::new("w:tblLook").with_attr("w:val", "04A0")),
        )
        .with_child(
            Element::new("w:tblGrid")
                .with_child(Element::new("w:gridCol").with_attr("w:w", &lw.to_string()))
                .with_child(Element::new("w:gridCol").with_attr("w:w", &rw.to_string())),
        )
        .with_child(Element::new("w:tr").with_child(cell(lw, left)).with_child(cell(rw, right)));
    // thay thế trong body: chèn bảng ở vị trí đoạn đầu, xóa các đoạn lo..=hi
    let first = child_of[&lo];
    let remove: std::collections::HashSet<usize> = (lo..=hi).map(|i| child_of[&i]).collect();
    let old = std::mem::take(&mut body.children);
    for (ci, nd) in old.into_iter().enumerate() {
        if ci == first {
            body.children.push(Node::Element(tbl.clone()));
        }
        if !remove.contains(&ci) {
            body.children.push(nd);
        }
    }
    // hoán vị vai trò cho khớp thứ tự mới
    let mut new_roles: Vec<Role> = roles[..lo].to_vec();
    new_roles.extend_from_slice(&roles[a0..=a1]);
    new_roles.extend_from_slice(&roles[b0..=b1]);
    new_roles.extend_from_slice(&roles[hi + 1..]);
    *roles = new_roles;
    Ok(true)
}

const TBLPR_ORDER: &[&str] = &[
    "w:tblStyle",
    "w:tblpPr",
    "w:tblOverlap",
    "w:bidiVisual",
    "w:tblStyleRowBandSize",
    "w:tblStyleColBandSize",
    "w:tblW",
    "w:jc",
    "w:tblCellSpacing",
    "w:tblInd",
    "w:tblBorders",
    "w:shd",
    "w:tblLayout",
    "w:tblCellMar",
    "w:tblLook",
    "w:tblCaption",
    "w:tblDescription",
    "w:tblPrChange",
];
const TCPR_ORDER: &[&str] = &[
    "w:cnfStyle",
    "w:tcW",
    "w:gridSpan",
    "w:hMerge",
    "w:vMerge",
    "w:tcBorders",
    "w:shd",
    "w:noWrap",
    "w:tcMar",
    "w:textDirection",
    "w:tcFitText",
    "w:vAlign",
    "w:hideMark",
];

/// Bảng tiêu đề (chứa Quốc hiệu) và bảng chữ ký: bỏ viền; bảng tiêu đề chia cột hợp lý để Quốc hiệu không xuống dòng.
fn adjust_tables(pkg: &mut DocxPackage, spec: &FormatSpec, paras: &[ParaInfo], roles: &[Role]) -> Result<()> {
    let mut header = HashSet::new();
    let mut sign = HashSet::new();
    let mut qh_width = 0.0f32;
    for p in paras {
        if let Some(t) = &p.table {
            match roles[p.index] {
                Role::QuocHieu => {
                    header.insert(t.table);
                    let st = spec.effective(Role::QuocHieu);
                    qh_width = estimate_text_width(&p.trimmed().to_uppercase(), st.size.unwrap_or(13.0), true);
                }
                Role::NoiNhan | Role::QuyenHanChucVu | Role::HoTen => {
                    sign.insert(t.table);
                }
                _ => {}
            }
        }
    }
    let text_w = mm_to_twips(spec.page.width_mm - spec.page.margin_left_mm - spec.page.margin_right_mm);
    let no_borders = || {
        let mut b = Element::new("w:tblBorders");
        for side in ["w:top", "w:left", "w:bottom", "w:right", "w:insideH", "w:insideV"] {
            b.children.push(Node::Element(Element::new(side).with_attr("w:val", "nil")));
        }
        b
    };
    let mut ti = 0usize;
    fn tables<'a>(el: &'a mut Element, out: &mut Vec<&'a mut Element>) {
        for c in el.elements_mut() {
            if c.name == "w:tbl" {
                out.push(c);
            } else if matches!(c.name.as_str(), "w:sdt" | "w:sdtContent" | "w:customXml") {
                tables(c, out);
            }
        }
    }
    let mut list = vec![];
    tables(pkg.body_mut()?, &mut list);
    for tbl in list {
        let idx = ti;
        ti += 1;
        let is_header = header.contains(&idx);
        if !is_header && !sign.contains(&idx) {
            continue;
        }
        {
            let pr = tbl.ensure_first_child("w:tblPr");
            pr.set_ordered_child(no_borders(), TBLPR_ORDER);
        }
        let n_grid = tbl
            .child("w:tblGrid")
            .map(|g| g.elements().filter(|e| e.name == "w:gridCol").count())
            .unwrap_or(0);
        let widths: Option<Vec<i64>> = if is_header && n_grid == 2 {
            // bảng tiêu đề được phép rộng hơn vùng chữ 1 cm mỗi bên (như mẫu NĐ30)
            let total = text_w + 1134;
            let right = ((qh_width + 300.0) as i64).max((total as f32 * 0.55) as i64).min(total - 3500);
            Some(vec![total - right, right])
        } else {
            None
        };
        if let Some(w) = &widths {
            let pr = tbl.ensure_first_child("w:tblPr");
            pr.set_ordered_child(
                Element::new("w:tblW")
                    .with_attr("w:w", &w.iter().sum::<i64>().to_string())
                    .with_attr("w:type", "dxa"),
                TBLPR_ORDER,
            );
            pr.set_ordered_child(Element::new("w:jc").with_attr("w:val", "center"), TBLPR_ORDER);
            pr.remove_children("w:tblInd");
            pr.set_ordered_child(Element::new("w:tblLayout").with_attr("w:type", "fixed"), TBLPR_ORDER);
            if let Some(g) = tbl.child_mut("w:tblGrid") {
                for (k, gc) in g.elements_mut().filter(|e| e.name == "w:gridCol").enumerate() {
                    gc.set_attr("w:w", &w[k].to_string());
                }
            }
        }
        for tr in tbl.elements_mut().filter(|e| e.name == "w:tr") {
            let cells: Vec<&mut Element> = tr.elements_mut().filter(|e| e.name == "w:tc").collect();
            let n = cells.len();
            for (k, tc) in cells.into_iter().enumerate() {
                let pr = tc.ensure_first_child("w:tcPr");
                pr.remove_children("w:tcBorders");
                if let Some(w) = &widths {
                    if n == 2 && !pr.has_child("w:gridSpan") {
                        pr.set_ordered_child(
                            Element::new("w:tcW").with_attr("w:w", &w[k].to_string()).with_attr("w:type", "dxa"),
                            TCPR_ORDER,
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

fn page_number_part(spec: &FormatSpec, footer: bool, empty: bool) -> String {
    let root = if footer { "w:ftr" } else { "w:hdr" };
    let f = crate::xml::escape_attr(&spec.font_family);
    let sz = half_points(spec.page_numbers.size);
    let jc = spec.page_numbers.align.ooxml().unwrap_or("center");
    let rpr = format!(
        r#"<w:rPr><w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:cs="{f}" w:eastAsia="{f}"/><w:sz w:val="{sz}"/><w:szCs w:val="{sz}"/></w:rPr>"#
    );
    let body = if empty {
        format!(r#"<w:p><w:pPr><w:jc w:val="{jc}"/>{rpr}</w:pPr></w:p>"#)
    } else {
        format!(
            r#"<w:p><w:pPr><w:jc w:val="{jc}"/>{rpr}</w:pPr><w:r>{rpr}<w:fldChar w:fldCharType="begin"/></w:r><w:r>{rpr}<w:instrText xml:space="preserve"> PAGE </w:instrText></w:r><w:r>{rpr}<w:fldChar w:fldCharType="separate"/></w:r><w:r>{rpr}<w:t>2</w:t></w:r><w:r>{rpr}<w:fldChar w:fldCharType="end"/></w:r></w:p>"#
        )
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<{root} xmlns:w=\"{NS_W}\" xmlns:r=\"{NS_R}\">{body}</{root}>"
    )
}

fn apply_sections(pkg: &mut DocxPackage, spec: &FormatSpec) -> Result<usize> {
    let pn = spec.page_numbers.clone();
    let mut refs: Option<(String, Option<String>, bool)> = None;
    if pn.enabled {
        let footer = pn.position == PageNumberPos::Footer;
        let (name, rel, ct, tag) = if footer {
            ("footer_vb_page.xml", REL_FOOTER, CT_FOOTER, "w:footerReference")
        } else {
            ("header_vb_page.xml", REL_HEADER, CT_HEADER, "w:headerReference")
        };
        pkg.set_part(&format!("word/{name}"), page_number_part(spec, footer, false).into_bytes());
        pkg.add_content_override(&format!("/word/{name}"), ct)?;
        let id = pkg.add_document_rel(rel, name)?;
        let first_id = if pn.hide_first_page {
            let fname = if footer { "footer_vb_first.xml" } else { "header_vb_first.xml" };
            pkg.set_part(&format!("word/{fname}"), page_number_part(spec, footer, true).into_bytes());
            pkg.add_content_override(&format!("/word/{fname}"), ct)?;
            Some(pkg.add_document_rel(rel, fname)?)
        } else {
            None
        };
        refs = Some((id, first_id, footer));
        let _ = tag;
        if pkg.document.root.attr("xmlns:r").is_none() {
            pkg.document.root.set_attr("xmlns:r", NS_R);
        }
    }

    let page = spec.page.clone();
    let mut count = 0usize;
    let mut fix = |sect: &mut Element| {
        count += 1;
        let landscape = sect
            .child("w:pgSz")
            .and_then(|s| s.attr("w:orient"))
            .map(|o| o == "landscape")
            .unwrap_or(false);
        let (w, h) = (mm_to_twips(page.width_mm), mm_to_twips(page.height_mm));
        let mut sz = Element::new("w:pgSz");
        if landscape {
            sz.set_attr("w:w", &h.to_string());
            sz.set_attr("w:h", &w.to_string());
            sz.set_attr("w:orient", "landscape");
        } else {
            sz.set_attr("w:w", &w.to_string());
            sz.set_attr("w:h", &h.to_string());
        }
        sect.set_ordered_child(sz, SECT_ORDER);
        let mar = Element::new("w:pgMar")
            .with_attr("w:top", &mm_to_twips(page.margin_top_mm).to_string())
            .with_attr("w:right", &mm_to_twips(page.margin_right_mm).to_string())
            .with_attr("w:bottom", &mm_to_twips(page.margin_bottom_mm).to_string())
            .with_attr("w:left", &mm_to_twips(page.margin_left_mm).to_string())
            .with_attr("w:header", &mm_to_twips(page.header_distance_mm).to_string())
            .with_attr("w:footer", &mm_to_twips(page.footer_distance_mm).to_string())
            .with_attr("w:gutter", "0");
        sect.set_ordered_child(mar, SECT_ORDER);
        if let Some((id, first, footer)) = &refs {
            let tag = if *footer { "w:footerReference" } else { "w:headerReference" };
            sect.children.retain(|n| {
                !matches!(n, Node::Element(e) if e.name == tag
                    && matches!(e.attr("w:type").as_deref(), Some("default") | Some("first")))
            });
            let mut new_refs = vec![Node::Element(
                Element::new(tag).with_attr("w:type", "default").with_attr("r:id", id),
            )];
            if let Some(f) = first {
                new_refs.push(Node::Element(Element::new(tag).with_attr("w:type", "first").with_attr("r:id", f)));
            }
            // headerReference/footerReference phải đứng đầu sectPr (header trước footer)
            let pos = if *footer {
                sect.children
                    .iter()
                    .rposition(|n| matches!(n, Node::Element(e) if e.name == "w:headerReference"))
                    .map(|p| p + 1)
                    .unwrap_or(0)
            } else {
                0
            };
            for (k, r) in new_refs.into_iter().enumerate() {
                sect.children.insert(pos + k, r);
            }
            if first.is_some() {
                sect.set_ordered_child(Element::new("w:titlePg"), SECT_ORDER);
            } else {
                sect.remove_children("w:titlePg");
            }
        }
    };
    let body = pkg.body_mut()?;
    fn visit(el: &mut Element, f: &mut dyn FnMut(&mut Element)) {
        for c in el.elements_mut() {
            if c.name == "w:sectPr" {
                f(c);
            } else if matches!(c.name.as_str(), "w:p" | "w:pPr" | "w:sdt" | "w:sdtContent") {
                visit(c, f);
            }
        }
    }
    if !body.has_child("w:sectPr") {
        body.children.push(Node::Element(Element::new("w:sectPr")));
    }
    visit(body, &mut fix);
    Ok(count)
}

fn apply_doc_defaults(pkg: &mut DocxPackage, spec: &FormatSpec) {
    let Some(styles) = pkg.styles.as_mut() else { return };
    let root = &mut styles.root;
    let dd = root.ensure_first_child("w:docDefaults");
    let rd = dd.ensure_first_child("w:rPrDefault");
    let rpr = rd.ensure_child("w:rPr");
    let f = &spec.font_family;
    rpr.set_ordered_child(
        Element::new("w:rFonts")
            .with_attr("w:ascii", f)
            .with_attr("w:hAnsi", f)
            .with_attr("w:cs", f)
            .with_attr("w:eastAsia", f),
        RPR_ORDER,
    );
    rpr.set_ordered_child(Element::new("w:sz").with_attr("w:val", &half_points(spec.body_size)), RPR_ORDER);
    rpr.set_ordered_child(Element::new("w:szCs").with_attr("w:val", &half_points(spec.body_size)), RPR_ORDER);
}
