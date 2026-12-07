//! Bộ tính công thức kiểu Excel: =SUM(A1:A5)*2, =IF(B2>=5;"Đạt";"Không đạt"), =VLOOKUP(...)

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Empty,
    Num(f64),
    Text(String),
    Bool(bool),
    Err(&'static str),
}

impl Value {
    pub fn num(&self) -> Result<f64, &'static str> {
        match self {
            Value::Empty => Ok(0.0),
            Value::Num(n) => Ok(*n),
            Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
            Value::Text(s) => parse_number(s).ok_or("#VALUE!"),
            Value::Err(e) => Err(e),
        }
    }
    pub fn text(&self) -> String {
        match self {
            Value::Empty => String::new(),
            Value::Num(n) => fmt_general(*n),
            Value::Text(s) => s.clone(),
            Value::Bool(b) => {
                if *b {
                    "TRUE".into()
                } else {
                    "FALSE".into()
                }
            }
            Value::Err(e) => e.to_string(),
        }
    }
    pub fn truthy(&self) -> Result<bool, &'static str> {
        match self {
            Value::Bool(b) => Ok(*b),
            Value::Text(s) if s.eq_ignore_ascii_case("true") => Ok(true),
            Value::Text(s) if s.eq_ignore_ascii_case("false") => Ok(false),
            Value::Text(_) => Err("#VALUE!"),
            v => Ok(v.num()? != 0.0),
        }
    }
    pub fn is_err(&self) -> bool {
        matches!(self, Value::Err(_))
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.text())
    }
}

pub fn fmt_general(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        let s = format!("{:.10}", n);
        let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
        if s.len() > 15 {
            format!("{n:.6e}")
        } else {
            s
        }
    }
}

/// Đọc số người dùng gõ: "1234.5", "1.234,5", "1,234.5", "12%", "1 000".
pub fn parse_number(s: &str) -> Option<f64> {
    let t = s.trim().replace(['\u{a0}', ' '], "");
    if t.is_empty() {
        return None;
    }
    let (t, pct) = match t.strip_suffix('%') {
        Some(x) => (x.to_string(), true),
        None => (t, false),
    };
    let t = t.trim_end_matches(['₫', 'đ']).trim_start_matches('$').to_string();
    let v = t.parse::<f64>().ok().or_else(|| {
        let dots = t.matches('.').count();
        let commas = t.matches(',').count();
        let cand = if dots > 1 && commas == 0 {
            // 9.200.000
            t.replace('.', "")
        } else if commas > 1 && dots == 0 {
            t.replace(',', "")
        } else if commas == 1 && (dots == 0 || t.rfind(',') > t.rfind('.')) {
            // kiểu Việt: 1.234,5
            t.replace('.', "").replace(',', ".")
        } else {
            t.replace(',', "")
        };
        cand.parse::<f64>().ok()
    })?;
    if !v.is_finite() {
        return None;
    }
    Some(if pct { v / 100.0 } else { v })
}

// ------------------------------------------------------------------ địa chỉ ô

pub fn col_name(mut c: u32) -> String {
    let mut s = String::new();
    c += 1;
    while c > 0 {
        let m = (c - 1) % 26;
        s.insert(0, (b'A' + m as u8) as char);
        c = (c - 1) / 26;
    }
    s
}

pub fn cell_name(r: u32, c: u32) -> String {
    format!("{}{}", col_name(c), r + 1)
}

/// "B12" → (11, 1)
pub fn parse_cell(s: &str) -> Option<(u32, u32)> {
    let s = s.trim().replace('$', "");
    let i = s.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = s.split_at(i);
    if letters.is_empty() || !letters.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut c: u32 = 0;
    for ch in letters.chars() {
        c = c * 26 + (ch.to_ascii_uppercase() as u32 - 'A' as u32 + 1);
    }
    let r: u32 = digits.parse().ok()?;
    if r == 0 || c == 0 {
        return None;
    }
    Some((r - 1, c - 1))
}

// ------------------------------------------------------------------ phân tích cú pháp

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    Str(String),
    Bool(bool),
    Ref {
        sheet: Option<String>,
        r: u32,
        c: u32,
    },
    Range {
        sheet: Option<String>,
        r1: u32,
        c1: u32,
        r2: u32,
        c2: u32,
    },
    Neg(Box<Expr>),
    Pct(Box<Expr>),
    Bin(char, Box<Expr>, Box<Expr>),
    /// so sánh: "=", "<>", "<", ">", "<=", ">="
    Cmp(&'static str, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Error(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Op(String),
    LParen,
    RParen,
    Sep,
    Colon,
    Bang,
}

fn tokenize(s: &str) -> Result<Vec<Tok>, &'static str> {
    let ch: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = vec![];
    while i < ch.len() {
        let c = ch[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && ch.get(i + 1).map(|d| d.is_ascii_digit()).unwrap_or(false)) {
            let st = i;
            while i < ch.len() && (ch[i].is_ascii_digit() || ch[i] == '.') {
                i += 1;
            }
            if i < ch.len()
                && (ch[i] == 'e' || ch[i] == 'E')
                && ch.get(i + 1).map(|d| d.is_ascii_digit() || *d == '-' || *d == '+').unwrap_or(false)
            {
                i += 2;
                while i < ch.len() && ch[i].is_ascii_digit() {
                    i += 1;
                }
            }
            // số kèm chữ (VD 1A?) không hợp lệ; nhưng "1:3" là dải hàng — bỏ qua
            let t: String = ch[st..i].iter().collect();
            out.push(Tok::Num(t.parse().map_err(|_| "#VALUE!")?));
        } else if c == '"' {
            i += 1;
            let mut s = String::new();
            loop {
                if i >= ch.len() {
                    return Err("#VALUE!");
                }
                if ch[i] == '"' {
                    if ch.get(i + 1) == Some(&'"') {
                        s.push('"');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                s.push(ch[i]);
                i += 1;
            }
            out.push(Tok::Str(s));
        } else if c == '\'' {
            // tên trang có dấu cách: 'Trang 1'!A1
            i += 1;
            let mut s = String::new();
            while i < ch.len() && ch[i] != '\'' {
                s.push(ch[i]);
                i += 1;
            }
            i += 1;
            out.push(Tok::Ident(s));
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let st = i;
            while i < ch.len() && (ch[i].is_alphanumeric() || ch[i] == '_' || ch[i] == '$' || ch[i] == '.') {
                i += 1;
            }
            out.push(Tok::Ident(ch[st..i].iter().collect()));
        } else {
            i += 1;
            match c {
                '(' => out.push(Tok::LParen),
                ')' => out.push(Tok::RParen),
                ',' | ';' => out.push(Tok::Sep),
                ':' => out.push(Tok::Colon),
                '!' => out.push(Tok::Bang),
                '<' | '>' => {
                    if ch.get(i) == Some(&'=') || (c == '<' && ch.get(i) == Some(&'>')) {
                        out.push(Tok::Op(format!("{c}{}", ch[i])));
                        i += 1;
                    } else {
                        out.push(Tok::Op(c.to_string()));
                    }
                }
                '+' | '-' | '*' | '/' | '^' | '&' | '=' | '%' => out.push(Tok::Op(c.to_string())),
                _ => return Err("#NAME?"),
            }
        }
    }
    Ok(out)
}

struct Parser {
    t: Vec<Tok>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.t.get(self.i).cloned();
        self.i += 1;
        t
    }
    fn is_op(&self, ops: &[&str]) -> Option<String> {
        match self.peek() {
            Some(Tok::Op(o)) if ops.contains(&o.as_str()) => Some(o.clone()),
            _ => None,
        }
    }
    fn cmp(&mut self) -> Result<Expr, &'static str> {
        let mut a = self.concat()?;
        while let Some(o) = self.is_op(&["=", "<>", "<", ">", "<=", ">="]) {
            self.i += 1;
            let b = self.concat()?;
            let op: &'static str = match o.as_str() {
                "=" => "=",
                "<>" => "<>",
                "<" => "<",
                ">" => ">",
                "<=" => "<=",
                _ => ">=",
            };
            a = Expr::Cmp(op, Box::new(a), Box::new(b));
        }
        Ok(a)
    }
    fn concat(&mut self) -> Result<Expr, &'static str> {
        let mut a = self.add()?;
        while self.is_op(&["&"]).is_some() {
            self.i += 1;
            a = Expr::Bin('&', Box::new(a), Box::new(self.add()?));
        }
        Ok(a)
    }
    fn add(&mut self) -> Result<Expr, &'static str> {
        let mut a = self.mul()?;
        while let Some(o) = self.is_op(&["+", "-"]) {
            self.i += 1;
            a = Expr::Bin(o.chars().next().unwrap(), Box::new(a), Box::new(self.mul()?));
        }
        Ok(a)
    }
    fn mul(&mut self) -> Result<Expr, &'static str> {
        let mut a = self.pow()?;
        while let Some(o) = self.is_op(&["*", "/"]) {
            self.i += 1;
            a = Expr::Bin(o.chars().next().unwrap(), Box::new(a), Box::new(self.pow()?));
        }
        Ok(a)
    }
    fn pow(&mut self) -> Result<Expr, &'static str> {
        let mut a = self.unary()?;
        while self.is_op(&["^"]).is_some() {
            self.i += 1;
            a = Expr::Bin('^', Box::new(a), Box::new(self.unary()?));
        }
        Ok(a)
    }
    fn unary(&mut self) -> Result<Expr, &'static str> {
        if let Some(o) = self.is_op(&["-", "+"]) {
            self.i += 1;
            let e = self.unary()?;
            return Ok(if o == "-" { Expr::Neg(Box::new(e)) } else { e });
        }
        let mut e = self.atom()?;
        while self.is_op(&["%"]).is_some() {
            self.i += 1;
            e = Expr::Pct(Box::new(e));
        }
        Ok(e)
    }
    fn reference(&mut self, sheet: Option<String>, first: &str) -> Result<Expr, &'static str> {
        let (r1, c1) = parse_cell(first).ok_or("#NAME?")?;
        if self.peek() == Some(&Tok::Colon) {
            self.i += 1;
            let second = match self.next() {
                Some(Tok::Ident(s)) => s,
                _ => return Err("#REF!"),
            };
            let (r2, c2) = parse_cell(&second).ok_or("#REF!")?;
            return Ok(Expr::Range {
                sheet,
                r1: r1.min(r2),
                c1: c1.min(c2),
                r2: r1.max(r2),
                c2: c1.max(c2),
            });
        }
        Ok(Expr::Ref { sheet, r: r1, c: c1 })
    }
    fn atom(&mut self) -> Result<Expr, &'static str> {
        match self.next() {
            Some(Tok::Num(n)) => Ok(Expr::Num(n)),
            Some(Tok::Str(s)) => Ok(Expr::Str(s)),
            Some(Tok::LParen) => {
                let e = self.cmp()?;
                if self.next() != Some(Tok::RParen) {
                    return Err("#VALUE!");
                }
                Ok(e)
            }
            Some(Tok::Ident(id)) => {
                if self.peek() == Some(&Tok::Bang) {
                    self.i += 1;
                    let cell = match self.next() {
                        Some(Tok::Ident(s)) => s,
                        _ => return Err("#REF!"),
                    };
                    return self.reference(Some(id), &cell);
                }
                if self.peek() == Some(&Tok::LParen) {
                    self.i += 1;
                    let mut args = vec![];
                    if self.peek() == Some(&Tok::RParen) {
                        self.i += 1;
                        return Ok(Expr::Call(id.to_uppercase(), args));
                    }
                    loop {
                        if matches!(self.peek(), Some(Tok::Sep) | Some(Tok::RParen)) {
                            args.push(Expr::Str(String::new()));
                        } else {
                            args.push(self.cmp()?);
                        }
                        match self.next() {
                            Some(Tok::Sep) => continue,
                            Some(Tok::RParen) => break,
                            _ => return Err("#VALUE!"),
                        }
                    }
                    return Ok(Expr::Call(id.to_uppercase(), args));
                }
                let up = id.to_uppercase();
                if up == "TRUE" {
                    return Ok(Expr::Bool(true));
                }
                if up == "FALSE" {
                    return Ok(Expr::Bool(false));
                }
                self.reference(None, &id)
            }
            _ => Err("#VALUE!"),
        }
    }
}

pub fn parse(src: &str) -> Expr {
    let src = src.trim().trim_start_matches('=');
    let toks = match tokenize(src) {
        Ok(t) => t,
        Err(e) => return Expr::Error(e),
    };
    let mut p = Parser { t: toks, i: 0 };
    match p.cmp() {
        Ok(e) if p.i >= p.t.len() => e,
        Ok(_) => Expr::Error("#VALUE!"),
        Err(e) => Expr::Error(e),
    }
}

/// Dịch tham chiếu tương đối khi chép công thức (chừa các phần có dấu $).
pub fn shift_formula(src: &str, dr: i64, dc: i64) -> String {
    let re = regex::Regex::new(r#"("[^"]*")|(\$?)([A-Za-z]{1,3})(\$?)(\d{1,7})\b"#).unwrap();
    let body = src.trim_start_matches('=');
    let out = re.replace_all(body, |c: &regex::Captures| {
        if let Some(s) = c.get(1) {
            return s.as_str().to_string();
        }
        let whole = c.get(0).unwrap();
        // không phải tham chiếu nếu đứng ngay trước "(" (tên hàm như LOG10)
        if body[whole.end()..].starts_with('(') {
            return whole.as_str().to_string();
        }
        let col_abs = !c[2].is_empty();
        let row_abs = !c[4].is_empty();
        let Some((r, col)) = parse_cell(&format!("{}{}", &c[3], &c[5])) else {
            return whole.as_str().to_string();
        };
        let nr = if row_abs { r as i64 } else { r as i64 + dr };
        let nc = if col_abs { col as i64 } else { col as i64 + dc };
        if nr < 0 || nc < 0 {
            return "#REF!".into();
        }
        format!("{}{}{}{}", &c[2], col_name(nc as u32), &c[4], nr + 1)
    });
    format!("={out}")
}

// ------------------------------------------------------------------ tính

pub trait Ctx {
    fn get(&mut self, sheet: Option<&str>, r: u32, c: u32) -> Value;
    /// giới hạn vùng dữ liệu thật (để A:A không lặp vô tận)
    fn extent(&self, sheet: Option<&str>) -> (u32, u32);
}

fn range_vals(ctx: &mut dyn Ctx, e: &Expr) -> Vec<Value> {
    match e {
        Expr::Range { sheet, r1, c1, r2, c2 } => {
            let (mr, mc) = ctx.extent(sheet.as_deref());
            let mut v = vec![];
            for r in *r1..=(*r2).min(mr) {
                for c in *c1..=(*c2).min(mc) {
                    v.push(ctx.get(sheet.as_deref(), r, c));
                }
            }
            v
        }
        _ => vec![eval(ctx, e)],
    }
}

fn range_dims(e: &Expr) -> Option<(Option<String>, u32, u32, u32, u32)> {
    match e {
        Expr::Range { sheet, r1, c1, r2, c2 } => Some((sheet.clone(), *r1, *c1, *r2, *c2)),
        Expr::Ref { sheet, r, c } => Some((sheet.clone(), *r, *c, *r, *c)),
        _ => None,
    }
}

/// Số trong các đối số (bỏ qua chữ/ô trống trong vùng, như Excel).
fn numbers(ctx: &mut dyn Ctx, args: &[Expr]) -> Result<Vec<f64>, &'static str> {
    let mut out = vec![];
    for a in args {
        match a {
            Expr::Range { .. } => {
                for v in range_vals(ctx, a) {
                    match v {
                        Value::Num(n) => out.push(n),
                        Value::Err(e) => return Err(e),
                        _ => {}
                    }
                }
            }
            Expr::Ref { .. } => match eval(ctx, a) {
                Value::Num(n) => out.push(n),
                Value::Err(e) => return Err(e),
                _ => {}
            },
            _ => out.push(eval(ctx, a).num()?),
        }
    }
    Ok(out)
}

fn cmp_values(a: &Value, b: &Value) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => x.partial_cmp(y).unwrap_or(Equal),
        (Value::Empty, Value::Num(y)) => 0.0_f64.partial_cmp(y).unwrap_or(Equal),
        (Value::Num(x), Value::Empty) => x.partial_cmp(&0.0).unwrap_or(Equal),
        (Value::Num(_), _) => Less,
        (_, Value::Num(_)) => Greater,
        _ => a.text().to_lowercase().cmp(&b.text().to_lowercase()),
    }
}

fn wildcard(pat: &str, s: &str) -> bool {
    let re = format!("^(?i){}$", regex::escape(pat).replace("\\*", ".*").replace("\\?", "."));
    regex::Regex::new(&re).map(|r| r.is_match(s)).unwrap_or(false)
}

/// Điều kiện của SUMIF/COUNTIF: ">5", "<>0", "=Đạt", "Đạt", "A*".
fn criteria(crit: &Value) -> impl Fn(&Value) -> bool {
    let c = crit.clone();
    move |v: &Value| {
        let s = c.text();
        let (op, rest) = ["<>", ">=", "<=", "=", ">", "<"]
            .iter()
            .find(|o| s.starts_with(**o))
            .map(|o| (*o, &s[o.len()..]))
            .unwrap_or(("=", s.as_str()));
        let target = match parse_number(rest) {
            Some(n) if !matches!(c, Value::Text(_)) || !rest.is_empty() => Value::Num(n),
            _ => Value::Text(rest.to_string()),
        };
        let ord = cmp_values(v, &target);
        match op {
            "=" => {
                if let Value::Text(t) = &target {
                    if t.contains(['*', '?']) {
                        return wildcard(t, &v.text());
                    }
                    if t.is_empty() {
                        return matches!(v, Value::Empty) || v.text().is_empty();
                    }
                    return v.text().eq_ignore_ascii_case(t);
                }
                matches!(v, Value::Num(_)) && ord == std::cmp::Ordering::Equal
            }
            "<>" => {
                if let Value::Text(t) = &target {
                    return !v.text().eq_ignore_ascii_case(t);
                }
                ord != std::cmp::Ordering::Equal
            }
            ">" => matches!(v, Value::Num(_)) && ord == std::cmp::Ordering::Greater,
            "<" => matches!(v, Value::Num(_)) && ord == std::cmp::Ordering::Less,
            ">=" => matches!(v, Value::Num(_)) && ord != std::cmp::Ordering::Less,
            _ => matches!(v, Value::Num(_)) && ord != std::cmp::Ordering::Greater,
        }
    }
}

// ngày dạng số sê-ri Excel (1900)
fn to_serial(d: chrono::NaiveDate) -> f64 {
    let base = chrono::NaiveDate::from_ymd_opt(1899, 12, 30).unwrap();
    (d - base).num_days() as f64
}

pub fn from_serial(n: f64) -> Option<chrono::NaiveDate> {
    let base = chrono::NaiveDate::from_ymd_opt(1899, 12, 30)?;
    base.checked_add_signed(chrono::Duration::days(n.floor() as i64))
}

/// Đọc ngày gõ tay "dd/mm/yyyy" → số sê-ri.
pub fn parse_date(s: &str) -> Option<f64> {
    let s = s.trim();
    for f in ["%d/%m/%Y", "%d-%m-%Y", "%Y-%m-%d", "%d/%m/%y"] {
        if let Ok(d) = chrono::NaiveDate::parse_from_str(s, f) {
            return Some(to_serial(d));
        }
    }
    None
}

fn round_to(x: f64, d: f64, mode: i8) -> f64 {
    let m = 10f64.powi(d as i32);
    let v = x * m;
    let r = match mode {
        0 => (v.abs() + 1e-9).round() * v.signum(),
        1 => v.abs().ceil() * v.signum(),
        _ => v.abs().floor() * v.signum(),
    };
    r / m
}

macro_rules! tri {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(e) => return Value::Err(e),
        }
    };
}

pub fn eval(ctx: &mut dyn Ctx, e: &Expr) -> Value {
    match e {
        Expr::Num(n) => Value::Num(*n),
        Expr::Str(s) => Value::Text(s.clone()),
        Expr::Bool(b) => Value::Bool(*b),
        Expr::Error(e) => Value::Err(e),
        Expr::Ref { sheet, r, c } => match ctx.get(sheet.as_deref(), *r, *c) {
            v => v,
        },
        Expr::Range { sheet, r1, c1, .. } => ctx.get(sheet.as_deref(), *r1, *c1),
        Expr::Neg(a) => Value::Num(-tri!(eval(ctx, a).num())),
        Expr::Pct(a) => Value::Num(tri!(eval(ctx, a).num()) / 100.0),
        Expr::Bin('&', a, b) => {
            let (x, y) = (eval(ctx, a), eval(ctx, b));
            if let Value::Err(e) = x {
                return Value::Err(e);
            }
            if let Value::Err(e) = y {
                return Value::Err(e);
            }
            Value::Text(format!("{}{}", x.text(), y.text()))
        }
        Expr::Bin(op, a, b) => {
            let x = tri!(eval(ctx, a).num());
            let y = tri!(eval(ctx, b).num());
            let v = match op {
                '+' => x + y,
                '-' => x - y,
                '*' => x * y,
                '/' => {
                    if y == 0.0 {
                        return Value::Err("#DIV/0!");
                    }
                    x / y
                }
                _ => x.powf(y),
            };
            if v.is_finite() {
                Value::Num(v)
            } else {
                Value::Err("#NUM!")
            }
        }
        Expr::Cmp(op, a, b) => {
            let (x, y) = (eval(ctx, a), eval(ctx, b));
            if let Value::Err(e) = x {
                return Value::Err(e);
            }
            if let Value::Err(e) = y {
                return Value::Err(e);
            }
            let o = cmp_values(&x, &y);
            use std::cmp::Ordering::*;
            Value::Bool(match *op {
                "=" => o == Equal,
                "<>" => o != Equal,
                "<" => o == Less,
                ">" => o == Greater,
                "<=" => o != Greater,
                _ => o != Less,
            })
        }
        Expr::Call(name, args) => call(ctx, name, args),
    }
}

fn arg(ctx: &mut dyn Ctx, args: &[Expr], i: usize) -> Value {
    args.get(i).map(|a| eval(ctx, a)).unwrap_or(Value::Empty)
}

fn call(ctx: &mut dyn Ctx, name: &str, args: &[Expr]) -> Value {
    let n = args.len();
    let need = |k: usize| if n < k { Err("#VALUE!") } else { Ok(()) };
    match name {
        "SUM" => Value::Num(tri!(numbers(ctx, args)).iter().sum()),
        "AVERAGE" => {
            let v = tri!(numbers(ctx, args));
            if v.is_empty() {
                Value::Err("#DIV/0!")
            } else {
                Value::Num(v.iter().sum::<f64>() / v.len() as f64)
            }
        }
        "MIN" => Value::Num(tri!(numbers(ctx, args)).into_iter().reduce(f64::min).unwrap_or(0.0)),
        "MAX" => Value::Num(tri!(numbers(ctx, args)).into_iter().reduce(f64::max).unwrap_or(0.0)),
        "PRODUCT" => Value::Num(tri!(numbers(ctx, args)).iter().product()),
        "MEDIAN" => {
            let mut v = tri!(numbers(ctx, args));
            if v.is_empty() {
                return Value::Err("#NUM!");
            }
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let m = v.len() / 2;
            Value::Num(if v.len() % 2 == 0 { (v[m - 1] + v[m]) / 2.0 } else { v[m] })
        }
        "STDEV" | "STDEV.S" => {
            let v = tri!(numbers(ctx, args));
            if v.len() < 2 {
                return Value::Err("#DIV/0!");
            }
            let m = v.iter().sum::<f64>() / v.len() as f64;
            Value::Num((v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (v.len() - 1) as f64).sqrt())
        }
        "COUNT" => {
            let mut k = 0;
            for a in args {
                for v in range_vals(ctx, a) {
                    if matches!(v, Value::Num(_)) {
                        k += 1;
                    }
                }
            }
            Value::Num(k as f64)
        }
        "COUNTA" => {
            let mut k = 0;
            for a in args {
                for v in range_vals(ctx, a) {
                    if !matches!(v, Value::Empty) && v.text() != "" {
                        k += 1;
                    }
                }
            }
            Value::Num(k as f64)
        }
        "COUNTBLANK" => {
            let mut k = 0;
            for a in args {
                if let Some((s, r1, c1, r2, c2)) = range_dims(a) {
                    for r in r1..=r2 {
                        for c in c1..=c2 {
                            if ctx.get(s.as_deref(), r, c).text().is_empty() {
                                k += 1;
                            }
                        }
                    }
                }
            }
            Value::Num(k as f64)
        }
        "ROUND" | "ROUNDUP" | "ROUNDDOWN" => {
            tri!(need(1));
            let x = tri!(arg(ctx, args, 0).num());
            let d = tri!(arg(ctx, args, 1).num());
            Value::Num(round_to(
                x,
                d,
                if name == "ROUND" {
                    0
                } else if name == "ROUNDUP" {
                    1
                } else {
                    2
                },
            ))
        }
        "INT" => Value::Num(tri!(arg(ctx, args, 0).num()).floor()),
        "ABS" => Value::Num(tri!(arg(ctx, args, 0).num()).abs()),
        "SQRT" => {
            let x = tri!(arg(ctx, args, 0).num());
            if x < 0.0 {
                Value::Err("#NUM!")
            } else {
                Value::Num(x.sqrt())
            }
        }
        "POWER" => Value::Num(tri!(arg(ctx, args, 0).num()).powf(tri!(arg(ctx, args, 1).num()))),
        "MOD" => {
            let (a, b) = (tri!(arg(ctx, args, 0).num()), tri!(arg(ctx, args, 1).num()));
            if b == 0.0 {
                Value::Err("#DIV/0!")
            } else {
                Value::Num(a - b * (a / b).floor())
            }
        }
        "PI" => Value::Num(std::f64::consts::PI),
        "IF" => {
            tri!(need(2));
            let c = tri!(arg(ctx, args, 0).truthy());
            if c {
                arg(ctx, args, 1)
            } else if n > 2 {
                arg(ctx, args, 2)
            } else {
                Value::Bool(false)
            }
        }
        "IFS" => {
            for p in args.chunks(2) {
                if p.len() == 2 && tri!(eval(ctx, &p[0]).truthy()) {
                    return eval(ctx, &p[1]);
                }
            }
            Value::Err("#N/A")
        }
        "IFERROR" => {
            let v = arg(ctx, args, 0);
            if v.is_err() {
                arg(ctx, args, 1)
            } else {
                v
            }
        }
        "ISBLANK" => Value::Bool(matches!(arg(ctx, args, 0), Value::Empty)),
        "ISNUMBER" => Value::Bool(matches!(arg(ctx, args, 0), Value::Num(_))),
        "ISERROR" => Value::Bool(arg(ctx, args, 0).is_err()),
        "AND" | "OR" => {
            let mut vals = vec![];
            for a in args {
                for v in range_vals(ctx, a) {
                    if !matches!(v, Value::Empty) {
                        vals.push(tri!(v.truthy()));
                    }
                }
            }
            Value::Bool(if name == "AND" {
                vals.iter().all(|x| *x)
            } else {
                vals.iter().any(|x| *x)
            })
        }
        "NOT" => Value::Bool(!tri!(arg(ctx, args, 0).truthy())),
        "SUMIF" | "COUNTIF" | "AVERAGEIF" => {
            tri!(need(2));
            let crit = arg(ctx, args, 1);
            let test = criteria(&crit);
            let cells = range_vals(ctx, &args[0]);
            let sums = if n > 2 { range_vals(ctx, &args[2]) } else { cells.clone() };
            let mut total = 0.0;
            let mut k = 0;
            for (i, v) in cells.iter().enumerate() {
                if test(v) {
                    k += 1;
                    if let Some(Value::Num(x)) = sums.get(i) {
                        total += x;
                    }
                }
            }
            match name {
                "COUNTIF" => Value::Num(k as f64),
                "SUMIF" => Value::Num(total),
                _ => {
                    if k == 0 {
                        Value::Err("#DIV/0!")
                    } else {
                        Value::Num(total / k as f64)
                    }
                }
            }
        }
        "SUMIFS" | "COUNTIFS" => {
            let (sum_range, pairs) = if name == "SUMIFS" {
                (Some(&args[0]), &args[1..])
            } else {
                (None, args)
            };
            let mut ranges = vec![];
            for p in pairs.chunks(2) {
                if p.len() < 2 {
                    return Value::Err("#VALUE!");
                }
                let c = eval(ctx, &p[1]);
                ranges.push((range_vals(ctx, &p[0]), c));
            }
            let sums = sum_range.map(|s| range_vals(ctx, s));
            let len = ranges.first().map(|r| r.0.len()).unwrap_or(0);
            let mut total = 0.0;
            let mut k = 0;
            for i in 0..len {
                if ranges.iter().all(|(vals, c)| vals.get(i).map(|v| criteria(c)(v)).unwrap_or(false)) {
                    k += 1;
                    if let Some(Some(Value::Num(x))) = sums.as_ref().map(|s| s.get(i)) {
                        total += x;
                    }
                }
            }
            Value::Num(if name == "SUMIFS" { total } else { k as f64 })
        }
        "SUMPRODUCT" => {
            let lists: Vec<Vec<Value>> = args.iter().map(|a| range_vals(ctx, a)).collect();
            let len = lists.iter().map(|l| l.len()).min().unwrap_or(0);
            let mut t = 0.0;
            for i in 0..len {
                let mut p = 1.0;
                for l in &lists {
                    p *= l[i].num().unwrap_or(0.0);
                }
                t += p;
            }
            Value::Num(t)
        }
        "VLOOKUP" | "HLOOKUP" => {
            tri!(need(3));
            let key = arg(ctx, args, 0);
            let Some((s, r1, c1, r2, c2)) = range_dims(&args[1]) else {
                return Value::Err("#REF!");
            };
            let idx = tri!(arg(ctx, args, 2).num()) as i64 - 1;
            let approx = n > 3 && tri!(arg(ctx, args, 3).truthy());
            let vertical = name == "VLOOKUP";
            let (len, width) = if vertical {
                (r2 - r1 + 1, c2 - c1 + 1)
            } else {
                (c2 - c1 + 1, r2 - r1 + 1)
            };
            if idx < 0 || idx as u32 >= width {
                return Value::Err("#REF!");
            }
            let at = |ctx: &mut dyn Ctx, i: u32, j: u32| {
                if vertical {
                    ctx.get(s.as_deref(), r1 + i, c1 + j)
                } else {
                    ctx.get(s.as_deref(), r1 + j, c1 + i)
                }
            };
            let mut found: Option<u32> = None;
            let (mr, mc) = ctx.extent(s.as_deref());
            let len = len.min(if vertical {
                mr.saturating_sub(r1) + 1
            } else {
                mc.saturating_sub(c1) + 1
            });
            for i in 0..len {
                let v = at(ctx, i, 0);
                let o = cmp_values(&v, &key);
                if approx {
                    if o != std::cmp::Ordering::Greater && !matches!(v, Value::Empty) {
                        found = Some(i);
                    } else if o == std::cmp::Ordering::Greater {
                        break;
                    }
                } else if o == std::cmp::Ordering::Equal && !matches!(v, Value::Empty) {
                    found = Some(i);
                    break;
                }
            }
            match found {
                Some(i) => at(ctx, i, idx as u32),
                None => Value::Err("#N/A"),
            }
        }
        "INDEX" => {
            let Some((s, r1, c1, r2, c2)) = range_dims(&args[0]) else {
                return Value::Err("#REF!");
            };
            let r = tri!(arg(ctx, args, 1).num()) as i64;
            let c = if n > 2 { tri!(arg(ctx, args, 2).num()) as i64 } else { 1 };
            let (rr, cc) = if r1 == r2 && n == 2 { (1, r) } else { (r, c) };
            if rr < 1 || cc < 1 || r1 + rr as u32 - 1 > r2 || c1 + cc as u32 - 1 > c2 {
                return Value::Err("#REF!");
            }
            ctx.get(s.as_deref(), r1 + rr as u32 - 1, c1 + cc as u32 - 1)
        }
        "MATCH" => {
            let key = arg(ctx, args, 0);
            let vals = range_vals(ctx, &args[1]);
            let exact = n > 2 && tri!(arg(ctx, args, 2).num()) == 0.0;
            let mut found = None;
            for (i, v) in vals.iter().enumerate() {
                let o = cmp_values(v, &key);
                if o == std::cmp::Ordering::Equal {
                    found = Some(i);
                    break;
                }
                if !exact && o == std::cmp::Ordering::Less {
                    found = Some(i);
                }
            }
            found.map(|i| Value::Num(i as f64 + 1.0)).unwrap_or(Value::Err("#N/A"))
        }
        "RANK" | "RANK.EQ" => {
            let x = tri!(arg(ctx, args, 0).num());
            let v = tri!(numbers(ctx, &args[1..2.min(n)]));
            let asc = n > 2 && tri!(arg(ctx, args, 2).num()) != 0.0;
            Value::Num(1.0 + v.iter().filter(|y| if asc { **y < x } else { **y > x }).count() as f64)
        }
        "CONCAT" | "CONCATENATE" => {
            let mut s = String::new();
            for a in args {
                for v in range_vals(ctx, a) {
                    if let Value::Err(e) = v {
                        return Value::Err(e);
                    }
                    s.push_str(&v.text());
                }
            }
            Value::Text(s)
        }
        "TEXTJOIN" => {
            let sep = arg(ctx, args, 0).text();
            let skip = tri!(arg(ctx, args, 1).truthy());
            let mut parts = vec![];
            for a in &args[2.min(n)..] {
                for v in range_vals(ctx, a) {
                    let t = v.text();
                    if !(skip && t.is_empty()) {
                        parts.push(t);
                    }
                }
            }
            Value::Text(parts.join(&sep))
        }
        "LEN" => Value::Num(arg(ctx, args, 0).text().chars().count() as f64),
        "UPPER" => Value::Text(arg(ctx, args, 0).text().to_uppercase()),
        "LOWER" => Value::Text(arg(ctx, args, 0).text().to_lowercase()),
        "PROPER" => Value::Text(
            arg(ctx, args, 0)
                .text()
                .split(' ')
                .map(|w| {
                    let mut c = w.chars();
                    c.next()
                        .map(|f| f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase())
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join(" "),
        ),
        "TRIM" => Value::Text(arg(ctx, args, 0).text().split_whitespace().collect::<Vec<_>>().join(" ")),
        "LEFT" | "RIGHT" => {
            let s: Vec<char> = arg(ctx, args, 0).text().chars().collect();
            let k = if n > 1 {
                tri!(arg(ctx, args, 1).num()).max(0.0) as usize
            } else {
                1
            }
            .min(s.len());
            Value::Text(if name == "LEFT" {
                s[..k].iter().collect()
            } else {
                s[s.len() - k..].iter().collect()
            })
        }
        "MID" => {
            let s: Vec<char> = arg(ctx, args, 0).text().chars().collect();
            let st = (tri!(arg(ctx, args, 1).num()).max(1.0) as usize - 1).min(s.len());
            let k = tri!(arg(ctx, args, 2).num()).max(0.0) as usize;
            Value::Text(s[st..(st + k).min(s.len())].iter().collect())
        }
        "FIND" | "SEARCH" => {
            let needle = arg(ctx, args, 0).text();
            let hay = arg(ctx, args, 1).text();
            let (h, nd) = if name == "SEARCH" {
                (hay.to_lowercase(), needle.to_lowercase())
            } else {
                (hay, needle)
            };
            match h.find(&nd) {
                Some(b) => Value::Num(h[..b].chars().count() as f64 + 1.0),
                None => Value::Err("#VALUE!"),
            }
        }
        "SUBSTITUTE" => Value::Text(
            arg(ctx, args, 0)
                .text()
                .replace(&arg(ctx, args, 1).text(), &arg(ctx, args, 2).text()),
        ),
        "VALUE" => match parse_number(&arg(ctx, args, 0).text()) {
            Some(v) => Value::Num(v),
            None => Value::Err("#VALUE!"),
        },
        "TEXT" => {
            let v = arg(ctx, args, 0);
            let f = arg(ctx, args, 1).text();
            let x = tri!(v.num());
            Value::Text(super::sheet::NumFmt::from_code(&f).format(x))
        }
        "TODAY" => Value::Num(to_serial(chrono::Local::now().date_naive())),
        "NOW" => {
            let n = chrono::Local::now();
            let secs = n.time().num_seconds_from_midnight() as f64;
            Value::Num(to_serial(n.date_naive()) + secs / 86400.0)
        }
        "DATE" => {
            let (y, m, d) = (
                tri!(arg(ctx, args, 0).num()) as i32,
                tri!(arg(ctx, args, 1).num()) as i32,
                tri!(arg(ctx, args, 2).num()) as i64,
            );
            let first = chrono::NaiveDate::from_ymd_opt(y + (m - 1).div_euclid(12), ((m - 1).rem_euclid(12) + 1) as u32, 1);
            match first {
                Some(f) => Value::Num(to_serial(f) + d as f64 - 1.0),
                None => Value::Err("#NUM!"),
            }
        }
        "YEAR" | "MONTH" | "DAY" | "WEEKDAY" => {
            let v = arg(ctx, args, 0);
            let x = match &v {
                Value::Text(s) => match parse_date(s) {
                    Some(x) => x,
                    None => return Value::Err("#VALUE!"),
                },
                _ => tri!(v.num()),
            };
            let Some(d) = from_serial(x) else { return Value::Err("#NUM!") };
            use chrono::Datelike;
            Value::Num(match name {
                "YEAR" => d.year() as f64,
                "MONTH" => d.month() as f64,
                "DAY" => d.day() as f64,
                _ => d.weekday().number_from_sunday() as f64,
            })
        }
        "DAYS" => Value::Num(tri!(arg(ctx, args, 0).num()) - tri!(arg(ctx, args, 1).num())),
        _ => Value::Err("#NAME?"),
    }
}

use chrono::Timelike;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct T(HashMap<(u32, u32), Value>);
    impl Ctx for T {
        fn get(&mut self, _s: Option<&str>, r: u32, c: u32) -> Value {
            self.0.get(&(r, c)).cloned().unwrap_or(Value::Empty)
        }
        fn extent(&self, _s: Option<&str>) -> (u32, u32) {
            (100, 30)
        }
    }

    fn ev(t: &mut T, f: &str) -> Value {
        eval(t, &parse(f))
    }

    #[test]
    fn formulas() {
        let mut t = T(HashMap::new());
        for (i, v) in [3.0, 7.0, 10.0].iter().enumerate() {
            t.0.insert((i as u32, 0), Value::Num(*v));
            t.0.insert((i as u32, 1), Value::Text(["An", "Bình", "Chi"][i].into()));
        }
        assert_eq!(ev(&mut t, "=SUM(A1:A3)*2"), Value::Num(40.0));
        assert_eq!(ev(&mut t, "=AVERAGE(A1:A3)"), Value::Num(20.0 / 3.0));
        assert_eq!(ev(&mut t, "=IF(A2>=5;\"Đạt\";\"Trượt\")"), Value::Text("Đạt".into()));
        assert_eq!(ev(&mut t, "=COUNTIF(A1:A3,\">5\")"), Value::Num(2.0));
        assert_eq!(ev(&mut t, "=SUMIF(B1:B3,\"B*\",A1:A3)"), Value::Num(7.0));
        assert_eq!(ev(&mut t, "=VLOOKUP(7,A1:B3,2,FALSE)"), Value::Text("Bình".into()));
        assert_eq!(ev(&mut t, "=B1&\" \"&UPPER(B2)"), Value::Text("An BÌNH".into()));
        assert_eq!(ev(&mut t, "=ROUND(2.345;2)"), Value::Num(2.35));
        assert_eq!(ev(&mut t, "=1/0"), Value::Err("#DIV/0!"));
        assert_eq!(ev(&mut t, "=IFERROR(1/0;0)"), Value::Num(0.0));
        assert_eq!(ev(&mut t, "=2^3+-1"), Value::Num(7.0));
        assert_eq!(ev(&mut t, "=50%*A3"), Value::Num(5.0));
        assert_eq!(ev(&mut t, "=MAX(A1:A3)-MIN(A1:A3)"), Value::Num(7.0));
        assert_eq!(ev(&mut t, "=INDEX(B1:B3,MATCH(10,A1:A3,0))"), Value::Text("Chi".into()));
        assert_eq!(ev(&mut t, "=YEAR(DATE(2026,12,7))"), Value::Num(2026.0));
        assert_eq!(ev(&mut t, "=FOO(1)"), Value::Err("#NAME?"));
    }

    #[test]
    fn shifting() {
        assert_eq!(shift_formula("=A1+$B$2+B$3+SUM(C1:C4)", 1, 1), "=B2+$B$2+C$3+SUM(D2:D5)");
        assert_eq!(shift_formula("=\"A1\"&A1", 2, 0), "=\"A1\"&A3");
        assert_eq!(parse_number("1.234,5"), Some(1234.5));
        assert_eq!(parse_number("1,234.5"), Some(1234.5));
        assert_eq!(parse_number("15%"), Some(0.15));
        assert_eq!(parse_number("9.200.000"), Some(9200000.0));
    }
}
