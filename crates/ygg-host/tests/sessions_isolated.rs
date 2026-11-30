//! 多会话隔离：同一个镜像开两个世界，谁也不许看别人的状态。
//!
//! 内核是进程内库，一个宿主进程里同时开多个会话是常态（多个存档、多个对局、
//! 一个跑规则一个跑回放）。这里钉住三条：**轨迹不串**、**预算不串**、**关闭不串**。

use std::collections::BTreeMap;

use ygg_host::{image, ErrorCode, Message, Session, CODEC, PROTOCOL};
use ygg_sandbox::modload::{Loaded, ModBundle};

/// 每 tick 掉 1 点血的确定世界：两条不同种子的轨迹必然分叉。
const PACK: &str = r#"
world.component{ name = "hp", kind = "i64" }
world.system{
  name = "damage",
  stage = "rules",
  reads = { "hp" },
  writes = { "hp" },
  run = function(dt, ctx)
    ctx.each_mut({ "hp" }, function(id, hp) return hp - 1 end)
  end,
}
world.spawn{ hp = 100 }
world.spawn{ hp = 100 }
world.seal()
"#;

/// 不终止的规则体：用来在**一个**会话里制造 `E_BUDGET`。
const PACK_SPIN: &str = r#"
world.component{ name = "hp", kind = "i64" }
world.system{
  name = "spin",
  stage = "rules",
  run = function() while true do end end,
}
world.seal()
"#;

fn image_of(pack: &str) -> String {
    let loaded = Loaded::from_bundle(&ModBundle::in_memory(pack)).expect("内存包应装载成功");
    image::to_image(&loaded).expect("镜像应生成成功")
}

fn open(pack: &str, seed: u64) -> Session {
    let mut session = Session::from_image(image_of(pack).as_bytes()).expect("镜像应能装载");
    let reply = session.handle(handshake(session.loaded().manifest_hash(), seed));
    assert!(
        matches!(reply, Message::Ready { .. }),
        "握手应回 ready，收到 {reply:?}"
    );
    session
}

fn handshake(pack_hash: &str, seed: u64) -> Message {
    Message::Hello {
        protocol: PROTOCOL.to_owned(),
        codec: CODEC.to_owned(),
        pack_id: "ygg:test".to_owned(),
        pack_hash: pack_hash.to_owned(),
        seed: Some(seed),
    }
}

fn step_once(session: &mut Session) {
    let replies = session.handle_all(Message::Step { ticks: 1, dt: 1 });
    assert!(
        matches!(replies.last(), Some(Message::Delta { .. })),
        "一步应终于 delta，收到 {replies:?}"
    );
}

fn hash_of(session: &Session) -> u64 {
    session.loaded().hash().expect("tick 0 之后的哈希应可算")
}

fn run_solo(pack: &str, seed: u64, steps: usize) -> u64 {
    let mut session = open(pack, seed);
    for _ in 0..steps {
        step_once(&mut session);
    }
    hash_of(&session)
}

#[test]
fn two_sessions_keep_their_own_trajectories() {
    let pack = PACK;
    let alone_a = run_solo(pack, 7, 100);
    let alone_b = run_solo(pack, 11, 100);
    assert_ne!(alone_a, alone_b, "不同种子必须走出不同轨迹");

    let mut a = open(pack, 7);
    let mut b = open(pack, 11);
    for _ in 0..100 {
        step_once(&mut a);
        step_once(&mut b);
    }
    assert_eq!(hash_of(&a), alone_a, "会话 a 的轨迹被 b 影响");
    assert_eq!(hash_of(&b), alone_b, "会话 b 的轨迹被 a 影响");
}

#[test]
fn a_budget_blow_up_stays_inside_its_own_session() {
    let mut stuck = open(PACK_SPIN, 3);
    let stuck_before = hash_of(&stuck);
    let first = stuck.handle(Message::Step { ticks: 1, dt: 1 });
    assert_eq!(
        error_code(&first),
        Some(ErrorCode::EBudget),
        "不终止的规则体应报 E_BUDGET，收到 {first:?}"
    );

    let mut healthy = open(PACK, 5);
    let before = hash_of(&healthy);
    step_once(&mut healthy);
    assert_ne!(hash_of(&healthy), before, "邻居超预算不该拖住本会话");

    let again = stuck.handle(Message::Step { ticks: 1, dt: 1 });
    assert_eq!(
        error_code(&again),
        Some(ErrorCode::EBudget),
        "预算耗尽应是粘住的，收到 {again:?}"
    );
    assert_eq!(hash_of(&stuck), stuck_before, "被拒的 step 不该推进世界");
}

#[test]
fn closing_one_session_leaves_the_other_alone() {
    let mut a = open(PACK, 13);
    let mut b = open(PACK, 17);
    step_once(&mut a);
    a.close();
    let before = hash_of(&b);
    step_once(&mut b);
    assert_ne!(hash_of(&b), before, "关掉 a 之后 b 仍能推进");
    assert_eq!(
        error_code(&a.handle(Message::Step { ticks: 1, dt: 1 })),
        Some(ErrorCode::EState),
        "已关闭的会话再发消息应报 E_STATE"
    );
}

fn error_code(reply: &Message) -> Option<ErrorCode> {
    match reply {
        Message::Error(err) => Some(err.code),
        _ => None,
    }
}

/// 让 `BTreeMap` 参与一次，避免「导入了但没用」的 lint 噪声消掉可读性。
#[test]
fn image_roundtrips_through_two_sessions() {
    let mut probes: BTreeMap<u64, u64> = BTreeMap::new();
    probes.insert(1, run_solo(PACK, 1, 3));
    probes.insert(2, run_solo(PACK, 2, 3));
    assert_eq!(probes.len(), 2);
    assert_ne!(probes[&1], probes[&2]);
}
