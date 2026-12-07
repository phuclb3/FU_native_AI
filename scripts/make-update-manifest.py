#!/usr/bin/env python3
"""Tạo latest.json (+ latest.json.sig) cho một bản phát hành.

  python3 scripts/make-update-manifest.py --version 0.3.0 --base-url https://github.com/<chủ>/<kho>/releases/download/v0.3.0 \
      --asset windows-x64=dist/FU-Native-AI-windows-x64.zip \
      --asset macos-universal=dist/FU-Native-AI-macos-universal.app.tar.gz \
      --notes-file CHANGELOG-release.md --out dist

Ký bằng khóa riêng trong biến môi trường UPDATE_PRIVATE_KEY (base64, 32 byte). Không có khóa → không tạo .sig.
"""
import argparse, base64, datetime, hashlib, json, os, pathlib

ap = argparse.ArgumentParser()
ap.add_argument("--version", required=True)
ap.add_argument("--base-url", required=True)
ap.add_argument("--asset", action="append", default=[], help="khóa=đường_dẫn")
ap.add_argument("--notes", default="")
ap.add_argument("--notes-file")
ap.add_argument("--min-version", default="")
ap.add_argument("--out", default="dist")
a = ap.parse_args()

notes = a.notes
if a.notes_file and os.path.exists(a.notes_file):
    notes = pathlib.Path(a.notes_file).read_text(encoding="utf-8").strip()

assets = {}
for item in a.asset:
    key, path = item.split("=", 1)
    p = pathlib.Path(path)
    if not p.exists():
        print(f"bỏ qua {key}: không có {p}")
        continue
    h = hashlib.sha256(p.read_bytes()).hexdigest()
    assets[key] = {"url": f"{a.base_url.rstrip('/')}/{p.name}", "sha256": h, "size": p.stat().st_size}

manifest = {
    "version": a.version.lstrip("v"),
    "notes": notes,
    "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d"),
    "min_version": a.min_version,
    "assets": assets,
}
out = pathlib.Path(a.out)
out.mkdir(parents=True, exist_ok=True)
data = json.dumps(manifest, ensure_ascii=False, indent=2).encode("utf-8")
(out / "latest.json").write_bytes(data)
print(data.decode())

key = os.environ.get("UPDATE_PRIVATE_KEY", "").strip()
if key:
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    sk = Ed25519PrivateKey.from_private_bytes(base64.b64decode(key))
    (out / "latest.json.sig").write_text(base64.b64encode(sk.sign(data)).decode())
    print("✔ đã ký latest.json")
else:
    print("⚠ không có UPDATE_PRIVATE_KEY — latest.json không được ký")
