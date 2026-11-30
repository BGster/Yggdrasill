#!/bin/sh
# H5 宿主的本地静态服务（零依赖：python3 标准库）。
#
# 为什么不用 `python3 -m http.server`：它不发 Cache-Control，浏览器按启发式缓存
# `ygg_wasm.js` 十几个小时；重建 wasm 之后旧胶水仍在缓存里，页面会卡在
# 「正在加载 WASM 内核…」并报 `does not provide an export named 'YggSession'`。
# 本脚本给每个响应加 `Cache-Control: no-store`。
#
# 用法：
#   sh scripts/serve-h5.sh [port]     # 缺省 8099
#   然后打开 http://127.0.0.1:<port>/hosts/h5/index.html
#
# 前提：wasm 产物已构建（`WASI_SDK_PATH=… bash scripts/build-wasm.sh`），
#       否则页面会报 404 取不到 `crates/ygg-wasm/pkg/ygg_wasm.js`。

set -eu
PORT="${1:-8099}"
ROOT="$(git rev-parse --show-toplevel)"

command -v python3 >/dev/null 2>&1 || { echo "error: python3 not found" >&2; exit 3; }

[ -f "$ROOT/crates/ygg-wasm/pkg/ygg_wasm.js" ] || {
  echo "error: crates/ygg-wasm/pkg/ 不存在——先构建 wasm：" >&2
  echo "       WASI_SDK_PATH=\$HOME/.local/wasi-sdk-34.0-arm64-macos bash scripts/build-wasm.sh" >&2
  exit 4
}

echo "http://127.0.0.1:${PORT}/hosts/h5/index.html?seed=24301&trace=1"
exec python3 - "$ROOT" "$PORT" <<'PY'
import functools
import http.server
import sys

root, port = sys.argv[1], int(sys.argv[2])


class Handler(http.server.SimpleHTTPRequestHandler):
    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def log_message(self, *args):
        pass


handler = functools.partial(Handler, directory=root)
http.server.ThreadingHTTPServer(("127.0.0.1", port), handler).serve_forever()
PY
