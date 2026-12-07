//! Ký số PDF chuẩn PAdES (adbe.pkcs7.detached / CMS, SHA-256), ghi dạng cập nhật tăng dần
//! (incremental update) nên KHÔNG làm hỏng các chữ ký đã có — ký được nhiều người lần lượt.
//!
//! Nguồn chứng thư:
//! - Tệp .pfx/.p12 (mọi hệ điều hành, xử lý thuần Rust).
//! - Kho chứng thư Windows — gồm USB token của Viettel-CA, VNPT-CA, BKAV-CA, FPT-CA… (qua .NET SignedCms).
//! - Keychain macOS (qua lệnh `security cms`).

use super::font::UniFont;
use super::ops::{encode_pdf_string, geom, image_xobject};
use super::text::apply;
use anyhow::{anyhow, bail, Context, Result};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream, StringFormat};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Dung lượng dành cho chữ ký (byte). Đủ cho chuỗi chứng thư + dấu thời gian.
const SIG_SPACE: usize = 30000;

// ================================================================== DER tối giản

pub mod der {
    pub fn len(n: usize) -> Vec<u8> {
        if n < 128 {
            vec![n as u8]
        } else {
            let b: Vec<u8> = n.to_be_bytes().iter().copied().skip_while(|x| *x == 0).collect();
            let mut v = vec![0x80 | b.len() as u8];
            v.extend(b);
            v
        }
    }
    pub fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut v = vec![tag];
        v.extend(len(content.len()));
        v.extend_from_slice(content);
        v
    }
    pub fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
        tlv(0x30, &parts.concat())
    }
    pub fn set(parts: &[Vec<u8>]) -> Vec<u8> {
        tlv(0x31, &parts.concat())
    }
    /// SET OF theo DER: các phần tử được sắp xếp theo mã hóa
    pub fn set_of(mut parts: Vec<Vec<u8>>) -> Vec<u8> {
        parts.sort();
        tlv(0x31, &parts.concat())
    }
    pub fn int(v: u64) -> Vec<u8> {
        let mut b: Vec<u8> = v.to_be_bytes().iter().copied().skip_while(|x| *x == 0).collect();
        if b.is_empty() || b[0] & 0x80 != 0 {
            b.insert(0, 0);
        }
        tlv(0x02, &b)
    }
    pub fn int_bytes(b: &[u8]) -> Vec<u8> {
        let mut v = b.to_vec();
        if v.is_empty() || v[0] & 0x80 != 0 {
            v.insert(0, 0);
        }
        tlv(0x02, &v)
    }
    pub fn octets(b: &[u8]) -> Vec<u8> {
        tlv(0x04, b)
    }
    pub fn null() -> Vec<u8> {
        vec![0x05, 0x00]
    }
    pub fn boolean(b: bool) -> Vec<u8> {
        vec![0x01, 0x01, if b { 0xFF } else { 0 }]
    }
    pub fn oid(s: &str) -> Vec<u8> {
        let p: Vec<u64> = s.split('.').map(|x| x.parse().unwrap()).collect();
        let mut out = vec![(p[0] * 40 + p[1]) as u8];
        for &v in &p[2..] {
            let mut stack = vec![(v & 0x7f) as u8];
            let mut x = v >> 7;
            while x > 0 {
                stack.push(((x & 0x7f) as u8) | 0x80);
                x >>= 7;
            }
            stack.reverse();
            out.extend(stack);
        }
        tlv(0x06, &out)
    }
    pub fn utctime(t: &chrono::DateTime<chrono::Utc>) -> Vec<u8> {
        tlv(0x17, t.format("%y%m%d%H%M%SZ").to_string().as_bytes())
    }
    /// Thẻ ngữ cảnh [n] dạng cấu trúc (constructed)
    pub fn ctx(n: u8, content: &[u8]) -> Vec<u8> {
        tlv(0xA0 | n, content)
    }

    /// Đọc một phần tử TLV: (tag, toàn bộ phần tử, nội dung)
    pub fn read(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
        if b.len() < 2 {
            return None;
        }
        let tag = b[0];
        let (l, hl) = if b[1] & 0x80 == 0 {
            (b[1] as usize, 2)
        } else {
            let n = (b[1] & 0x7f) as usize;
            if n == 0 || n > 4 || b.len() < 2 + n {
                return None;
            }
            let mut l = 0usize;
            for i in 0..n {
                l = (l << 8) | b[2 + i] as usize;
            }
            (l, 2 + n)
        };
        if b.len() < hl + l {
            return None;
        }
        Some((tag, &b[..hl + l], &b[hl..hl + l]))
    }
    /// Tách các phần tử con của một SEQUENCE/SET
    pub fn children(mut b: &[u8]) -> Vec<(u8, &[u8], &[u8])> {
        let mut v = vec![];
        while let Some((t, all, c)) = read(b) {
            v.push((t, all, c));
            b = &b[all.len()..];
        }
        v
    }
}

const OID_DATA: &str = "1.2.840.113549.1.7.1";
const OID_SIGNED_DATA: &str = "1.2.840.113549.1.7.2";
const OID_SHA256: &str = "2.16.840.1.101.3.4.2.1";
const OID_RSA: &str = "1.2.840.113549.1.1.1";
const OID_CONTENT_TYPE: &str = "1.2.840.113549.1.9.3";
const OID_MESSAGE_DIGEST: &str = "1.2.840.113549.1.9.4";
const OID_SIGNING_TIME: &str = "1.2.840.113549.1.9.5";
const OID_SIGNING_CERT_V2: &str = "1.2.840.113549.1.9.16.2.47";
const OID_TIMESTAMP_TOKEN: &str = "1.2.840.113549.1.9.16.2.14";

fn alg(oid: &str) -> Vec<u8> {
    der::seq(&[der::oid(oid), der::null()])
}

/// (issuer Name DER, serial INTEGER nội dung) từ chứng thư X.509
fn issuer_serial(cert: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    let (_, _, c) = der::read(cert).ok_or_else(|| anyhow!("Chứng thư không hợp lệ"))?;
    let parts = der::children(c);
    let tbs = parts.first().ok_or_else(|| anyhow!("Chứng thư không hợp lệ"))?.2;
    let t = der::children(tbs);
    let mut i = 0;
    if t.first().map(|x| x.0 == 0xA0).unwrap_or(false) {
        i = 1; // version
    }
    let serial = t.get(i).ok_or_else(|| anyhow!("Thiếu serial"))?.2.to_vec();
    let issuer = t.get(i + 2).ok_or_else(|| anyhow!("Thiếu issuer"))?.1.to_vec();
    Ok((issuer, serial))
}

// ================================================================== nguồn chữ ký

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Signer {
    /// Tệp .pfx/.p12
    Pfx { path: PathBuf, password: String },
    /// Kho chứng thư Windows (CurrentUser\My) — gồm USB token. Giá trị: thumbprint.
    WindowsStore { thumbprint: String },
    /// Keychain macOS — tên chứng thư (common name)
    MacKeychain { name: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CertInfo {
    pub id: String,
    pub subject: String,
    pub issuer: String,
    pub not_after: String,
}

/// Danh sách chứng thư có khóa bí mật trong máy (Windows: kể cả USB token đang cắm).
pub fn list_system_certs() -> Result<Vec<CertInfo>> {
    if cfg!(windows) {
        let script = "Get-ChildItem Cert:\\CurrentUser\\My | Where-Object { $_.HasPrivateKey } | ForEach-Object { \"$($_.Thumbprint)|$($_.Subject)|$($_.Issuer)|$($_.NotAfter.ToString('yyyy-MM-dd'))\" }";
        let out = powershell(script)?;
        Ok(out
            .lines()
            .filter_map(|l| {
                let p: Vec<&str> = l.trim().split('|').collect();
                (p.len() == 4).then(|| CertInfo {
                    id: p[0].into(),
                    subject: p[1].into(),
                    issuer: p[2].into(),
                    not_after: p[3].into(),
                })
            })
            .collect())
    } else if cfg!(target_os = "macos") {
        let o = std::process::Command::new("security").args(["find-identity", "-v"]).output()?;
        let s = String::from_utf8_lossy(&o.stdout);
        Ok(s.lines()
            .filter_map(|l| {
                let q1 = l.find('"')?;
                let q2 = l.rfind('"')?;
                (q2 > q1).then(|| {
                    let name = l[q1 + 1..q2].to_string();
                    CertInfo {
                        id: name.clone(),
                        subject: name,
                        issuer: String::new(),
                        not_after: String::new(),
                    }
                })
            })
            .collect())
    } else {
        Ok(vec![])
    }
}

fn powershell(script: &str) -> Result<String> {
    let mut c = std::process::Command::new("powershell");
    c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let o = c.output().context("Không chạy được PowerShell")?;
    if !o.status.success() {
        bail!("{}", String::from_utf8_lossy(&o.stderr));
    }
    Ok(String::from_utf8_lossy(&o.stdout).to_string())
}

pub struct PfxMaterial {
    pub key_der: Vec<u8>,
    pub certs: Vec<Vec<u8>>,
    pub subject: String,
}

pub fn load_pfx(path: &Path, password: &str) -> Result<PfxMaterial> {
    let data = std::fs::read(path).with_context(|| format!("Không đọc được {}", path.display()))?;
    let ks = p12_keystore::KeyStore::from_pkcs12(&data, password, p12_keystore::Pkcs12ImportPolicy::Relaxed)
        .map_err(|e| anyhow!("Không mở được tệp chứng thư (sai mật khẩu?): {e:?}"))?;
    let (_, chain) = ks.private_key_chain().ok_or_else(|| anyhow!("Tệp .pfx không chứa khóa bí mật"))?;
    let certs: Vec<Vec<u8>> = chain.certs().iter().map(|c| c.as_der().to_vec()).collect();
    if certs.is_empty() {
        bail!("Tệp .pfx không có chứng thư");
    }
    let subject = chain.certs()[0].subject().to_string();
    Ok(PfxMaterial {
        key_der: chain.key().as_der().to_vec(),
        certs,
        subject,
    })
}

/// Tạo CMS SignedData (detached) bằng khóa RSA trong tệp PFX.
pub fn cms_sign_pfx(m: &PfxMaterial, data_hash: &[u8], tsa: Option<&str>) -> Result<Vec<u8>> {
    use rsa::pkcs8::DecodePrivateKey;
    let key = rsa::RsaPrivateKey::from_pkcs8_der(&m.key_der).map_err(|e| anyhow!("Chỉ hỗ trợ khóa RSA trong tệp .pfx ({e})"))?;
    let cert = &m.certs[0];
    let (issuer, serial) = issuer_serial(cert)?;
    let now = chrono::Utc::now();
    let cert_hash = Sha256::digest(cert);
    let attrs = vec![
        der::seq(&[der::oid(OID_CONTENT_TYPE), der::set(&[der::oid(OID_DATA)])]),
        der::seq(&[der::oid(OID_SIGNING_TIME), der::set(&[der::utctime(&now)])]),
        der::seq(&[der::oid(OID_MESSAGE_DIGEST), der::set(&[der::octets(data_hash)])]),
        der::seq(&[
            der::oid(OID_SIGNING_CERT_V2),
            der::set(&[der::seq(&[der::seq(&[der::seq(&[der::octets(&cert_hash)])])])]),
        ]),
    ];
    let signed_attrs_set = der::set_of(attrs);
    let to_sign_hash = Sha256::digest(&signed_attrs_set);
    let signature = key
        .sign(rsa::Pkcs1v15Sign::new::<Sha256>(), &to_sign_hash)
        .map_err(|e| anyhow!("Lỗi ký: {e}"))?;
    let signed_attrs_ctx = {
        let mut v = signed_attrs_set.clone();
        v[0] = 0xA0;
        v
    };
    let mut signer_info = vec![
        der::int(1),
        der::seq(&[issuer, der::int_bytes(&serial)]),
        alg(OID_SHA256),
        signed_attrs_ctx,
        alg(OID_RSA),
        der::octets(&signature),
    ];
    if let Some(url) = tsa.filter(|u| !u.trim().is_empty()) {
        let token = timestamp_token(url, &Sha256::digest(&signature))?;
        let attr = der::seq(&[der::oid(OID_TIMESTAMP_TOKEN), der::set(&[token])]);
        signer_info.push(der::tlv(0xA1, &attr));
    }
    let signed_data = der::seq(&[
        der::int(1),
        der::set(&[alg(OID_SHA256)]),
        der::seq(&[der::oid(OID_DATA)]),
        der::ctx(0, &m.certs.concat()),
        der::set(&[der::seq(&signer_info)]),
    ]);
    Ok(der::seq(&[der::oid(OID_SIGNED_DATA), der::ctx(0, &signed_data)]))
}

/// Lấy dấu thời gian RFC 3161 từ máy chủ TSA (VD http://timestamp.digicert.com hoặc TSA của CA Việt Nam).
pub fn timestamp_token(url: &str, hash: &[u8]) -> Result<Vec<u8>> {
    let nonce: u64 = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(1) as u64;
    let req = der::seq(&[
        der::int(1),
        der::seq(&[alg(OID_SHA256), der::octets(hash)]),
        der::int(nonce >> 1),
        der::boolean(true),
    ]);
    let resp = ureq::post(url)
        .set("Content-Type", "application/timestamp-query")
        .timeout(std::time::Duration::from_secs(20))
        .send_bytes(&req)
        .map_err(|e| anyhow!("Không lấy được dấu thời gian từ {url}: {e}"))?;
    let mut body = vec![];
    std::io::Read::read_to_end(&mut resp.into_reader(), &mut body)?;
    let (_, _, c) = der::read(&body).ok_or_else(|| anyhow!("Phản hồi TSA không hợp lệ"))?;
    let parts = der::children(c);
    let status = parts
        .first()
        .and_then(|s| der::children(s.2).first().map(|x| x.2.to_vec()))
        .unwrap_or_default();
    if status.last().copied().unwrap_or(9) > 1 {
        bail!("Máy chủ TSA từ chối yêu cầu");
    }
    Ok(parts.get(1).ok_or_else(|| anyhow!("TSA không trả về token"))?.1.to_vec())
}

/// Ký qua hệ điều hành (Windows cert store / macOS keychain): trả về CMS DER.
fn cms_sign_system(signer: &Signer, data: &[u8]) -> Result<Vec<u8>> {
    let dir = std::env::temp_dir().join(format!("fuai-sign-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let input = dir.join("data.bin");
    let output = dir.join("sig.p7s");
    std::fs::write(&input, data)?;
    match signer {
        Signer::WindowsStore { thumbprint } => {
            let script = format!(
                "Add-Type -AssemblyName System.Security; \
                 $cert = Get-Item 'Cert:\\CurrentUser\\My\\{thumbprint}'; \
                 $data = [IO.File]::ReadAllBytes('{inp}'); \
                 $ci = New-Object Security.Cryptography.Pkcs.ContentInfo(,$data); \
                 $cms = New-Object Security.Cryptography.Pkcs.SignedCms($ci, $true); \
                 $s = New-Object Security.Cryptography.Pkcs.CmsSigner($cert); \
                 $s.DigestAlgorithm = New-Object Security.Cryptography.Oid('{OID_SHA256}'); \
                 $s.IncludeOption = [Security.Cryptography.X509Certificates.X509IncludeOption]::WholeChain; \
                 $s.SignedAttributes.Add((New-Object Security.Cryptography.Pkcs.Pkcs9SigningTime)) | Out-Null; \
                 $cms.ComputeSignature($s, $false); \
                 [IO.File]::WriteAllBytes('{out}', $cms.Encode())",
                inp = input.display().to_string().replace('\'', "''"),
                out = output.display().to_string().replace('\'', "''"),
            );
            powershell(&script)?;
        }
        Signer::MacKeychain { name } => {
            let st = std::process::Command::new("security")
                .args(["cms", "-S", "-G", "-H", "SHA256", "-T", "-N", name, "-i"])
                .arg(&input)
                .arg("-o")
                .arg(&output)
                .status()?;
            if !st.success() {
                bail!("Keychain từ chối ký (kiểm tra tên chứng thư / mật khẩu)");
            }
        }
        Signer::Pfx { .. } => unreachable!(),
    }
    let r = std::fs::read(&output).context("Không nhận được chữ ký từ hệ điều hành")?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(r)
}

// ================================================================== ghi đối tượng PDF

fn write_name(out: &mut Vec<u8>, n: &[u8]) {
    out.push(b'/');
    for &c in n {
        if c.is_ascii_alphanumeric() || b"-_.+*".contains(&c) {
            out.push(c);
        } else {
            out.extend(format!("#{c:02X}").as_bytes());
        }
    }
}

pub fn write_object(out: &mut Vec<u8>, o: &Object) {
    match o {
        Object::Null => out.extend(b"null"),
        Object::Boolean(b) => out.extend(if *b { &b"true"[..] } else { &b"false"[..] }),
        Object::Integer(i) => out.extend(i.to_string().as_bytes()),
        Object::Real(r) => {
            let s = format!("{r:.4}");
            let s = s.trim_end_matches('0').trim_end_matches('.');
            out.extend(if s.is_empty() || s == "-" { "0" } else { s }.as_bytes())
        }
        Object::Name(n) => write_name(out, n),
        Object::String(s, StringFormat::Hexadecimal) => {
            out.push(b'<');
            for c in s {
                out.extend(format!("{c:02X}").as_bytes());
            }
            out.push(b'>');
        }
        Object::String(s, _) => {
            out.push(b'(');
            for &c in s {
                match c {
                    b'(' | b')' | b'\\' => {
                        out.push(b'\\');
                        out.push(c)
                    }
                    b'\r' => out.extend(b"\\r"),
                    b'\n' => out.extend(b"\\n"),
                    _ => out.push(c),
                }
            }
            out.push(b')');
        }
        Object::Array(a) => {
            out.push(b'[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(b' ');
                }
                write_object(out, x);
            }
            out.push(b']');
        }
        Object::Dictionary(d) => write_dict(out, d),
        Object::Stream(s) => {
            let mut d = s.dict.clone();
            d.set("Length", s.content.len() as i64);
            write_dict(out, &d);
            out.extend(b"\nstream\n");
            out.extend(&s.content);
            out.extend(b"\nendstream");
        }
        Object::Reference((id, g)) => out.extend(format!("{id} {g} R").as_bytes()),
    }
}

fn write_dict(out: &mut Vec<u8>, d: &Dictionary) {
    out.extend(b"<<");
    for (k, v) in d.iter() {
        write_name(out, k);
        out.push(b' ');
        write_object(out, v);
    }
    out.extend(b">>");
}

/// Ghi cập nhật tăng dần: nối các đối tượng mới/sửa + bảng xref + trailer vào cuối tệp gốc.
fn incremental_update(orig: &[u8], doc: &Document, objects: &BTreeMap<ObjectId, Object>, size: u32) -> Result<Vec<u8>> {
    let prev = find_startxref(orig).ok_or_else(|| anyhow!("Không tìm thấy startxref trong tệp gốc"))?;
    let uses_stream = !orig[prev..].starts_with(b"xref");
    let mut out = orig.to_vec();
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    let mut offsets: BTreeMap<u32, usize> = BTreeMap::new();
    for ((id, g), o) in objects {
        offsets.insert(*id, out.len());
        out.extend(format!("{id} {g} obj\n").as_bytes());
        write_object(&mut out, o);
        out.extend(b"\nendobj\n");
    }
    let mut trailer = Dictionary::new();
    for k in [&b"Root"[..], b"Info", b"ID"] {
        if let Ok(v) = doc.trailer.get(k) {
            trailer.set(k.to_vec(), v.clone());
        }
    }
    trailer.set("Prev", prev as i64);
    // các nhóm id liên tiếp
    let mut groups: Vec<(u32, Vec<usize>)> = vec![];
    for (id, off) in &offsets {
        match groups.last_mut() {
            Some((s, v)) if *s + v.len() as u32 == *id => v.push(*off),
            _ => groups.push((*id, vec![*off])),
        }
    }
    let xref_pos = out.len();
    if uses_stream {
        let xref_id = size;
        let mut groups = groups;
        groups.push((xref_id, vec![xref_pos]));
        let mut data = vec![];
        let mut index = vec![];
        for (s, v) in &groups {
            index.push(Object::Integer(*s as i64));
            index.push(Object::Integer(v.len() as i64));
            for off in v {
                data.push(1u8);
                data.extend((*off as u32).to_be_bytes());
                data.extend(0u16.to_be_bytes());
            }
        }
        trailer.set("Type", "XRef");
        trailer.set("Size", (size + 1) as i64);
        trailer.set("W", vec![1.into(), 4.into(), 2.into()]);
        trailer.set("Index", index);
        out.extend(format!("{xref_id} 0 obj\n").as_bytes());
        write_object(&mut out, &Object::Stream(Stream::new(trailer, data)));
        out.extend(b"\nendobj\n");
    } else {
        out.extend(b"xref\n");
        for (s, v) in &groups {
            out.extend(format!("{s} {}\n", v.len()).as_bytes());
            for off in v {
                out.extend(format!("{off:010} 00000 n\r\n").as_bytes());
            }
        }
        trailer.set("Size", size as i64);
        out.extend(b"trailer\n");
        write_dict(&mut out, &trailer);
        out.push(b'\n');
    }
    out.extend(format!("startxref\n{xref_pos}\n%%EOF\n").as_bytes());
    Ok(out)
}

fn find_startxref(b: &[u8]) -> Option<usize> {
    let tail_start = b.len().saturating_sub(2048);
    let tail = &b[tail_start..];
    let p = tail.windows(9).rposition(|w| w == b"startxref")?;
    let s = String::from_utf8_lossy(&tail[p + 9..]);
    s.split_whitespace().next()?.parse().ok()
}

// ================================================================== ký

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignOptions {
    pub reason: String,
    pub location: String,
    pub contact: String,
    /// Trang đặt chữ ký hiển thị (1-based; 0 = trang cuối)
    pub page: u32,
    /// Vị trí/kích thước ô chữ ký (mm, từ góc trên-trái); None = chữ ký ẩn
    pub rect_mm: Option<(f32, f32, f32, f32)>,
    /// Ảnh chữ ký tay / con dấu hiển thị trong ô chữ ký
    pub image: Option<PathBuf>,
    /// Máy chủ dấu thời gian (để trống = dùng giờ máy)
    pub tsa_url: Option<String>,
    pub show_text: bool,
}

impl Default for SignOptions {
    fn default() -> Self {
        SignOptions {
            reason: "Phê duyệt văn bản".into(),
            location: "Việt Nam".into(),
            contact: String::new(),
            page: 0,
            rect_mm: Some((110.0, 230.0, 80.0, 30.0)),
            image: None,
            tsa_url: None,
            show_text: true,
        }
    }
}

fn cn_of(subject: &str) -> String {
    for part in subject.split([',', '/']) {
        let p = part.trim();
        if let Some(v) = p.strip_prefix("CN=") {
            return v.trim_matches('"').to_string();
        }
    }
    subject.to_string()
}

/// Ký số tệp PDF.
pub fn sign_pdf(input: &Path, output: &Path, signer: &Signer, opts: &SignOptions) -> Result<()> {
    let orig = std::fs::read(input).with_context(|| format!("Không đọc được {}", input.display()))?;
    let doc = Document::load_mem(&orig).context("PDF không hợp lệ")?;
    if doc.is_encrypted() {
        bail!("PDF đang có mật khẩu — hãy gỡ mật khẩu trước khi ký số");
    }
    let pfx = match signer {
        Signer::Pfx { path, password } => Some(load_pfx(path, password)?),
        _ => None,
    };
    let signer_name = match (&pfx, signer) {
        (Some(p), _) => cn_of(&p.subject),
        (_, Signer::WindowsStore { thumbprint }) => list_system_certs()
            .ok()
            .and_then(|l| l.into_iter().find(|c| c.id.eq_ignore_ascii_case(thumbprint)))
            .map(|c| cn_of(&c.subject))
            .unwrap_or_else(|| "Người ký".into()),
        (_, Signer::MacKeychain { name }) => name.clone(),
        _ => "Người ký".into(),
    };

    let pages = doc.get_pages();
    let page_no = if opts.page == 0 || opts.page as usize > pages.len() {
        pages.len() as u32
    } else {
        opts.page
    };
    let pid = pages[&page_no];

    // tài liệu nháp để tạo đối tượng mới với id tiếp nối
    let mut scratch = Document::with_version("1.7");
    scratch.max_id = doc.max_id;
    let now = chrono::Local::now();
    let z = now.format("%z").to_string();
    let m_date = format!(
        "D:{}{}'{}'",
        now.format("%Y%m%d%H%M%S"),
        z.get(..3).unwrap_or("+07"),
        z.get(3..5).unwrap_or("00")
    );

    // giá trị chữ ký với chỗ trống
    let sig_v = scratch.add_object(dictionary! {
        "Type" => "Sig",
        "Filter" => "Adobe.PPKLite",
        "SubFilter" => "adbe.pkcs7.detached",
        "ByteRange" => vec![0.into(), 9_999_999_999i64.into(), 9_999_999_999i64.into(), 9_999_999_999i64.into()],
        "Contents" => Object::String(vec![0u8; SIG_SPACE], StringFormat::Hexadecimal),
        "M" => Object::string_literal(m_date.clone()),
        "Name" => encode_pdf_string(&signer_name),
        "Reason" => encode_pdf_string(&opts.reason),
        "Location" => encode_pdf_string(&opts.location),
        "ContactInfo" => encode_pdf_string(&opts.contact),
    });

    // ô chữ ký + hình hiển thị
    let (rect, ap) = match opts.rect_mm {
        Some((x, y, w, h)) => {
            let g = geom(&doc, pid);
            let mm = 72.0 / 25.4;
            let (vx0, vy1) = (x * mm, g.h - y * mm);
            let (vw, vh) = (w * mm, h * mm);
            let p0 = apply(&g.cm, vx0, vy1 - vh);
            let p1 = apply(&g.cm, vx0 + vw, vy1);
            let rect = [p0.0.min(p1.0), p0.1.min(p1.1), p0.0.max(p1.0), p0.1.max(p1.1)];
            let (bw, bh) = (rect[2] - rect[0], rect[3] - rect[1]);
            // nội dung ô ký
            let lines = [
                format!("Ký bởi: {signer_name}"),
                format!("Ngày ký: {}", now.format("%d/%m/%Y %H:%M")),
                format!("Lý do: {}", opts.reason),
            ];
            let mut content = String::from("q\n");
            let mut res = Dictionary::new();
            let mut text_x = 2.0;
            if let Some(img) = &opts.image {
                let (iid, iw, ih) = image_xobject(&mut scratch, img)?;
                let s = (bh / ih as f32).min(bw * 0.45 / iw as f32);
                let (dw, dh) = (iw as f32 * s, ih as f32 * s);
                content.push_str(&format!("q {dw:.2} 0 0 {dh:.2} 0 {:.2} cm /Im1 Do Q\n", (bh - dh) / 2.0));
                res.set("XObject", dictionary! { "Im1" => iid });
                text_x = dw + 4.0;
            }
            if opts.show_text {
                let font = UniFont::styled(false, false, false)?;
                let used: String = lines.concat();
                let emb = font.embed(&mut scratch, &used)?;
                let avail = (bw - text_x - 2.0).max(10.0);
                let maxw = lines.iter().map(|l| font.width(l, 1.0)).fold(0.0, f32::max).max(1.0);
                let size = (avail / maxw).min(bh / 4.0).clamp(4.0, 12.0);
                content.push_str("0 0 0.55 rg\nBT\n");
                for (i, l) in lines.iter().enumerate() {
                    content.push_str(&format!(
                        "/F1 {size:.2} Tf 1 0 0 1 {text_x:.2} {:.2} Tm <{}> Tj\n",
                        bh - size * 1.25 * (i as f32 + 1.0),
                        emb.hex(l)
                    ));
                }
                content.push_str("ET\n");
                res.set("Font", dictionary! { "F1" => emb.id });
            }
            content.push_str("Q\n");
            let mut s = Stream::new(
                dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), Object::Real(bw), Object::Real(bh)], "Resources" => res },
                content.into_bytes(),
            );
            // xoay hình theo hướng trang
            let rot = super::ops::page_rotation(&doc, pid);
            if rot != 0 {
                let m: [f32; 6] = match rot {
                    90 => [0.0, 1.0, -1.0, 0.0, bh, 0.0],
                    180 => [-1.0, 0.0, 0.0, -1.0, bw, bh],
                    _ => [0.0, -1.0, 1.0, 0.0, 0.0, bw],
                };
                if rot == 90 || rot == 270 {
                    s.dict.set("BBox", vec![0.into(), 0.into(), Object::Real(bh), Object::Real(bw)]);
                }
                s.dict.set("Matrix", m.iter().map(|v| Object::Real(*v)).collect::<Vec<_>>());
            }
            let _ = s.compress();
            (rect, Some(scratch.add_object(s)))
        }
        None => ([0.0; 4], None),
    };

    // tên trường duy nhất
    let existing_sigs = count_signatures(&doc);
    let mut widget = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Sig",
        "T" => encode_pdf_string(&format!("Chữ ký {}", existing_sigs + 1)),
        "V" => sig_v,
        "Rect" => rect.iter().map(|v| Object::Real(*v)).collect::<Vec<_>>(),
        "P" => pid,
        "F" => 132,
    };
    if let Some(ap) = ap {
        widget.set("AP", dictionary! { "N" => ap });
    }
    let widget_id = scratch.add_object(widget);

    let mut changed: BTreeMap<ObjectId, Object> = BTreeMap::new();
    // trang: thêm vào Annots
    let mut page = doc.get_dictionary(pid)?.clone();
    match page.get(b"Annots").cloned() {
        Ok(Object::Reference(aid)) => {
            let mut arr = doc.get_object(aid)?.as_array()?.clone();
            arr.push(Object::Reference(widget_id));
            changed.insert(aid, Object::Array(arr));
        }
        Ok(Object::Array(mut arr)) => {
            arr.push(Object::Reference(widget_id));
            page.set("Annots", arr);
            changed.insert(pid, Object::Dictionary(page));
        }
        _ => {
            page.set("Annots", vec![Object::Reference(widget_id)]);
            changed.insert(pid, Object::Dictionary(page));
        }
    }
    // AcroForm
    let root_id = doc.trailer.get(b"Root")?.as_reference()?;
    let mut catalog = doc.get_dictionary(root_id)?.clone();
    match catalog.get(b"AcroForm").cloned() {
        Ok(Object::Reference(afid)) => {
            let mut af = doc.get_dictionary(afid)?.clone();
            add_field(&doc, &mut af, widget_id, &mut changed)?;
            changed.insert(afid, Object::Dictionary(af));
        }
        Ok(Object::Dictionary(mut af)) => {
            add_field(&doc, &mut af, widget_id, &mut changed)?;
            catalog.set("AcroForm", af);
            changed.insert(root_id, Object::Dictionary(catalog));
        }
        _ => {
            let mut af = dictionary! {};
            add_field(&doc, &mut af, widget_id, &mut changed)?;
            catalog.set("AcroForm", af);
            changed.insert(root_id, Object::Dictionary(catalog));
        }
    }
    for (id, o) in scratch.objects {
        changed.insert(id, o);
    }
    let size = changed.keys().map(|k| k.0).max().unwrap_or(doc.max_id).max(doc.max_id) + 1;
    let mut bytes = incremental_update(&orig, &doc, &changed, size)?;

    // vị trí chỗ trống
    let hex_zeros = vec![b'0'; SIG_SPACE * 2];
    let search_from = orig.len();
    let rel = bytes[search_from..]
        .windows(hex_zeros.len() + 2)
        .position(|w| w[0] == b'<' && w[w.len() - 1] == b'>' && w[1..w.len() - 1] == hex_zeros[..])
        .ok_or_else(|| anyhow!("Không tìm thấy vùng chữ ký"))?;
    let c_start = search_from + rel; // vị trí '<'
    let c_end = c_start + hex_zeros.len() + 2; // sau '>'
    let br_rel = bytes[search_from..]
        .windows(10)
        .position(|w| w == b"/ByteRange")
        .ok_or_else(|| anyhow!("Thiếu ByteRange"))?;
    let br_start = search_from + br_rel + 10;
    let lb = br_start + bytes[br_start..].iter().position(|c| *c == b'[').unwrap();
    let rb = lb + bytes[lb..].iter().position(|c| *c == b']').unwrap();
    let br_text = format!("[0 {} {} {}]", c_start, c_end, bytes.len() - c_end);
    let slot = rb - lb + 1;
    if br_text.len() > slot {
        bail!("Không đủ chỗ ghi ByteRange");
    }
    let padded = format!("{br_text:<slot$}");
    bytes[lb..=rb].copy_from_slice(padded.as_bytes());

    let mut data = bytes[..c_start].to_vec();
    data.extend_from_slice(&bytes[c_end..]);
    let cms = match (&pfx, signer) {
        (Some(m), _) => cms_sign_pfx(m, &Sha256::digest(&data), opts.tsa_url.as_deref())?,
        _ => cms_sign_system(signer, &data)?,
    };
    if cms.len() > SIG_SPACE {
        bail!("Chữ ký quá lớn ({} byte)", cms.len());
    }
    let hex: String = cms.iter().map(|b| format!("{b:02X}")).collect();
    bytes[c_start + 1..c_start + 1 + hex.len()].copy_from_slice(hex.as_bytes());
    let mut f = std::fs::File::create(output).with_context(|| format!("Không ghi được {}", output.display()))?;
    f.write_all(&bytes)?;
    Ok(())
}

fn add_field(doc: &Document, af: &mut Dictionary, widget: ObjectId, changed: &mut BTreeMap<ObjectId, Object>) -> Result<()> {
    match af.get(b"Fields").cloned() {
        Ok(Object::Reference(fid)) => {
            let mut arr = doc.get_object(fid)?.as_array()?.clone();
            arr.push(Object::Reference(widget));
            changed.insert(fid, Object::Array(arr));
        }
        Ok(Object::Array(mut arr)) => {
            arr.push(Object::Reference(widget));
            af.set("Fields", arr);
        }
        _ => af.set("Fields", vec![Object::Reference(widget)]),
    }
    af.set("SigFlags", 3);
    Ok(())
}

fn count_signatures(doc: &Document) -> usize {
    doc.objects
        .values()
        .filter(|o| {
            o.as_dict()
                .ok()
                .and_then(|d| d.get(b"FT").ok())
                .and_then(|f| f.as_name().ok())
                .map(|n| n == b"Sig")
                .unwrap_or(false)
        })
        .count()
}

// ================================================================== kiểm tra chữ ký

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignatureInfo {
    pub name: String,
    pub date: String,
    pub reason: String,
    /// Dữ liệu được ký có còn nguyên vẹn không (so khớp messageDigest)
    pub intact: bool,
    /// Chữ ký có phủ đến cuối tệp không (không có sửa đổi sau khi ký)
    pub covers_whole_file: bool,
}

/// Kiểm tra tính toàn vẹn các chữ ký trong tệp (băm lại vùng ký, so với messageDigest trong CMS).
pub fn verify(path: &Path) -> Result<Vec<SignatureInfo>> {
    let bytes = std::fs::read(path)?;
    let doc = Document::load_mem(&bytes)?;
    let mut out = vec![];
    for o in doc.objects.values() {
        let Ok(d) = o.as_dict() else { continue };
        if d.get(b"Type").and_then(|t| t.as_name()).map(|n| n != b"Sig").unwrap_or(true) || !d.has(b"ByteRange") {
            continue;
        }
        let br: Vec<usize> = d
            .get(b"ByteRange")?
            .as_array()?
            .iter()
            .map(|x| x.as_i64().unwrap_or(0) as usize)
            .collect();
        let contents = match d.get(b"Contents")? {
            Object::String(s, _) => s.clone(),
            _ => continue,
        };
        if br.len() != 4 || br[2] + br[3] > bytes.len() {
            continue;
        }
        let mut data = bytes[br[0]..br[0] + br[1]].to_vec();
        data.extend_from_slice(&bytes[br[2]..br[2] + br[3]]);
        let digest = Sha256::digest(&data);
        let intact = find_message_digest(&contents).map(|md| md == digest.as_slice()).unwrap_or(false);
        let s = |k: &[u8]| {
            d.get(k)
                .ok()
                .and_then(|o| o.as_str().ok())
                .map(super::ops::decode_pdf_string)
                .unwrap_or_default()
        };
        out.push(SignatureInfo {
            name: s(b"Name"),
            date: s(b"M"),
            reason: s(b"Reason"),
            intact,
            covers_whole_file: br[2] + br[3] == bytes.len() || bytes[br[2] + br[3]..].iter().all(|c| c.is_ascii_whitespace()),
        });
    }
    Ok(out)
}

fn find_message_digest(cms: &[u8]) -> Option<Vec<u8>> {
    let oid = der::oid(OID_MESSAGE_DIGEST);
    let p = cms.windows(oid.len()).position(|w| w == oid.as_slice())?;
    let rest = &cms[p + oid.len()..];
    let (_, _, set) = der::read(rest)?;
    let (_, _, oct) = der::read(set)?;
    Some(oct.to_vec())
}
