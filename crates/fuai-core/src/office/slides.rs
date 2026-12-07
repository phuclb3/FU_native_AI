//! Trình chiếu: slide gồm các khung chữ, ảnh, hình; đọc/ghi .pptx.

use super::pkg::{esc, esc_attr, hex, image_ext, image_size, parse_hex, write_zip, Package, XML_HEAD};
use crate::xml::Element;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

pub const EMU_PT: f32 = 12700.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SPara {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub size: f32,
    pub color: Option<[u8; 3]>,
    pub align: TAlign,
    pub bullet: bool,
    pub level: u8,
}

impl SPara {
    pub fn new(text: &str, size: f32) -> Self {
        SPara {
            text: text.into(),
            bold: false,
            italic: false,
            underline: false,
            size,
            color: None,
            align: TAlign::Left,
            bullet: false,
            level: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Role {
    Title,
    Subtitle,
    Body,
    #[default]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Geom {
    #[default]
    Rect,
    RoundRect,
    Ellipse,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub role: Role,
    pub paras: Vec<SPara>,
    pub fill: Option<[u8; 3]>,
    pub line: Option<[u8; 3]>,
    pub geom: Geom,
    /// ảnh (png/jpeg)
    pub image: Option<Vec<u8>>,
    /// căn chữ giữa theo chiều dọc
    pub v_center: bool,
}

impl Shape {
    pub fn text_box(x: f32, y: f32, w: f32, h: f32, role: Role, paras: Vec<SPara>) -> Self {
        Shape {
            x,
            y,
            w,
            h,
            role,
            paras,
            fill: None,
            line: None,
            geom: Geom::Rect,
            image: None,
            v_center: false,
        }
    }
    pub fn text(&self) -> String {
        self.paras.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n")
    }
    /// Đặt lại chữ từ chuỗi nhiều dòng, giữ định dạng dòng đầu.
    pub fn set_text(&mut self, s: &str) {
        let tpl = self.paras.first().cloned().unwrap_or_else(|| SPara::new("", 20.0));
        let old = std::mem::take(&mut self.paras);
        for (i, line) in s.split('\n').enumerate() {
            let mut p = old.get(i).cloned().unwrap_or_else(|| tpl.clone());
            p.text = line.to_string();
            self.paras.push(p);
        }
        if self.paras.is_empty() {
            let mut p = tpl;
            p.text.clear();
            self.paras.push(p);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: &'static str,
    pub bg: [u8; 3],
    pub title: [u8; 3],
    pub text: [u8; 3],
    pub accent: [u8; 3],
}

pub const THEMES: [Theme; 6] = [
    Theme {
        name: "Trắng",
        bg: [255, 255, 255],
        title: [31, 41, 55],
        text: [55, 65, 81],
        accent: [37, 99, 235],
    },
    Theme {
        name: "Xanh đậm",
        bg: [16, 35, 69],
        title: [255, 255, 255],
        text: [214, 224, 240],
        accent: [96, 165, 250],
    },
    Theme {
        name: "Cam FU",
        bg: [255, 250, 245],
        title: [234, 88, 12],
        text: [51, 51, 51],
        accent: [249, 115, 22],
    },
    Theme {
        name: "Xanh lá",
        bg: [240, 253, 244],
        title: [21, 128, 61],
        text: [31, 41, 55],
        accent: [34, 197, 94],
    },
    Theme {
        name: "Tối",
        bg: [24, 24, 27],
        title: [250, 250, 250],
        text: [212, 212, 216],
        accent: [244, 63, 94],
    },
    Theme {
        name: "Đỏ trang trọng",
        bg: [255, 255, 255],
        title: [185, 28, 28],
        text: [41, 37, 36],
        accent: [185, 28, 28],
    },
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Slide {
    pub shapes: Vec<Shape>,
    pub bg: Option<[u8; 3]>,
    pub notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Title,
    Content,
    TwoColumn,
    Section,
    Blank,
}

impl Layout {
    pub const ALL: [Layout; 5] = [Layout::Title, Layout::Content, Layout::TwoColumn, Layout::Section, Layout::Blank];
    pub fn label(self) -> &'static str {
        match self {
            Layout::Title => "Trang bìa",
            Layout::Content => "Tiêu đề + nội dung",
            Layout::TwoColumn => "Hai cột",
            Layout::Section => "Chuyển mục",
            Layout::Blank => "Trống",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    pub slides: Vec<Slide>,
    /// kích thước slide (pt)
    pub width: f32,
    pub height: f32,
    pub theme: usize,
}

impl Default for Deck {
    fn default() -> Self {
        let mut d = Deck {
            slides: vec![],
            width: 960.0,
            height: 540.0,
            theme: 0,
        };
        d.slides
            .push(d.make(Layout::Title, "Tiêu đề bài trình chiếu", &["Tên người trình bày · Đơn vị"]));
        d
    }
}

impl Deck {
    pub fn theme(&self) -> Theme {
        THEMES[self.theme.min(THEMES.len() - 1)]
    }

    /// Tạo slide theo bố cục.
    pub fn make(&self, layout: Layout, title: &str, body: &[&str]) -> Slide {
        let (w, h) = (self.width, self.height);
        let t = self.theme();
        let mk = |text: &str, size: f32, bold: bool, color: [u8; 3], align: TAlign, bullet: bool| SPara {
            text: text.into(),
            bold,
            italic: false,
            underline: false,
            size,
            color: Some(color),
            align,
            bullet,
            level: 0,
        };
        let body_paras = |items: &[&str], size: f32| -> Vec<SPara> {
            let v: Vec<SPara> = items.iter().map(|s| mk(s, size, false, t.text, TAlign::Left, true)).collect();
            if v.is_empty() {
                vec![mk("", size, false, t.text, TAlign::Left, true)]
            } else {
                v
            }
        };
        let mut shapes = vec![];
        match layout {
            Layout::Title => {
                let mut s = Shape::text_box(
                    w * 0.08,
                    h * 0.30,
                    w * 0.84,
                    h * 0.22,
                    Role::Title,
                    vec![mk(title, 44.0, true, t.title, TAlign::Center, false)],
                );
                s.v_center = true;
                shapes.push(s);
                let sub: Vec<SPara> = body.iter().map(|b| mk(b, 22.0, false, t.text, TAlign::Center, false)).collect();
                shapes.push(Shape::text_box(
                    w * 0.12,
                    h * 0.56,
                    w * 0.76,
                    h * 0.16,
                    Role::Subtitle,
                    if sub.is_empty() {
                        vec![mk("", 22.0, false, t.text, TAlign::Center, false)]
                    } else {
                        sub
                    },
                ));
                let mut bar = Shape::text_box(w * 0.42, h * 0.535, w * 0.16, 4.0, Role::Other, vec![]);
                bar.fill = Some(t.accent);
                shapes.push(bar);
            }
            Layout::Content => {
                shapes.push(Shape::text_box(
                    w * 0.06,
                    h * 0.06,
                    w * 0.88,
                    h * 0.16,
                    Role::Title,
                    vec![mk(title, 34.0, true, t.title, TAlign::Left, false)],
                ));
                shapes.push(Shape::text_box(
                    w * 0.06,
                    h * 0.26,
                    w * 0.88,
                    h * 0.66,
                    Role::Body,
                    body_paras(body, 22.0),
                ));
            }
            Layout::TwoColumn => {
                shapes.push(Shape::text_box(
                    w * 0.06,
                    h * 0.06,
                    w * 0.88,
                    h * 0.16,
                    Role::Title,
                    vec![mk(title, 34.0, true, t.title, TAlign::Left, false)],
                ));
                let half = body.len().div_ceil(2);
                shapes.push(Shape::text_box(
                    w * 0.06,
                    h * 0.26,
                    w * 0.42,
                    h * 0.66,
                    Role::Body,
                    body_paras(&body[..half], 20.0),
                ));
                shapes.push(Shape::text_box(
                    w * 0.52,
                    h * 0.26,
                    w * 0.42,
                    h * 0.66,
                    Role::Body,
                    body_paras(&body[half..], 20.0),
                ));
            }
            Layout::Section => {
                let mut s = Shape::text_box(
                    w * 0.08,
                    h * 0.36,
                    w * 0.84,
                    h * 0.2,
                    Role::Title,
                    vec![mk(title, 40.0, true, t.title, TAlign::Left, false)],
                );
                s.v_center = true;
                shapes.push(s);
                let mut bar = Shape::text_box(w * 0.08, h * 0.58, w * 0.12, 5.0, Role::Other, vec![]);
                bar.fill = Some(t.accent);
                shapes.push(bar);
            }
            Layout::Blank => {}
        }
        Slide {
            shapes,
            bg: None,
            notes: String::new(),
        }
    }

    /// Đổi chủ đề màu: tô lại màu chữ tiêu đề/nội dung theo chủ đề mới.
    pub fn set_theme(&mut self, i: usize) {
        let old = self.theme();
        self.theme = i.min(THEMES.len() - 1);
        let t = self.theme();
        for s in self.slides.iter_mut() {
            s.bg = None;
            for sh in s.shapes.iter_mut() {
                if sh.fill == Some(old.accent) {
                    sh.fill = Some(t.accent);
                }
                for p in sh.paras.iter_mut() {
                    let target = if sh.role == Role::Title { t.title } else { t.text };
                    if p.color.is_none() || p.color == Some(old.title) || p.color == Some(old.text) {
                        p.color = Some(target);
                    }
                }
            }
        }
    }

    pub fn slide_bg(&self, s: &Slide) -> [u8; 3] {
        s.bg.unwrap_or(self.theme().bg)
    }

    pub fn outline(&self) -> String {
        let mut o = String::new();
        for (i, s) in self.slides.iter().enumerate() {
            o.push_str(&format!("Slide {}:\n", i + 1));
            for sh in &s.shapes {
                let t = sh.text();
                if !t.trim().is_empty() {
                    o.push_str(&format!("  {}\n", t.replace('\n', "\n  ")));
                }
            }
        }
        o
    }

    // -------------------------------------------------------------- mở .pptx

    pub fn open(path: &Path) -> Result<Self> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "ppt" || ext == "odp" {
            let out = std::env::temp_dir().join(format!("fuai-ppt-{}.pptx", std::process::id()));
            crate::convert::convert_with_office(path, &out, "pptx")?;
            return Self::from_bytes(&std::fs::read(&out)?);
        }
        Self::from_bytes(&std::fs::read(path)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let pkg = Package::from_bytes(bytes)?;
        let pres = pkg
            .xml("ppt/presentation.xml")
            .ok_or_else(|| anyhow!("Không phải tệp PowerPoint (.pptx)"))?;
        let mut d = Deck {
            slides: vec![],
            width: 960.0,
            height: 540.0,
            theme: 0,
        };
        if let Some(sz) = pres.root.child("p:sldSz") {
            if let (Some(cx), Some(cy)) = (
                sz.attr("cx").and_then(|v| v.parse::<f32>().ok()),
                sz.attr("cy").and_then(|v| v.parse::<f32>().ok()),
            ) {
                d.width = cx / EMU_PT;
                d.height = cy / EMU_PT;
            }
        }
        let rels = pkg.rels("ppt/presentation.xml");
        let ids: Vec<String> = pres
            .root
            .child("p:sldIdLst")
            .map(|l| l.elements().filter_map(|e| e.attr("r:id")).collect())
            .unwrap_or_default();
        for rid in ids {
            let Some(path) = rels.iter().find(|r| r.0 == rid).map(|r| r.2.clone()) else {
                continue;
            };
            if let Ok(s) = read_slide(&pkg, &path) {
                d.slides.push(s);
            }
        }
        if d.slides.is_empty() {
            d.slides.push(d.make(Layout::Blank, "", &[]));
        }
        Ok(d)
    }

    // -------------------------------------------------------------- lưu .pptx

    pub fn save(&self, path: &Path) -> Result<()> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "pdf" {
            let tmp = std::env::temp_dir().join(format!("fuai-deck-{}.pptx", std::process::id()));
            write_zip(&tmp, &self.to_entries())?;
            crate::convert::convert_with_office(&tmp, path, "pdf")?;
            let _ = std::fs::remove_file(&tmp);
            return Ok(());
        }
        write_zip(path, &self.to_entries())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let tmp = std::env::temp_dir().join(format!("fuai-deck-b-{}-{}.pptx", std::process::id(), crate::workflow::new_id()));
        write_zip(&tmp, &self.to_entries())?;
        let b = std::fs::read(&tmp)?;
        let _ = std::fs::remove_file(&tmp);
        Ok(b)
    }

    fn to_entries(&self) -> Vec<(String, Vec<u8>)> {
        const NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";
        let e = |pt: f32| (pt * EMU_PT).round() as i64;
        let mut entries: Vec<(String, Vec<u8>)> = vec![];
        let mut ct_slides = String::new();
        let mut pres_rels = String::from(
            "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"theme/theme1.xml\"/>\
<Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/presProps\" Target=\"presProps.xml\"/>\
<Relationship Id=\"rId4\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/viewProps\" Target=\"viewProps.xml\"/>\
<Relationship Id=\"rId5\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles\" Target=\"tableStyles.xml\"/>",
        );
        let mut sld_ids = String::new();
        let mut img_n = 0;
        let th = self.theme();
        for (i, s) in self.slides.iter().enumerate() {
            let n = i + 1;
            pres_rels.push_str(&format!(
                "<Relationship Id=\"rIdS{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide{n}.xml\"/>"
            ));
            sld_ids.push_str(&format!("<p:sldId id=\"{}\" r:id=\"rIdS{n}\"/>", 255 + n));
            ct_slides.push_str(&format!(
                "<Override PartName=\"/ppt/slides/slide{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"
            ));
            let mut srels = String::from(
                "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>",
            );
            let mut tree = String::new();
            for (k, sh) in s.shapes.iter().enumerate() {
                let id = k + 2;
                let xfrm = format!(
                    "<a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
                    e(sh.x),
                    e(sh.y),
                    e(sh.w.max(1.0)),
                    e(sh.h.max(1.0))
                );
                if let Some(img) = &sh.image {
                    img_n += 1;
                    let ext = image_ext(img);
                    let name = format!("image{img_n}.{ext}");
                    entries.push((format!("ppt/media/{name}"), img.clone()));
                    srels.push_str(&format!(
                        "<Relationship Id=\"rIdI{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/{name}\"/>"
                    ));
                    tree.push_str(&format!(
                        "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Ảnh {id}\"/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"rIdI{id}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{xfrm}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>"
                    ));
                    continue;
                }
                let name = match sh.role {
                    Role::Title => format!("Title {id}"),
                    Role::Subtitle => format!("Subtitle {id}"),
                    Role::Body => format!("Content {id}"),
                    Role::Other => format!("Shape {id}"),
                };
                let geom = match sh.geom {
                    Geom::Rect => "rect",
                    Geom::RoundRect => "roundRect",
                    Geom::Ellipse => "ellipse",
                };
                let fill = sh
                    .fill
                    .map(|c| format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(c)))
                    .unwrap_or_else(|| "<a:noFill/>".into());
                let line = sh
                    .line
                    .map(|c| {
                        format!(
                            "<a:ln w=\"19050\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:ln>",
                            hex(c)
                        )
                    })
                    .unwrap_or_else(|| "<a:ln><a:noFill/></a:ln>".into());
                let mut body = String::new();
                for p in &sh.paras {
                    let algn = match p.align {
                        TAlign::Left => "l",
                        TAlign::Center => "ctr",
                        TAlign::Right => "r",
                    };
                    let bullet = if p.bullet {
                        format!(" marL=\"{}\" indent=\"-285750\"", 285750 + p.level as i64 * 457200)
                    } else if p.level > 0 {
                        format!(" marL=\"{}\" indent=\"0\"", p.level as i64 * 457200)
                    } else {
                        String::new()
                    };
                    let bu = if p.bullet {
                        "<a:buFont typeface=\"Arial\"/><a:buChar char=\"•\"/>"
                    } else {
                        "<a:buNone/>"
                    };
                    let rpr = format!(
                        "lang=\"vi-VN\" sz=\"{}\"{}{}{} dirty=\"0\"",
                        (p.size * 100.0).round() as i64,
                        if p.bold { " b=\"1\"" } else { "" },
                        if p.italic { " i=\"1\"" } else { "" },
                        if p.underline { " u=\"sng\"" } else { "" }
                    );
                    let color = p
                        .color
                        .map(|c| format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(c)))
                        .unwrap_or_default();
                    let fonts = "<a:latin typeface=\"Arial\"/><a:cs typeface=\"Arial\"/>";
                    if p.text.is_empty() {
                        body.push_str(&format!(
                            "<a:p><a:pPr algn=\"{algn}\"{bullet}>{bu}</a:pPr><a:endParaRPr {rpr}>{color}{fonts}</a:endParaRPr></a:p>"
                        ));
                    } else {
                        body.push_str(&format!(
                            "<a:p><a:pPr algn=\"{algn}\"{bullet}>{bu}</a:pPr><a:r><a:rPr {rpr}>{color}{fonts}</a:rPr><a:t>{}</a:t></a:r></a:p>",
                            esc(&p.text)
                        ));
                    }
                }
                if body.is_empty() {
                    body.push_str("<a:p><a:endParaRPr lang=\"vi-VN\" dirty=\"0\"/></a:p>");
                }
                tree.push_str(&format!(
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr{}/><p:nvPr/></p:nvSpPr><p:spPr>{xfrm}<a:prstGeom prst=\"{geom}\"><a:avLst/></a:prstGeom>{fill}{line}</p:spPr><p:txBody><a:bodyPr wrap=\"square\" lIns=\"91440\" tIns=\"45720\" rIns=\"91440\" bIns=\"45720\" anchor=\"{}\"><a:normAutofit/></a:bodyPr><a:lstStyle/>{body}</p:txBody></p:sp>",
                    esc_attr(&name),
                    if sh.fill.is_none() && sh.role != Role::Other { " txBox=\"1\"" } else { "" },
                    if sh.v_center { "ctr" } else { "t" },
                ));
            }
            let bg = self.slide_bg(s);
            let slide = format!(
                "{XML_HEAD}<p:sld {NS}><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>{tree}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
                hex(bg)
            );
            entries.push((format!("ppt/slides/slide{n}.xml"), slide.into_bytes()));
            entries.push((
                format!("ppt/slides/_rels/slide{n}.xml.rels"),
                format!("{XML_HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{srels}</Relationships>").into_bytes(),
            ));
        }
        let pres = format!(
            "{XML_HEAD}<p:presentation {NS} saveSubsetFonts=\"1\"><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst><p:sldIdLst>{sld_ids}</p:sldIdLst><p:sldSz cx=\"{}\" cy=\"{}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/><p:defaultTextStyle><a:defPPr><a:defRPr lang=\"vi-VN\"/></a:defPPr></p:defaultTextStyle></p:presentation>",
            e(self.width),
            e(self.height)
        );
        let master = format!(
            "{XML_HEAD}<p:sldMaster {NS}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle><a:lvl1pPr algn=\"l\"><a:defRPr sz=\"4000\" kern=\"1200\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"+mj-lt\"/></a:defRPr></a:lvl1pPr></p:titleStyle><p:bodyStyle><a:lvl1pPr marL=\"228600\" indent=\"-228600\"><a:defRPr sz=\"2400\" kern=\"1200\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"+mn-lt\"/></a:defRPr></a:lvl1pPr></p:bodyStyle><p:otherStyle><a:defPPr><a:defRPr lang=\"vi-VN\"/></a:defPPr></p:otherStyle></p:txStyles></p:sldMaster>"
        );
        let layout = format!(
            "{XML_HEAD}<p:sldLayout {NS} type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\"><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"
        );
        let theme = theme_xml(&th);
        let ct = format!(
            "{XML_HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/>\
<Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/><Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/><Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/><Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/><Override PartName=\"/ppt/presProps.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presProps+xml\"/><Override PartName=\"/ppt/viewProps.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.viewProps+xml\"/><Override PartName=\"/ppt/tableStyles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml\"/>{ct_slides}<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/><Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/></Types>"
        );
        let rel = |body: &str| {
            format!(
                "{XML_HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{body}</Relationships>"
            )
            .into_bytes()
        };
        let mut out: Vec<(String, Vec<u8>)> = vec![
            ("[Content_Types].xml".into(), ct.into_bytes()),
            ("_rels/.rels".into(), super::doc::root_rels("ppt/presentation.xml").into_bytes()),
            ("ppt/presentation.xml".into(), pres.into_bytes()),
            ("ppt/_rels/presentation.xml.rels".into(), rel(&pres_rels)),
            ("ppt/slideMasters/slideMaster1.xml".into(), master.into_bytes()),
            (
                "ppt/slideMasters/_rels/slideMaster1.xml.rels".into(),
                rel("<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme1.xml\"/>"),
            ),
            ("ppt/slideLayouts/slideLayout1.xml".into(), layout.into_bytes()),
            (
                "ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(),
                rel("<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/>"),
            ),
            ("ppt/theme/theme1.xml".into(), theme.into_bytes()),
            (
                "ppt/presProps.xml".into(),
                format!("{XML_HEAD}<p:presentationPr {NS}/>").into_bytes(),
            ),
            (
                "ppt/viewProps.xml".into(),
                format!("{XML_HEAD}<p:viewPr {NS}><p:normalViewPr><p:restoredLeft sz=\"15620\"/><p:restoredTop sz=\"94660\"/></p:normalViewPr><p:gridSpacing cx=\"76200\" cy=\"76200\"/></p:viewPr>").into_bytes(),
            ),
            (
                "ppt/tableStyles.xml".into(),
                format!("{XML_HEAD}<a:tblStyleLst xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" def=\"{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}\"/>").into_bytes(),
            ),
            ("docProps/core.xml".into(), super::doc::core_props().into_bytes()),
            ("docProps/app.xml".into(), super::doc::app_props().into_bytes()),
        ];
        out.extend(entries);
        out
    }
}

fn theme_xml(t: &Theme) -> String {
    let fill3 = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>".repeat(3);
    let ln = |w: u32| {
        format!("<a:ln w=\"{w}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:prstDash val=\"solid\"/><a:miter lim=\"800000\"/></a:ln>")
    };
    format!(
        "{XML_HEAD}<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"FU Native AI\"><a:themeElements><a:clrScheme name=\"FU\">\
<a:dk1><a:srgbClr val=\"{}\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1><a:dk2><a:srgbClr val=\"1F2937\"/></a:dk2><a:lt2><a:srgbClr val=\"F3F4F6\"/></a:lt2>\
<a:accent1><a:srgbClr val=\"{}\"/></a:accent1><a:accent2><a:srgbClr val=\"F97316\"/></a:accent2><a:accent3><a:srgbClr val=\"22C55E\"/></a:accent3><a:accent4><a:srgbClr val=\"EAB308\"/></a:accent4><a:accent5><a:srgbClr val=\"8B5CF6\"/></a:accent5><a:accent6><a:srgbClr val=\"EF4444\"/></a:accent6>\
<a:hlink><a:srgbClr val=\"2563EB\"/></a:hlink><a:folHlink><a:srgbClr val=\"7C3AED\"/></a:folHlink></a:clrScheme>\
<a:fontScheme name=\"FU\"><a:majorFont><a:latin typeface=\"Arial\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"Arial\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme>\
<a:fmtScheme name=\"FU\"><a:fillStyleLst>{fill3}</a:fillStyleLst><a:lnStyleLst>{}{}{}</a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst>{fill3}</a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>",
        hex(t.text),
        hex(t.accent),
        ln(6350),
        ln(12700),
        ln(19050)
    )
}

// ------------------------------------------------------------------ đọc slide

struct ThemeColors(HashMap<String, [u8; 3]>);

impl ThemeColors {
    fn get(&self, name: &str) -> Option<[u8; 3]> {
        let key = match name {
            "tx1" => "dk1",
            "bg1" => "lt1",
            "tx2" => "dk2",
            "bg2" => "lt2",
            k => k,
        };
        self.0.get(key).copied()
    }
}

fn color_of(e: &Element, tc: &ThemeColors) -> Option<[u8; 3]> {
    let sf = if e.name == "a:solidFill" { Some(e) } else { e.child("a:solidFill") }?;
    if let Some(c) = sf.child("a:srgbClr").and_then(|c| c.attr("val")) {
        return parse_hex(&c);
    }
    if let Some(c) = sf.child("a:schemeClr").and_then(|c| c.attr("val")) {
        return tc.get(&c);
    }
    sf.child("a:sysClr").and_then(|c| c.attr("lastClr")).and_then(|v| parse_hex(&v))
}

fn xfrm_of(sp_pr: Option<&Element>) -> Option<(f32, f32, f32, f32)> {
    let x = sp_pr?.child("a:xfrm")?;
    let off = x.child("a:off")?;
    let ext = x.child("a:ext")?;
    let g = |e: &Element, k: &str| e.attr(k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / EMU_PT;
    Some((g(off, "x"), g(off, "y"), g(ext, "cx"), g(ext, "cy")))
}

/// Vị trí và cỡ chữ mặc định của placeholder (type, idx) tìm trong layout rồi master.
fn placeholder_info(pkg: &Package, parts: &[String], ty: &str, idx: &str) -> (Option<(f32, f32, f32, f32)>, Option<f32>) {
    for part in parts {
        let Some(x) = pkg.xml(part) else { continue };
        let Some(tree) = x.root.child("p:cSld").and_then(|c| c.child("p:spTree")) else {
            continue;
        };
        for sp in tree.elements().filter(|e| e.name == "p:sp") {
            let ph = sp.child("p:nvSpPr").and_then(|n| n.child("p:nvPr")).and_then(|n| n.child("p:ph"));
            let Some(ph) = ph else { continue };
            let pty = ph.attr("type").unwrap_or_else(|| "body".into());
            let pidx = ph.attr("idx").unwrap_or_default();
            let same_type = norm_ph(&pty) == norm_ph(ty);
            if (same_type && (idx.is_empty() || pidx == idx || ty != "body")) || (!idx.is_empty() && pidx == idx) {
                let sz = {
                    let mut v = vec![];
                    sp.find_all("a:defRPr", &mut v);
                    v.first()
                        .and_then(|r| r.attr("sz"))
                        .and_then(|s| s.parse::<f32>().ok())
                        .map(|s| s / 100.0)
                };
                if let Some(xf) = xfrm_of(sp.child("p:spPr")) {
                    return (Some(xf), sz);
                }
            }
        }
    }
    (None, None)
}

fn norm_ph(t: &str) -> &str {
    match t {
        "ctrTitle" | "title" => "title",
        "subTitle" => "subTitle",
        "obj" | "body" => "body",
        x => x,
    }
}

fn read_slide(pkg: &Package, path: &str) -> Result<Slide> {
    let x = pkg.xml(path).ok_or_else(|| anyhow!("thiếu slide"))?;
    let rels = pkg.rels(path);
    let layout = rels.iter().find(|r| r.1.ends_with("/slideLayout")).map(|r| r.2.clone());
    let master = layout
        .as_ref()
        .and_then(|l| pkg.rels(l).into_iter().find(|r| r.1.ends_with("/slideMaster")).map(|r| r.2));
    let theme = master
        .as_ref()
        .and_then(|m| pkg.rels(m).into_iter().find(|r| r.1.ends_with("/theme")).map(|r| r.2));
    let mut tc = ThemeColors(HashMap::new());
    if let Some(cs) = theme
        .and_then(|t| pkg.xml(&t))
        .and_then(|t| t.root.child("a:themeElements").and_then(|e| e.child("a:clrScheme")).cloned())
    {
        for c in cs.elements() {
            let key = c.name.trim_start_matches("a:").to_string();
            let v = c
                .child("a:srgbClr")
                .and_then(|x| x.attr("val"))
                .or_else(|| c.child("a:sysClr").and_then(|x| x.attr("lastClr")))
                .and_then(|v| parse_hex(&v));
            if let Some(v) = v {
                tc.0.insert(key, v);
            }
        }
    }
    let ph_parts: Vec<String> = [layout.clone(), master.clone()].into_iter().flatten().collect();
    let csld = x.root.child("p:cSld").ok_or_else(|| anyhow!("slide rỗng"))?;
    let mut bg = csld.child("p:bg").and_then(|b| b.child("p:bgPr")).and_then(|b| color_of(b, &tc));
    if bg.is_none() {
        // nền kế thừa từ layout / master
        for p in &ph_parts {
            if let Some(c) = pkg.xml(p).and_then(|x| {
                x.root
                    .child("p:cSld")
                    .and_then(|c| c.child("p:bg"))
                    .and_then(|b| b.child("p:bgPr"))
                    .and_then(|b| color_of(b, &tc))
            }) {
                bg = Some(c);
                break;
            }
        }
    }
    let mut slide = Slide {
        shapes: vec![],
        bg,
        notes: String::new(),
    };
    if let Some(tree) = csld.child("p:spTree") {
        read_tree(pkg, &rels, &ph_parts, &tc, tree, (0.0, 0.0), &mut slide.shapes);
    }
    // ghi chú
    if let Some(n) = rels.iter().find(|r| r.1.ends_with("/notesSlide")).and_then(|r| pkg.xml(&r.2)) {
        let mut sps = vec![];
        n.root.find_all("p:sp", &mut sps);
        for sp in sps {
            let is_body = sp
                .child("p:nvSpPr")
                .and_then(|n| n.child("p:nvPr"))
                .and_then(|n| n.child("p:ph"))
                .and_then(|p| p.attr("type"))
                .as_deref()
                == Some("body");
            if is_body {
                let mut ts = vec![];
                sp.find_all("a:t", &mut ts);
                slide.notes = ts.iter().map(|t| t.text()).collect::<Vec<_>>().join(" ");
            }
        }
    }
    Ok(slide)
}

fn read_tree(
    pkg: &Package,
    rels: &[(String, String, String)],
    ph_parts: &[String],
    tc: &ThemeColors,
    tree: &Element,
    off: (f32, f32),
    out: &mut Vec<Shape>,
) {
    for e in tree.elements() {
        match e.name.as_str() {
            "p:sp" => {
                let ph = e.child("p:nvSpPr").and_then(|n| n.child("p:nvPr")).and_then(|n| n.child("p:ph"));
                let (ty, idx) = ph
                    .map(|p| (p.attr("type").unwrap_or_else(|| "body".into()), p.attr("idx").unwrap_or_default()))
                    .unwrap_or_default();
                let cname = e
                    .child("p:nvSpPr")
                    .and_then(|n| n.child("p:cNvPr"))
                    .and_then(|c| c.attr("name"))
                    .unwrap_or_default();
                let role = match norm_ph(&ty) {
                    "title" if ph.is_some() => Role::Title,
                    "subTitle" if ph.is_some() => Role::Subtitle,
                    "body" if ph.is_some() => Role::Body,
                    _ if cname.starts_with("Title") => Role::Title,
                    _ if cname.starts_with("Subtitle") => Role::Subtitle,
                    _ if cname.starts_with("Content") => Role::Body,
                    _ => Role::Other,
                };
                if matches!(ty.as_str(), "dt" | "ftr" | "sldNum") {
                    continue;
                }
                let sp_pr = e.child("p:spPr");
                let (mut inh_xf, inh_sz) = if ph.is_some() {
                    placeholder_info(pkg, ph_parts, &ty, &idx)
                } else {
                    (None, None)
                };
                let xf = xfrm_of(sp_pr).or(inh_xf.take());
                let Some((x, y, w, h)) = xf else { continue };
                let def_size = inh_sz.unwrap_or(match role {
                    Role::Title => 40.0,
                    Role::Subtitle => 24.0,
                    Role::Body => 24.0,
                    Role::Other => 18.0,
                });
                let mut paras = vec![];
                if let Some(tb) = e.child("p:txBody") {
                    let anchor = tb.child("a:bodyPr").and_then(|b| b.attr("anchor"));
                    let _ = anchor;
                    for p in tb.elements().filter(|p| p.name == "a:p") {
                        let ppr = p.child("a:pPr");
                        let mut sp = SPara::new("", def_size);
                        sp.align = match ppr.and_then(|x| x.attr("algn")).as_deref() {
                            Some("ctr") => TAlign::Center,
                            Some("r") => TAlign::Right,
                            _ => TAlign::Left,
                        };
                        sp.level = ppr.and_then(|x| x.attr("lvl")).and_then(|v| v.parse().ok()).unwrap_or(0);
                        let explicit_none = ppr.map(|x| x.child("a:buNone").is_some()).unwrap_or(false);
                        let explicit_bu = ppr
                            .map(|x| x.child("a:buChar").is_some() || x.child("a:buAutoNum").is_some())
                            .unwrap_or(false);
                        sp.bullet = explicit_bu || (role == Role::Body && ph.is_some() && !explicit_none);
                        let mut first = true;
                        for r in p.elements() {
                            match r.name.as_str() {
                                "a:r" | "a:fld" => {
                                    let t = r.child("a:t").map(|t| t.text()).unwrap_or_default();
                                    if first {
                                        if let Some(rp) = r.child("a:rPr") {
                                            sp.bold = rp.attr("b").as_deref() == Some("1");
                                            sp.italic = rp.attr("i").as_deref() == Some("1");
                                            sp.underline = rp.attr("u").map(|u| u != "none").unwrap_or(false);
                                            if let Some(s) = rp.attr("sz").and_then(|s| s.parse::<f32>().ok()) {
                                                sp.size = s / 100.0;
                                            }
                                            sp.color = color_of(rp, tc);
                                        }
                                        first = false;
                                    }
                                    sp.text.push_str(&t);
                                }
                                "a:br" => sp.text.push(' '),
                                _ => {}
                            }
                        }
                        paras.push(sp);
                    }
                }
                let fill = sp_pr.and_then(|s| color_of(s, tc));
                let line = sp_pr.and_then(|s| s.child("a:ln")).and_then(|l| color_of(l, tc));
                let geom = match sp_pr.and_then(|s| s.child("a:prstGeom")).and_then(|g| g.attr("prst")).as_deref() {
                    Some("ellipse") => Geom::Ellipse,
                    Some("roundRect") => Geom::RoundRect,
                    _ => Geom::Rect,
                };
                let v_center = e
                    .child("p:txBody")
                    .and_then(|t| t.child("a:bodyPr"))
                    .and_then(|b| b.attr("anchor"))
                    .as_deref()
                    == Some("ctr")
                    || role == Role::Title && ph.is_some() && ty == "ctrTitle";
                if paras.iter().all(|p| p.text.is_empty()) && fill.is_none() && line.is_none() && ph.is_some() {
                    // placeholder rỗng (chưa nhập) — bỏ
                    continue;
                }
                out.push(Shape {
                    x: x + off.0,
                    y: y + off.1,
                    w,
                    h,
                    role,
                    paras,
                    fill,
                    line,
                    geom,
                    image: None,
                    v_center,
                });
            }
            "p:pic" => {
                let rid = e
                    .child("p:blipFill")
                    .and_then(|b| b.child("a:blip"))
                    .and_then(|b| b.attr("r:embed"));
                let Some(target) = rid.and_then(|rid| rels.iter().find(|r| r.0 == rid)).map(|r| r.2.clone()) else {
                    continue;
                };
                let Some(bytes) = pkg.get(&target).map(|b| b.to_vec()) else {
                    continue;
                };
                if image_size(&bytes).is_none() {
                    continue; // emf/wmf — không hiển thị được
                }
                let Some((x, y, w, h)) = xfrm_of(e.child("p:spPr")) else { continue };
                let mut s = Shape::text_box(x + off.0, y + off.1, w, h, Role::Other, vec![]);
                s.image = Some(bytes);
                out.push(s);
            }
            "p:grpSp" => {
                let gx = e.child("p:grpSpPr").and_then(|g| g.child("a:xfrm"));
                let d = gx
                    .and_then(|x| {
                        let off = x.child("a:off")?;
                        let ch = x.child("a:chOff")?;
                        let g = |e: &Element, k: &str| e.attr(k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / EMU_PT;
                        Some((g(off, "x") - g(ch, "x"), g(off, "y") - g(ch, "y")))
                    })
                    .unwrap_or((0.0, 0.0));
                read_tree(pkg, rels, ph_parts, tc, e, (off.0 + d.0, off.1 + d.1), out);
            }
            "p:graphicFrame" => {
                // bảng → khung chữ (mỗi hàng một dòng)
                let mut trs = vec![];
                e.find_all("a:tr", &mut trs);
                if trs.is_empty() {
                    continue;
                }
                let xf = e.child("p:xfrm").and_then(|x| {
                    let off = x.child("a:off")?;
                    let ext = x.child("a:ext")?;
                    let g = |e: &Element, k: &str| e.attr(k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / EMU_PT;
                    Some((g(off, "x"), g(off, "y"), g(ext, "cx"), g(ext, "cy")))
                });
                let Some((x, y, w, h)) = xf else { continue };
                let paras = trs
                    .iter()
                    .map(|tr| {
                        let cells: Vec<String> = tr
                            .elements()
                            .filter(|c| c.name == "a:tc")
                            .map(|c| {
                                let mut ts = vec![];
                                c.find_all("a:t", &mut ts);
                                ts.iter().map(|t| t.text()).collect::<String>()
                            })
                            .collect();
                        SPara::new(&cells.join("   |   "), 16.0)
                    })
                    .collect();
                let mut s = Shape::text_box(x + off.0, y + off.1, w, h, Role::Other, paras);
                s.line = Some([156, 163, 175]);
                out.push(s);
            }
            _ => {}
        }
    }
}

/// Ảnh → khung ảnh giữ tỉ lệ, rộng tối đa `max_w`.
pub fn image_shape(bytes: Vec<u8>, deck: &Deck) -> Shape {
    let (pw, ph) = image_size(&bytes).unwrap_or((800, 600));
    let max_w = deck.width * 0.6;
    let max_h = deck.height * 0.6;
    let k = (max_w / pw as f32).min(max_h / ph as f32);
    let (w, h) = (pw as f32 * k, ph as f32 * k);
    let mut s = Shape::text_box((deck.width - w) / 2.0, (deck.height - h) / 2.0, w, h, Role::Other, vec![]);
    s.image = Some(bytes);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pptx_roundtrip() {
        let mut d = Deck::default();
        d.slides
            .push(d.make(Layout::Content, "Nội dung chính", &["Ý thứ nhất", "Ý thứ hai"]));
        d.slides.push(d.make(Layout::TwoColumn, "So sánh", &["A", "B", "C", "D"]));
        d.set_theme(2);
        let b = d.to_bytes().unwrap();
        let d2 = Deck::from_bytes(&b).unwrap();
        assert_eq!(d2.slides.len(), 3);
        let s1 = &d2.slides[1];
        assert!(s1.shapes.iter().any(|s| s.text() == "Nội dung chính" && s.paras[0].bold));
        let body = s1.shapes.iter().find(|s| s.text().contains("Ý thứ hai")).unwrap();
        assert!(body.paras[0].bullet);
        assert!((body.paras[0].size - 22.0).abs() < 0.1);
        assert_eq!(d2.slides[0].bg, Some(THEMES[2].bg));
        assert!((d2.width - 960.0).abs() < 0.5);
    }
}
