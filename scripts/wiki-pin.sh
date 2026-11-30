#!/bin/sh
# wiki-pin.sh —— 把 claims 的证据版本钉到当前字节（写 openwiki/.claims/**）。
#
# 什么时候用：改过被 claims 引用的文件之后、提交之前。claims 的 `version` 记的是
# 证据文件当时的 sha256；内核快速演进时它必然漂移，漂移本身不是缺陷，掩盖漂移才是。
# 这个脚本让「重钉」成为一条显式命令，而不是让人手改 JSON。
#
# 它拒绝给不可解析的证据补 pin（路径不存在 / 指 openwiki/ 自身 / 非 repo:// 前缀）——
# 那是真缺陷，必须改 claim 或改文档，不能靠重钉糊过去。
#
# 用法：
#   wiki-pin.sh [--repo <dir>] [--dry-run]
#   wiki-pin.sh --help
#
# 输出（exit 0）：
#   claims=<n>;repinned=<k>;already=<k>;bad=<k>;first=<relpath|->;ok=<0|1>
#   ok = 1 当且仅当 bad=0。
#
# exit 码：0 正常执行（结论在 ok 键）；2 用法错；3 环境缺失（无 python3/git）；
#          4 claims 目录不可读。「证据不可解析」不阻断（它已计进 ok=0）——
#          使用者可先看 first 定位，再决定改 claim 还是改文档。

set -eu

usage() {
  cat <<'EOF'
wiki-pin.sh [--repo <dir>] [--dry-run]
  --repo <dir>   default: git toplevel of the script
  --dry-run      report what would change, write nothing
  --help         this text
exit: 0 ok (see ok=), 2 usage, 3 env missing, 4 unreadable
EOF
}

REPO=""
DRY=0

while [ $# -gt 0 ]; do
  case "$1" in
    --help|-h) usage; exit 0 ;;
    --repo) REPO="${2-}"; shift 2 ;;
    --dry-run) DRY=1; shift ;;
    *) echo "unknown arg: $1" >&2; usage >&2; exit 2 ;;
  esac
done

command -v python3 >/dev/null 2>&1 || { echo "python3 required" >&2; exit 3; }

if [ -z "$REPO" ]; then
  command -v git >/dev/null 2>&1 || { echo "git required (or pass --repo)" >&2; exit 3; }
  REPO=$(git rev-parse --show-toplevel 2>/dev/null) || { echo "not in a git repo; pass --repo" >&2; exit 3; }
fi

CLAIMS_DIR="$REPO/openwiki/.claims"
[ -d "$CLAIMS_DIR" ] || { echo "claims dir missing: $CLAIMS_DIR" >&2; exit 4; }

python3 - "$REPO" "$CLAIMS_DIR" "$DRY" <<'PYEOF'
import glob, hashlib, json, os, sys

repo, claims_dir, dry = sys.argv[1], sys.argv[2], sys.argv[3] == "1"
total = repinned = already = bad = 0
first = "-"

for path in sorted(glob.glob(os.path.join(claims_dir, "**/*.json"), recursive=True)):
    try:
        data = json.load(open(path, "r", encoding="utf-8"))
    except Exception:
        bad += 1
        first = first if first != "-" else os.path.relpath(path, repo)
        continue

    dirty = False
    for claim in data.get("claims", []):
        for ev in claim.get("evidence", []):
            total += 1
            res = str(ev.get("resource", ""))
            rel = res[len("repo://"):].split("#")[0] if res.startswith("repo://") else ""
            target = os.path.join(repo, rel) if rel else ""
            # 不可解析 = 真缺陷：路径必须在仓内、不能是 openwiki 自身（生成页不能自证）。
            if not rel or rel.startswith("openwiki/") or not os.path.isfile(target):
                bad += 1
                if first == "-":
                    first = rel or res or os.path.relpath(path, repo)
                continue
            want = "repo-file-v1:sha256:" + hashlib.sha256(open(target, "rb").read()).hexdigest()
            have = str(ev.get("version", ""))
            if have == want:
                already += 1
                continue
            repinned += 1
            if not dry:
                ev["version"] = want
                dirty = True

    if dirty:
        with open(path, "w", encoding="utf-8") as fh:
            json.dump(data, fh, indent=2, ensure_ascii=False)
            fh.write("\n")

ok = 1 if bad == 0 else 0
print("claims=%d;repinned=%d;already=%d;bad=%d;first=%s;ok=%d"
      % (total, repinned, already, bad, first, ok))
PYEOF
