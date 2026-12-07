//! Tự cập nhật phần mềm.
//!
//! Mỗi bản phát hành có tệp `latest.json` (manifest) kèm chữ ký `latest.json.sig` (Ed25519).
//! Ứng dụng: tải manifest → kiểm tra chữ ký bằng khóa công khai gắn sẵn lúc build → so phiên bản →
//! tải gói cập nhật → so SHA-256 → cài đặt (thay tệp sau khi ứng dụng thoát) → mở lại.
//!
//! Biến môi trường lúc build:
//! - `FUAI_UPDATE_URL`  : URL manifest (mặc định lấy từ `FUAI_UPDATE_REPO` = "chủ/kho" trên GitHub)
//! - `FUAI_UPDATE_PUBKEY`: khóa công khai Ed25519 (base64, 32 byte). Có khóa → bắt buộc chữ ký hợp lệ.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Asset {
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub pub_date: String,
    /// Phiên bản thấp nhất có thể tự cập nhật lên bản này (trống = mọi bản)
    #[serde(default)]
    pub min_version: String,
    pub assets: BTreeMap<String, Asset>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub version: String,
    pub notes: String,
    pub pub_date: String,
    pub asset: Asset,
    pub signed: bool,
}

/// URL manifest mặc định (gắn lúc build).
pub fn default_manifest_url() -> Option<String> {
    if let Some(u) = option_env!("FUAI_UPDATE_URL").filter(|s| !s.is_empty()) {
        return Some(u.to_string());
    }
    option_env!("FUAI_UPDATE_REPO")
        .filter(|s| s.contains('/'))
        .map(|r| format!("https://github.com/{r}/releases/latest/download/latest.json"))
}

fn public_key() -> Option<&'static str> {
    option_env!("FUAI_UPDATE_PUBKEY").filter(|s| !s.trim().is_empty())
}

/// Tên gói phù hợp với máy đang chạy.
pub fn platform_key() -> Option<&'static str> {
    if cfg!(all(windows, target_arch = "x86_64")) {
        Some("windows-x64")
    } else if cfg!(all(windows, target_arch = "aarch64")) {
        Some("windows-arm64")
    } else if cfg!(target_os = "macos") {
        Some("macos-universal")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("linux-x64")
    } else {
        None
    }
}

/// So sánh phiên bản dạng a.b.c[-pre]. Bản có hậu tố (-beta) nhỏ hơn bản chính thức cùng số.
pub fn cmp_version(a: &str, b: &str) -> std::cmp::Ordering {
    fn parse(v: &str) -> (Vec<u64>, Option<String>) {
        let v = v.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match v.split_once('-') {
            Some((c, p)) => (c, Some(p.to_string())),
            None => (v, None),
        };
        let mut nums: Vec<u64> = core.split('.').map(|x| x.parse().unwrap_or(0)).collect();
        nums.resize(3, 0);
        (nums, pre)
    }
    let (na, pa) = parse(a);
    let (nb, pb) = parse(b);
    na.cmp(&nb).then_with(|| match (pa, pb) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(x), Some(y)) => x.cmp(&y),
    })
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(10))
        .timeout_read(std::time::Duration::from_secs(60))
        .user_agent(&format!("FUNativeAI/{CURRENT_VERSION}"))
        .build()
}

fn get_bytes(url: &str) -> Result<Vec<u8>> {
    let r = agent().get(url).call().map_err(|e| anyhow!("Không tải được {url}: {e}"))?;
    let mut b = vec![];
    std::io::Read::read_to_end(&mut r.into_reader(), &mut b)?;
    Ok(b)
}

/// Kiểm tra chữ ký Ed25519 (base64) của dữ liệu.
pub fn verify_signature(data: &[u8], sig_b64: &str, pubkey_b64: &str) -> Result<()> {
    use base64::Engine;
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    let b64 = base64::engine::general_purpose::STANDARD;
    let pk: [u8; 32] = b64
        .decode(pubkey_b64.trim())?
        .try_into()
        .map_err(|_| anyhow!("Khóa công khai không hợp lệ"))?;
    let sig: [u8; 64] = b64.decode(sig_b64.trim())?.try_into().map_err(|_| anyhow!("Chữ ký không hợp lệ"))?;
    VerifyingKey::from_bytes(&pk)?
        .verify(data, &Signature::from_bytes(&sig))
        .map_err(|_| anyhow!("Chữ ký bản cập nhật KHÔNG hợp lệ — đã từ chối cài đặt"))
}

/// Tải và kiểm tra manifest. Trả về Some nếu có bản mới hơn bản đang chạy.
pub fn check(manifest_url: &str) -> Result<Option<UpdateInfo>> {
    check_against(manifest_url, CURRENT_VERSION, public_key())
}

pub fn check_against(manifest_url: &str, current: &str, pubkey: Option<&str>) -> Result<Option<UpdateInfo>> {
    let body = get_bytes(manifest_url)?;
    let signed = match pubkey {
        Some(pk) => {
            let sig = get_bytes(&format!("{manifest_url}.sig")).context("Bản cập nhật thiếu chữ ký")?;
            verify_signature(&body, &String::from_utf8_lossy(&sig), pk)?;
            true
        }
        None => false,
    };
    let m: Manifest = serde_json::from_slice(&body).context("Tệp latest.json không hợp lệ")?;
    if cmp_version(&m.version, current) != std::cmp::Ordering::Greater {
        return Ok(None);
    }
    if !m.min_version.is_empty() && cmp_version(current, &m.min_version) == std::cmp::Ordering::Less {
        bail!("Bản {} cần cài thủ công (bản hiện tại quá cũ để tự cập nhật)", m.version);
    }
    let key = platform_key().ok_or_else(|| anyhow!("Hệ điều hành này chưa hỗ trợ tự cập nhật"))?;
    let asset = m
        .assets
        .get(key)
        .cloned()
        .ok_or_else(|| anyhow!("Bản {} chưa có gói cho {key}", m.version))?;
    Ok(Some(UpdateInfo {
        version: m.version,
        notes: m.notes,
        pub_date: m.pub_date,
        asset,
        signed,
    }))
}

pub fn updates_dir() -> PathBuf {
    let d = crate::config_dir().join("updates");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Tải gói cập nhật (có tiếp tục được nếu đã tải xong trước đó) và kiểm tra SHA-256.
pub fn download(info: &UpdateInfo, mut progress: impl FnMut(f32)) -> Result<PathBuf> {
    let name = info
        .asset
        .url
        .rsplit('/')
        .next()
        .unwrap_or("update.bin")
        .split('?')
        .next()
        .unwrap_or("update.bin")
        .to_string();
    let dest = updates_dir().join(format!("{}-{name}", info.version));
    if dest.exists() && sha256_file(&dest)?.eq_ignore_ascii_case(&info.asset.sha256) {
        progress(1.0);
        return Ok(dest);
    }
    let resp = agent()
        .get(&info.asset.url)
        .call()
        .map_err(|e| anyhow!("Không tải được gói cập nhật: {e}"))?;
    let total = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(info.asset.size as f64);
    let tmp = dest.with_extension("part");
    let mut f = std::fs::File::create(&tmp)?;
    let mut r = resp.into_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0f64;
    loop {
        let n = std::io::Read::read(&mut r, &mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        std::io::Write::write_all(&mut f, &buf[..n])?;
        done += n as f64;
        if total > 0.0 {
            progress((done / total) as f32);
        }
    }
    drop(f);
    let got = hex(&hasher.finalize());
    if !got.eq_ignore_ascii_case(&info.asset.sha256) {
        let _ = std::fs::remove_file(&tmp);
        bail!("Gói cập nhật bị lỗi khi tải (SHA-256 không khớp) — hãy thử lại");
    }
    std::fs::rename(&tmp, &dest)?;
    progress(1.0);
    Ok(dest)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn sha256_file(p: &Path) -> Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(hex(&h.finalize()))
}

/// Giải nén gói cập nhật (.zip hoặc .tar.gz) vào thư mục mới, trả về thư mục đó.
pub fn extract(archive: &Path) -> Result<PathBuf> {
    let out = archive.with_extension("dir");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out)?;
    let name = archive.to_string_lossy().to_lowercase();
    if name.ends_with(".zip") {
        let mut z = zip::ZipArchive::new(std::fs::File::open(archive)?)?;
        for i in 0..z.len() {
            let mut f = z.by_index(i)?;
            let Some(rel) = f.enclosed_name() else { continue };
            let p = out.join(rel);
            if f.is_dir() {
                std::fs::create_dir_all(&p)?;
            } else {
                if let Some(d) = p.parent() {
                    std::fs::create_dir_all(d)?;
                }
                let mut w = std::fs::File::create(&p)?;
                std::io::copy(&mut f, &mut w)?;
                #[cfg(unix)]
                if let Some(mode) = f.unix_mode() {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode));
                }
            }
        }
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        let gz = flate2::read::GzDecoder::new(std::fs::File::open(archive)?);
        let mut t = tar::Archive::new(gz);
        t.set_preserve_permissions(true);
        t.unpack(&out)?;
    } else {
        bail!("Định dạng gói cập nhật không hỗ trợ: {}", archive.display());
    }
    Ok(out)
}

/// Thư mục/gói đang cài: Windows = thư mục chứa FUNativeAI.exe; macOS = gói .app.
pub fn install_target() -> Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    if cfg!(target_os = "macos") {
        // …/FU Native AI.app/Contents/MacOS/FUNativeAI
        let app = exe
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
            .ok_or_else(|| anyhow!("Không xác định được gói .app"))?;
        if app.extension().map(|e| e == "app").unwrap_or(false) {
            return Ok(app.to_path_buf());
        }
        bail!("Ứng dụng không chạy từ gói .app — hãy cập nhật thủ công");
    }
    Ok(exe
        .parent()
        .ok_or_else(|| anyhow!("Không xác định được thư mục cài đặt"))?
        .to_path_buf())
}

#[allow(dead_code)]
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".fuai-write-test-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"x").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Chuẩn bị cài đặt: giải nén và khởi chạy tiến trình phụ — tiến trình này chờ ứng dụng thoát,
/// chép tệp mới vào chỗ cũ rồi mở lại ứng dụng. Gọi xong thì ứng dụng cần thoát ngay.
pub fn install_and_restart(archive: &Path) -> Result<()> {
    let src = extract(archive)?;
    let target = install_target()?;
    let pid = std::process::id();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // gói zip có thể chứa sẵn một thư mục gốc
        let root = single_subdir(&src).unwrap_or(src.clone());
        let exe = std::env::current_exe()?;
        let script = updates_dir().join("apply-update.ps1");
        let q = |p: &Path| p.display().to_string().replace('\'', "''");
        std::fs::write(
            &script,
            format!(
                "$ErrorActionPreference = 'Stop'\r\n\
                 try {{ Wait-Process -Id {pid} -Timeout 60 -ErrorAction SilentlyContinue }} catch {{}}\r\n\
                 Start-Sleep -Milliseconds 400\r\n\
                 for ($i = 0; $i -lt 20; $i++) {{\r\n\
                   try {{ Copy-Item -Path '{src}\\*' -Destination '{dst}' -Recurse -Force; break }} catch {{ Start-Sleep -Milliseconds 500 }}\r\n\
                 }}\r\n\
                 Start-Process -FilePath '{exe}'\r\n",
                src = q(&root),
                dst = q(&target),
                exe = q(&exe),
            ),
        )?;
        let elevate = !writable(&target);
        let mut c = std::process::Command::new("powershell");
        if elevate {
            // thư mục cài trong Program Files → xin quyền quản trị (hộp thoại UAC)
            c.args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &format!("Start-Process powershell -Verb RunAs -WindowStyle Hidden -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File','{}'", q(&script)),
            ]);
        } else {
            c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"])
                .arg(&script);
        }
        c.creation_flags(0x0800_0000 | 0x0000_0008); // CREATE_NO_WINDOW | DETACHED_PROCESS
        c.spawn().context("Không khởi chạy được trình cài cập nhật")?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        let new_app = find_app(&src).ok_or_else(|| anyhow!("Gói cập nhật không chứa ứng dụng .app"))?;
        let script = updates_dir().join("apply-update.sh");
        let q = |p: &Path| p.display().to_string().replace('\'', "'\\''");
        let body = format!(
            "#!/bin/bash\nwhile kill -0 {pid} 2>/dev/null; do sleep 0.3; done\n\
             APP='{app}'\nNEW='{new}'\n\
             rm -rf \"$APP.old\"\nmv \"$APP\" \"$APP.old\" && mv \"$NEW\" \"$APP\" && rm -rf \"$APP.old\" || {{ [ -d \"$APP.old\" ] && [ ! -d \"$APP\" ] && mv \"$APP.old\" \"$APP\"; }}\n\
             xattr -dr com.apple.quarantine \"$APP\" 2>/dev/null\n",
            app = q(&target),
            new = q(&new_app),
        );
        std::fs::write(&script, body)?;
        let parent = target.parent().unwrap_or(Path::new("/Applications"));
        if writable(parent) {
            std::process::Command::new("/bin/bash")
                .arg("-c")
                .arg(format!("nohup /bin/bash '{}' >/dev/null 2>&1; open '{}' &", q(&script), q(&target)))
                .spawn()?;
        } else {
            // xin quyền quản trị bằng hộp thoại hệ thống
            let osa = format!(
                "do shell script \"/bin/bash '{}'\" with administrator privileges",
                q(&script).replace('"', "\\\"")
            );
            std::process::Command::new("/bin/bash")
                .arg("-c")
                .arg(format!(
                    "while kill -0 {pid} 2>/dev/null; do sleep 0.3; done; osascript -e {} && open '{}'",
                    shell_quote(&osa),
                    q(&target)
                ))
                .spawn()?;
        }
        return Ok(());
    }
    #[allow(unreachable_code)]
    {
        let _ = (src, target, pid);
        bail!("Hệ điều hành này chưa hỗ trợ tự cài cập nhật — hãy tải bản mới thủ công")
    }
}

#[allow(dead_code)]
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[allow(dead_code)]
fn single_subdir(dir: &Path) -> Option<PathBuf> {
    if dir.join("FUNativeAI.exe").exists() {
        return Some(dir.to_path_buf());
    }
    let subdirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    subdirs.into_iter().find(|p| p.join("FUNativeAI.exe").exists())
}

#[allow(dead_code)]
fn find_app(dir: &Path) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.extension().map(|x| x == "app").unwrap_or(false) {
            return Some(p);
        }
    }
    None
}

/// Dọn tệp tạm của các lần cập nhật trước (gọi khi khởi động).
pub fn cleanup() {
    let d = updates_dir();
    if let Ok(rd) = std::fs::read_dir(&d) {
        for e in rd.flatten() {
            let p = e.path();
            // giữ lại gói của bản mới hơn bản đang chạy (đã tải sẵn, chưa cài)
            let name = e.file_name().to_string_lossy().to_string();
            let ver = name.split('-').next().unwrap_or("");
            if cmp_version(ver, CURRENT_VERSION) == std::cmp::Ordering::Greater && !p.is_dir() {
                continue;
            }
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(&p);
            } else {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering::*;

    #[test]
    fn versions() {
        assert_eq!(cmp_version("0.3.0", "0.2.9"), Greater);
        assert_eq!(cmp_version("v1.0.0", "1.0.0"), Equal);
        assert_eq!(cmp_version("1.0.0-beta", "1.0.0"), Less);
        assert_eq!(cmp_version("1.10.0", "1.9.3"), Greater);
    }

    #[test]
    fn signature() {
        use base64::Engine;
        use ed25519_dalek::{Signer, SigningKey};
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let b64 = base64::engine::general_purpose::STANDARD;
        let pk = b64.encode(sk.verifying_key().to_bytes());
        let data = b"{\"version\":\"9.9.9\"}";
        let sig = b64.encode(sk.sign(data).to_bytes());
        assert!(verify_signature(data, &sig, &pk).is_ok());
        assert!(verify_signature(b"tampered", &sig, &pk).is_err());
    }
}
