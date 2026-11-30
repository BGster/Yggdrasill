//! 信封层（`proto`）的**常驻**属性测试（proptest，随 `cargo test --workspace` 进 CI）。
//!
//! 三条不变量，共同点是「手写用例只能覆盖想到的那几种」：
//!
//! 1. [`any_bytes_never_panic_on_decode`]：解码器对任何输入只答 `Ok` / `Err`。信封是
//!    唯一的未受信输入面（宿主可以是任何语言手写的一段文本），一次 panic 就是一条能
//!    杀掉宿主进程的拒绝服务。
//! 2. [`decoded_message_roundtrips`]：自己编出来的字节必须读回**同一个** `Message`，
//!    且二次编码逐字节相同（规范序 = serde 的声明序，键序不是随意可变的）。
//! 3. [`floats_are_rejected_at_the_wire`]：内核禁 f64，而 JSON Schema 的 `integer` 面
//!    分不清 `1` 与 `1.0`（两者在多数实现里都是「一个 number」），所以浮点必须在
//!    **反序列化层**被拒——逐个整数字段换成 `1.0` / `1.5`，每一次都必须 `Err`。
//!
//! 为什么住在 `ygg-host` 而不是 `ygg-sim`：`crates/ygg-sim/tests/determinism_scan.rs`
//! 的 R4 守卫逐键断言 `ygg-sim` 的 `[dev-dependencies]` 键集只能是 `serde_json`——
//! proptest 进那个 crate 的 dev-deps 会直接拆掉守卫本身。

use proptest::prelude::*;
use serde_json::{json, Value as Json};

use ygg_host::proto::{
    self, Changed, Component, ComponentKind, ComponentValues, ErrorCode, Frame, Log, LogHeader,
    LogLevel, LogLine, Message, Op, ProtocolError, Snapshot, Stage, SystemInfo, Value, CODEC,
    PROTOCOL,
};

/// CI 时间预算：本文件三条性质 × 256 例 ≈ 秒级（生成器都是小结构）。
fn config() -> ProptestConfig {
    ProptestConfig::with_cases(256)
}

// ---------------------------------------------------------------------------
// 策略：先叶子，再往上拼
// ---------------------------------------------------------------------------

/// 名字面：小写标识符，长度收敛（信封对它没有词法约束，但真实宿主写的长这样）。
fn name() -> impl Strategy<Value = String> {
    "[a-z][a-z0-9_]{0,15}"
}

/// `hello.pack_hash`：64 位小写十六进制（`strict::sha256_hex` 的合法面）。
fn pack_hash() -> impl Strategy<Value = String> {
    "[0-9a-f]{64}"
}

fn error_code() -> impl Strategy<Value = ErrorCode> {
    prop::sample::select(ErrorCode::ALL.to_vec())
}

fn stage() -> impl Strategy<Value = Stage> {
    prop::sample::select(vec![Stage::Pre, Stage::Rules, Stage::Post])
}

fn component_kind() -> impl Strategy<Value = ComponentKind> {
    prop::sample::select(vec![
        ComponentKind::Number,
        ComponentKind::String,
        ComponentKind::Boolean,
        ComponentKind::Ref,
        ComponentKind::Tag,
        ComponentKind::F64Bits,
    ])
}

fn log_level() -> impl Strategy<Value = LogLevel> {
    prop::sample::select(vec![
        LogLevel::Debug,
        LogLevel::Info,
        LogLevel::Warn,
        LogLevel::Error,
    ])
}

/// 一格世界值：四个变体全覆盖（含 `i64::MIN` / `u64::MAX` 这类边界）。
fn value() -> impl Strategy<Value = Value> {
    prop_oneof![
        any::<i64>().prop_map(Value::Int),
        any::<u64>().prop_map(Value::Uint),
        any::<String>().prop_map(Value::Str),
        any::<bool>().prop_map(Value::Bool),
    ]
}

fn component_values() -> impl Strategy<Value = ComponentValues> {
    (any::<u32>(), prop::collection::vec(value(), 0..4))
        .prop_map(|(cid, values)| ComponentValues { cid, values })
}

fn component() -> impl Strategy<Value = Component> {
    (any::<u32>(), name(), component_kind()).prop_map(|(id, name, kind)| Component {
        id,
        name,
        kind,
    })
}

fn system_info() -> impl Strategy<Value = SystemInfo> {
    (name(), stage()).prop_map(|(name, stage)| SystemInfo { name, stage })
}

fn protocol_error() -> impl Strategy<Value = ProtocolError> {
    (error_code(), any::<String>()).prop_map(|(code, msg)| ProtocolError::new(code, msg))
}

fn log_line() -> impl Strategy<Value = LogLine> {
    (log_level(), any::<String>()).prop_map(|(level, text)| LogLine { level, text })
}

fn changed() -> impl Strategy<Value = Changed> {
    (
        any::<u64>(),
        prop::collection::vec(component_values(), 0..3),
    )
        .prop_map(|(eid, comps)| Changed { eid, comps })
}

/// `submit` 的五种操作，权重均等。
fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        // `n` ≥ 1（0 是无效指令，`strict::non_zero_u32` 在解码期拒）
        (1u32..=8, prop::collection::vec(component_values(), 0..3))
            .prop_map(|(n, comps)| Op::Spawn { n, comps }),
        prop::collection::vec(any::<u64>(), 0..4).prop_map(|ids| Op::Despawn { ids }),
        (
            any::<u64>(),
            prop::collection::vec(component_values(), 0..3)
        )
            .prop_map(|(id, comps)| Op::Set { id, comps }),
        (
            any::<u64>(),
            prop::collection::vec(component_values(), 0..3)
        )
            .prop_map(|(id, comps)| Op::Insert { id, comps }),
        (any::<u64>(), prop::collection::vec(any::<u32>(), 0..4))
            .prop_map(|(id, cids)| Op::Remove { id, cids }),
    ]
}

fn frame() -> impl Strategy<Value = Frame> {
    (
        any::<u64>(),
        any::<u32>(),
        prop::collection::vec(op(), 0..3),
        any::<u64>(),
    )
        .prop_map(|(tick, dt, ops, hash)| Frame {
            tick,
            dt,
            ops,
            hash,
        })
}

fn replay_log() -> impl Strategy<Value = Log> {
    (
        any::<u64>(),
        any::<u64>(),
        prop::collection::vec(frame(), 0..3),
    )
        .prop_map(|(seed, start_tick, frames)| Log {
            header: LogHeader { seed, start_tick },
            frames,
        })
}

fn snapshot_message() -> impl Strategy<Value = Snapshot> {
    prop_oneof![
        Just(Snapshot::Request {}),
        (any::<u64>(), any::<u64>(), any::<String>())
            .prop_map(|(tick, hash, bytes)| Snapshot::Reply { tick, hash, bytes }),
    ]
}

/// `command.args` 的值面：只放整数字 / 字符串 / 布尔 / null。
///
/// **不放浮点**：`args` 是 Mod 的词汇，协议层只搬运（见 [`Message::Command`] 头注），
/// 里面的 `1.5` 完全合法——把它放进生成器会让「线上无浮点」这条生成事实含混。
fn arg_value() -> impl Strategy<Value = Json> {
    prop_oneof![
        any::<i64>().prop_map(|v| json!(v)),
        any::<u64>().prop_map(|v| json!(v)),
        any::<String>().prop_map(|v| json!(v)),
        any::<bool>().prop_map(|v| json!(v)),
        Just(Json::Null),
    ]
}

fn args() -> impl Strategy<Value = serde_json::Map<String, Json>> {
    prop::collection::btree_map(name(), arg_value(), 0..3).prop_map(|map| map.into_iter().collect())
}

/// `Message` 的十二个变体全覆盖（`replay_result` 的两种形态各一）。
fn message() -> impl Strategy<Value = Message> {
    prop_oneof![
        (name(), pack_hash(), prop::option::of(any::<u64>())).prop_map(
            |(pack_id, pack_hash, seed)| Message::Hello {
                protocol: PROTOCOL.to_owned(),
                codec: CODEC.to_owned(),
                pack_id,
                pack_hash,
                seed,
            }
        ),
        (
            any::<u64>(),
            any::<u64>(),
            any::<bool>(),
            prop::collection::vec(component(), 0..3),
            prop::collection::vec(system_info(), 0..3),
        )
            .prop_map(|(tick, hash, sealed, components, systems)| Message::Ready {
                tick,
                hash,
                sealed,
                components,
                systems,
            }),
        any::<String>().prop_map(|bytes| Message::Open { bytes }),
        prop::collection::vec(op(), 0..4).prop_map(|ops| Message::Submit { ops }),
        (name(), args()).prop_map(|(name, args)| Message::Command { name, args }),
        (1u32..=16, any::<u32>()).prop_map(|(ticks, dt)| Message::Step { ticks, dt }),
        (
            any::<u64>(),
            any::<u64>(),
            prop::collection::vec(log_line(), 0..4),
            prop::collection::vec(protocol_error(), 0..3),
        )
            .prop_map(|(tick, hash, log, errors)| Message::Events {
                tick,
                hash,
                log,
                errors,
            }),
        (any::<u64>(), prop::collection::vec(changed(), 0..4))
            .prop_map(|(tick, changed)| Message::Delta { tick, changed }),
        snapshot_message().prop_map(Message::Snapshot),
        replay_log().prop_map(|log| Message::Replay { log }),
        (any::<bool>(), prop::option::of(any::<u64>()))
            .prop_map(|(ok, first_bad_tick)| Message::ReplayResult { ok, first_bad_tick }),
        protocol_error().prop_map(Message::Error),
    ]
}

// ---------------------------------------------------------------------------
// 浮点拒收：在**编码后的 JSON 树**上逐字段替换，逐个验拒
// ---------------------------------------------------------------------------

/// JSON 树里的一段路径。
#[derive(Clone, Debug, PartialEq)]
enum Seg {
    Key(String),
    Index(usize),
}

/// 这个键的子树整棵跳过。
///
/// `args` 是 `Message::Command` 唯一的自由 JSON 面（Mod 的词汇，协议层原样搬运），
/// 里面的整数**不是**内核的整数字段——把它的 `7` 换成 `7.0` 合法，不该被这条性质要求
/// 拒绝。全信封只有 `command` 用这个键，所以按名字跳过是精确的。
const FREE_JSON_KEY: &str = "args";

/// 收集所有整数叶子（`is_i64` 或 `is_u64`）的路径。
fn collect_int_paths(value: &Json, path: &mut Vec<Seg>, out: &mut Vec<Vec<Seg>>) {
    match value {
        Json::Number(n) if n.is_i64() || n.is_u64() => out.push(path.clone()),
        Json::Object(map) => {
            for (key, child) in map {
                if key == FREE_JSON_KEY {
                    continue;
                }
                path.push(Seg::Key(key.clone()));
                collect_int_paths(child, path, out);
                path.pop();
            }
        }
        Json::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                path.push(Seg::Index(index));
                collect_int_paths(child, path, out);
                path.pop();
            }
        }
        _ => {}
    }
}

/// 把 `path` 指向的位置换成 `replacement`（路径来自同一棵树，故 `expect` 是内部不变量）。
fn set_at(root: &mut Json, path: &[Seg], replacement: Json) {
    let mut cursor = root;
    for seg in path {
        cursor = match (seg, &mut *cursor) {
            (Seg::Key(key), Json::Object(map)) => {
                map.get_mut(key).expect("路径来自同一棵树：键必须存在")
            }
            (Seg::Index(index), Json::Array(items)) => items
                .get_mut(*index)
                .expect("路径来自同一棵树：下标必须存在"),
            _ => panic!("路径与树形状不符：{path:?}"),
        };
    }
    *cursor = replacement;
}

/// 线上形态的浮点字面量：整数值的 `1.0`（最容易被误读成整数的一种）+ 真小数 + 负数。
fn float_literal() -> impl Strategy<Value = Json> {
    prop_oneof![
        Just(Json::from(1.0f64)),
        Just(Json::from(1.5f64)),
        Just(Json::from(-0.5f64)),
    ]
}

// ---------------------------------------------------------------------------
// 三条性质
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(config())]

    /// 解码器对任何输入只答 `Ok` / `Err`：没有 panic、没有栈溢出、没有 OOM。
    ///
    /// 两种喂法都要过：任意字节（按 lossy UTF-8 读，覆盖孤立代理段与非法续字节）与
    /// 任意 `String`（Rust 面能构造出的全部 Unicode）。`serde_json` 的递归上限在
    /// 128 层，所以 `[[[[…` 这种只会在解码处得到 `Err`，不会打穿栈。
    #[test]
    fn any_bytes_never_panic_on_decode(raw in prop::collection::vec(any::<u8>(), 0..2048)) {
        let lossy = String::from_utf8_lossy(&raw);
        let outcome = proto::decode(&lossy);
        // 只要没 panic 就通过；顺带钉住「Err 必带原因、Ok 必能再编回去」。
        match outcome {
            Ok(message) => prop_assert!(proto::encode(&message).is_ok(), "解出来的消息编不回去"),
            Err(err) => prop_assert!(!err.msg.is_empty(), "拒绝必须带原因"),
        }
    }

    /// 任意 `String`（不只是字节序列）同样只答 `Ok` / `Err`。
    #[test]
    fn any_text_never_panic_on_decode(text in any::<String>()) {
        match proto::decode(&text) {
            Ok(message) => prop_assert!(proto::encode(&message).is_ok()),
            Err(err) => prop_assert!(!err.msg.is_empty()),
        }
    }

    /// 生成 → 编码 → 解码 → 相等；二次编码逐字节相同。
    ///
    /// 相等面覆盖十二个变体（`hello` / `submit` / `step` / `command` / `delta` /
    /// `error` 是要求的六条，其余七个变体一并钉住——信封只有一个联合类型，
    /// 漏掉哪个变体都等于允许它悄悄分叉）。
    #[test]
    fn decoded_message_roundtrips(message in message()) {
        let wire = proto::encode(&message).expect("合法消息必须编得出来");
        let back = proto::decode(&wire).expect("自己编出来的字节必须读得回来");
        prop_assert_eq!(&back, &message, "编解码往返丢信息");
        prop_assert_eq!(
            proto::encode(&back).expect("回读出来的消息必须还能再编"),
            wire,
            "二次编码必须逐字节相同（规范序）"
        );
    }

    /// 逐个整数字段换成浮点：每一次都必须 `Err`。
    ///
    /// 一次只换一个，所以每次 `Err` 都是**该字段**拒绝浮点的证据（整批换掉只能证明
    /// 「至少有一个拒」）。`command.args` 子树整棵跳过，理由见 [`FREE_JSON_KEY`]。
    #[test]
    fn floats_are_rejected_at_the_wire(message in message(), float in float_literal()) {
        let wire = proto::encode(&message).expect("合法消息必须编得出来");
        let doc: Json = serde_json::from_str(&wire).expect("编码结果必须是合法 JSON");

        let mut ints = Vec::new();
        collect_int_paths(&doc, &mut Vec::new(), &mut ints);
        // `snapshot{request}` 这类没有整数字段的消息不构成反例，跳过（计数由
        // 其余十一变体保证）。
        prop_assume!(!ints.is_empty());

        for path in &ints {
            let mut mutated = doc.clone();
            set_at(&mut mutated, path, float.clone());
            let line = serde_json::to_string(&mutated).expect("改过的树仍是合法 JSON");
            prop_assert!(
                proto::decode(&line).is_err(),
                "整数字段被换成浮点后仍被接受：路径={:?} 报文={}",
                path,
                line
            );
        }
    }
}
