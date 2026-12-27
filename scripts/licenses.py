#!/usr/bin/python3 -I
"""Prints the licenses of all libraries that are part of mou. Whoever passes mou on has to pass them on too.

It fails if a library has no license text, so that a new one cannot be forgotten.
"""
import json, os, re, subprocess, sys

root = os.path.realpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
data = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "aarch64-apple-darwin"],
    cwd=root, check=True, capture_output=True, text=True).stdout)
own = set(data["workspace_members"])
nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
used, queue = set(), list(own)
while queue:
    i = queue.pop()
    if i not in used:
        used.add(i)
        queue += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

# Libraries from one repository often have the text in only some of the packages, or in none.
fallback = {"https://github.com/madsmtm/objc2": open(os.path.join(root, "assets/licenses/objc2.txt")).read().strip()}
texts, missing = {}, []
packages = sorted((p for p in data["packages"] if p["id"] in used - own), key=lambda p: p["name"])


def read(p):
    folder = os.path.dirname(p["manifest_path"])
    names = sorted(n for n in os.listdir(folder) if re.match(r"(?i)(licen[sc]e|copying|unlicense)", n))
    # Where there is a choice, mou uses the MIT License.
    mit = [n for n in names if "mit" in n.lower()]
    also = [n for n in names if "unicode" in n.lower()]
    chosen = (mit + also) or names
    chosen = [n for n in chosen if os.path.isfile(os.path.join(folder, n))]
    return "\n\n".join(open(os.path.join(folder, n), encoding="utf-8").read().strip() for n in chosen)


for p in packages:
    if t := read(p):
        fallback.setdefault(p["repository"], t)
for p in packages:
    t = read(p) or fallback.get(p["repository"])
    if t:
        texts.setdefault(t, []).append(p)
    else:
        missing.append(p)
if missing:
    for p in missing:
        print(f"no license text: {p['name']} {p['version']} ({p['license']}) {p['repository']}", file=sys.stderr)
    sys.exit(1)
print("mou contains these libraries. Their licenses ask for the following texts.\n")
for t, ps in texts.items():
    print("=" * 80)
    for p in ps:
        print(f"{p['name']} {p['version']}  {p['repository'] or ''}")
    print(f"\n{t}\n")
