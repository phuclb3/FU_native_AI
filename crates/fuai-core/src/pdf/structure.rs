//! Giữ cấu trúc khi gộp/sắp xếp: mục lục (bookmark/outline) và biểu mẫu (AcroForm).

use super::ops::{decode_pdf_string, encode_pdf_string};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId};
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct OutlineNode {
    pub title: String,
    pub page: Option<ObjectId>,
    pub children: Vec<OutlineNode>,
}

fn deref<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    match o {
        Object::Reference(r) => doc.get_object(*r).unwrap_or(o),
        _ => o,
    }
}

fn lookup_named_dest(doc: &Document, name: &[u8]) -> Option<Object> {
    let cat = doc.catalog().ok()?;
    // kiểu cũ: /Dests trong Catalog
    if let Some(d) = cat.get(b"Dests").ok().map(|o| deref(doc, o)).and_then(|o| o.as_dict().ok()) {
        if let Ok(v) = d.get(name) {
            return Some(deref(doc, v).clone());
        }
    }
    // kiểu mới: cây /Names /Dests
    let root = cat
        .get(b"Names")
        .ok()
        .map(|o| deref(doc, o))
        .and_then(|o| o.as_dict().ok())?
        .get(b"Dests")
        .ok()
        .map(|o| deref(doc, o))?
        .as_dict()
        .ok()?;
    fn walk(doc: &Document, node: &Dictionary, name: &[u8], depth: u32) -> Option<Object> {
        if depth > 20 {
            return None;
        }
        if let Ok(arr) = node.get(b"Names").and_then(|o| o.as_array()) {
            let mut i = 0;
            while i + 1 < arr.len() {
                if let Object::String(k, _) = deref(doc, &arr[i]) {
                    if k.as_slice() == name {
                        return Some(deref(doc, &arr[i + 1]).clone());
                    }
                }
                i += 2;
            }
        }
        if let Ok(kids) = node.get(b"Kids").and_then(|o| o.as_array()) {
            for k in kids {
                if let Ok(kd) = deref(doc, k).as_dict() {
                    if let Some(v) = walk(doc, kd, name, depth + 1) {
                        return Some(v);
                    }
                }
            }
        }
        None
    }
    walk(doc, root, name, 0)
}

fn dest_page(doc: &Document, item: &Dictionary) -> Option<ObjectId> {
    let mut dest = item.get(b"Dest").ok().map(|o| deref(doc, o).clone());
    if dest.is_none() {
        if let Some(a) = item.get(b"A").ok().map(|o| deref(doc, o)).and_then(|o| o.as_dict().ok()) {
            if a.get(b"S").and_then(|s| s.as_name()).map(|n| n == b"GoTo").unwrap_or(false) {
                dest = a.get(b"D").ok().map(|o| deref(doc, o).clone());
            }
        }
    }
    let mut dest = dest?;
    for _ in 0..3 {
        match dest {
            Object::Name(ref n) | Object::String(ref n, _) => dest = lookup_named_dest(doc, n)?,
            Object::Dictionary(ref d) => dest = deref(doc, d.get(b"D").ok()?).clone(),
            _ => break,
        }
    }
    dest.as_array().ok()?.first()?.as_reference().ok()
}

pub fn collect_outlines(doc: &Document) -> Vec<OutlineNode> {
    let Some(first) = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"Outlines").ok())
        .map(|o| deref(doc, o))
        .and_then(|o| o.as_dict().ok())
        .and_then(|d| d.get(b"First").ok())
        .and_then(|o| o.as_reference().ok())
    else {
        return vec![];
    };
    fn siblings(doc: &Document, first: ObjectId, depth: u32, seen: &mut HashSet<ObjectId>) -> Vec<OutlineNode> {
        let mut out = vec![];
        let mut cur = Some(first);
        while let Some(id) = cur {
            if !seen.insert(id) || depth > 30 {
                break;
            }
            let Ok(d) = doc.get_dictionary(id) else { break };
            let title = d
                .get(b"Title")
                .ok()
                .map(|o| deref(doc, o))
                .and_then(|o| o.as_str().ok())
                .map(decode_pdf_string)
                .unwrap_or_default();
            let children = d
                .get(b"First")
                .ok()
                .and_then(|o| o.as_reference().ok())
                .map(|f| siblings(doc, f, depth + 1, seen))
                .unwrap_or_default();
            out.push(OutlineNode {
                title,
                page: dest_page(doc, d),
                children,
            });
            cur = d.get(b"Next").ok().and_then(|o| o.as_reference().ok());
        }
        out
    }
    siblings(doc, first, 0, &mut HashSet::new())
}

/// Bỏ các mục trỏ đến trang không còn (đưa mục con lên thay).
pub fn filter_outlines(nodes: Vec<OutlineNode>, pages: &HashSet<ObjectId>) -> Vec<OutlineNode> {
    let mut out = vec![];
    for mut n in nodes {
        n.children = filter_outlines(n.children, pages);
        match n.page {
            Some(p) if pages.contains(&p) => out.push(n),
            _ if !n.children.is_empty() => {
                n.page = n.children[0].page;
                out.push(n);
            }
            _ => {}
        }
    }
    out
}

/// Ghi cây mục lục vào tài liệu; trả về id của từ điển /Outlines.
pub fn write_outlines(doc: &mut Document, nodes: &[OutlineNode]) -> Option<ObjectId> {
    if nodes.is_empty() {
        return None;
    }
    let root = doc.new_object_id();
    fn build(doc: &mut Document, nodes: &[OutlineNode], parent: ObjectId) -> (ObjectId, ObjectId, i64) {
        let ids: Vec<ObjectId> = nodes.iter().map(|_| doc.new_object_id()).collect();
        let mut total = 0i64;
        for (i, n) in nodes.iter().enumerate() {
            let mut d = dictionary! { "Title" => encode_pdf_string(&n.title), "Parent" => parent };
            if let Some(p) = n.page {
                d.set("Dest", vec![Object::Reference(p), Object::Name(b"Fit".to_vec())]);
            }
            if i > 0 {
                d.set("Prev", ids[i - 1]);
            }
            if i + 1 < ids.len() {
                d.set("Next", ids[i + 1]);
            }
            if !n.children.is_empty() {
                let (f, l, c) = build(doc, &n.children, ids[i]);
                d.set("First", f);
                d.set("Last", l);
                d.set("Count", c);
                total += c;
            }
            doc.objects.insert(ids[i], Object::Dictionary(d));
            total += 1;
        }
        (ids[0], *ids.last().unwrap(), total)
    }
    let (f, l, c) = build(doc, nodes, root);
    doc.objects.insert(
        root,
        Object::Dictionary(dictionary! { "Type" => "Outlines", "First" => f, "Last" => l, "Count" => c }),
    );
    Some(root)
}

/// Thông tin biểu mẫu của một tài liệu.
pub struct FormInfo {
    pub fields: Vec<Object>,
    pub dr: Option<Object>,
    pub da: Option<Object>,
}

pub fn collect_form(doc: &Document) -> Option<FormInfo> {
    let af = doc.catalog().ok()?.get(b"AcroForm").ok().map(|o| deref(doc, o))?.as_dict().ok()?;
    let fields = af
        .get(b"Fields")
        .ok()
        .map(|o| deref(doc, o))
        .and_then(|o| o.as_array().ok())
        .cloned()
        .unwrap_or_default();
    if fields.is_empty() {
        return None;
    }
    Some(FormInfo {
        fields,
        dr: af.get(b"DR").ok().cloned(),
        da: af.get(b"DA").ok().cloned(),
    })
}

/// Gộp biểu mẫu; đổi tên trường bị trùng (VD gộp hai bản của cùng một mẫu).
pub fn write_form(doc: &mut Document, forms: Vec<FormInfo>) -> Option<ObjectId> {
    if forms.is_empty() {
        return None;
    }
    let mut names: HashSet<Vec<u8>> = HashSet::new();
    let mut all = vec![];
    let mut dr = None;
    let mut da = None;
    for (k, f) in forms.into_iter().enumerate() {
        if dr.is_none() {
            dr = f.dr;
        }
        if da.is_none() {
            da = f.da;
        }
        for fld in f.fields {
            if let Object::Reference(id) = fld {
                if let Ok(d) = doc.get_dictionary_mut(id) {
                    if let Ok(Object::String(t, fmt)) = d.get(b"T").cloned() {
                        if !names.insert(t.clone()) {
                            let mut nt = t.clone();
                            nt.extend(format!("_{}", k + 1).into_bytes());
                            names.insert(nt.clone());
                            d.set("T", Object::String(nt, fmt));
                        }
                    }
                }
            }
            all.push(fld);
        }
    }
    let mut af = dictionary! { "Fields" => all, "NeedAppearances" => true };
    if let Some(d) = dr {
        af.set("DR", d);
    }
    if let Some(d) = da {
        af.set("DA", d);
    }
    Some(doc.add_object(af))
}
