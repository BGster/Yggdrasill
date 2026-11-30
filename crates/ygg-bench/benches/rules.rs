//! 规则面基准（2 个）：真 Lua 规则推进、`ygg/2` 信封往返。
//!
//! 全部走真内核：`packs/example` 是参考包（棋盘 / 回合 / AI / 战斗），装载面是
//! `ygg-sandbox::modload::Loaded`；会话面是 `ygg-host::Session`。这两个 bench 守的
//! 是「宿主每次推进要付多少解释器与协议成本」，不是「内核 tick 有多快」。
//!
//! # 每个 bench 守哪条不变量
//!
//! - [`sandbox_step_rules`]：Lua 预算 hook 的节奏是每 1000 指令一次——规则的每 tick
//!   成本必须主要花在规则本身，而不是 hook 往返；它一旦上跳一个数量级，先查预算
//!   计数的粒度，再查规则代码。
//! - [`host_step_json_1tick`]：`ygg/2` 的信封是文本进、文本出——协议编解码 + 会话
//!   状态机是每个宿主帧的固定税。它与 [`sandbox_step_rules`] 的差值就是这层税。

use std::hint::black_box;
use std::path::PathBuf;
use std::time::Duration;

use criterion::{criterion_group, criterion_main, Criterion};
use ygg_host::{Session, CODEC, PROTOCOL};
use ygg_sandbox::modload::Loaded;

/// 参考包目录：用 `CARGO_MANIFEST_DIR` 定位，不依赖 bench 进程的 CWD。
fn example_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/example")
}

/// 一条已握手的会话（握手开销不计入 `step` 的测量）。
fn ready_session() -> Session {
    let loaded = Loaded::from_dir(&example_dir()).expect("装载 packs/example");
    let pack_hash = loaded.manifest_hash().to_owned();
    let mut session = Session::new(loaded);
    let hello = format!(
        r#"{{"type":"hello","protocol":"{PROTOCOL}","codec":"{CODEC}","pack_id":"example","pack_hash":"{pack_hash}"}}"#
    );
    let reply = session.handle_json(&hello);
    assert!(
        reply.contains(r#""type":"ready""#),
        "握手应得 ready 帧，得到 {reply}"
    );
    session
}

/// 真 Lua 规则：装载 `packs/example` 后逐 tick 推进 `Loaded::step(1, 1)`；
/// 守「预算 hook（每 1000 指令）不成为每 tick 的主成本」。
fn sandbox_step_rules(c: &mut Criterion) {
    let mut loaded = Loaded::from_dir(&example_dir()).expect("装载 packs/example");
    c.bench_function("sandbox_step_rules", |b| {
        b.iter(|| black_box(loaded.step(1, 1).unwrap()))
    });
}

/// `Session::handle_json` 完整信封：`{"type":"step","ticks":1,"dt":1}`；
/// 守「协议编解码 + 会话状态机是每个宿主帧的固定税，与规则成本可分离」。
fn host_step_json_1tick(c: &mut Criterion) {
    let mut session = ready_session();
    const STEP: &str = r#"{"type":"step","ticks":1,"dt":1}"#;
    c.bench_function("host_step_json_1tick", |b| {
        b.iter(|| black_box(session.handle_json(black_box(STEP))))
    });
}

criterion_group! {
    name = rules;
    config = Criterion::default()
        .sample_size(20)
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(5));
    targets = sandbox_step_rules
}

criterion_group! {
    name = envelope;
    config = Criterion::default()
        .sample_size(20)
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(3));
    targets = host_step_json_1tick
}

criterion_main!(rules, envelope);
