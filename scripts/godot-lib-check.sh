#!/bin/sh
# Godot 扩展的「库名对得上」检查：构建产物名必须与 `.gdextension` 里
# 当前平台的条目逐字相同。
#
# 为什么需要它：`.gdextension` 的键名写错不会有任何构建报错——只会在
# 引擎装载时 `dlsym` 失败。这类错误跨平台最容易漏（macOS 上一切正常，
# 换到 Linux 才发现 `libygg_godot.so` 写成了 `ygg_godot.so`）。
set -eu

cd "$(dirname "$0")/.."

CARGO_TARGET=hosts/godot/rust/target/debug
GODOT_FILE=hosts/godot/project/bin/ygg_host.gdextension

cargo build --manifest-path hosts/godot/rust/Cargo.toml

case "$(uname -s)" in
  Darwin)
    lib=libygg_godot.dylib
    keys='macos.debug macos.release'
    ;;
  Linux)
    lib=libygg_godot.so
    keys='linux.debug.x86_64 linux.release.x86_64'
    ;;
  *)
    echo "skipped: 未覆盖的平台 $(uname -s)（Windows 见 hosts/godot/README.md）"
    exit 0
    ;;
esac

test -f "$CARGO_TARGET/$lib" || {
  echo "构建产物不存在：$CARGO_TARGET/$lib"
  exit 1
}

for key in $keys; do
  line=$(grep -E "^$key = \"res://bin/$lib\"$" "$GODOT_FILE" || true)
  if [ -z "$line" ]; then
    echo "库名对不上：$GODOT_FILE 缺少 $key = res://bin/$lib"
    exit 1
  fi
done

echo "ok: $(uname -s) 产物 $lib 与 .gdextension 的 $keys 一致"
