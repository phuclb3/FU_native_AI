//! Bảng tính: ô, kiểu ô, nhiều trang, tính lại công thức, đọc/ghi .xlsx và .csv.

use super::formula::{self, col_name, parse_cell, Ctx, Expr, Value};
use super::pkg::{esc, esc_attr, hex, parse_hex, write_zip, Package, XML_HEAD};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum HAlign {
    #[default]
    Auto,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum NumFmt {
    #[default]
    General,
    /// 1.234
    Integer,
    /// 1.234,56
    Decimal2,
    /// 12%
    Percent,
    /// 1.234 ₫
    Vnd,
    /// dd/mm/yyyy
    Date,
    Text,
}

impl NumFmt {
    pub const ALL: [NumFmt; 7] = [
        NumFmt::General,
        NumFmt::Integer,
        NumFmt::Decimal2,
        NumFmt::Percent,
        NumFmt::Vnd,
        NumFmt::Date,
        NumFmt::Text,
    ];
    pub fn label(self) -> &'static str {
        match self {
            NumFmt::General => "Chung",
            NumFmt::Integer => "Số nguyên 1.234",
            NumFmt::Decimal2 => "Số thập phân 1.234,56",
            NumFmt::Percent => "Phần trăm %",
            NumFmt::Vnd => "Tiền đồng ₫",
            NumFmt::Date => "Ngày dd/mm/yyyy",
            NumFmt::Text => "Văn bản",
        }
    }
    pub fn code(self) -> Option<&'static str> {
        match self {
            NumFmt::General => None,
            NumFmt::Integer => Some("#,##0"),
            NumFmt::Decimal2 => Some("#,##0.00"),
            NumFmt::Percent => Some("0%"),
            NumFmt::Vnd => Some("#,##0 \"₫\""),
            NumFmt::Date => Some("dd/mm/yyyy"),
            NumFmt::Text => Some("@"),
        }
    }
    pub fn from_code(c: &str) -> NumFmt {
        let l = c.to_lowercase();
        if l == "@" {
            NumFmt::Text
        } else if l.contains('%') {
            NumFmt::Percent
        } else if l.contains("yy") || l.contains("dd") || l.contains("mmm") || l.contains("d/m") || l.contains("m/d") {
            NumFmt::Date
        } else if l.contains('₫') || l.contains("vnd") || l.contains("đ") {
            NumFmt::Vnd
        } else if l.contains(".00") || l.contains("0.0") || l.contains(",00") {
            NumFmt::Decimal2
        } else if l.contains('0') || l.contains('#') {
            NumFmt::Integer
        } else {
            NumFmt::General
        }
    }
    fn from_builtin(id: u32) -> NumFmt {
        match id {
            1 | 3 | 37 | 38 => NumFmt::Integer,
            2 | 4 | 39 | 40 => NumFmt::Decimal2,
            9 | 10 => NumFmt::Percent,
            14..=17 | 22 => NumFmt::Date,
            49 => NumFmt::Text,
            _ => NumFmt::General,
        }
    }
    /// Hiển thị số theo kiểu Việt Nam: dấu chấm ngăn nghìn, dấu phẩy thập phân.
    pub fn format(self, x: f64) -> String {
        fn group(n: f64, decimals: usize) -> String {
            let s = format!("{:.*}", decimals, n.abs());
            let (int, frac) = s
                .split_once('.')
                .map(|(a, b)| (a.to_string(), Some(b.to_string())))
                .unwrap_or((s.clone(), None));
            let mut out = String::new();
            for (i, c) in int.chars().enumerate() {
                if i > 0 && (int.len() - i) % 3 == 0 {
                    out.push('.');
                }
                out.push(c);
            }
            if let Some(f) = frac {
                out.push(',');
                out.push_str(&f);
            }
            if n < 0.0 && out.chars().any(|c| c != '0' && c != '.' && c != ',') {
                format!("-{out}")
            } else {
                out
            }
        }
        match self {
            NumFmt::General | NumFmt::Text => {
                let g = formula::fmt_general(x);
                g.replace('.', ",")
            }
            NumFmt::Integer => group(x.round(), 0),
            NumFmt::Decimal2 => group(x, 2),
            NumFmt::Percent => format!("{}%", formula::fmt_general((x * 100.0 * 100.0).round() / 100.0).replace('.', ",")),
            NumFmt::Vnd => format!("{} ₫", group(x.round(), 0)),
            NumFmt::Date => formula::from_serial(x)
                .map(|d| d.format("%d/%m/%Y").to_string())
                .unwrap_or_else(|| "#####".into()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct CellStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub color: Option<[u8; 3]>,
    pub fill: Option<[u8; 3]>,
    pub align: HAlign,
    pub fmt: NumFmt,
    pub border: bool,
    pub wrap: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Cell {
    /// nội dung gõ vào (bắt đầu bằng "=" là công thức)
    pub input: String,
    pub style: CellStyle,
}

impl Cell {
    pub fn is_formula(&self) -> bool {
        self.input.starts_with('=') && self.input.len() > 1
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub name: String,
    pub cells: BTreeMap<(u32, u32), Cell>,
    /// độ rộng cột (điểm ảnh)
    pub col_w: BTreeMap<u32, f32>,
    #[serde(skip)]
    pub values: HashMap<(u32, u32), Value>,
}

pub const DEFAULT_COL_W: f32 = 96.0;

impl Sheet {
    pub fn new(name: &str) -> Self {
        Sheet {
            name: name.into(),
            cells: BTreeMap::new(),
            col_w: BTreeMap::new(),
            values: HashMap::new(),
        }
    }
    pub fn col_width(&self, c: u32) -> f32 {
        self.col_w.get(&c).copied().unwrap_or(DEFAULT_COL_W)
    }
    pub fn input(&self, r: u32, c: u32) -> &str {
        self.cells.get(&(r, c)).map(|x| x.input.as_str()).unwrap_or("")
    }
    pub fn style(&self, r: u32, c: u32) -> CellStyle {
        self.cells.get(&(r, c)).map(|x| x.style).unwrap_or_default()
    }
    pub fn set(&mut self, r: u32, c: u32, input: &str) {
        if input.is_empty() {
            if let Some(x) = self.cells.get_mut(&(r, c)) {
                x.input.clear();
                if x.style == CellStyle::default() {
                    self.cells.remove(&(r, c));
                }
            }
            return;
        }
        let e = self.cells.entry((r, c)).or_default();
        e.input = input.to_string();
        // ngày gõ tay → tự đặt định dạng ngày
        if e.style.fmt == NumFmt::General && formula::parse_date(input).is_some() && input.contains(['/', '-']) {
            e.style.fmt = NumFmt::Date;
        }
        if e.style.fmt == NumFmt::General && input.trim().ends_with('%') && formula::parse_number(input).is_some() {
            e.style.fmt = NumFmt::Percent;
        }
    }
    pub fn style_mut(&mut self, r: u32, c: u32) -> &mut CellStyle {
        &mut self.cells.entry((r, c)).or_default().style
    }
    pub fn value(&self, r: u32, c: u32) -> Value {
        self.values.get(&(r, c)).cloned().unwrap_or(Value::Empty)
    }
    /// Chuỗi hiển thị của ô.
    pub fn display(&self, r: u32, c: u32) -> String {
        let st = self.style(r, c);
        match self.value(r, c) {
            Value::Num(n) => st.fmt.format(n),
            Value::Bool(b) => {
                if b {
                    "TRUE".into()
                } else {
                    "FALSE".into()
                }
            }
            v => v.text(),
        }
    }
    /// Hàng/cột cuối có dữ liệu.
    pub fn used(&self) -> (u32, u32) {
        let mut mr = 0;
        let mut mc = 0;
        for ((r, c), cell) in &self.cells {
            if !cell.input.is_empty() {
                mr = mr.max(*r);
                mc = mc.max(*c);
            }
        }
        (mr, mc)
    }

    // ------------------------------------------------------------ thao tác hàng/cột

    fn remap(&mut self, f: impl Fn(u32, u32) -> Option<(u32, u32)>, shift: (i64, i64, u32, u32)) {
        // shift = (dr, dc, từ hàng, từ cột) để sửa công thức
        let old = std::mem::take(&mut self.cells);
        for ((r, c), mut cell) in old {
            if let Some(k) = f(r, c) {
                if cell.is_formula() {
                    cell.input = shift_refs_after(&cell.input, shift);
                }
                self.cells.insert(k, cell);
            }
        }
    }
    pub fn insert_row(&mut self, at: u32) {
        self.remap(|r, c| Some((if r >= at { r + 1 } else { r }, c)), (1, 0, at, 0));
    }
    pub fn delete_row(&mut self, at: u32) {
        self.remap(
            |r, c| if r == at { None } else { Some((if r > at { r - 1 } else { r }, c)) },
            (-1, 0, at + 1, 0),
        );
    }
    pub fn insert_col(&mut self, at: u32) {
        self.remap(|r, c| Some((r, if c >= at { c + 1 } else { c })), (0, 1, 0, at));
        let w: BTreeMap<u32, f32> = self.col_w.iter().map(|(c, w)| (if *c >= at { c + 1 } else { *c }, *w)).collect();
        self.col_w = w;
    }
    pub fn delete_col(&mut self, at: u32) {
        self.remap(
            |r, c| if c == at { None } else { Some((r, if c > at { c - 1 } else { c })) },
            (0, -1, 0, at + 1),
        );
        let w: BTreeMap<u32, f32> = self
            .col_w
            .iter()
            .filter(|(c, _)| **c != at)
            .map(|(c, w)| (if *c > at { c - 1 } else { *c }, *w))
            .collect();
        self.col_w = w;
    }
    /// Sắp xếp các hàng r1..=r2 theo cột `key` (giữ nguyên hàng tiêu đề nếu ngoài vùng).
    pub fn sort_rows(&mut self, r1: u32, r2: u32, c1: u32, c2: u32, key: u32, asc: bool) {
        let mut rows: Vec<(Value, Vec<Option<Cell>>)> = (r1..=r2)
            .map(|r| (self.value(r, key), (c1..=c2).map(|c| self.cells.get(&(r, c)).cloned()).collect()))
            .collect();
        rows.sort_by(|a, b| {
            let o = match (&a.0, &b.0) {
                (Value::Num(x), Value::Num(y)) => x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal),
                (Value::Empty, Value::Empty) => std::cmp::Ordering::Equal,
                (Value::Empty, _) => return std::cmp::Ordering::Greater,
                (_, Value::Empty) => return std::cmp::Ordering::Less,
                (Value::Num(_), _) => std::cmp::Ordering::Less,
                (_, Value::Num(_)) => std::cmp::Ordering::Greater,
                (x, y) => vi_key(&x.text()).cmp(&vi_key(&y.text())),
            };
            if asc {
                o
            } else {
                o.reverse()
            }
        });
        for (i, (_, cells)) in rows.into_iter().enumerate() {
            let r = r1 + i as u32;
            for (j, cell) in cells.into_iter().enumerate() {
                let c = c1 + j as u32;
                match cell {
                    Some(x) => {
                        self.cells.insert((r, c), x);
                    }
                    None => {
                        self.cells.remove(&(r, c));
                    }
                }
            }
        }
    }
    /// Chép ô (công thức được dịch tham chiếu tương đối).
    pub fn copy_cell(&mut self, from: (u32, u32), to: (u32, u32)) {
        let Some(mut cell) = self.cells.get(&from).cloned() else {
            self.cells.remove(&to);
            return;
        };
        if cell.is_formula() {
            cell.input = formula::shift_formula(&cell.input, to.0 as i64 - from.0 as i64, to.1 as i64 - from.1 as i64);
        }
        self.cells.insert(to, cell);
    }
}

/// Khóa sắp xếp tiếng Việt (bỏ dấu, rồi so dấu).
fn vi_key(s: &str) -> (String, String) {
    (crate::workflow::extract::fold(s), s.to_lowercase())
}

/// Dịch tham chiếu nằm sau hàng/cột chèn/xóa.
fn shift_refs_after(src: &str, (dr, dc, from_r, from_c): (i64, i64, u32, u32)) -> String {
    let re = regex::Regex::new(r#"("[^"]*")|(\$?)([A-Za-z]{1,3})(\$?)(\d{1,7})\b"#).unwrap();
    let body = src.trim_start_matches('=');
    let out = re.replace_all(body, |c: &regex::Captures| {
        if let Some(s) = c.get(1) {
            return s.as_str().to_string();
        }
        let whole = c.get(0).unwrap();
        if body[whole.end()..].starts_with('(') {
            return whole.as_str().to_string();
        }
        let Some((r, col)) = parse_cell(&format!("{}{}", &c[3], &c[5])) else {
            return whole.as_str().to_string();
        };
        let nr = if dr != 0 && r >= from_r { r as i64 + dr } else { r as i64 };
        let nc = if dc != 0 && col >= from_c { col as i64 + dc } else { col as i64 };
        if nr < 0 || nc < 0 {
            return "#REF!".into();
        }
        format!("{}{}{}{}", &c[2], col_name(nc as u32), &c[4], nr + 1)
    });
    format!("={out}")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workbook {
    pub sheets: Vec<Sheet>,
}

impl Default for Workbook {
    fn default() -> Self {
        Workbook {
            sheets: vec![Sheet::new("Trang1")],
        }
    }
}

struct EvalCtx<'a> {
    wb: &'a Workbook,
    cur: usize,
    cache: HashMap<(usize, u32, u32), Value>,
    visiting: HashSet<(usize, u32, u32)>,
    parsed: HashMap<(usize, u32, u32), Expr>,
}

impl EvalCtx<'_> {
    fn sheet_idx(&self, name: Option<&str>) -> Option<usize> {
        match name {
            None => Some(self.cur),
            Some(n) => self.wb.sheets.iter().position(|s| s.name.eq_ignore_ascii_case(n)),
        }
    }
    fn compute(&mut self, si: usize, r: u32, c: u32) -> Value {
        if let Some(v) = self.cache.get(&(si, r, c)) {
            return v.clone();
        }
        let Some(cell) = self.wb.sheets[si].cells.get(&(r, c)) else {
            return Value::Empty;
        };
        let v = if cell.is_formula() {
            if !self.visiting.insert((si, r, c)) {
                return Value::Err("#CIRC!");
            }
            let e = self.parsed.entry((si, r, c)).or_insert_with(|| formula::parse(&cell.input)).clone();
            let saved = self.cur;
            self.cur = si;
            let v = formula::eval(self, &e);
            self.cur = saved;
            self.visiting.remove(&(si, r, c));
            v
        } else {
            literal(&cell.input, cell.style.fmt)
        };
        self.cache.insert((si, r, c), v.clone());
        v
    }
}

impl Ctx for EvalCtx<'_> {
    fn get(&mut self, sheet: Option<&str>, r: u32, c: u32) -> Value {
        match self.sheet_idx(sheet) {
            Some(i) => self.compute(i, r, c),
            None => Value::Err("#REF!"),
        }
    }
    fn extent(&self, sheet: Option<&str>) -> (u32, u32) {
        self.sheet_idx(sheet).map(|i| self.wb.sheets[i].used()).unwrap_or((0, 0))
    }
}

/// Giá trị của nội dung không phải công thức.
pub fn literal(input: &str, fmt: NumFmt) -> Value {
    let t = input.trim();
    if t.is_empty() {
        return Value::Empty;
    }
    if fmt == NumFmt::Text || t.starts_with('\'') {
        return Value::Text(t.trim_start_matches('\'').to_string());
    }
    if let Some(n) = formula::parse_number(t) {
        // số điện thoại / mã có số 0 đầu → giữ chữ
        if t.len() > 1 && t.starts_with('0') && !t.starts_with("0.") && !t.starts_with("0,") && t.chars().all(|c| c.is_ascii_digit()) {
            return Value::Text(t.to_string());
        }
        return Value::Num(n);
    }
    if let Some(d) = formula::parse_date(t) {
        return Value::Num(d);
    }
    match t.to_uppercase().as_str() {
        "TRUE" => Value::Bool(true),
        "FALSE" => Value::Bool(false),
        _ => Value::Text(t.to_string()),
    }
}

impl Workbook {
    pub fn recalc(&mut self) {
        let results: Vec<HashMap<(u32, u32), Value>> = {
            let mut cx = EvalCtx {
                wb: self,
                cur: 0,
                cache: HashMap::new(),
                visiting: HashSet::new(),
                parsed: HashMap::new(),
            };
            (0..self.sheets.len())
                .map(|si| {
                    let keys: Vec<(u32, u32)> = self.sheets[si].cells.keys().copied().collect();
                    keys.into_iter().map(|(r, c)| ((r, c), cx.compute(si, r, c))).collect()
                })
                .collect()
        };
        for (s, v) in self.sheets.iter_mut().zip(results) {
            s.values = v;
        }
    }

    /// Tính thử một công thức trên trang `si` (không lưu).
    pub fn eval_formula(&self, si: usize, f: &str) -> Value {
        let mut cx = EvalCtx {
            wb: self,
            cur: si,
            cache: HashMap::new(),
            visiting: HashSet::new(),
            parsed: HashMap::new(),
        };
        formula::eval(&mut cx, &formula::parse(f))
    }

    pub fn unique_name(&self, base: &str) -> String {
        let mut i = self.sheets.len() + 1;
        loop {
            let n = format!("{base}{i}");
            if !self.sheets.iter().any(|s| s.name == n) {
                return n;
            }
            i += 1;
        }
    }

    // ------------------------------------------------------------ mở

    pub fn open(path: &Path) -> Result<Self> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mut wb = match ext.as_str() {
            "csv" | "txt" => Self::from_csv(
                &std::fs::read_to_string(path)?,
                path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or("Trang1".into()),
            ),
            "xls" | "ods" => {
                let out = std::env::temp_dir().join(format!("fuai-xls-{}.xlsx", std::process::id()));
                crate::convert::convert_with_office(path, &out, "xlsx")?;
                Self::from_xlsx(&std::fs::read(&out)?)?
            }
            _ => Self::from_xlsx(&std::fs::read(path)?)?,
        };
        wb.recalc();
        Ok(wb)
    }

    pub fn from_csv(s: &str, name: String) -> Self {
        let delim = {
            let first = s.lines().next().unwrap_or("");
            [',', ';', '\t']
                .into_iter()
                .max_by_key(|d| first.matches(*d).count())
                .unwrap_or(',')
        };
        let mut sh = Sheet::new(&name);
        for (r, row) in parse_csv(s.trim_start_matches('\u{feff}'), delim).into_iter().enumerate() {
            for (c, v) in row.into_iter().enumerate() {
                if !v.is_empty() {
                    sh.set(r as u32, c as u32, &v);
                }
            }
        }
        Workbook { sheets: vec![sh] }
    }

    pub fn from_xlsx(bytes: &[u8]) -> Result<Self> {
        let pkg = Package::from_bytes(bytes)?;
        let wbx = pkg.xml("xl/workbook.xml").ok_or_else(|| anyhow!("Không phải tệp Excel (.xlsx)"))?;
        let rels = pkg.rels("xl/workbook.xml");
        // chuỗi dùng chung
        let mut shared: Vec<String> = vec![];
        if let Some(ss) = pkg.xml("xl/sharedStrings.xml") {
            for si in ss.root.elements().filter(|e| e.name == "si") {
                let mut ts = vec![];
                si.find_all("t", &mut ts);
                // bỏ phần phiên âm (rPh)
                let mut s = String::new();
                for t in ts {
                    s.push_str(&t.text());
                }
                if let Some(rph) = si.child("rPh") {
                    let mut x = vec![];
                    rph.find_all("t", &mut x);
                    for t in x {
                        let tt = t.text();
                        if let Some(p) = s.rfind(&tt) {
                            s.replace_range(p..p + tt.len(), "");
                        }
                    }
                }
                shared.push(s);
            }
        }
        let styles = read_styles(&pkg);
        let mut wb = Workbook { sheets: vec![] };
        let mut sheet_list = vec![];
        if let Some(sheets) = wbx.root.child("sheets") {
            for s in sheets.elements().filter(|e| e.name == "sheet") {
                let name = crate::xml::unescape(&s.attr("name").unwrap_or_default());
                let rid = s.attr("r:id").unwrap_or_default();
                if let Some(t) = rels.iter().find(|r| r.0 == rid) {
                    sheet_list.push((name, t.2.clone()));
                }
            }
        }
        for (name, part) in sheet_list {
            let Some(x) = pkg.xml(&part) else { continue };
            let mut sh = Sheet::new(&name);
            if let Some(cols) = x.root.child("cols") {
                for col in cols.elements().filter(|e| e.name == "col") {
                    let (Some(a), Some(b), Some(w)) = (
                        col.attr("min").and_then(|v| v.parse::<u32>().ok()),
                        col.attr("max").and_then(|v| v.parse::<u32>().ok()),
                        col.attr("width").and_then(|v| v.parse::<f32>().ok()),
                    ) else {
                        continue;
                    };
                    for c in a..=b.min(a + 200) {
                        sh.col_w.insert(c - 1, (w * 7.0 + 5.0).clamp(24.0, 600.0));
                    }
                }
            }
            let mut shared_f: HashMap<String, (String, u32, u32)> = HashMap::new();
            if let Some(data) = x.root.child("sheetData") {
                for row in data.elements().filter(|e| e.name == "row") {
                    for c in row.elements().filter(|e| e.name == "c") {
                        let Some((r, col)) = c.attr("r").and_then(|a| parse_cell(&a)) else {
                            continue;
                        };
                        let t = c.attr("t").unwrap_or_default();
                        let st = c
                            .attr("s")
                            .and_then(|v| v.parse::<usize>().ok())
                            .and_then(|i| styles.get(i).copied())
                            .unwrap_or_default();
                        let v = c.child("v").map(|v| v.text()).unwrap_or_default();
                        let mut input = match t.as_str() {
                            "s" => v.parse::<usize>().ok().and_then(|i| shared.get(i).cloned()).unwrap_or_default(),
                            "inlineStr" => {
                                let mut ts = vec![];
                                c.find_all("t", &mut ts);
                                ts.iter().map(|t| t.text()).collect()
                            }
                            "b" => {
                                if v == "1" {
                                    "TRUE".into()
                                } else {
                                    "FALSE".into()
                                }
                            }
                            "str" | "e" => v.clone(),
                            _ => {
                                if st.fmt == NumFmt::Date {
                                    v.parse::<f64>()
                                        .ok()
                                        .and_then(formula::from_serial)
                                        .map(|d| d.format("%d/%m/%Y").to_string())
                                        .unwrap_or(v.clone())
                                } else {
                                    v.clone()
                                }
                            }
                        };
                        if let Some(f) = c.child("f") {
                            let ft = f.text();
                            let si = f.attr("si");
                            if !ft.is_empty() {
                                input = format!("={ft}");
                                if let Some(si) = si {
                                    shared_f.insert(si, (input.clone(), r, col));
                                }
                            } else if let Some((base, br, bc)) = si.and_then(|s| shared_f.get(&s)) {
                                input = formula::shift_formula(base, r as i64 - *br as i64, col as i64 - *bc as i64);
                            }
                        }
                        if !input.is_empty() || st != CellStyle::default() {
                            sh.cells.insert((r, col), Cell { input, style: st });
                        }
                    }
                }
            }
            wb.sheets.push(sh);
        }
        if wb.sheets.is_empty() {
            wb.sheets.push(Sheet::new("Trang1"));
        }
        Ok(wb)
    }

    // ------------------------------------------------------------ lưu

    pub fn save(&mut self, path: &Path) -> Result<()> {
        self.recalc();
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "csv" {
            let sh = &self.sheets[0];
            let (mr, mc) = sh.used();
            let mut s = String::from("\u{feff}");
            for r in 0..=mr {
                let row: Vec<String> = (0..=mc)
                    .map(|c| {
                        let v = sh.value(r, c).text();
                        if v.contains([',', '"', '\n']) {
                            format!("\"{}\"", v.replace('"', "\"\""))
                        } else {
                            v
                        }
                    })
                    .collect();
                s.push_str(&row.join(","));
                s.push_str("\r\n");
            }
            std::fs::write(path, s)?;
            return Ok(());
        }
        if ext == "pdf" {
            let tmp = std::env::temp_dir().join(format!("fuai-sheet-{}.xlsx", std::process::id()));
            write_zip(&tmp, &self.to_entries())?;
            crate::convert::convert_with_office(&tmp, path, "pdf")?;
            let _ = std::fs::remove_file(&tmp);
            return Ok(());
        }
        write_zip(path, &self.to_entries())
    }

    pub fn to_xlsx_bytes(&mut self) -> Result<Vec<u8>> {
        self.recalc();
        let tmp = std::env::temp_dir().join(format!("fuai-x-{}-{}.xlsx", std::process::id(), crate::workflow::new_id()));
        write_zip(&tmp, &self.to_entries())?;
        let b = std::fs::read(&tmp)?;
        let _ = std::fs::remove_file(&tmp);
        Ok(b)
    }

    fn to_entries(&self) -> Vec<(String, Vec<u8>)> {
        // bảng kiểu: mỗi CellStyle khác nhau → một xf
        let mut xfs: Vec<CellStyle> = vec![CellStyle::default()];
        for s in &self.sheets {
            for c in s.cells.values() {
                if !xfs.contains(&c.style) {
                    xfs.push(c.style);
                }
            }
        }
        let mut entries = vec![];
        let mut sheet_rels = String::new();
        let mut sheet_tags = String::new();
        let mut overrides = String::new();
        for (i, s) in self.sheets.iter().enumerate() {
            let n = i + 1;
            sheet_tags.push_str(&format!("<sheet name=\"{}\" sheetId=\"{n}\" r:id=\"rId{n}\"/>", esc_attr(&s.name)));
            sheet_rels.push_str(&format!(
                "<Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{n}.xml\"/>"
            ));
            overrides.push_str(&format!(
                "<Override PartName=\"/xl/worksheets/sheet{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
            ));
            let mut x = format!("{XML_HEAD}<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">");
            let (mr, mc) = s.used();
            x.push_str(&format!("<dimension ref=\"A1:{}\"/>", formula::cell_name(mr, mc)));
            if i == 0 {
                x.push_str("<sheetViews><sheetView workbookViewId=\"0\" tabSelected=\"1\"/></sheetViews>");
            }
            x.push_str("<sheetFormatPr defaultRowHeight=\"15\"/>");
            if !s.col_w.is_empty() {
                x.push_str("<cols>");
                for (c, w) in &s.col_w {
                    x.push_str(&format!(
                        "<col min=\"{0}\" max=\"{0}\" width=\"{1:.2}\" customWidth=\"1\"/>",
                        c + 1,
                        ((w - 5.0) / 7.0).max(1.0)
                    ));
                }
                x.push_str("</cols>");
            }
            x.push_str("<sheetData>");
            let mut cur_row: Option<u32> = None;
            for ((r, c), cell) in &s.cells {
                if cur_row != Some(*r) {
                    if cur_row.is_some() {
                        x.push_str("</row>");
                    }
                    x.push_str(&format!("<row r=\"{}\">", r + 1));
                    cur_row = Some(*r);
                }
                let xf = xfs.iter().position(|y| *y == cell.style).unwrap_or(0);
                let sattr = if xf > 0 { format!(" s=\"{xf}\"") } else { String::new() };
                let rf = formula::cell_name(*r, *c);
                let val = s.value(*r, *c);
                if cell.is_formula() {
                    let f = esc(cell.input.trim_start_matches('=').trim());
                    match val {
                        Value::Num(n) => x.push_str(&format!("<c r=\"{rf}\"{sattr}><f>{f}</f><v>{n}</v></c>")),
                        Value::Bool(b) => x.push_str(&format!("<c r=\"{rf}\"{sattr} t=\"b\"><f>{f}</f><v>{}</v></c>", b as u8)),
                        Value::Err(e) => x.push_str(&format!("<c r=\"{rf}\"{sattr} t=\"e\"><f>{f}</f><v>{e}</v></c>")),
                        v => x.push_str(&format!("<c r=\"{rf}\"{sattr} t=\"str\"><f>{f}</f><v>{}</v></c>", esc(&v.text()))),
                    }
                } else {
                    match val {
                        Value::Empty => x.push_str(&format!("<c r=\"{rf}\"{sattr}/>")),
                        Value::Num(n) => x.push_str(&format!("<c r=\"{rf}\"{sattr}><v>{n}</v></c>")),
                        Value::Bool(b) => x.push_str(&format!("<c r=\"{rf}\"{sattr} t=\"b\"><v>{}</v></c>", b as u8)),
                        v => x.push_str(&format!(
                            "<c r=\"{rf}\"{sattr} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                            esc(&v.text())
                        )),
                    }
                }
            }
            if cur_row.is_some() {
                x.push_str("</row>");
            }
            x.push_str("</sheetData><pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" bottom=\"0.75\" header=\"0.3\" footer=\"0.3\"/></worksheet>");
            entries.push((format!("xl/worksheets/sheet{n}.xml"), x.into_bytes()));
        }
        let rel_n = self.sheets.len() + 1;
        sheet_rels.push_str(&format!(
            "<Relationship Id=\"rId{rel_n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>"
        ));
        let workbook = format!(
            "{XML_HEAD}<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><bookViews><workbookView/></bookViews><sheets>{sheet_tags}</sheets><calcPr calcId=\"191029\" fullCalcOnLoad=\"1\"/></workbook>"
        );
        let ct = format!(
            "{XML_HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>{overrides}<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/><Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/></Types>"
        );
        entries.insert(0, ("[Content_Types].xml".into(), ct.into_bytes()));
        entries.insert(1, ("_rels/.rels".into(), super::doc::root_rels("xl/workbook.xml").into_bytes()));
        entries.push(("xl/workbook.xml".into(), workbook.into_bytes()));
        entries.push((
            "xl/_rels/workbook.xml.rels".into(),
            format!("{XML_HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{sheet_rels}</Relationships>").into_bytes(),
        ));
        entries.push(("xl/styles.xml".into(), styles_xml(&xfs).into_bytes()));
        entries.push(("docProps/core.xml".into(), super::doc::core_props().into_bytes()));
        entries.push(("docProps/app.xml".into(), super::doc::app_props().into_bytes()));
        entries
    }
}

fn styles_xml(xfs: &[CellStyle]) -> String {
    let mut fonts: Vec<(bool, bool, bool, Option<[u8; 3]>)> = vec![(false, false, false, None)];
    let mut fills: Vec<Option<[u8; 3]>> = vec![None, None];
    let mut numfmts: Vec<(u32, &'static str)> = vec![];
    let mut xf_xml = String::new();
    for s in xfs {
        let fk = (s.bold, s.italic, s.underline, s.color);
        let fi = fonts.iter().position(|f| *f == fk).unwrap_or_else(|| {
            fonts.push(fk);
            fonts.len() - 1
        });
        let fl = match s.fill {
            None => 0,
            Some(c) => fills.iter().skip(2).position(|f| *f == Some(c)).map(|i| i + 2).unwrap_or_else(|| {
                fills.push(Some(c));
                fills.len() - 1
            }),
        };
        let nf = match s.fmt {
            NumFmt::General => 0,
            NumFmt::Integer => 3,
            NumFmt::Decimal2 => 4,
            NumFmt::Percent => 9,
            NumFmt::Text => 49,
            f => {
                let code = f.code().unwrap();
                match numfmts.iter().find(|x| x.1 == code) {
                    Some(x) => x.0,
                    None => {
                        let id = 164 + numfmts.len() as u32;
                        numfmts.push((id, code));
                        id
                    }
                }
            }
        };
        let align = match s.align {
            HAlign::Auto if !s.wrap => String::new(),
            a => format!(
                "<alignment{}{}/>",
                match a {
                    HAlign::Left => " horizontal=\"left\"",
                    HAlign::Center => " horizontal=\"center\"",
                    HAlign::Right => " horizontal=\"right\"",
                    HAlign::Auto => "",
                },
                if s.wrap { " wrapText=\"1\" vertical=\"top\"" } else { "" }
            ),
        };
        xf_xml.push_str(&format!(
            "<xf numFmtId=\"{nf}\" fontId=\"{fi}\" fillId=\"{fl}\" borderId=\"{}\" xfId=\"0\"{}{}{}{}>{align}</xf>",
            s.border as u8,
            if nf > 0 { " applyNumberFormat=\"1\"" } else { "" },
            if fi > 0 { " applyFont=\"1\"" } else { "" },
            if fl > 0 { " applyFill=\"1\"" } else { "" },
            if s.border { " applyBorder=\"1\"" } else { "" },
        ));
    }
    let mut x = format!("{XML_HEAD}<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">");
    if !numfmts.is_empty() {
        x.push_str(&format!("<numFmts count=\"{}\">", numfmts.len()));
        for (id, code) in &numfmts {
            x.push_str(&format!("<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>", esc_attr(code)));
        }
        x.push_str("</numFmts>");
    }
    x.push_str(&format!("<fonts count=\"{}\">", fonts.len()));
    for (b, i, u, c) in &fonts {
        x.push_str(&format!(
            "<font>{}{}{}<sz val=\"11\"/>{}<name val=\"Calibri\"/><family val=\"2\"/></font>",
            if *b { "<b/>" } else { "" },
            if *i { "<i/>" } else { "" },
            if *u { "<u/>" } else { "" },
            c.map(|c| format!("<color rgb=\"FF{}\"/>", hex(c)))
                .unwrap_or_else(|| "<color theme=\"1\"/>".into())
        ));
    }
    x.push_str(&format!(
        "</fonts><fills count=\"{}\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill>",
        fills.len()
    ));
    for f in fills.iter().skip(2).flatten() {
        x.push_str(&format!(
            "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF{}\"/><bgColor indexed=\"64\"/></patternFill></fill>",
            hex(*f)
        ));
    }
    x.push_str("</fills><borders count=\"2\"><border><left/><right/><top/><bottom/><diagonal/></border><border><left style=\"thin\"><color auto=\"1\"/></left><right style=\"thin\"><color auto=\"1\"/></right><top style=\"thin\"><color auto=\"1\"/></top><bottom style=\"thin\"><color auto=\"1\"/></bottom><diagonal/></border></borders>");
    x.push_str("<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>");
    x.push_str(&format!("<cellXfs count=\"{}\">{xf_xml}</cellXfs>", xfs.len()));
    x.push_str("<cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>");
    x
}

fn read_styles(pkg: &Package) -> Vec<CellStyle> {
    let Some(st) = pkg.xml("xl/styles.xml") else { return vec![] };
    let r = &st.root;
    let mut custom: HashMap<u32, NumFmt> = HashMap::new();
    if let Some(nf) = r.child("numFmts") {
        for f in nf.elements() {
            if let (Some(id), Some(code)) = (f.attr("numFmtId").and_then(|v| v.parse().ok()), f.attr("formatCode")) {
                custom.insert(id, NumFmt::from_code(&crate::xml::unescape(&code)));
            }
        }
    }
    let fonts: Vec<(bool, bool, bool, Option<[u8; 3]>)> = r
        .child("fonts")
        .map(|f| {
            f.elements()
                .map(|font| {
                    let col = font
                        .child("color")
                        .and_then(|c| c.attr("rgb"))
                        .and_then(|v| parse_hex(&v))
                        .filter(|c| *c != [0, 0, 0]);
                    let flag = |t: &str| {
                        font.child(t)
                            .map(|x| x.attr("val").map(|v| v != "0" && v != "false" && v != "none").unwrap_or(true))
                            .unwrap_or(false)
                    };
                    (flag("b"), flag("i"), flag("u"), col)
                })
                .collect()
        })
        .unwrap_or_default();
    let fills: Vec<Option<[u8; 3]>> = r
        .child("fills")
        .map(|f| {
            f.elements()
                .map(|fill| {
                    let p = fill.child("patternFill")?;
                    if p.attr("patternType").as_deref() != Some("solid") {
                        return None;
                    }
                    p.child("fgColor").and_then(|c| c.attr("rgb")).and_then(|v| parse_hex(&v))
                })
                .collect()
        })
        .unwrap_or_default();
    let borders: Vec<bool> = r
        .child("borders")
        .map(|b| {
            b.elements()
                .map(|bd| bd.elements().any(|side| side.attr("style").is_some()))
                .collect()
        })
        .unwrap_or_default();
    r.child("cellXfs")
        .map(|x| {
            x.elements()
                .map(|xf| {
                    let g = |k: &str| xf.attr(k).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                    let (b, i, u, col) = fonts.get(g("fontId")).copied().unwrap_or_default();
                    let nf = g("numFmtId") as u32;
                    let fmt = custom.get(&nf).copied().unwrap_or_else(|| NumFmt::from_builtin(nf));
                    let al = xf.child("alignment");
                    let align = match al.and_then(|a| a.attr("horizontal")).as_deref() {
                        Some("left") => HAlign::Left,
                        Some("center") | Some("centerContinuous") => HAlign::Center,
                        Some("right") => HAlign::Right,
                        _ => HAlign::Auto,
                    };
                    CellStyle {
                        bold: b,
                        italic: i,
                        underline: u,
                        color: col,
                        fill: fills.get(g("fillId")).copied().flatten(),
                        align,
                        fmt,
                        border: borders.get(g("borderId")).copied().unwrap_or(false),
                        wrap: al
                            .and_then(|a| a.attr("wrapText"))
                            .map(|v| v == "1" || v == "true")
                            .unwrap_or(false),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_csv(s: &str, d: char) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let mut row = vec![];
    let mut cur = String::new();
    let mut q = false;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if q {
            if c == '"' {
                if it.peek() == Some(&'"') {
                    cur.push('"');
                    it.next();
                } else {
                    q = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            q = true;
        } else if c == d {
            row.push(std::mem::take(&mut cur));
        } else if c == '\n' {
            row.push(std::mem::take(&mut cur).trim_end_matches('\r').to_string());
            rows.push(std::mem::take(&mut row));
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() || !row.is_empty() {
        row.push(cur.trim_end_matches('\r').to_string());
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workbook_roundtrip() {
        let mut wb = Workbook::default();
        let s = &mut wb.sheets[0];
        s.set(0, 0, "Họ tên");
        s.set(0, 1, "Điểm");
        s.style_mut(0, 0).bold = true;
        s.style_mut(0, 1).fill = Some([230, 240, 255]);
        for (i, (n, d)) in [("An", "8,5"), ("Bình", "6"), ("Chi", "9")].iter().enumerate() {
            s.set(i as u32 + 1, 0, n);
            s.set(i as u32 + 1, 1, d);
        }
        s.set(4, 0, "Trung bình");
        s.set(4, 1, "=ROUND(AVERAGE(B2:B4),2)");
        s.style_mut(4, 1).fmt = NumFmt::Decimal2;
        s.set(5, 1, "07/12/2026");
        s.col_w.insert(0, 160.0);
        wb.sheets.push(Sheet::new("Tổng"));
        wb.sheets[1].set(0, 0, "=Trang1!B5*2");
        wb.recalc();
        assert_eq!(wb.sheets[0].value(4, 1), Value::Num(7.83));
        assert_eq!(wb.sheets[0].display(4, 1), "7,83");
        assert_eq!(wb.sheets[1].value(0, 0), Value::Num(15.66));
        assert_eq!(wb.sheets[0].display(5, 1), "07/12/2026");
        let b = wb.to_xlsx_bytes().unwrap();
        let mut w2 = Workbook::from_xlsx(&b).unwrap();
        w2.recalc();
        assert_eq!(w2.sheets.len(), 2);
        assert_eq!(w2.sheets[0].input(4, 1), "=ROUND(AVERAGE(B2:B4),2)");
        assert!(w2.sheets[0].style(0, 0).bold);
        assert_eq!(w2.sheets[0].style(0, 1).fill, Some([230, 240, 255]));
        assert_eq!(w2.sheets[0].style(4, 1).fmt, NumFmt::Decimal2);
        assert_eq!(w2.sheets[1].value(0, 0), Value::Num(15.66));
        assert_eq!(w2.sheets[0].display(5, 1), "07/12/2026");
        assert!((w2.sheets[0].col_width(0) - 160.0).abs() < 2.0);
    }

    #[test]
    fn rows_and_sort() {
        let mut wb = Workbook::default();
        let s = &mut wb.sheets[0];
        s.set(0, 0, "3");
        s.set(1, 0, "1");
        s.set(2, 0, "2");
        s.set(3, 0, "=SUM(A1:A3)");
        s.insert_row(0);
        assert_eq!(s.input(4, 0), "=SUM(A2:A4)");
        wb.recalc();
        assert_eq!(wb.sheets[0].value(4, 0), Value::Num(6.0));
        wb.sheets[0].sort_rows(1, 3, 0, 0, 0, true);
        assert_eq!(wb.sheets[0].input(1, 0), "1");
        wb.sheets[0].delete_row(0);
        assert_eq!(wb.sheets[0].input(3, 0), "=SUM(A1:A3)");
        wb.sheets[0].copy_cell((3, 0), (3, 1));
        assert_eq!(wb.sheets[0].input(3, 1), "=SUM(B1:B3)");
    }
}
