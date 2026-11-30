# Godot 宿主（第二宿主）

GDExtension 把 `ygg-host` 的字节面挂进 Godot 4：宿主工程只做协议循环，
规则、世界、哈希全在内核里。它存在的理由是**证明协议不是 H5 专属**——
同一份 `packs/example/golden.json`，在浏览器与引擎里逐 tick 同值。

## 布局

```text
hosts/godot/
├── rust/          # GDExtension crate（独立 workspace，cdylib；依赖 ygg-host）
├── project/       # Godot 工程：main.gd 跑金值循环或场景回放，board.gd 是呈现
└── project/bin/   # ygg_host.gdextension + 构建产物（dylib 不入库）
```

`rust/src/lib.rs` 三个方法就是全部：`open_image` / `handle` / `snapshot`。
`YggHost` 不读规则，也不认识 `pos`、`hp` 这些组件名。

`project/board.gd` 是**呈现层**：格子与单位都是真 `ColorRect` 节点（headless 也能数），
点击只翻译成 `command`，一条规则都不判；快照偏移取自生成物
`project/snapshot_fields.gd`（与 `hosts/h5/snapshot-fields.js` 同源，
`cargo run -q --example snapshot_fields -p ygg-sim -- <路径>`）。

## 跑

```bash
bash scripts/run-godot-host.sh            # 构建 + 拷 dylib + headless 跑金值
bash scripts/run-godot-host.sh --scripted # 建场景 + 回放点击脚本（hosts/godot/test/clicks.txt）
GODOT=/path/to/Godot bash scripts/run-godot-host.sh [--scripted]
```

脚本会在首次运行时自己让编辑器扫一次扩展（写 `.godot/extension_list.cfg`）；
手动做也可以：

```bash
"$GODOT" --headless --editor --quit --path hosts/godot/project
```

脚本在找不到 Godot 时打印 `skipped` 并退出 0（同 `scripts/wasm-lane.mjs` 的口径）。

## 版本

- Godot 4.7.2-stable（macOS），`/Applications/Godot.app`，不进仓
- `godot` crate 0.5.5，feature `api-4-7`；`.gdextension` 的 `compatibility_minimum = "4.2"`

升级 Godot：改 `Cargo.toml` 的 feature（`api-4-8` 等）并重跑 `run-godot-host.sh`；
`golden.json` 不该因此变化——变了就是内核的确定性问题，不是宿主问题。

## 场景回放的断言

`--scripted` 先断言 `格子节点数 == 宽×高`、`单位节点数 == 快照实体数`，再按
`hosts/godot/test/clicks.txt` 发点击，逐条比对 hash（基线值同 `hosts/h5/README.md`）：

| 点击 | 期望 |
| --- | --- |
| `click 1 0` | 合法 move，`hash=4206962874467499479` |
| `click 3 0` | 跨两格，`refused`（`E_RULE`）且 hash 不变 |
| `click 2 1` | 斜走一格，`refused`（`E_RULE`）且 hash 不变 |

## 产物与三平台

`.gdextension` 的 `[libraries]` 已写齐三个桌面平台，库名与 `cargo` 的 cdylib 产物一致
（在各自的构建机上跑同一命令，再把产物拷进 `project/bin/`）：

| 平台 | 条目 | 文件名 |
| --- | --- | --- |
| macOS | `macos.debug` / `macos.release` | `libygg_godot.dylib` |
| Windows | `windows.debug.x86_64` / `windows.release.x86_64` | `ygg_godot.dll` |
| Linux | `linux.debug.x86_64` / `linux.release.x86_64` | `libygg_godot.so` |

```bash
cargo build --manifest-path hosts/godot/rust/Cargo.toml           # debug
cargo build --release --manifest-path hosts/godot/rust/Cargo.toml # release
```

**Windows / Linux 未实机验证**：条目与库名按 gdextension 的命名约定写好，但没有
在这两台机器上跑过 `run-godot-host.sh`；谁先在真机上跑通，就把那一行改成实测证据。

## 已知边界

- 场景是「能看见、能点」，不是能玩：没有胜负判定、没有回合提示、没有动画。
  它证明的是第三方宿主能驱动内核并把世界画出来，不是这个包有多好玩。
- 哈希精度：`JSON.parse_string` 会把 u64 落成浮点，`main.gd` 从原始文本取十进制字面量比较。
