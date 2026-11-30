//! 目标：`Sim::restore` 对任意字节只答 `Ok`/`Err`，且**被拒的一律不留下痕迹**。
//!
//! 两条输入路径：
//!
//! 1. **原样**喂 `data`。绝大多数落在 `decode` 的 digest 校验上。
//! 2. **语义翻动**：以一份真实快照为底，按 `fuzz::flip_plan` 翻几个 bit，再重算尾
//!    digest。修了 digest 之后帧才「语法合法、语义变了」，才走得到 `rebind` 与
//!    `from_parts` 的类型判定——那是单靠原样喂字节永远到不了的深度。
//!
//! 目标世界的注册表故意只有 `hp`，而快照里有 `hp` + `enemy`：`rebind` 必须把 `enemy`
//! 登记进**传入的**注册表，若那寄存器是活的那一份，一次被拒的 restore 就会多登记一个
//! 组件，此后每个 hash 都漂移。断言就架在这里。

#![no_main]

use libfuzzer_sys::fuzz_target;
use ygg_sim::component::{AttrType, ComponentDef};
use ygg_sim::Sim;

/// 目标世界：注册表比快照小，重绑才需要「补登记」。
fn target_world() -> Sim {
    let mut sim = Sim::new(0x1234_5678);
    sim.register(
        "hp",
        ComponentDef {
            ty: AttrType::Number { frac_bits: 32 },
        },
    )
    .expect("声明 hp");
    sim
}

fuzz_target!(|data: &[u8]| {
    if data.len() > fuzz::MAX_INPUT {
        return;
    }

    // 路径 1：原样。
    {
        let mut sim = target_world();
        let before = sim.snapshot();
        if sim.restore(data).is_err() {
            assert_eq!(sim.snapshot(), before, "被拒的 restore 改了世界");
        }
    }

    // 路径 2：语义翻动（digest 重算）。
    let mut mutated = fuzz::world_snapshot();
    for (index, bit) in fuzz::flip_plan(data) {
        fuzz::flip(&mut mutated, index, bit);
    }
    fuzz::repair_digest(&mut mutated);

    let mut sim = target_world();
    let before = sim.snapshot();
    if sim.restore(&mutated).is_err() {
        assert_eq!(
            sim.snapshot(),
            before,
            "被 rebind / from_parts 拒掉的 restore 改了世界"
        );
    }
});
