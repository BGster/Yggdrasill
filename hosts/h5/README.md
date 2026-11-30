# `hosts/h5` — 无构建步骤的第三方画面

一个**没有任何构建工具**的浏览器宿主：原生 ES module 直接 `import`，无打包器、无 TypeScript、
无 npm 依赖、无外链字体/CDN。它只做三件事——把 `ready` 的组件元数据摊成表、把 `delta.changed`
涂到格子、把点击/按键翻译成 `command` 帧；**一行规则逻辑都没有**（可达格、伤害、胜负全在内核的
Lua 里，被拒绝时原样显示内核回的 `E_RULE` 文案）。

## 起服务（一条命令，在仓库根执行）

```bash
sh scripts/serve-h5.sh          # 缺省 8099，可用 `sh scripts/serve-h5.sh 8080` 换端口
# 打开 http://127.0.0.1:8099/hosts/h5/index.html?seed=24301&trace=1
```

**别用 `python3 -m http.server`**：它不发 `Cache-Control`，浏览器会按启发式缓存
`ygg_wasm.js`；重建 wasm 后旧胶水仍在缓存里，页面卡在「正在加载 WASM 内核…」并报
`does not provide an export named 'YggSession'`。本仓的 `scripts/serve-h5.sh` 每个响应都带
`no-store`，顺带检查 `pkg/` 是否存在。

前提：先构建 wasm 产物（`crates/ygg-wasm/pkg/` 已被 gitignore，不入库）：

```bash
WASI_SDK_PATH="$HOME/.local/wasi-sdk-34.0-arm64-macos" bash scripts/build-wasm.sh
# 末尾会自动跑 node scripts/wasm-lane.mjs --smoke
```

页面 import 的是仓库里**已构建**的两份文件，零复制、零别名：
`../../crates/ygg-wasm/pkg/ygg_wasm.js` 与 `../../crates/ygg-wasm/wasi-shim.js`。

## 四个交互步骤

1. **看启动态**：页面加载后状态栏为 `就绪：tick 0 …`，画布上是 10×5 棋盘与 10 个单位
   （蓝=team 0 在左、红=team 1 在右），右侧表格列出 `ready.components` 的四列
   （`pos / hp / team / moved`）与每个实体的当前值。
2. **走一步**：点棋盘上的空格 → 发 `command{"name":"move","args":{"id":…,"dx":…,"dy":…}}`
   → 回执 `delta` 就地更新画面 → 再按 `Step` 发 `step{ticks:1,dt:1}` 推进一 tick
   （命令本身不推进时间，D3：时间只从宿主走）。
   也可用方向键 / WASD 对当前选中单位走一格。**点墙或越界**时状态栏显示内核回的
   `[E_RULE] …` 文案，`tick` 与画面都不变（内核拒绝即零写入）。
3. **打一下**：点另一个单位 → 发 `command{"name":"attack","args":{"attacker":…,"target":…}}`，
   血量变化完全来自 `delta`（不整表重绘）。同队或不相邻同样由内核回 `E_RULE`。
4. **存档续跑**：点 `Snapshot` 下载 `snapshot.bin`；刷新页面后用 `Open snapshot` 选中该文件 →
   发 `open{bytes}` → 从同一 `tick`/`hash` 继续。`End turn` 发 `end_turn`，`Step` 单独推进 tick。

选中规则：默认选中第一个实体；点表格某行选中它；点棋盘上另一单位 = 对它 `attack`；
按住 `Shift` 点另一单位 = 只切换选中（不发命令）。

## 验收基线（`?seed=24301&trace=1`，`packs/example`）

真实浏览器（Chromium，`scripts/serve-h5.sh`）跑过四步，值是断言而非观感：

| 步骤 | 期望 |
| --- | --- |
| 装载 | `tick 0`、`hash 6492099460516690635`、10 个实体、seed `24301` |
| 一次合法 `move` | `delta.changed=1`，hash 变 `4206962874467499479`；trace 一行 `[move] tick=0 changed=1` |
| 一次非法 `move`（斜走/跨格） | 状态栏 `[E_RULE] E_STEP_REFUSED: …`，`tick` 与 `hash` 都不变 |
| `Step` × 3 | `3894146741098379338` / `15782364623611949364` / `1588387159733934705`（与 `packs/example/golden.json` 前三逐位相同） |

没有浏览器时，同一条链路由 `node scripts/wasm-lane.mjs` 在 node 里跑完（50 tick + replay 逐 tick 对
`golden.json`）——浏览器只额外覆盖 canvas 与指针映射，规则与哈希来自同一份内核。

## 热重载演示（`?image=…`）

页面默认加载参考包 `hosts/h5/pack.image.js`；`?image=` 可以换镜像（相对路径按仓库根解析）：

```text
http://127.0.0.1:8099/hosts/h5/index.html?image=packs/reload-demo/pack.image.js
```

`packs/reload-demo` 只有一条规则：每 tick 掉 `DAMAGE` 点血（`src/main.lua` 第一行）。步骤与期望：

| 操作 | 期望 |
| --- | --- |
| 打开页面 | 2 个单位，`hp=100`，`tick 0` |
| `Step` 一次 | `hp=99`（伤害 1） |
| `Reload rules (damage 2)` | 状态栏「已重载（伤害 1 → 2）：tick 与 hash 未变」 |
| 再 `Step` 一次 | `hp=97`（伤害 2）；`tick`/`hash` 从重载那刻起继续，不回退 |

按钮只做一件事：把镜像里的 `local DAMAGE = 1` 改成 `2` 后发
`reload{image}`——**世界原样保留，规则当场换掉**。机器版同口径（CI 的 wasm job 也跑）：

```bash
node scripts/h5-reload-check.mjs
# ok: hp [100,100] → [99,99] → reload（tick 1 / hash … 未变）→ [97,97]
```

## `?trace=1` 看什么

```bash
http://localhost:8080/hosts/h5/?trace=1
```

页面底部出现 Trace 面板，并把每帧的 `delta.changed` 同时打到 console：条目形如
`[step] tick=3 changed=10` 后跟逐实体 `{eid, comps:[{name, val}]}`。用它核对
「`delta` 只含被写的组件」——例如单条 `move` 命令只写 1 个实体的 `pos/moved`，
而 `step` 一 tick 会写全部 10 个实体的 `pos/moved`，不含 `hp/team`。

## 文件

| 文件 | 职责 |
| --- | --- |
| `index.html` | 画布 + 状态栏 + 按钮，仅此而已 |
| `main.js` | 协议循环：握手 → 视图状态 → 点击/按键 → `command` / `step` / `snapshot` / `open` |
| `render.js` | 纯像素：格子底色与单位方块、组件表；不读规则、不做判断 |
| `pack.image.js` | **生成物**：`export const IMAGE = {...}`，由下面这条命令产出，勿手改 |
| `snapshot.js` | 快照二进制 → 实体/列值；纯函数、无 DOM（`scripts/h5-decode-check.mjs` 复用它） |
| `snapshot-fields.js` | **生成物**：快照布局表（偏移/宽度/列型），从内核常量生成，勿手改 |

```bash
cargo run -q --example image -p ygg-host -- packs/example --out hosts/h5/pack.image.js
cargo run -q --example image -p ygg-host -- packs/example --check hosts/h5/pack.image.js   # 校验
```

`hosts/h5/*.js` 里出现的 `hp / attack / move / team` 只可能是三类：命令名（`"move"` / `"attack"`）、
协议字段名（组件 `hp/team`、`delta` 的列）、状态栏文案——没有第四类。

## 快照字段表（生成物）

`snapshot-fields.js` 由内核生成，页面与 `snapshot.js` 都从它取偏移与宽度：

```bash
cargo run -q --example snapshot_fields -p ygg-sim -- hosts/h5/snapshot-fields.js
cargo run -q --example snapshot_fields -p ygg-sim -- --check hosts/h5/snapshot-fields.js
node scripts/h5-decode-check.mjs   # 用真实快照验解码器（需先 build-wasm）
```

改快照布局 = 改 `crates/ygg-sim/src/{canonical,snapshot}.rs` 后重生成，CI 会对零 diff 做断言。
