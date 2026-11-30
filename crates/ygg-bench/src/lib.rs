//! Yggdrasill 内核基准 crate（**不是内核，只测量内核**）。
//!
//! 本 crate 没有库面：`src/lib.rs` 存在的唯一理由是让 `cargo test -p ygg-bench`
//! 有一个可跑目标，使 `--workspace` 的测试枚举形状保持一致。真正的测量都在
//! `benches/**`，每个 bench 跑的是**真内核**——`ygg-sim` 的列式世界、`ygg-sandbox`
//! 的 Lua 规则装载、`ygg-host` 的 `ygg/2` 会话状态机——不在这里复制任何逻辑。
//!
//! 为什么基准不放在被测 crate 自己身上：`crates/ygg-sim/tests/determinism_scan.rs`
//! 的 R4 守卫逐键断言 ygg-sim 的 dev-dependencies 键集只能是 `serde_json`（内核编译面
//! 不被测试工具污染）。criterion 挂在 ygg-sim 会直接拆掉那条守卫，所以基准独立成 crate，
//! criterion 只进本 crate 的 dev-deps。
//!
//! 跑法：`cargo bench -p ygg-bench`。基线数字与对比方法见 `README.md`。
