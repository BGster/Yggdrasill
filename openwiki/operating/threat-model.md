# 威胁模型 — 外部字节能做什么、内核拦住什么

> **id** operating/threat-model · **操作** 读 · **触发** 接入别人的规则集 / 评审内核边界 / 改宿主、镜像、快照或日志前
> **读不到代价** silent-drift（把「已挡住」当成「没人写过测试」或反过来，安全面会被悄悄放宽）

本文只谈**内核侧**攻击面。宿主自己的 XSS、CSRF、鉴权、限流不在此列——内核把世界与规则
当不可信输入，把宿主代码当可信但会犯错。

## 1. 信任边界

| 输入 | 信任 | 理由 |
| --- | --- | --- |
| `pack.json` + `src/*.lua` | **不可信** | 第三方规则集；沙箱 + 预算 + 能力表兜底 |
| 镜像 JSON（`image::load`） | **不可信** | 可能是别人给的 `.js`/`.json`，字段可能缺、可能超长 |
| 快照字节（`open` / `restore`） | **不可信** | 存档会被手改、被截断 |
| 事件日志（`replay`） | **不可信** | 同上；判据是逐帧哈希，不是「没报错」 |
| 宿主代码（`hosts/*`） | **可信但会犯错** | 传错 `ticks`、忘记 seal、错指纹握手都当调用方 bug |

## 2. 六类攻击面

### 2.1 规则不终止（预算）

- **威胁**：`while true do end` 卡死宿主进程。
- **机制**：每个宿主入口装指令计数 hook（`crates/ygg-sandbox/src/sandbox.rs` 的
  `install_budget_hook`），默认 2,000,000 条/入口，**按入口重置**——长跑世界不会因为
  跑得久而被误杀；`pcall`/`xpcall` 被换成内核 shim，预算耗尽无法被规则吞掉。
- **证明**：`crates/ygg-sandbox/tests/budget.rs` 七例（`runaway_loop_is_cut_by_the_budget`、
  `pcall_cannot_swallow_the_budget`、`budget_resets_per_tick_so_long_runs_do_not_drift`）；
  `crates/ygg-host/tests/error_matrix.rs` 的 `E_BUDGET` 触发用例。

### 2.2 世界撑爆内存（配额）

- **威胁**：包疯狂 `spawn` 或把字符串写到几 GB，宿主 OOM。
- **机制**：`crates/ygg-sim/src/limits.rs` 的硬顶（262,144 实体 / 128 MiB 载荷），结构增长
  在**落笔前**判（`store.rs` 的 `check_growth`），值写入在 tick 结算复核；`restore` 按**当前**
  世界上限拒，越界快照不替换世界。
- **证明**：`crates/ygg-sim/tests/quota.rs` 六例（分配前判实体、整批拒字符串、让位可再生成、
  越界快照不改世界）。

### 2.3 镜像被伪造或撑爆（镜像）

- **威胁**：换一份镜像冒充同一个包，或塞入超长 `modSource` 让装载变慢/吃内存。
- **机制**：`hello` 必须报 `pack_hash`（manifest 的 sha256），不符即 `E_PACK` 且会话留在
  `Fresh`；镜像装载失败先校验后改，坏镜像不产生半个世界（`crates/ygg-host/src/image.rs`）。
- **证明**：`crates/ygg-host/tests/session.rs` 的 `wrong_pack_hash_is_rejected_and_state_stays_fresh`；
  `crates/ygg-sandbox/tests/proptest_image.rs`（任意镜像字节不 panic、不越界读）；
  `crates/ygg-host/tests/reload.rs`（坏镜像/宽注册表被拒后旧包继续跑）。

### 2.4 快照被改或截断（快照）

- **威胁**：手改存档让世界进入非法状态，或伪造计数让解码器预分配爆内存。
- **机制**：帧头 magic/版本 + 尾 `fnv1a64` 摘要；所有计数先与剩余字节比（`bounded_count`）；
  `restore` 在**克隆的**注册表上重绑，被拒的恢复不改动现有世界与后续哈希。
- **证明**：`crates/ygg-sim/tests/snapshot_guards.rs` 四例（`absurd_component_count_is_rejected_before_allocation`、
  `truncated_frame_is_rejected_without_panic`、`rejected_restore_leaves_the_snapshot_unchanged`）；
  `crates/ygg-host/tests/replay_tamper.rs` 四例（改值/改哈希定位到帧、截断是合法前缀）。

### 2.5 包越权用面（capabilities）

- **威胁**：声明「只用 world」的包偷偷读写宿主 KV，或反过来用声明的能力表探路。
- **机制**：`capabilities` 按表装面（本版 `world` / `kv`），未声明就**不装**那张表；
  镜像缺省全开、显式 `[]` 全关；未知名字只进诊断不拒（`crates/ygg-sandbox/src/capability.rs`、
  `host_api/world/install.rs` 的 `with_kv` 闸）。
- **证明**：`crates/ygg-host/tests/capabilities.rs` 六例（`world_only_leaves_kv_absent`、
  `kv_using_pack_loads_then_fails_at_the_call_site`、`empty_capabilities_installs_nothing`）。

### 2.6 事件面被误读或伪造（事件面）

- **威胁**：宿主把 `delta` 当成完整世界快照，或被拒绝的命令留下「看起来写了」的回执。
- **机制**：`delta.changed` 只报**值写入**的格子（结构变更靠重新取快照）；被拒的命令/步骤
  零写入——tick、hash、快照都不动；错误码分段（`E_*` 协议 / `E_STEP_*` 规则 / `YGG-SIM-*` 内核），
  文案只带错误码首段与规则自己的话，不暴露宿主路径。
- **证明**：`crates/ygg-host/tests/command.rs` 的 `refused_command_changes_neither_tick_hash_nor_snapshot`；
  `crates/ygg-host/tests/session.rs` 的 `submit_with_one_bad_op_writes_nothing`；
  `crates/ygg-host/tests/error_matrix.rs` 的码表集合相等（删一行即红）。

## 3. 已知不设防（写在这里，而不是留给读者猜）

- **宿主进程本身**：内核只保证规则与外部字节不越界；宿主代码有 `fs`/网络时，它能做任何事。
  这条靠宿主选型与能力表约束，不靠内核。
- **wasm/C 绑定**：只搬字节，不做额外校验；调用方传错 JSON 得到 `E_PROTOCOL`，不是 panic。
- **模糊测试**：`fuzz/` 只在本地 nightly 手动跑，未进 CI（成本原因，见 `openwiki/operating/dev-workflow.md`）。
- **侧信道**：不防计时/内存占用差异；内核的确定性是「同输入同输出」，不是「同时间」。

## 4. 维护责任

- **触发**：加错误码、改镜像/快照格式、改能力表、新增宿主绑定、放宽任何一条预算或配额。
- **检查**：`cargo test --workspace`；`cargo run -q -p ygg-lint -- --pack packs/example`；
  本页每条「证明」列的用例名必须能在仓内 `grep` 到——挪了测试就同提交改这一行。
