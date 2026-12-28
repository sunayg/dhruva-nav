#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""List every third-party Rust crate compiled into the app, with licences.

Reads `cargo metadata` for the bridge crate (app/rust) and for Dhruva's MCP
server (crates/dhruvad, shipped with the Linux app), follows only normal
dependencies (no dev or build dependencies) for the targets each is built
for, skips Dhruva's own path crates, and writes one text file the app shows
on its licences page.

    python3 tools/rust-licences/rust_licences.py           # write the file
    python3 tools/rust-licences/rust_licences.py --check   # fail if stale

Needs the crates' sources (run `cargo fetch` first on a clean checkout).
Output is sorted and has no dates, so the same inputs give the same file.

File format: for each crate, a line of 80 '=' signs, then
`crate: NAME VERSION`, `licence: SPDX-EXPRESSION`, a line `---`, and the
licence text. Texts are separated by the next '=' line.
"""

import argparse
import json
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
BRIDGE = os.path.join(ROOT, "app", "rust", "Cargo.toml")
MCP_SERVER = os.path.join(ROOT, "crates", "dhruvad", "Cargo.toml")
OUT = os.path.join(ROOT, "app", "assets", "licences", "rust_crates.txt")
SEP = "=" * 80
TARGETS = [
    "x86_64-unknown-linux-gnu",
    "aarch64-linux-android",
    "armv7-linux-androideabi",
    "x86_64-linux-android",
]
# What ships, and for which targets. The MCP server is Linux only.
ROOTS = [(BRIDGE, target) for target in TARGETS] + [
    (MCP_SERVER, "x86_64-unknown-linux-gnu"),
]
LICENCE_PREFIXES = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")

# Fallback texts for crates that ship no licence file. Minimal set.
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""

APACHE = """Licensed under the Apache License, Version 2.0 (the "License"); you may not use this file except in compliance with the License. You may obtain a copy of the License at

    http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software distributed under the License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied. See the License for the specific language governing permissions and limitations under the License."""

BSD3 = """Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.
3. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE."""

ISC = """Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE."""

ZLIB = """This software is provided 'as-is', without any express or implied warranty. In no event will the authors be held liable for any damages arising from the use of this software.

Permission is granted to anyone to use this software for any purpose, including commercial applications, and to alter it and redistribute it freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not claim that you wrote the original software. If you use this software in a product, an acknowledgment in the product documentation would be appreciated but is not required.
2. Altered source versions must be plainly marked as such, and must not be misrepresented as being the original software.
3. This notice may not be removed or altered from any source distribution."""

MPL2 = """This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0. If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/."""

UNICODE3 = """Licensed under the Unicode License v3 (Unicode-3.0). The full terms are at https://www.unicode.org/license.txt"""

CDLA = """Licensed under the Community Data License Agreement, Permissive, Version 2.0 (CDLA-Permissive-2.0). The full terms are at https://cdla.dev/permissive-2-0/"""

FALLBACK = {
    "MIT": MIT,
    "Apache-2.0": APACHE,
    "BSD-3-Clause": BSD3,
    "ISC": ISC,
    "Zlib": ZLIB,
    "MPL-2.0": MPL2,
    "Unicode-3.0": UNICODE3,
    "CDLA-Permissive-2.0": CDLA,
}
FALLBACK_USED = []


def metadata():
    """Union of the normal-dependency closure over everything that ships."""
    packages = {}
    keep = set()
    root_id = None
    for manifest, target in ROOTS:
        raw = subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked",
             "--manifest-path", manifest, "--filter-platform", target],
            check=True, capture_output=True, text=True,
        ).stdout
        data = json.loads(raw)
        for p in data["packages"]:
            packages[p["id"]] = p
        nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
        root_id = data["resolve"]["root"]
        stack = [root_id]
        seen = set()
        while stack:
            cur = stack.pop()
            if cur in seen:
                continue
            seen.add(cur)
            for dep in nodes[cur]["deps"]:
                # A dependency edge counts if it is used as a normal
                # dependency (kind null); dev and build edges are ignored.
                if any(k["kind"] is None for k in dep["dep_kinds"]):
                    stack.append(dep["pkg"])
        keep |= seen
    return packages, keep


def is_own(pkg):
    # Dhruva's own crates are path crates (no registry/git source).
    return pkg["source"] is None


def licence_files(pkg):
    d = os.path.dirname(pkg["manifest_path"])
    files = []
    for name in sorted(os.listdir(d)):
        full = os.path.join(d, name)
        if os.path.isfile(full) and name.upper().startswith(LICENCE_PREFIXES):
            files.append(name)
    return d, files


def copyright_holders(pkg):
    """The crate's authors from its Cargo.toml, e-mail addresses left out."""
    names = [a.split("<")[0].strip() for a in pkg.get("authors") or []]
    names = [n for n in names if n]
    return ", ".join(names) if names else f"the {pkg['name']} authors"


def licence_text(pkg):
    d, files = licence_files(pkg)
    parts = []
    for name in files:
        with open(os.path.join(d, name), encoding="utf-8", errors="replace") as f:
            body = f.read().replace("\r\n", "\n").strip("\n")
        parts.append(f"[{name}]\n{body}")
    if parts:
        return "\n\n".join(parts)
    expr = pkg["license"] or ""
    # Old crates write "Apache-2.0/MIT" for "Apache-2.0 OR MIT".
    ids = [t for t in expr.replace("(", " ").replace(")", " ").replace("/", " ").split()
           if t not in ("OR", "AND", "WITH")]
    texts = []
    for i in ids:
        if i in FALLBACK:
            body = FALLBACK[i]
            if i == "MIT":
                # MIT's text starts with the copyright line; with no file
                # to read it from, name the authors Cargo lists.
                body = f"Copyright (c) {copyright_holders(pkg)}\n\n{body}"
            texts.append(f"[{i}]\n{body}")
    if not texts:
        sys.exit(f"error: {pkg['name']} {pkg['version']} has no licence file "
                 f"and no fallback text for '{expr}'. Add one to {__file__}.")
    FALLBACK_USED.append(f"{pkg['name']} {pkg['version']} ({expr})")
    return "\n\n".join(texts)


def render():
    packages, keep = metadata()
    crates = sorted(
        (packages[i] for i in keep if not is_own(packages[i])),
        key=lambda p: (p["name"], p["version"]),
    )
    out = []
    for p in crates:
        expr = p["license"] or "see licence text"
        out.append(f"{SEP}\ncrate: {p['name']} {p['version']}\nlicence: {expr}\n---\n"
                   f"{licence_text(p)}\n")
    return "".join(out), len(crates)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--check", action="store_true",
                    help="exit 1 if the committed file is out of date")
    args = ap.parse_args()
    text, n = render()
    if args.check:
        with open(OUT, encoding="utf-8") as f:
            current = f.read()
        if current != text:
            print("app/assets/licences/rust_crates.txt is out of date.\n"
                  "Regenerate it with: python3 tools/rust-licences/rust_licences.py\n"
                  "and commit the result.", file=sys.stderr)
            return 1
        print(f"rust_crates.txt is up to date ({n} crates)")
        return 0
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"wrote {OUT}: {n} crates")
    for s in FALLBACK_USED:
        print(f"fallback text used: {s}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
