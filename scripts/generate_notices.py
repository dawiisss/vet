#!/usr/bin/env python3
"""Generate packaging/THIRD_PARTY_NOTICES.md from the locked Cargo metadata graph."""
import json
from pathlib import Path
import subprocess as sp

rust_dir = Path(__file__).resolve().parent.parent
meta = json.loads(
    sp.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1"],
        cwd=rust_dir,
        text=True,
    )
)

workspace_ids = set(meta["workspace_members"])
pkgs = [
    p
    for p in meta["packages"]
    if p["id"] not in workspace_ids
]
pkgs.sort(key=lambda p: (p["name"].lower(), p["version"]))

license_counts = {}
for p in pkgs:
    lic = p.get("license") or "UNKNOWN"
    license_counts[lic] = license_counts.get(lic, 0) + 1

lines = [
    "# Third-Party Software Notices for Vet",
    "",
    "Vet's own source code is licensed under the MIT License (see `LICENSE`).",
    "The compiled `vet` binary statically links third-party Rust crates and bundled C libraries",
    "under the licences inventoried below. Do not describe the complete binary as MIT-only.",
    "",
    "## Bundled Non-Rust Native Components",
    "",
    "| Component | Version / Crate | Licence | Notes |",
    "| --- | --- | --- | --- |",
    "| SQLite | `libsqlite3-sys` (`bundled`) | Public Domain | Statically compiled via `rusqlite` for FTS5 terminal history |",
    "| Unicode tables | `unicode-*` crates | Unicode-3.0 / MIT / Apache-2.0 | Grapheme, width, bidi, linebreak, script tables |",
    "",
    "## Licence Distribution Across Resolved Cargo Dependencies",
    "",
    "| Licence Expression | Crate Count |",
    "| --- | ---: |",
]
for lic, cnt in sorted(license_counts.items(), key=lambda kv: (-kv[1], kv[0])):
    lines.append(f"| `{lic}` | {cnt} |")

lines.extend([
    "",
    f"## Complete Resolved Dependency Inventory ({len(pkgs)} crates)",
    "",
    "| Crate | Version | Licence | Repository |",
    "| --- | --- | --- | --- |",
])
for p in pkgs:
    name = p["name"]
    ver = p["version"]
    lic = p.get("license") or "UNKNOWN"
    repo = p.get("repository") or p.get("homepage") or ""
    lines.append(f"| `{name}` | `{ver}` | `{lic}` | {repo} |")

lines.append("")
out_path = rust_dir / "packaging" / "THIRD_PARTY_NOTICES.md"
out_path.write_text("\n".join(lines), encoding="utf-8")
print(f"Wrote {out_path} ({len(pkgs)} third-party crates)")
