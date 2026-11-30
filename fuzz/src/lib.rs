//! 五个 fuzz 目标的共同部分。
//!
//! fuzz 目标在 libFuzzer 下是「用一次 panic 换一个 report」，所以这里的每个函数都必须
//! 对任意输入 O(1) 有界、不分配爆炸、不越界。

/// 输入上限：超过它的输入直接丢弃。
///
/// 不是为了省时间——是为了别让 libFuzzer 的变异器把「4 KiB 的合法帧」长成「40 MiB 的
/// 随机后缀」，那样每次执行都在 memcpy 上耗掉，覆盖率反而停滞。
pub const MAX_INPUT: usize = 256 * 1024;

/// 把输入切成 `(字节下标, bit 位)` 的翻动计划，最多 `MAX_FLIPS` 条。
///
/// 每个翻动 5 字节：4 字节小端下标 + 1 字节 bit 位。用一张**显式计划**而不是「整段
/// 当字节用」，是为了让翻动的落点由前 5 字节决定、后续字节照常被变异器搅动——否则
/// 一个合法的 4 KiB 快照里能翻的位置太多，变异器永远踩不中解析器的边界。
pub const MAX_FLIPS: usize = 64;

pub fn flip_plan(data: &[u8]) -> Vec<(usize, u8)> {
    data.as_chunks::<5>()
        .0
        .iter()
        .take(MAX_FLIPS)
        .map(|chunk| {
            let index = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as usize;
            (index, chunk[4] % 8)
        })
        .collect()
}

/// 在载荷区翻一个 bit。`index` 取模收敛，永远不越界。
pub fn flip(bytes: &mut [u8], index: usize, bit: u8) {
    if let Some(payload) = payload_len(bytes) {
        bytes[index % payload] ^= 1u8 << bit;
    }
}

/// 快照帧的载荷区长度（尾 8 字节是 digest）。帧太短时返回 `None`。
fn payload_len(bytes: &[u8]) -> Option<usize> {
    bytes.len().checked_sub(8).filter(|len| *len > 0)
}

/// 重算尾 digest，把「帧坏了」降级成「语义变了」。
///
/// 这是 fuzz 能摸到 `rebind` / `from_parts` 的唯一门路：不修 digest 时任何翻动都被
/// `FrameReader::finish` 拦在 `decode` 里，深层的重绑逻辑一行都跑不到。
pub fn repair_digest(bytes: &mut [u8]) {
    if let Some(at) = payload_len(bytes) {
        let digest = ygg_sim::hash::fnv1a64(&bytes[..at]);
        bytes[at..].copy_from_slice(&digest.to_le_bytes());
    }
}

/// 一份「有组件表、有实体」的世界，供语义翻动类目标当输入基底。
///
/// 名字故意取成 `hp` / `enemy`：源世界与目标世界的注册表要错开，重绑才会真的去登记
/// 快照里有、注册表里没有的组件——那正是「被拒的 restore 写活了注册表」的发生处。
pub fn world_snapshot() -> Vec<u8> {
    use ygg_sim::archetype::Column;
    use ygg_sim::component::{AttrType, ComponentDef};

    let mut sim = ygg_sim::Sim::new(0x5eed_5eed);
    let hp = sim
        .register(
            "hp",
            ComponentDef {
                ty: AttrType::Number { frac_bits: 32 },
            },
        )
        .expect("声明 hp");
    let enemy = sim
        .register("enemy", ComponentDef { ty: AttrType::Tag })
        .expect("声明 enemy");
    sim.world_mut()
        .spawn_columns(2, &[(hp, Column::I64(vec![7, 9]))], &[enemy])
        .expect("生成两个实体");
    sim.snapshot()
}
