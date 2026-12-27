"""moru.exe 에 들어가는 크레이트의 라이선스 전문을 모아 assets/CRATES.txt 를 만든다. 의존을 바꾸면 다시 돌린다."""
import json, pathlib, subprocess

root = pathlib.Path(__file__).resolve().parent.parent
meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc"], cwd=root, capture_output=True, check=True).stdout)
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
seen, todo = set(), [meta["resolve"]["root"]]
while todo:
    i = todo.pop()
    if i in seen:
        continue
    seen.add(i)
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
out, missing = [], []
for p in sorted((packages[i] for i in seen if i != meta["resolve"]["root"]), key=lambda p: p["name"]):
    files = [f for f in sorted(pathlib.Path(p["manifest_path"]).parent.iterdir()) if f.name.upper().startswith(("LICENSE", "COPYING", "UNLICENSE", "LICENCE"))]
    # 여러 라이선스 중 하나를 고를 수 있으면 MIT를 고른다
    mit = [f for f in files if "MIT" in f.name.upper()] or files
    if not mit:
        missing.append(p["name"])
    text = "\n\n".join(f.read_text("utf-8", "replace").strip() for f in mit)
    out.append(f"{'=' * 78}\n{p['name']} {p['version']}  ({p['license']})\n{p.get('repository') or ''}\n{'=' * 78}\n{text}\n")
(root / "assets/CRATES.txt").write_text("\n".join(out), "utf-8", newline="\n")
print(f"{len(out)}개, 전문 없음: {missing or '없음'}")
