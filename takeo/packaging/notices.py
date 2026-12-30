#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES.md: what Takeo reuses and the licence texts of every crate that ships in it.

    python3 packaging/notices.py          # writes the file
    python3 packaging/notices.py --check  # fails when it is out of date (the texts of the crates apart)
"""
import collections, json, pathlib, re, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD-PARTY-NOTICES.md"
TARGETS = ("aarch64-apple-darwin", "x86_64-pc-windows-msvc")
HEAD = """# Third-party notices

Takeo is MIT licensed. It includes or builds on the works below.

## OpenScreen

The zoom planner outline and several motion constants come from OpenScreen
(https://github.com/getopenscreen/openscreen), used under the MIT License.

> Copyright (c) 2025 Siddharth Vaddem
> Copyright (c) 2025-2026 OpenScreen contributors

## Fonts

Inter (Copyright 2016 The Inter Project Authors), Sora (Copyright 2019 The Sora Project Authors) and JetBrains Mono
(Copyright 2020 The JetBrains Mono Project Authors), under the SIL Open Font License 1.1. The texts are in
`crates/takeo-render/fonts`.

## Icons of the animated highlights

Icons from Lucide (https://lucide.dev), turned into plain lines, under the ISC License. Some of them come from the Feather
project, under the MIT License; `crates/takeo-core/assets/icons/LICENSE` says which.

```text
ISC License

Copyright (c) 2026 Lucide Icons and Contributors

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```

```text
The MIT License (MIT) (for the icons that come from Feather)

Copyright (c) 2013-present Cole Bemis

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Face detection

The model that finds faces is the frontal detector of SeetaFace (Copyright (c) 2016, Visual Information Processing and
Learning (VIPL) group, Institute of Computing Technology, Chinese Academy of Sciences, Beijing, China), used by the
rustface crate, under the BSD 2-Clause License. The text is in `crates/takeo-engine/assets`.

"""
OPEN = """## Speech recognition

whisper.cpp and ggml (Copyright (c) 2023-2026 The ggml authors) and the Silero VAD model (Copyright (c) 2020-present
Silero Team), under the MIT License. Whisper models are downloaded on request; they were published by OpenAI under the
MIT License.

"""


def packages():
    """Normal dependencies of the two programs, on the systems we ship to."""
    found = {}
    for target in TARGETS:
        m = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target], cwd=ROOT))
        by_id = {p["id"]: p for p in m["packages"]}
        nodes = {n["id"]: n for n in m["resolve"]["nodes"]}
        todo = [p["id"] for p in m["packages"] if p["name"] in ("takeo-app", "takeo-cli")]
        seen = set()
        while todo:
            i = todo.pop()
            if i in seen:
                continue
            seen.add(i)
            if by_id[i]["source"] or "vendor" in pathlib.Path(by_id[i]["manifest_path"]).parts:
                found[(by_id[i]["name"], by_id[i]["version"])] = by_id[i]
            todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    return found


def main():
    found = packages()
    rows = [f"| {n} | {v} | {p['license'] or 'see text'} |" for (n, v), p in sorted(found.items())]
    table = "## Rust crates\n\n| Crate | Version | Licence |\n|---|---|---|\n" + "\n".join(rows) + "\n"
    if "--check" in sys.argv:
        now = OUT.read_text(encoding="utf-8")
        if table not in now or not now.startswith(HEAD):
            sys.exit("THIRD-PARTY-NOTICES.md is out of date: run packaging/notices.py")
        return
    texts = collections.defaultdict(list)
    for (n, v), p in sorted(found.items()):
        folder = pathlib.Path(p["manifest_path"]).parent
        for f in sorted(folder.iterdir()):
            if f.is_file() and re.match(r"(?i)(licen[cs]e|copying|notice|unlicense)", f.name):
                t = f.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
                texts["\n".join(l.rstrip() for l in t.split("\n"))].append(f"{n} {v}")
    out = [HEAD, OPEN if any(n.startswith("whisper-rs") for n, _ in found) else "", table, "\n## Licence texts\n"]
    for t, users in sorted(texts.items(), key=lambda x: (-len(x[1]), x[1])):
        out.append(f"\n### {', '.join(dict.fromkeys(users))}\n\n```text\n{t.replace('```', chr(39) * 3)}\n```\n")
    OUT.write_text("".join(out), encoding="utf-8")
    print(f"{len(found)} crates, {len(texts)} texts, {OUT.stat().st_size // 1024} KiB")


main()
