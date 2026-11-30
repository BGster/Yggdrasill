//! 热重载（`reload`）：换规则面而不动世界。

use ygg_host::{ComponentValues, ErrorCode, Message, Op, Session, State, Value, CODEC, PROTOCOL};
use ygg_sandbox::modload::{Loaded, ModBundle};
use ygg_sim::archetype::ValueRef;

const HP: u32 = 0;
const START: i64 = 10;

fn pack(damage: i64) -> String {
    format!(
        r#"
world.component{{ name = "hp", kind = "i64" }}
world.system{{
  name = "damage",
  stage = "rules",
  reads = {{ "hp" }},
  writes = {{ "hp" }},
  run = function(dt, ctx)
    ctx.each_mut({{ "hp" }}, function(id, hp) return hp - {damage} end)
  end,
}}
world.seal()
"#
    )
}

const WIDER_PACK: &str = r#"
world.component{ name = "hp", kind = "i64" }
world.component{ name = "shield", kind = "i64" }
world.system{
  name = "damage",
  stage = "rules",
  reads = { "hp" },
  writes = { "hp" },
  run = function(dt, ctx)
    ctx.each_mut({ "hp" }, function(id, hp) return hp - 1 end)
  end,
}
world.seal()
"#;

fn loaded(damage: i64) -> Loaded {
    Loaded::from_bundle(&ModBundle::in_memory(pack(damage))).expect("内存包应装载成功")
}

fn image_of(loaded: &Loaded) -> String {
    ygg_host::image::to_image(loaded).expect("镜像序列化应成功")
}

fn session_with(damage: i64) -> (Session, u64) {
    let loaded = loaded(damage);
    let pack_hash = loaded.manifest_hash().to_string();
    let mut session = Session::new(loaded);
    let reply = session.handle(Message::Hello {
        protocol: PROTOCOL.to_owned(),
        codec: CODEC.to_owned(),
        pack_id: "ygg:reload".to_owned(),
        pack_hash,
        seed: None,
    });
    assert!(
        matches!(reply, Message::Ready { .. }),
        "握手应成功：{reply:?}"
    );

    let reply = session.handle(Message::Submit {
        ops: vec![Op::Spawn {
            n: 1,
            comps: vec![ComponentValues {
                cid: HP,
                values: vec![Value::Int(START)],
            }],
        }],
    });
    assert!(
        matches!(reply, Message::Delta { .. }),
        "spawn 应回 delta：{reply:?}"
    );
    // `delta.changed` 只报值写入（结构变更不进撤销日志），所以实体 id 从世界读。
    let eid = first_entity(&session);
    (session, eid)
}

fn first_entity(session: &Session) -> u64 {
    let sim = session.loaded().sim();
    let sim = sim.as_ref().expect("世界已挂载");
    let world = sim.world();
    // 实体 id 从 1 开始单调递增；这里只有一个，扫到即返回。
    (1..world.next_id())
        .find(|id| world.value_of(*id, HP).is_ok())
        .expect("应有一个带 hp 的实体")
}

fn hp_of(session: &Session, eid: u64) -> i64 {
    let sim = session.loaded().sim();
    let sim = sim.as_ref().expect("世界已挂载");
    match sim.world().value_of(eid, HP).expect("读 hp") {
        ValueRef::I64(value) => value,
        _ => panic!("hp 应是 i64"),
    }
}

fn step_once(session: &mut Session) -> (u64, u64) {
    let frames = session.handle_all(Message::Step { ticks: 1, dt: 1 });
    let Message::Events { tick, hash, .. } = frames.first().expect("step 至少一帧") else {
        panic!("step 第一帧应是 events：{frames:?}");
    };
    (*tick, *hash)
}

fn error_of(reply: &Message) -> (ErrorCode, String) {
    match reply {
        Message::Error(err) => (err.code, err.msg.clone()),
        other => panic!("期望 error 帧，实得 {other:?}"),
    }
}

#[test]
fn reload_keeps_the_world_and_takes_the_new_rules() {
    let (mut session, eid) = session_with(1);
    let (tick_before, hash_before) = step_once(&mut session);
    assert_eq!(hp_of(&session, eid), START - 1);

    let reply = session.handle(Message::Reload {
        image: image_of(&loaded(2)),
    });
    let Message::Ready {
        tick,
        hash,
        components,
        ..
    } = reply
    else {
        panic!("reload 应回 ready：{reply:?}");
    };
    assert_eq!(tick, tick_before, "热重载不推进时间");
    assert_eq!(hash, hash_before, "热重载不动世界（hash 逐位相同）");
    assert_eq!(components.len(), 1, "注册表必须原样留下");

    let (tick_after, _) = step_once(&mut session);
    assert_eq!(tick_after, tick_before + 1);
    assert_eq!(
        hp_of(&session, eid),
        START - 1 - 2,
        "新包的规则（扣 2）应立刻生效"
    );
}

#[test]
fn reload_matches_a_fresh_load_with_the_same_world() {
    let (mut session, _eid) = session_with(1);
    for _ in 0..3 {
        step_once(&mut session);
    }
    let snapshot = session.loaded().snapshot().expect("拍快照");

    let mut fresh = loaded(2);
    fresh.adopt_world(&snapshot).expect("装回同一世界");
    let reference: Vec<u64> = (0..100)
        .map(|_| fresh.step(1, 1).expect("step").hash)
        .collect();

    let reply = session.handle(Message::Reload {
        image: image_of(&loaded(2)),
    });
    assert!(matches!(reply, Message::Ready { .. }), "reload：{reply:?}");
    let got: Vec<u64> = (0..100).map(|_| step_once(&mut session).1).collect();

    assert_eq!(
        got, reference,
        "重载后的 100 tick 必须与「一次装载就带新规则」逐位相同"
    );
}

#[test]
fn reload_with_a_wider_registry_is_refused_and_the_world_stays() {
    let (mut session, eid) = session_with(1);
    let (tick_before, hash_before) = step_once(&mut session);
    let hp_before = hp_of(&session, eid);

    let wider = Loaded::from_bundle(&ModBundle::in_memory(WIDER_PACK)).expect("应装载");
    let reply = session.handle(Message::Reload {
        image: image_of(&wider),
    });
    let (code, msg) = error_of(&reply);
    assert_eq!(code, ErrorCode::EPack);
    assert!(msg.contains("组件数"), "拒绝理由应指出注册表：{msg}");

    assert_eq!(session.loaded().tick().expect("tick"), tick_before);
    assert_eq!(session.loaded().hash().expect("hash"), hash_before);
    assert_eq!(hp_of(&session, eid), hp_before, "被拒的 reload 不许碰世界");

    // 旧包仍然在跑：再一步仍然是扣 1。
    let reply = session.handle(Message::Command {
        name: "nope".to_owned(),
        args: serde_json::Map::new(),
    });
    let (code, _) = error_of(&reply);
    assert_eq!(
        code,
        ErrorCode::EState,
        "旧命令面仍在（未知命令 → E_STATE）"
    );
    step_once(&mut session);
    assert_eq!(hp_of(&session, eid), hp_before - 1);
}

#[test]
fn reload_before_hello_is_a_protocol_error() {
    let mut session = Session::new(loaded(1));
    assert_eq!(session.state(), State::Fresh);
    let reply = session.handle(Message::Reload {
        image: image_of(&loaded(2)),
    });
    let (code, _) = error_of(&reply);
    assert_eq!(code, ErrorCode::EProtocol);
    assert_eq!(session.state(), State::Fresh, "状态不因被拒的消息改变");
}

#[test]
fn reload_with_a_broken_image_is_a_pack_error() {
    let (mut session, eid) = session_with(1);
    let (tick_before, hash_before) = step_once(&mut session);

    let reply = session.handle(Message::Reload {
        image: "{\"modSource\": \"world.seal(\"".to_owned(),
    });
    let (code, _) = error_of(&reply);
    assert_eq!(code, ErrorCode::EPack);
    assert_eq!(session.loaded().tick().expect("tick"), tick_before);
    assert_eq!(session.loaded().hash().expect("hash"), hash_before);
    assert_eq!(hp_of(&session, eid), START - 1, "坏镜像不许碰世界");
}
