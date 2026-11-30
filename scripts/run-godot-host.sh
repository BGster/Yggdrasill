#!/usr/bin/env bash
# 第二宿主（Godot 4）：金值复跑（缺省）或场景+点击回放（--scripted）：构建 GDExtension → 拷 dylib → headless 跑。
# `--pack <包目录>` 换包（镜像与金值都从包里取；缺省仍用参考包与 hosts/h5 的镜像）。
# 没有 Godot 时打印 skipped 并 exit 0（同 wasm-lane 对未建产物的口径）。
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GODOT="${GODOT:-/Applications/Godot.app/Contents/MacOS/Godot}"

if [ ! -x "$GODOT" ]; then
  echo "skipped: 没有 Godot（设 GODOT=/path/to/Godot 后重试）"
  exit 0
fi

cargo build -q --manifest-path "$ROOT/hosts/godot/rust/Cargo.toml"
cp "$ROOT/hosts/godot/rust/target/debug/libygg_godot.dylib" "$ROOT/hosts/godot/project/bin/"

# 换一台机器/新检出时，扩展要先被编辑器扫进 .godot/extension_list.cfg，
# 否则引擎根本不会加载 dylib（表现是「找不到 YggHost」）。
if [ ! -f "$ROOT/hosts/godot/project/.godot/extension_list.cfg" ]; then
  timeout 300 "$GODOT" --headless --editor --quit --path "$ROOT/hosts/godot/project" >/dev/null 2>&1 || true
fi

IMAGE="$ROOT/hosts/h5/pack.image.js"
if [ "${1:-}" = "--pack" ]; then
  PACK="$ROOT/${2:?--pack 需要包目录}"
  IMAGE="$PACK/pack.image.js"
  shift 2
fi
if [ "${1:-}" = "--scripted" ]; then
  MODE=(--scripted="$ROOT/hosts/godot/test/clicks.txt")
else
  MODE=(--golden="${PACK:-$ROOT/packs/example}/golden.json")
fi

OUT="$(
  timeout 300 "$GODOT" --headless --quit-after 200000 --path "$ROOT/hosts/godot/project" -- \
    --image="$IMAGE" \
    "${MODE[@]}" 2>&1 || echo "godot host: 超时或异常退出"
)"
echo "$OUT"
echo "$OUT" | grep -q 'ok=1' || { echo "godot host: FAIL" >&2; exit 1; }
