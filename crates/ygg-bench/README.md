# ygg-bench

Yggdrasill 内核基准面：criterion 载体，**只测量内核、不实现内核**。所有 bench 跑真内核——
`ygg-sim` 的列式世界、`ygg-sandbox` 的 Lua 规则装载、`ygg-host` 的 `ygg/1` 会话——不在这里
复制任何逻辑。

为什么基准独立成 crate：`crates/ygg-sim/tests/determinism_scan.rs` 的 R4 守卫逐键断言
`ygg-sim` 的 dev-dependencies 键集只能是 `serde_json`（内核编译面不被测试工具污染）。
criterion 挂在 `ygg-sim` 的 dev-deps 或 `benches/` 会直接拆掉那条守卫，所以 criterion
只进本 crate 的 `[dev-dependencies]`（且 `default-features = false`：不拉 `plotters` /
`rayon`）。

## 怎么跑

```bash
cargo bench -p ygg-bench                              # 6 个 bench 全跑
cargo bench -p ygg-bench -- tick_10k_move            # 只跑名字含该串的
cargo bench -p ygg-bench -- --test                   # test 模式：每个 bench 只跑一次（冒烟）
```

`cargo test -p ygg-bench` / `cargo test --workspace` 也会以 test 模式各跑一次这些 bench
（criterion 的 `harness = false` 入口不加 `--bench` 即 test 模式）——这是冒烟，不是测量。

## 怎么比

```bash
cargo bench -p ygg-bench -- --save-baseline 2026-11-29   # 存一份基线（写到 target/criterion/）
cargo bench -p ygg-bench -- --baseline 2026-11-29        # 与基线逐项对比（输出 change / p 值）
```

基线是 `target/` 下的本地数据（不进版本库）：换机器、换 profile 都应当重新存一份，
不要跨机器拿旧基线判「退化」。

## 为什么不在 CI

共享 runner 的调度抖动与 CPU 频率漂移会让微秒级阈值变成噪声，红绿取决于邻居在跑什么。
CI 只需守住**粗粒度悬崖**，那两条已经在别处：

- `crates/ygg-sim/tests/perf_tick.rs`：10⁴ 实体 / 200 tick 的中位 **16.6 ms** 契约线
  （以及 10 万实体的 snapshot **100 ms** 线）；
- `crates/ygg-sim/tests/perf_query.rs` / `query_batch.rs`：查询面与批量帧的上界。

这里的数字用于**同一台机器上的前后对比**：改内核前后各跑一次，看 change 百分比与
置信区间，而不是看某个绝对值是否越线。

## 基线（起点，不是门槛）

机器：Apple M4 Pro / macOS 27.2.1　日期：2026-11-29　命令：

```bash
cargo bench -p ygg-bench -- --save-baseline 2026-11-29
```

| bench | 测什么 | time（中位） |
| --- | --- | --- |
| `tick_empty` | 空世界 `step(1)` 的固定开销（一次快照编码 + 一次 FNV 摘要） | 139.67 ns |
| `tick_10k_move` | 1 万实体、每 tick 写 1 万个值：列式热路径 + F64Bits 列 pack∘unpack | 617.82 µs |
| `snapshot_capture_10k` | `Sim::snapshot()` 规范编码器（1 万实体、3 组件、2 archetype） | 286.19 µs |
| `snapshot_restore_10k` | `Sim::restore()`：解码 + 重绑 + 校验 | 995.80 µs |
| `sandbox_step_rules` | 真 Lua 规则：装载 `packs/example` 后 `Loaded::step(1, 1)` | 21.102 µs |
| `host_step_json_1tick` | `Session::handle_json` 完整信封 `{"type":"step","ticks":1,"dt":1}` | 22.688 µs |

这六行是「下次对比的起点」，**不是门槛**：绝对值随机器/编译器版本漂移，只有同机前后
对比才有意义。口径固定为 `sample_size(20)`、`warm_up_time(1s)`、`measurement_time(5s)`
（`tick_empty` 与 `host_step_json_1tick` 为 3s），见各 `benches/*.rs` 的 `criterion_group!`。
