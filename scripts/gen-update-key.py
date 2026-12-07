#!/usr/bin/env python3
"""Tạo cặp khóa Ed25519 để ký bản cập nhật (chạy MỘT lần).

  pip install cryptography
  python3 scripts/gen-update-key.py

Kết quả:
  - UPDATE_PRIVATE_KEY : lưu vào GitHub → Settings → Secrets and variables → Actions → *Secrets*
  - UPDATE_PUBLIC_KEY  : lưu vào GitHub → Settings → Secrets and variables → Actions → *Variables*
Giữ bí mật khóa riêng. Mất khóa riêng = các bản đã cài không nhận bản cập nhật ký bằng khóa mới.
"""
import base64
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives import serialization

sk = Ed25519PrivateKey.generate()
raw_sk = sk.private_bytes(serialization.Encoding.Raw, serialization.PrivateFormat.Raw, serialization.NoEncryption())
raw_pk = sk.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)
print("UPDATE_PRIVATE_KEY =", base64.b64encode(raw_sk).decode())
print("UPDATE_PUBLIC_KEY  =", base64.b64encode(raw_pk).decode())
