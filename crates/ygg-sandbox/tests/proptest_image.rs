//! 世界面的常驻属性测试（proptest，随 `cargo test --workspace` 进 CI）。
//!
//! 为什么住在这里而不是 `ygg-sim`：`crates/ygg-sim/tests/determinism_scan.rs` 的 R4
//! 守卫逐键断言 `ygg-sim` 的 `[dev-dependencies]` 键集只能是 `serde_json`——把 proptest
//! 放进那个 crate 的 dev-deps 会直接拆掉守卫本身。本 crate 是能直接看见
//! `ygg_sim::…` 公开面、又能合法带 proptest 的最低层。
//!
//! 三条性质都对着**未受信字节**：快照与包镜像都来自磁盘 / 网络，解析它们的地方
//! 不允许 panic（一次 panic = 宿主进程被杀），也不允许「读失败却改了世界」
//! （一次半途写入 = 此后每一个 hash 都漂移）。

use std::collections::BTreeMap;

use proptest::prelude::*;
use serde_json::{json, Map, Value as Json};

use ygg_sim::archetype::Column;
use ygg_sim::component::{AttrType, ComponentDef};
use ygg_sim::hash::fnv1a64;
use ygg_sim::snapshot;
use ygg_sim::Sim;

/// CI 时间预算：本文件三条性质 × 256 例 ≈ 秒级。
fn config() -> ProptestConfig {
    ProptestConfig::with_cases(256)
}

/// 空转 Mod 的镜像：装载成功、不声明任何组件（与 `image.rs` 单元用例同一份字面量）。
fn valid_image() -> Vec<u8> {
    json!({ "modSource": "-- idle mod: no world declarations", "manifest": "" })
        .to_string()
        .into_bytes()
}

/// 有组件表、有实体的世界：快照解码的每条路径（组件表 / 资源表 / 随机流 /
/// archetype / 列载荷）都能被翻到。
fn populated() -> Sim {
    let mut sim = Sim::new(0x5eed_5eed);
    let hp = sim
        .register("hp", def(AttrType::Number { frac_bits: 32 }))
        .expect("声明 hp");
    let pos = sim
        .register("pos", def(AttrType::Number { frac_bits: 32 }))
        .expect("声明 pos");
    let label = sim
        .register("label", def(AttrType::Str))
        .expect("声明 label");
    let enemy = sim
        .register("enemy", def(AttrType::Tag))
        .expect("声明 enemy");
    sim.resources_mut().insert(7, 42);
    sim.world_mut()
        .spawn_columns(
            3,
            &[
                (hp, Column::I64(vec![10, 20, 30])),
                (pos, Column::I64(vec![1, 2, 3])),
                (
                    label,
                    // off 是**行边界**（n 行要 n+1 个偏移），不是逐行下标：
                    // 三个值 = 两行，这里给四个 = 三行（第三行是空串）。
                    Column::Bytes {
                        off: vec![0, 5, 10, 10],
                        buf: b"elitehero!".to_vec(),
                    },
                ),
            ],
            &[enemy],
        )
        .expect("生成三个实体");
    sim
}

fn def(ty: AttrType) -> ComponentDef {
    ComponentDef { ty }
}

/// 快照帧的尾 8 字节是 digest（`fnv1a64` 覆盖之前全部字节），载荷区止于此。
fn payload_len(bytes: &[u8]) -> usize {
    bytes.len() - 8
}

/// 在载荷区翻一个 bit（`index` 取模收敛）。
fn flip(bytes: &mut [u8], index: usize, bit: u8) {
    let at = index % payload_len(bytes);
    bytes[at] ^= 1u8 << (bit % 8);
}

/// 重算尾 digest，把「帧坏了」降级成「语义变了」。
///
/// 这一步是这条性质能咬住重绑路径的前提：不修 digest 时单个 bit 翻动**全部**被
/// `FrameReader::finish` 拦在 `decode` 里，根本走不到 `rebind`。
fn repair_digest(bytes: &mut [u8]) {
    let at = payload_len(bytes);
    let digest = fnv1a64(&bytes[..at]);
    bytes[at..].copy_from_slice(&digest.to_le_bytes());
}

// ---------------------------------------------------------------------------
// 性质 1：包镜像装载
// ---------------------------------------------------------------------------

/// 镜像 JSON 的键面（真实镜像的全部键 + 两个虚构键）。
fn image_key() -> impl Strategy<Value = String> {
    prop::sample::select(vec![
        "modSource".to_string(),
        "manifest".to_string(),
        "schemas".to_string(),
        "resources".to_string(),
        "modules".to_string(),
        "chunkPaths".to_string(),
        "unknown".to_string(),
    ])
}

fn image_leaf() -> impl Strategy<Value = Json> {
    prop_oneof![
        Just(Json::Null),
        any::<u64>().prop_map(|v| json!(v)),
        any::<bool>().prop_map(|v| json!(v)),
        any::<String>().prop_map(|v| json!(v)),
        prop::collection::vec(any::<String>(), 0..3).prop_map(|v| json!(v)),
    ]
}

/// 结构上像镜像的 JSON 文档（键随机、值随机）：比纯随机字节更容易钻进 `decode_image`
/// 的字段判定（未知键 / 类型不符 / 空 manifest 分支）。
fn image_doc() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::btree_map(image_key(), image_leaf(), 0..5).prop_map(|map: BTreeMap<_, _>| {
        let object: Map<String, Json> = map.into_iter().collect();
        serde_json::to_vec(&Json::Object(object)).expect("JSON 树总能序列化")
    })
}

proptest! {
    #![proptest_config(config())]

    /// 任意字节 / 任意结构文档 / 合法镜像的任意 bit 翻动 → `image::load` 只答 `Ok`/`Err`；
    /// `Ok` 时 `to_image → load → to_image` 逐字节相同（规范化幂等）。
    ///
    /// 为什么把翻动放在这条里：纯随机字节几乎永远卡在 JSON 语法，装载器的语义判定
    /// （缺 `modSource` / 未知键 / manifest 不是 UTF-8）一行都跑不到。以合法镜像为底
    /// 做 bit 翻动，才有机会落到「语法合法、语义坏」的那一层。
    #[test]
    fn image_load_never_panics(
        raw in prop::collection::vec(any::<u8>(), 0..4096),
        doc in image_doc(),
        flips in prop::collection::vec((any::<usize>(), any::<u8>()), 0..6),
    ) {
        let mut mutated = valid_image();
        for (index, bit) in &flips {
            // 镜像不是帧：整个字节串都算载荷（没有 digest 尾）。
            let at = index % mutated.len();
            mutated[at] ^= 1u8 << (bit % 8);
        }

        for input in [raw, doc, mutated, valid_image()] {
            match ygg_host::image::load(&input) {
                Err(err) => prop_assert!(!err.is_empty(), "拒绝必须带原因"),
                Ok(loaded) => {
                    let text = ygg_host::image::to_image(&loaded)
                        .expect("装载成功的镜像必须能写回镜像");
                    let reloaded = ygg_host::image::load(text.as_bytes())
                        .expect("自己写出来的镜像必须读得回来");
                    prop_assert_eq!(
                        ygg_host::image::to_image(&reloaded).expect("二次写回"),
                        text,
                        "镜像规范化必须幂等"
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 性质 2：快照解码
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(config())]

    /// 任意字节 / 合法快照的任意 bit 翻动 → `snapshot::decode` 只答 `Ok`/`Err`。
    ///
    /// `decode` 是 `pub`（`ygg_sim::snapshot::decode`），所以不需要绕 `Sim::restore`
    /// 去摸它——可见性一个字都没改。
    #[test]
    fn snapshot_decode_never_panics(
        raw in prop::collection::vec(any::<u8>(), 0..4096),
        cuts in prop::collection::vec(any::<usize>(), 0..4),
        flips in prop::collection::vec((any::<usize>(), any::<u8>()), 0..6),
    ) {
        let frame = populated().snapshot();

        let mut mutated = frame.clone();
        for (index, bit) in &flips {
            flip(&mut mutated, *index, *bit);
        }
        // 截断：帧头 / 组件表 / 载荷 / digest 各段都可能被切在中间。
        let mut truncated = Vec::new();
        for cut in &cuts {
            truncated.push(frame[..cut % (frame.len() + 1)].to_vec());
        }

        let mut inputs = vec![raw, mutated, frame.clone()];
        inputs.extend(truncated);

        for input in inputs {
            match snapshot::decode(&input) {
                Err(err) => prop_assert!(!err.to_string().is_empty(), "拒绝必须带原因"),
                Ok(state) => {
                    // 解码是纯函数：同一份字节两次必须给出同一个 tick。
                    let again = snapshot::decode(&input).expect("同一份字节必须稳定可解");
                    prop_assert_eq!(again.tick, state.tick);
                    prop_assert_eq!(snapshot::hash_of(&input), fnv1a64(&input[..payload_len(&input)]));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 性质 3：被拒的 restore 不得改动世界
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(config())]

    /// `Sim::restore` 失败时，世界必须与失败之前**逐字节**相同。
    ///
    /// 两步，理由不同：
    ///
    /// ① **语义敌对的快照**（确定性，每一例都跑）：源世界在名称序上先给目标补一个
    ///    组件，再用同名异型把重绑打断——正是「半途失败」的形状。`rebind` 把快照里
    ///    有、注册表里没有的组件逐个登记进**传入的**注册表；若那是活注册表，被拒的
    ///    一次 restore 就会多登记一个组件，而 `encode` 从注册表全量写组件表，此后
    ///    每一个 hash 都漂移。① 是这条性质能咬住那处 bug 的唯一成因：单 bit 翻动
    ///    永远先被尾 digest 拦在 `decode` 里，根本走不到 `rebind`（见 ② 的注释）。
    ///
    /// ② **合法快照的随机单 bit 翻动**：digest 不修时必被 `decode` 拒；修了 digest
    ///    之后才可能落到 rebind / `from_parts` 的语义判定上。两种都只在**失败**时
    ///    断言惰性——成功的 restore 当然会改变世界。
    #[test]
    fn restore_failure_is_inert(
        seed in any::<u64>(),
        suffix in "[a-z0-9]{0,6}",
        index in any::<usize>(),
        bit in any::<u8>(),
    ) {
        // ① 半途失败：`aa<suffix>` 先登记成功，`hp` 异型才失败。
        let fresh = format!("aa{suffix}");
        let mut source = Sim::new(seed);
        source
            .register(&fresh, def(AttrType::Number { frac_bits: 32 }))
            .expect("声明新组件");
        source
            .register("hp", def(AttrType::Bool))
            .expect("声明同名异型组件");
        let frame = source.snapshot();

        let mut target = Sim::new(seed ^ 0x5a5a);
        target
            .register("hp", def(AttrType::Number { frac_bits: 32 }))
            .expect("声明 hp");
        let before = target.snapshot();

        prop_assert!(
            target.restore(&frame).is_err(),
            "同名异型组件必须让重绑失败"
        );
        prop_assert_eq!(
            &target.snapshot(),
            &before,
            "被拒的 restore 改了世界：快照字节与失败前不同（注册表被写活了）"
        );

        // ② 单 bit 翻动：先按原样（digest 必然不符），再修 digest。
        let intact = populated().snapshot();
        let mut sim = populated();
        let before = sim.snapshot();
        prop_assert_eq!(&before, &intact, "同一份世界必须给同一份字节");

        let mut corrupted = intact.clone();
        flip(&mut corrupted, index, bit);
        prop_assert!(sim.restore(&corrupted).is_err(), "digest 不符必须被拒");
        prop_assert_eq!(
            &sim.snapshot(),
            &before,
            "被 digest 拒掉的 restore 改了世界"
        );

        repair_digest(&mut corrupted);
        if sim.restore(&corrupted).is_err() {
            prop_assert_eq!(
                &sim.snapshot(),
                &before,
                "被 rebind / from_parts 拒掉的 restore 改了世界"
            );
        }
    }
}
