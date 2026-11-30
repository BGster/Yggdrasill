//! 内核数据面基准（4 个）：空世界 tick 固定开销、1 万实体列式热路径、
//! 1 万实体快照捕获与恢复。
//!
//! 全部跑真内核（`ygg-sim`），不复制任何内核逻辑；夹具（1 万实体世界）在本文件里
//! 就地构造，不往内核里加 `#[cfg(test)]` 辅助函数。
//!
//! # 每个 bench 守哪条不变量
//!
//! - [`tick_empty`]：`step` 的固定开销只应来自「一次快照编码 + 一次 FNV 摘要」。
//!   它若随世界内容无关的东西（系统表、KV、日志）增长，说明 tick 边界被塞了额外工作。
//! - [`tick_10k_move`]：每 tick 一次全量列写必须落在列式热路径上（`query_mut` 行迭代），
//!   F64Bits 列的写入口只做 pack∘unpack 归一，不得退回整列重排。
//! - [`snapshot_capture_10k`]：`state_hash == fnv1a64(snapshot_bytes)` 这条等式意味着
//!   每个 tick 都在付编码器的成本；捕获吞吐就是这条等式的成本面。
//! - [`snapshot_restore_10k`]：恢复 = 解码 + 重绑 + 校验，必须保持与捕获同一个数量级；
//!   它一旦显著慢于捕获，说明「先校验后改」里混进了二次拷贝或逐实体分配。
//!
//! 「快」不是判据：这些数字是下次对比的起点（见 `README.md` 的基线表），
//! 粗粒度悬崖由 `crates/ygg-sim/tests/perf_tick.rs` 的 16.6 ms 契约线守。

use std::hint::black_box;
use std::time::Duration;

use criterion::{criterion_group, criterion_main, Criterion};
use ygg_sim::canonical::FrameWriter;
use ygg_sim::component::ComponentDef;
use ygg_sim::fixed::ONE;
use ygg_sim::sim::Sim;
use ygg_sim::system::{Stage, SystemDecl};

/// 60 fps 的定点步长（与 `crates/ygg-sim/tests/perf_tick.rs` 同口径）。
const DT: i64 = ONE / 60;

/// 1 万实体的固定构成：7,500 行 Pos+Vel+Hp、2,500 行 Pos+Vel（两个 archetype）。
const ENTITIES: usize = 10_000;
const WIDE_ROWS: usize = 7_500;

/// 没有系统的空世界：`step` 只剩 tick 边界的固定成本。
fn empty_world() -> Sim {
    Sim::new(20_261_129)
}

/// 1 万实体 + 一个「每 tick 每行写一次」的系统。
///
/// 值列全部是 F64Bits：`set_u64` 的写入口会走 pack∘unpack 归一（位串列的规范
/// 化回退），同时 `query_mut` 仍是列式遍历——一个 bench 同时压住两条路径。
fn world_10k() -> Sim {
    let mut sim = Sim::new(20_261_129);
    let pos = sim.register("Pos", ComponentDef::f64_bits()).unwrap();
    let vel = sim.register("Vel", ComponentDef::f64_bits()).unwrap();
    sim.register("Hp", ComponentDef::f64_bits()).unwrap();

    // pos ← pack(unpack(vel))：读列 1、写列 0，n=10⁴ 次写/每 tick。
    sim.add_system(
        SystemDecl::new("move").reads(&[pos, vel]).writes(&[pos]),
        Stage::Rules,
        move |ctx| {
            ctx.query_mut(&[pos, vel], |row| {
                let Some(raw) = row.u64v(1) else {
                    return Ok(());
                };
                row.set_u64(0, ygg_sim::bits::pack(ygg_sim::bits::unpack(raw)))
            })?;
            Ok(())
        },
    )
    .unwrap();

    // 两桶：宽桶带 Hp，窄桶不带——两段行迭代、两条列布局。
    let pos_bits = vec![0u64; ENTITIES];
    let vel_bits = vec![0x3FF0_0000_0000_0000u64; ENTITIES];
    let hp_bits = vec![0x4034_0000_0000_0000u64; WIDE_ROWS];
    sim.spawn_batch(&spawn_frame_bits(
        WIDE_ROWS,
        &["Pos", "Vel", "Hp"],
        &[
            pos_bits[..WIDE_ROWS].to_vec(),
            vel_bits[..WIDE_ROWS].to_vec(),
            hp_bits,
        ],
    ))
    .unwrap();
    sim.spawn_batch(&spawn_frame_bits(
        ENTITIES - WIDE_ROWS,
        &["Pos", "Vel"],
        &[
            pos_bits[WIDE_ROWS..].to_vec(),
            vel_bits[WIDE_ROWS..].to_vec(),
        ],
    ))
    .unwrap();
    sim
}

/// F64Bits 列的 `spawn_batch` 帧（与 `spawn_frame` 同构，载荷是位串 u64 LE）。
fn spawn_frame_bits(rows: usize, names: &[&str], columns: &[Vec<u64>]) -> Vec<u8> {
    let mut writer = FrameWriter::new();
    writer.u32(rows as u32);
    writer.u16(names.len() as u16);
    for name in names {
        writer.u16(name.len() as u16);
        writer.raw(name.as_bytes());
    }
    for column in columns {
        for value in column {
            writer.u64(*value);
        }
    }
    writer.finish()
}

/// 注册与 [`world_10k`] 相同的组件表，但不铺实体——`restore` 的重绑目标。
fn empty_shell() -> Sim {
    let mut sim = Sim::new(20_261_129);
    for name in ["Pos", "Vel", "Hp"] {
        sim.register(name, ComponentDef::f64_bits()).unwrap();
    }
    sim
}

/// 空世界 `step(1)` 的固定开销；守「tick 边界只做一次快照编码 + 一次 FNV 摘要」。
fn tick_empty(c: &mut Criterion) {
    let mut sim = empty_world();
    c.bench_function("tick_empty", |b| {
        b.iter(|| black_box(sim.step(black_box(DT)).unwrap()))
    });
}

/// 1 万实体、每 tick 写 1 万个值：列式热路径 + F64Bits 列 pack∘unpack 回退；
/// 守「每 tick 的全量列写留在 `query_mut` 行迭代上，不退回整列重排」。
fn tick_10k_move(c: &mut Criterion) {
    let mut sim = world_10k();
    c.bench_function("tick_10k_move", |b| {
        b.iter(|| black_box(sim.step(black_box(DT)).unwrap()))
    });
}

/// `Sim::snapshot()` 规范编码器：1 万实体、3 组件、2 archetype；
/// 守「`state_hash == fnv1a64(snapshot_bytes)` 这条等式是每个 tick 都在付的成本」。
fn snapshot_capture_10k(c: &mut Criterion) {
    let sim = world_10k();
    c.bench_function("snapshot_capture_10k", |b| {
        b.iter(|| black_box(sim.snapshot()))
    });
}

/// `Sim::restore()`：解码 + 重绑 + 校验，目标壳与来源同组件表；
/// 守「恢复与捕获同一数量级，不混入二次拷贝或逐实体分配」。
fn snapshot_restore_10k(c: &mut Criterion) {
    let bytes = world_10k().snapshot();
    let mut target = empty_shell();
    c.bench_function("snapshot_restore_10k", |b| {
        b.iter(|| target.restore(black_box(&bytes)).unwrap())
    });
}

criterion_group! {
    name = fast_sim;
    config = Criterion::default()
        .sample_size(20)
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(3));
    targets = tick_empty
}

criterion_group! {
    name = heavy_sim;
    config = Criterion::default()
        .sample_size(20)
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(5));
    targets = tick_10k_move, snapshot_capture_10k, snapshot_restore_10k
}

criterion_main!(fast_sim, heavy_sim);
