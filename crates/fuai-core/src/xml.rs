//! Bộ phân tích/ghi XML tối giản, giữ nguyên cấu trúc (round-trip) cho các phần của gói OOXML.
//!
//! Thuộc tính được lưu dạng *thô* (đã escape) để ghi lại y nguyên; nội dung text được
//! unescape khi đọc và escape lại khi ghi.

use anyhow::{bail, Result};

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Element(Element),
    Text(String),
    /// Comment, processing instruction, CDATA... giữ nguyên dạng thô.
    Raw(String),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Element {
    pub name: String,
    /// (tên, giá trị thô đã escape)
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone)]
pub struct XmlDoc {
    pub prolog: String,
    pub root: Element,
}

pub fn escape_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            _ => o.push(c),
        }
    }
    o
}

pub fn escape_attr(s: &str) -> String {
    escape_text(s).replace('"', "&quot;")
}

pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(j) = rest.find(';') {
            let ent = &rest[1..j];
            let rep = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            match rep {
                Some(c) => {
                    out.push(c);
                    rest = &rest[j + 1..];
                }
                None => {
                    out.push('&');
                    rest = &rest[1..];
                }
            }
        } else {
            out.push_str(rest);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

impl Element {
    pub fn new(name: &str) -> Self {
        Element {
            name: name.to_string(),
            attrs: vec![],
            children: vec![],
        }
    }

    pub fn with_attr(mut self, k: &str, v: &str) -> Self {
        self.set_attr(k, v);
        self
    }

    pub fn with_child(mut self, e: Element) -> Self {
        self.children.push(Node::Element(e));
        self
    }

    pub fn attr(&self, k: &str) -> Option<String> {
        self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| unescape(v))
    }

    pub fn set_attr(&mut self, k: &str, v: &str) {
        let v = escape_attr(v);
        if let Some(a) = self.attrs.iter_mut().find(|(n, _)| n == k) {
            a.1 = v;
        } else {
            self.attrs.push((k.to_string(), v));
        }
    }

    pub fn remove_attr(&mut self, k: &str) {
        self.attrs.retain(|(n, _)| n != k);
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            _ => None,
        })
    }

    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.children.iter_mut().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            _ => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.name == name)
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut Element> {
        self.elements_mut().find(|e| e.name == name)
    }

    pub fn has_child(&self, name: &str) -> bool {
        self.child(name).is_some()
    }

    pub fn remove_children(&mut self, name: &str) {
        self.children.retain(|n| !matches!(n, Node::Element(e) if e.name == name));
    }

    /// Lấy (hoặc tạo, chèn ở cuối) phần tử con.
    pub fn ensure_child(&mut self, name: &str) -> &mut Element {
        if !self.has_child(name) {
            self.children.push(Node::Element(Element::new(name)));
        }
        self.child_mut(name).unwrap()
    }

    /// Lấy (hoặc tạo, chèn ở đầu) phần tử con — dùng cho w:pPr, w:rPr, w:tcPr…
    pub fn ensure_first_child(&mut self, name: &str) -> &mut Element {
        if !self.has_child(name) {
            self.children.insert(0, Node::Element(Element::new(name)));
        }
        self.child_mut(name).unwrap()
    }

    /// Đặt/thay một phần tử con, giữ thứ tự theo danh sách `order` (schema OOXML yêu cầu thứ tự).
    pub fn set_ordered_child(&mut self, el: Element, order: &[&str]) {
        let name = el.name.clone();
        if let Some(pos) = self.children.iter().position(|n| matches!(n, Node::Element(e) if e.name == name)) {
            self.children[pos] = Node::Element(el);
            return;
        }
        let my_rank = order.iter().position(|n| *n == name).unwrap_or(usize::MAX);
        let insert_at = self
            .children
            .iter()
            .position(|n| match n {
                Node::Element(e) => order.iter().position(|o| *o == e.name).unwrap_or(usize::MAX) > my_rank,
                _ => false,
            })
            .unwrap_or(self.children.len());
        self.children.insert(insert_at, Node::Element(el));
    }

    /// Nối toàn bộ text trong cây con (unescape).
    pub fn text(&self) -> String {
        let mut s = String::new();
        collect_text(self, &mut s);
        s
    }

    pub fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a Element>) {
        for e in self.elements() {
            if e.name == name {
                out.push(e);
            }
            e.find_all(name, out);
        }
    }

    pub fn contains_element(&self, name: &str) -> bool {
        self.elements().any(|e| e.name == name || e.contains_element(name))
    }

    pub fn write_to(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        for (k, v) in &self.attrs {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            out.push_str(v);
            out.push('"');
        }
        if self.children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        for c in &self.children {
            match c {
                Node::Element(e) => e.write_to(out),
                Node::Text(t) => out.push_str(&escape_text(t)),
                Node::Raw(r) => out.push_str(r),
            }
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push('>');
    }
}

fn collect_text(e: &Element, s: &mut String) {
    for c in &e.children {
        match c {
            Node::Text(t) => s.push_str(t),
            Node::Element(x) => collect_text(x, s),
            _ => {}
        }
    }
}

impl XmlDoc {
    pub fn parse(src: &str) -> Result<Self> {
        let src = src.trim_start_matches('\u{feff}');
        let mut p = Parser {
            s: src.as_bytes(),
            src,
            i: 0,
        };
        let mut prolog = String::new();
        // Prolog: khai báo XML, comment, PI trước phần tử gốc.
        loop {
            p.skip_ws_into(&mut prolog);
            if p.starts_with("<?") || p.starts_with("<!--") || p.starts_with("<!DOCTYPE") {
                let raw = p.read_special()?;
                prolog.push_str(&raw);
            } else {
                break;
            }
        }
        if !p.starts_with("<") {
            bail!("XML không hợp lệ: không tìm thấy phần tử gốc");
        }
        let root = p.read_element()?;
        Ok(XmlDoc { prolog, root })
    }

    pub fn to_string(&self) -> String {
        let mut out = String::with_capacity(4096);
        if self.prolog.trim().is_empty() {
            out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n");
        } else {
            out.push_str(&self.prolog);
        }
        self.root.write_to(&mut out);
        out
    }
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
}

impl<'a> Parser<'a> {
    fn starts_with(&self, t: &str) -> bool {
        self.s[self.i..].starts_with(t.as_bytes())
    }

    fn skip_ws_into(&mut self, out: &mut String) {
        let st = self.i;
        while self.i < self.s.len() && (self.s[self.i] as char).is_ascii_whitespace() {
            self.i += 1;
        }
        out.push_str(&self.src[st..self.i]);
    }

    fn skip_ws(&mut self) {
        while self.i < self.s.len() && (self.s[self.i] as char).is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn find(&self, t: &str) -> Result<usize> {
        match self.src[self.i..].find(t) {
            Some(p) => Ok(self.i + p),
            None => bail!("XML không hợp lệ: thiếu '{t}'"),
        }
    }

    fn read_special(&mut self) -> Result<String> {
        let end = if self.starts_with("<?") {
            self.find("?>")? + 2
        } else if self.starts_with("<!--") {
            self.find("-->")? + 3
        } else if self.starts_with("<![CDATA[") {
            self.find("]]>")? + 3
        } else {
            self.find(">")? + 1
        };
        let raw = self.src[self.i..end].to_string();
        self.i = end;
        Ok(raw)
    }

    fn read_name(&mut self) -> String {
        let st = self.i;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c.is_ascii_whitespace() || c == b'>' || c == b'/' || c == b'=' {
                break;
            }
            self.i += 1;
        }
        self.src[st..self.i].to_string()
    }

    fn read_element(&mut self) -> Result<Element> {
        // tại '<'
        self.i += 1;
        let name = self.read_name();
        if name.is_empty() {
            bail!("XML không hợp lệ: tên phần tử rỗng tại {}", self.i);
        }
        let mut el = Element {
            name,
            attrs: vec![],
            children: vec![],
        };
        loop {
            self.skip_ws();
            if self.i >= self.s.len() {
                bail!("XML không hợp lệ: kết thúc đột ngột");
            }
            if self.starts_with("/>") {
                self.i += 2;
                return Ok(el);
            }
            if self.starts_with(">") {
                self.i += 1;
                break;
            }
            let k = self.read_name();
            self.skip_ws();
            if !self.starts_with("=") {
                bail!("XML không hợp lệ: thuộc tính '{k}' thiếu '='");
            }
            self.i += 1;
            self.skip_ws();
            let q = self.s[self.i];
            if q != b'"' && q != b'\'' {
                bail!("XML không hợp lệ: giá trị thuộc tính không có dấu nháy");
            }
            self.i += 1;
            let st = self.i;
            while self.i < self.s.len() && self.s[self.i] != q {
                self.i += 1;
            }
            let mut v = self.src[st..self.i].to_string();
            if q == b'\'' {
                v = v.replace('"', "&quot;");
            }
            self.i += 1;
            el.attrs.push((k, v));
        }
        // nội dung
        loop {
            if self.i >= self.s.len() {
                bail!("XML không hợp lệ: thiếu thẻ đóng </{}>", el.name);
            }
            if self.starts_with("</") {
                let end = self.find(">")?;
                self.i = end + 1;
                return Ok(el);
            }
            if self.starts_with("<![CDATA[") {
                let raw = self.read_special()?;
                let inner = &raw[9..raw.len() - 3];
                el.children.push(Node::Text(inner.to_string()));
                continue;
            }
            if self.starts_with("<!--") || self.starts_with("<?") {
                let raw = self.read_special()?;
                el.children.push(Node::Raw(raw));
                continue;
            }
            if self.starts_with("<") {
                let c = self.read_element()?;
                el.children.push(Node::Element(c));
                continue;
            }
            let st = self.i;
            while self.i < self.s.len() && self.s[self.i] != b'<' {
                self.i += 1;
            }
            el.children.push(Node::Text(unescape(&self.src[st..self.i])));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let src = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="x" a='b"c'><w:body><w:p><w:r><w:t xml:space="preserve">A &amp; B &lt; Đ</w:t></w:r></w:p><!-- c --><w:sectPr/></w:body></w:document>"#;
        let d = XmlDoc::parse(src).unwrap();
        assert_eq!(d.root.text(), "A & B < Đ");
        let out = d.to_string();
        assert!(out.contains("A &amp; B &lt; Đ"));
        assert!(out.contains("<!-- c -->"));
        let d2 = XmlDoc::parse(&out).unwrap();
        assert_eq!(d2.root, d.root);
    }
}
