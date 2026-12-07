use fuai_core::docx::DocxPackage;
use fuai_core::nd30::{self, FormatSpec, Role};
use fuai_core::pdf;
use std::path::PathBuf;

fn fixture(n: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(n)
}

#[test]
fn format_quyet_dinh() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.docx");
    let (rep, issues) = nd30::format_file(&fixture("quyetdinh.docx"), &out, &FormatSpec::default()).unwrap();
    assert!(rep.paragraphs.iter().any(|p| p.role == Role::TenLoai));
    assert!(rep.rules_inserted >= 3);
    // chỉ cảnh báo về ngày tháng thiếu số 0
    assert!(issues.iter().all(|i| i.message.contains("số 0")), "{issues:?}");

    let pkg = DocxPackage::open(&out).unwrap();
    let xml = pkg.document.to_string();
    assert!(xml.contains("QUYẾT ĐỊNH"), "tên loại phải được in hoa");
    assert!(xml.contains(r#"w:left="1701""#), "lề trái 30 mm");
    assert!(xml.contains("<w:titlePg/>"), "ẩn số trang đầu");
    assert!(xml.contains(r#"w:ascii="Times New Roman""#));
    assert!(pkg.part("word/header_vb_page.xml").is_some());

    // chạy lại lần 2 không nhân đôi đường kẻ
    let out2 = dir.path().join("out2.docx");
    let (rep2, _) = nd30::format_file(&out, &out2, &FormatSpec::default()).unwrap();
    assert_eq!(rep2.rules_inserted, rep.rules_inserted);
    assert_eq!(rep2.paragraphs.len(), rep.paragraphs.len());
}

#[test]
fn cong_van_signature_table() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("cv.docx");
    let (rep, _) = nd30::format_file(&fixture("congvan.docx"), &out, &FormatSpec::default()).unwrap();
    let nn = rep.paragraphs.iter().find(|p| p.role == Role::NoiNhan).unwrap();
    assert!(nn.in_table, "nơi nhận phải được đưa vào bảng chữ ký");
    let ht = rep.paragraphs.iter().find(|p| p.role == Role::HoTen).unwrap();
    assert_eq!(ht.text, "Hoàng Minh Sơn");
}

#[test]
fn prompt_patch() {
    let mut s = FormatSpec::default();
    let r = fuai_core::ai::tasks::prompt_to_patch(None, &s, "cỡ chữ 13; lề phải 2cm; in đậm Điều 2").unwrap();
    s.apply_json_patch(&r.patch).unwrap();
    assert_eq!(s.body_size, 13.0);
    assert_eq!(s.page.margin_right_mm, 20.0);
    assert_eq!(s.overrides.len(), 1);
}

#[test]
fn pdf_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    // tạo ảnh và PDF 3 trang
    let img = dir.path().join("a.png");
    image::RgbaImage::from_pixel(60, 90, image::Rgba([200, 30, 30, 128]))
        .save(&img)
        .unwrap();
    let src = dir.path().join("src.pdf");
    assert_eq!(
        pdf::images_to_pdf(&[img.clone(), img.clone(), img.clone()], &src, 10.0, false).unwrap(),
        3
    );

    let merged = dir.path().join("m.pdf");
    assert_eq!(
        pdf::merge(&[(src.clone(), None), (src.clone(), Some("2-3".into()))], &merged).unwrap(),
        5
    );
    assert_eq!(pdf::info(&merged, None).unwrap().pages, 5);

    let parts = pdf::split(&merged, &pdf::SplitMode::Every(2), &dir.path().join("sp"), None).unwrap();
    assert_eq!(parts.len(), 3);

    let del = dir.path().join("d.pdf");
    assert_eq!(pdf::delete_pages(&merged, "1,last", &del, None).unwrap(), 3);

    let rot = dir.path().join("r.pdf");
    pdf::rotate(&merged, "odd", 90, &rot, None).unwrap();
    let wm = dir.path().join("w.pdf");
    if pdf::font::load_system_font(true).is_ok() {
        pdf::stamp_text(&rot, &pdf::TextStamp::default(), &wm, None).unwrap();
        pdf::number_pages(&wm, &pdf::PageNumbering::default(), &dir.path().join("n.pdf"), None).unwrap();
    }
    let enc = dir.path().join("e.pdf");
    pdf::encrypt(&merged, &enc, "123", "", true, false, false).unwrap();
    assert!(pdf::info(&enc, Some("123")).unwrap().encrypted);
    let dec = dir.path().join("dec.pdf");
    pdf::decrypt(&enc, "123", &dec).unwrap();
    assert_eq!(pdf::info(&dec, None).unwrap().pages, 5);

    assert_eq!(pdf::parse_ranges("1-3,5,last", 9).unwrap(), vec![1, 2, 3, 5, 9]);
    assert_eq!(pdf::parse_ranges("3-1", 9).unwrap(), vec![3, 2, 1]);
    assert!(pdf::parse_ranges("12", 9).is_err());
}

// ---------------------------------------------------------------- sửa chữ, tìm-thay, xóa thông tin

fn page_text(p: &std::path::Path, page: u32) -> String {
    let doc = pdf::open(p, None).unwrap();
    pdf::text::page_lines(&doc, page)
        .unwrap()
        .iter()
        .map(|l| l.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn pdf_edit_replace_redact() {
    let dir = tempfile::tempdir().unwrap();
    let src = fixture("qd_nd30.pdf");
    let t = page_text(&src, 1);
    assert!(t.contains("CỘNG HÒA XÃ HỘI CHỦ NGHĨA VIỆT NAM"), "{t}");

    // sửa một dòng (dòng ngày tháng)
    let doc = pdf::open(&src, None).unwrap();
    let lines = pdf::text::page_lines(&doc, 1).unwrap();
    let li = lines.iter().position(|l| l.text.contains("ngày 5 tháng 1")).unwrap();
    let e1 = dir.path().join("e1.pdf");
    pdf::edit::edit_lines(
        &src,
        &[pdf::edit::LineEdit {
            page: 1,
            line: li,
            text: "Cần Thơ, ngày 05 tháng 01 năm 2026".into(),
            size: None,
            color: None,
        }],
        &e1,
        None,
    )
    .unwrap();
    let t1 = page_text(&e1, 1);
    assert!(t1.contains("ngày 05 tháng 01") && !t1.contains("ngày 5 tháng 1 "), "{t1}");

    // tìm & thay
    let e2 = dir.path().join("e2.pdf");
    let n = pdf::edit::replace_text(&e1, "Tổ công tác", "Tổ chuyên trách", true, &e2, None).unwrap();
    assert!(n >= 3);
    let t2 = page_text(&e2, 1);
    assert!(t2.contains("Tổ chuyên trách") && !t2.contains("Tổ công tác"));

    // xóa thật thông tin
    let e3 = dir.path().join("e3.pdf");
    let r = pdf::edit::redact_text(&e2, &["125/QĐ".to_string(), "TCCB".to_string()], true, true, &e3, None).unwrap();
    assert!(r.glyphs_removed >= 10);
    let t3 = page_text(&e3, 1);
    assert!(!t3.contains("125/QĐ") && !t3.contains("TCCB"), "{t3}");
}

#[test]
fn merge_keeps_bookmarks_and_forms() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("m.pdf");
    let f = fixture("form_bm.pdf");
    pdf::merge(&[(f.clone(), None), (f.clone(), Some("1".into()))], &out).unwrap();
    let doc = pdf::open(&out, None).unwrap();
    let outl = pdf::structure::collect_outlines(&doc);
    assert_eq!(outl.len(), 2, "mỗi tệp một mục lục cấp 1");
    assert!(!outl[0].children.is_empty());
    let form = pdf::structure::collect_form(&doc).unwrap();
    assert_eq!(form.fields.len(), 4);
}

#[test]
fn digital_signature_two_signers() {
    let dir = tempfile::tempdir().unwrap();
    let s1 = dir.path().join("s1.pdf");
    let s2 = dir.path().join("s2.pdf");
    let signer = pdf::sign::Signer::Pfx {
        path: fixture("test_cert.pfx"),
        password: "1234".into(),
    };
    pdf::sign::sign_pdf(&fixture("qd_nd30.pdf"), &s1, &signer, &Default::default()).unwrap();
    let opts = pdf::sign::SignOptions {
        rect_mm: Some((20.0, 240.0, 70.0, 25.0)),
        ..Default::default()
    };
    pdf::sign::sign_pdf(&s1, &s2, &signer, &opts).unwrap();
    let v = pdf::sign::verify(&s2).unwrap();
    assert_eq!(v.len(), 2);
    assert!(v.iter().all(|s| s.intact), "{v:?}");
    assert!(v.iter().any(|s| s.covers_whole_file));
    // sửa 1 byte trong vùng đã ký → chữ ký không còn nguyên vẹn
    let mut b = std::fs::read(&s2).unwrap();
    let p = b.windows(6).position(|w| w == b"stream").unwrap() + 20;
    b[p] ^= 0x20;
    let bad = dir.path().join("bad.pdf");
    std::fs::write(&bad, b).unwrap();
    assert!(pdf::sign::verify(&bad).unwrap().iter().any(|s| !s.intact));
}

#[test]
fn ocr_paragraph_grouping() {
    use fuai_core::ocr::*;
    let w = |t: &str, x: f32, y: f32, line: u32| OcrWord {
        text: t.into(),
        x,
        y,
        w: 40.0,
        h: 20.0,
        conf: 90.0,
        block: 1,
        par: 1,
        line,
    };
    let words = vec![
        w("Điều", 0.0, 0.0, 1),
        w("1.", 50.0, 0.0, 1),
        w("Nội", 100.0, 0.0, 1),
        w("dung", 900.0, 0.0, 1),
        w("tiếp", 0.0, 30.0, 2),
    ];
    let p = words_to_paragraphs(&words);
    assert!(!p.is_empty());
}

#[test]
fn assistant_plan_runs_end_to_end() {
    use fuai_core::workflow::{assistant, exec, NodeKind};
    let out = std::env::temp_dir().join(format!("vb-assist-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let req = format!(
        "gộp các file này rồi đánh số trang, đặt mật khẩu 1234 và lưu vào \"{}\"",
        out.display()
    );
    let p = assistant::plan(None, &req, &[], true).unwrap();
    let assistant::Action::Process(b) = &p.actions[0] else {
        panic!("{:?}", p.actions)
    };
    let wf = assistant::one_off(b);
    assert!(wf
        .nodes
        .iter()
        .any(|n| matches!(&n.kind, NodeKind::SaveTo { folder, .. } if folder == &out.display().to_string())));
    let files = vec![fixture("qd_nd30.pdf"), fixture("form_bm.pdf")];
    let rec = exec::run(&wf, files, &Default::default(), |_| {});
    assert!(rec.ok, "{:?}", rec.errors);
    let merged = std::path::PathBuf::from(&rec.outputs[0]);
    assert!(merged.exists());
    assert!(fuai_core::pdf::open(&merged, None).is_err(), "phải bị khóa mật khẩu");
    let d = fuai_core::pdf::open(&merged, Some("1234")).unwrap();
    assert!(d.get_pages().len() >= 2);
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn office_files_open_elsewhere() {
    use fuai_core::office::{ai, doc::*, sheet::*, slides::*};
    let dir = std::env::var("FUAI_OFFICE_OUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("fuai-office-test"));
    std::fs::create_dir_all(&dir).unwrap();
    // Word: mở tệp mẫu, sửa, lưu
    let mut d = Document::open(&fixture("quyetdinh.docx")).unwrap();
    assert!(d.plain_text().contains("QUYẾT ĐỊNH"));
    d.blocks.push(Block::Para(Para::new("Đoạn thêm bởi FU Native AI.")));
    let mut t = Table::new(3, 3);
    t.rows[0] = vec!["STT".into(), "Nội dung".into(), "Ghi chú".into()];
    t.rows[1] = vec!["1".into(), "Thử bảng".into(), "".into()];
    d.blocks.push(Block::Table(t));
    d.save(&dir.join("van_ban.docx")).unwrap();
    let d2 = Document::open(&dir.join("van_ban.docx")).unwrap();
    assert!(d2.plain_text().contains("Đoạn thêm bởi FU Native AI."));
    // Excel
    let mut wb = Workbook::default();
    let s = &mut wb.sheets[0];
    for (c, h) in ["Họ tên", "Lương", "Thưởng", "Tổng"].iter().enumerate() {
        s.set(0, c as u32, h);
        s.style_mut(0, c as u32).bold = true;
    }
    for r in 1..=3 {
        s.set(r, 0, &format!("Nhân viên {r}"));
        s.set(r, 1, &format!("{}", 8_000_000 + r * 1_000_000));
        s.set(r, 2, "=B{}*10%".replace("{}", &(r + 1).to_string()).as_str());
        s.set(r, 3, &format!("=B{0}+C{0}", r + 1));
        s.style_mut(r, 3).fmt = NumFmt::Vnd;
    }
    s.set(4, 3, "=SUM(D2:D4)");
    wb.save(&dir.join("bang_tinh.xlsx")).unwrap();
    let w2 = Workbook::open(&dir.join("bang_tinh.xlsx")).unwrap();
    assert_eq!(w2.sheets[0].value(4, 3), fuai_core::office::formula::Value::Num(33_000_000.0));
    // PowerPoint
    let plans = ai::outline_to_slides(
        "Báo cáo quý IV\n- Phòng Đào tạo\nKết quả\n- Tuyển sinh tăng 12%\n- 3 chương trình mới\nKế hoạch 2027\n- Mở rộng hợp tác",
    );
    let deck = ai::build_deck(&plans, 2);
    deck.save(&dir.join("trinh_chieu.pptx")).unwrap();
    let k = Deck::open(&dir.join("trinh_chieu.pptx")).unwrap();
    assert_eq!(k.slides.len(), 3);
}
