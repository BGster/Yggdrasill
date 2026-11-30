# fuzz —— 常驻 fuzz 目标（libFuzzer）

**这不是 `cargo test` 的一部分，也不要让它成为一部分。** 本目录是**独立 workspace**
（自带 `[workspace]`，根 `Cargo.toml` 用 `exclude = ["fuzz"]` 与之对齐），理由只有一条：
libFuzzer 目标必须由 `cargo +nightly fuzz` 以 `-Zsanitizer` 编出来，而交付机的默认工具链
往往没有 nightly。把它写成根 workspace 的成员，就等于让 `cargo test --workspace` 在一台
没装 nightly 的机器上永久失败——用「CI 绿不绿」去赌「这台机器装没装 rustup 组件」。

属性测试是常驻门禁（`cargo test` 每次都跑），fuzz 是**人工/夜间深度**的那一层：

| 层 | 位置 | 触发 | 输入规模 | 断言 |
| --- | --- | --- | --- | --- |
| 属性测试 | `crates/ygg-host/tests/proptest_proto.rs`<br>`crates/ygg-sandbox/tests/proptest_image.rs` | 每次 `cargo test` | 256 例/条 | 结构性不变量 |
| fuzz | `fuzz/fuzz_targets/*.rs` | 人工 `cargo fuzz run` | 千万级执行 | 同一条不变量 + 崩溃复现 |

两层的断言是同一批：**不受信字节不许 panic，被拒的写入不许留下痕迹**。

属性测试失败时，proptest 会在测试文件旁写一份 `测试名.proptest-regressions`（记下能复现该
失败的最小种子）。那份文件**要入库**：它是一条回归清单，而不是临时垃圾。

## 工具链

libFuzzer 需要 nightly。这台机器上 `nightly` 频道名不存在（只有具体日期版），
`cargo +nightly` 会去同步频道元数据然后挂住——用完整的日期名：

```bash
rustup toolchain list                      # nightly-2026-10-27-aarch64-apple-darwin
cargo +nightly-2026-10-27 fuzz --version
```

首次还需 `cargo install cargo-fuzz --locked`（一次性，约数分钟）。

本目录在 `cargo fmt --all` 的视野**之外**（它只走 workspace 成员），所以改完这里要单独跑
（在仓库根，不是 `fuzz/` 里）：

```bash
rustfmt --edition 2021 fuzz/src/lib.rs fuzz/fuzz_targets/*.rs
```

## 跑

```bash
cd fuzz

# 冒烟：2 万次执行，够跑穿解码器的每条分支
cargo +nightly-2026-10-27 fuzz run snapshot_decode -- -runs=20000

# 长跑：不限次数，Ctrl-C 停
cargo +nightly-2026-10-27 fuzz run sim_restore

# 并行（每个 worker 一份独立状态；libFuzzer 按 pid 分种子）
cargo +nightly-2026-10-27 fuzz run proto_decode -- -jobs=4 -workers=4
```

跑完的语料与崩溃用例落在 `fuzz/corpus/` 与 `fuzz/artifacts/`（按目标名分子目录，都已在
`fuzz/.gitignore` 里）。`artifacts/` 下每个文件都是**一次可复现的 panic**：

```bash
cargo +nightly-2026-10-27 fuzz run snapshot_decode fuzz/artifacts/snapshot_decode/crash-<hash>
```

## 种子

`corpus/` 默认是空的，这是有意的：`sim_restore` / `image_load` 在目标内部用
`fuzz::flip_plan` + `repair_digest` 自己把输入翻成「语法合法、语义变了」的形状，
不需要一份入库的二进制种子（种子入库就会被当成测试资产管理，而它只是起点）。

若手头恰有一份合法的快照帧想当起点，直接丢进语料目录即可，不往仓里加任何文件：

```bash
mkdir -p corpus/sim_restore
cp <某个合法快照帧> corpus/sim_restore/seed
cargo +nightly-2026-10-27 fuzz run sim_restore
```

## 五个目标

| 目标 | 入口 | 崩了意味着 |
| --- | --- | --- |
| `snapshot_decode` | `ygg_sim::snapshot::decode` | 快照字节能打死宿主；快照来自磁盘与网络，这条最致命 |
| `sim_restore` | `Sim::restore` | 被拒的 restore 改了世界——此后每个 hash 都漂移 |
| `image_load` | `ygg_host::image::load` / `to_image` | 包镜像装载 panic，或写回不幂等 |
| `proto_decode` | `ygg_host::proto::decode` / `encode` | `ygg/1` 信封解不开、或 `decode → encode → decode` 漂移 |
| `session_handle_json` | `Session::handle_json` | 客户端一发坏 JSON 就能杀掉会话，或坏输入不回 `error` 帧 |

`sim_restore` 的 `assert_eq!(sim.snapshot(), before, ...)` 是整个目录里最值钱的一行：它守的是
「读失败 ≠ 世界变了」。`Sim::restore` 必须把 `snapshot::rebind` 跑在**注册表副本**上——`rebind`
会往传入的注册表里登记快照独有组件，而 `encode` 从注册表全量写组件表；一旦写的是活注册表，
一次被拒的 restore 就会让组件表变长，之后每个 hash 都对不上。

## 与属性测试的关系

属性测试里的 `restore_failure_is_inert` 有一个**确定性**的敌对用例（源世界在名称序上先给
目标补一个组件，再用同名异型把重绑打断）。那个用例是刻意的：单 bit 翻动永远先被尾 digest
拦在 `decode` 里，走不到 `rebind`，所以纯翻动的用例对「活注册表」这个 bug 是**绿**的。
fuzz 这边用 `repair_digest` 做同一件事——把 digest 修好，让变异真的落到语义层。
