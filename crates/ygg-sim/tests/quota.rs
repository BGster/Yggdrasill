//! 用收紧后的小世界验上限（硬顶是 262144 实体 / 128 MiB，真造会吃掉几百 MB）。
//! `Limits::check` 只比较「实际 vs 上限」，两条上限走同一条路径。

use ygg_sim::{
    ArchetypeStore, Column, ComponentDef, Limits, Sim, ValueRef, MAX_COMPONENT_BYTES, MAX_ENTITIES,
};

fn store(entities: usize, bytes: usize) -> ArchetypeStore {
    ArchetypeStore::with_limits(Limits::new(entities, bytes))
}

/// 每行 `each` 字节的字符串列（`off` 表按行累加）。
fn strings(rows: usize, each: usize) -> Column {
    let mut off = Vec::with_capacity(rows + 1);
    let mut buf = Vec::with_capacity(rows * each);
    off.push(0u32);
    for i in 0..rows {
        buf.extend(std::iter::repeat_n(b'x', each));
        off.push(((i + 1) * each) as u32);
    }
    Column::Bytes { off, buf }
}

#[test]
fn the_hard_caps_are_a_ceiling_not_a_default() {
    assert_eq!(Limits::new(usize::MAX, usize::MAX), Limits::hard());
    assert_eq!(Limits::hard().entities, MAX_ENTITIES);
    assert_eq!(Limits::hard().bytes, MAX_COMPONENT_BYTES);
    let tightened = ArchetypeStore::with_limits(Limits::new(8, 64));
    assert_eq!(tightened.limits(), Limits::new(8, 64));
}

#[test]
fn the_entity_cap_is_judged_before_any_row_is_allocated() {
    let mut world = store(4, MAX_COMPONENT_BYTES);
    let hp = world.register("hp", ComponentDef::number()).expect("注册");
    world
        .spawn_columns(4, &[(hp, Column::I64(vec![1, 2, 3, 4]))], &[])
        .expect("4 个实体内");
    assert_eq!(world.entity_count(), 4);

    let err = world
        .spawn_columns(1, &[(hp, Column::I64(vec![5]))], &[])
        .expect_err("第 5 个实体必须被拒");
    let text = err.to_string();
    assert!(text.contains("实体数 5"), "{text}");
    assert!(text.contains("超出世界配额 4"), "{text}");
    // 被拒的这一批没有留下任何行。
    assert_eq!(world.entity_count(), 4);
    world.spawn_columns(0, &[], &[]).expect("空批次仍然合法");
}

#[test]
fn the_byte_cap_counts_string_payloads_and_rejects_the_whole_batch() {
    let mut world = store(MAX_ENTITIES, 1000);
    let name = world
        .register("name", ComponentDef::string())
        .expect("注册");
    // 2 行 × 500 字节 = 1012 字节载荷（含 `off` 表），加行 id 与索引必然越 1000。
    let err = world
        .spawn_columns(2, &[(name, strings(2, 500))], &[])
        .expect_err("越界的一批必须整批被拒");
    assert!(err.to_string().contains("超出配额 1000 字节"), "{err}");
    // 全拒：不是「写了一行再说」。
    assert_eq!(world.entity_count(), 0);
    assert_eq!(world.heap_bytes(), 0);
    assert!(world.value_of(1, name).is_err());
}

#[test]
fn inserting_components_is_judged_by_the_payload_it_adds() {
    let mut world = store(MAX_ENTITIES, 5000);
    let hp = world.register("hp", ComponentDef::number()).expect("注册");
    let name = world
        .register("name", ComponentDef::string())
        .expect("注册");
    let id = world
        .spawn_columns(1, &[(hp, Column::I64(vec![7]))], &[])
        .expect("生成一个实体")
        .remove(0);

    let err = world
        .insert_columns(&[id], &[(name, strings(1, 6000))], &[])
        .expect_err("一条 6000 字节的字符串必须被拒");
    assert!(err.to_string().contains("超出配额 5000 字节"), "{err}");
    // 拒了就是没插：实体还在原桶，新组件仍然缺席。
    assert_eq!(world.entity_count(), 1);
    assert!(world.value_of(id, name).is_err());
    assert!(matches!(world.value_of(id, hp), Ok(ValueRef::I64(7))));
}

#[test]
fn despawning_releases_room_for_the_next_spawn() {
    let mut world = store(2, MAX_COMPONENT_BYTES);
    let hp = world.register("hp", ComponentDef::number()).expect("注册");
    let ids = world
        .spawn_columns(2, &[(hp, Column::I64(vec![1, 2]))], &[])
        .expect("两个实体");
    assert!(world
        .spawn_columns(1, &[(hp, Column::I64(vec![3]))], &[])
        .is_err());

    world.despawn_ids(&ids[..1]).expect("删掉一个");
    world
        .spawn_columns(1, &[(hp, Column::I64(vec![3]))], &[])
        .expect("让出位置后可以再生成");
    assert_eq!(world.entity_count(), 2);
}

#[test]
fn a_snapshot_that_does_not_fit_is_refused_before_it_replaces_the_world() {
    let mut wide = Sim::new(0x5eed);
    let hp = wide.register("hp", ComponentDef::number()).expect("注册");
    wide.world_mut()
        .spawn_columns(3, &[(hp, Column::I64(vec![1, 2, 3]))], &[])
        .expect("三行");
    let bytes = wide.snapshot();

    let mut narrow = Sim::with_limits(0x5eed, Limits::new(2, MAX_COMPONENT_BYTES));
    let before = narrow.snapshot();
    let err = narrow.restore(&bytes).expect_err("装不下的快照必须被拒");
    assert!(err.to_string().contains("超出世界配额 2"), "{err}");
    assert_eq!(narrow.snapshot(), before, "被拒的快照不得改变世界");
}
