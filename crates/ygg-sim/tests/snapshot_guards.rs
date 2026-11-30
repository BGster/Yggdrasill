//! 快照的**拒绝路径**与类型归一化：伪造计数不许变成 OOM，失败的重绑不许污染之后的 hash。
//!
//! 三条不变量都只在坏输入或打圈时显形，正常路径（`snapshot_roundtrip.rs`）看不见：
//! - 计数闸：`comp_n`/`arch_n`/`row_n` 直接喂 `Vec::with_capacity`，`u32::MAX` 会让进程被
//!   allocator abort——那是崩溃，不是「这帧快照坏了」。
//! - 重绑隔离：`rebind` 把快照里有、注册表里没有的组件逐个登记进传入的注册表；若写的是
//!   活注册表，中途失败会留下多注册的组件，而 `encode` 从注册表全量写组件表，
//!   一次被拒的 `restore` 就会改变此后的每一个 hash。
//! - `frac_bits = 0` 是「未声明」，线上按 32 传；不在注册口归一化，`Number{0}` 的世界
//!   存一次档再读回来就会变成 `Number{32}`，重绑自比自反而不等。

use ygg_sim::component::{AttrType, ComponentDef};
use ygg_sim::{snapshot, Sim};

/// 组件表计数在帧头 12（magic 8 + fmt 2 + flags 2）后接 tick 8 + next 8，即偏移 28。
const COMP_N_AT: usize = 28;

fn def(ty: AttrType) -> ComponentDef {
    ComponentDef { ty }
}

fn number(frac_bits: u8) -> AttrType {
    AttrType::Number { frac_bits }
}

#[test]
fn absurd_component_count_is_rejected_before_allocation() {
    let sim = Sim::new(0x5eed);
    let mut bytes = sim.snapshot();
    bytes[COMP_N_AT..COMP_N_AT + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let err = snapshot::decode(&bytes).expect_err("u32::MAX 个组件必须被计数闸拒绝");
    assert!(
        err.to_string().contains("计数"),
        "期望计数闸的报错，得到：{err}"
    );
}

#[test]
fn truncated_frame_is_rejected_without_panic() {
    let sim = Sim::new(7);
    let bytes = sim.snapshot();
    for cut in [12, 20, 28, bytes.len() - 1] {
        let err = snapshot::decode(&bytes[..cut]).expect_err("截断帧必须被拒");
        assert!(!err.to_string().is_empty(), "拒绝必须带原因（cut={cut}）");
    }
}

#[test]
fn rejected_restore_leaves_the_snapshot_unchanged() {
    // 源世界：aaa / bbb / ccc。目标世界：aaa 同型、ccc **异型**。
    // 重绑按名称序走 aaa → bbb → ccc：bbb 先登记成功，ccc 才失败——正是「半途失败」。
    let mut source = Sim::new(11);
    source.register("aaa", def(number(32))).expect("aaa");
    source.register("bbb", def(AttrType::Bool)).expect("bbb");
    source.register("ccc", def(AttrType::Bool)).expect("ccc");
    let frame = source.snapshot();

    let mut target = Sim::new(12);
    target.register("aaa", def(number(32))).expect("aaa");
    target.register("ccc", def(number(32))).expect("ccc");
    let before = target.snapshot();

    let err = target.restore(&frame).expect_err("异型组件必须让重绑失败");
    assert!(!err.to_string().is_empty(), "拒绝必须带原因");
    assert_eq!(
        target.snapshot(),
        before,
        "被拒的 restore 不得改动注册表/世界（否则 hash 会在此后每一 tick 漂移）"
    );
    assert_eq!(target.world().registry().len(), 2, "bbb 不得被留进活注册表");
}

#[test]
fn undeclared_frac_bits_roundtrips_as_32() {
    // `Number{0}` 是「未声明」，线上按 32 传；必须能被自己的快照读回来。
    let mut source = Sim::new(13);
    source.register("aaa", def(number(0))).expect("aaa");
    let frame = source.snapshot();

    let mut target = Sim::new(14);
    target.register("aaa", def(number(0))).expect("aaa");
    target.restore(&frame).expect("同一声明必须读得回来");
    assert_eq!(target.snapshot(), frame, "打圈后字节必须相同");
}
