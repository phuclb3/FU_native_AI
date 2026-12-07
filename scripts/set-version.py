#!/usr/bin/env python3
"""Đặt phiên bản trong Cargo.toml theo tag phát hành (VD v0.4.0)."""
import re, sys, pathlib
v = sys.argv[1].lstrip("v")
p = pathlib.Path(__file__).resolve().parent.parent / "Cargo.toml"
s = p.read_text(encoding="utf-8")
s = re.sub(r'(\[workspace\.package\][^\[]*?\nversion = ")[^"]+(")', lambda m: m.group(1) + v + m.group(2), s, count=1)
p.write_text(s, encoding="utf-8")
print("version =", v)
