//! 错误码可达性矩阵（W2-S8）：每个码都必须有一条真的能触达它的路径。
//!
//! 码是给外部世界看的契约。一枚没人能撞到的码等于死枚举——重构时会被无声删掉，
//! 而删的人不会知道自己删掉的是「规则作者会看到的一句话」。所以这里不测「错误
//! 处理对不对」（那是各模块自己的测试），只测**可达性**：一条路径、一个码。
//!
//! 三组数组按**产生它的那一层**分组，每行是「码 + 触发闭包」：
//!
//! - 协议面（[`PROTOCOL_CODES`]）：宿主与调用者之间的 `E_*`，判据是
//!   [`ProtocolError::code`] 这个枚举值本身，不是文本；
//! - 规则面（[`STEP_CODES`]）：`E_STEP_*`，Rust 路径上判 [`StepError::code`]；
//! - 内核面（[`KERNEL_CODES`]）：`YGG-SIM-*`，判 [`SimError::code`]。
//!
//! 只有**经 Lua 才看得见**的码（世界面拒绝、预算中止）才退到文本匹配，并且必须
//! 连冒号一起匹配：`E_BUDGET` 是 `E_STEP_BUDGET` 的子串，裸 `contains` 会把两者
//! 认成同一个码。
//!
//! 防「新增码不加用例」有三重闸，任一重都能单独拦住：
//!
//! 1. 编译期——[`ErrorCode::ALL`] 与协议面行数钉死（见下方 `const _` 断言）；
//! 2. 实现侧——[`count_step_variants`] / [`count_sim_variants`] 是穷尽 match，
//!    新增变体编译不过；变体数与矩阵行数不符时计数断言红；
//! 3. 文档侧——`openwiki/contracts/kernel/errors.md` 的码表与三组数组比对，
//!    实现有、文档没有的必须登记进 [`UNDOCUMENTED`]。
//!
//! 文档解析器刻意只有十来行、零依赖：它守的是「码表格式」这条约定（行以 `| `
//! 开头、首列整格只包一个反引号），不是 Markdown 语义。格式走样时它取不到码，
//! 于是「文档里有的码矩阵必须有」会红——宁可红，不要静默漏检。

use std::collections::BTreeSet;

use ygg_host::{decode, ErrorCode, Message, ProtocolError, Session, CODEC, PROTOCOL};
use ygg_sandbox::modload::{LoadError, Loaded, ModBundle};
use ygg_sandbox::sandbox::{BudgetExhausted, Sandbox, StepError, STEP_TICK_BUDGET};
use ygg_sandbox::world_ops::WorldOp;
use ygg_sim::archetype::Column;
use ygg_sim::error::SimError;

/// 一行矩阵：码 + 触发它的闭包。闭包返回**证据文本**，首段必须是该码。
///
/// 用 `fn` 而不是 `Box<dyn Fn>`：`const` 数组要的是零捕获函数指针，写不出
/// 「闭包偷偷抓了共享状态」这种会串味的用例。
type Probe = fn() -> String;

// ---------------------------------------------------------------------------
// 包体：三个内存包，覆盖「有命令面 / 空命令面 / 无命令面 / 转不动的系统」。
// ---------------------------------------------------------------------------

/// 一张命令面，把规则面七枚码与「只有经 Lua 才可见」的两枚内核码都撞一遍。
const PACK_COMMANDS: &str = r#"
world.component{ name = "hp", kind = "i64" }
world.seal()
return {
  commands = {
    ok      = function() return true end,
    refused = function() return false, "hp 不够" end,
    raised  = function() error("规则自己炸了") end,
    value   = function() return 1 end,
    fixed   = function()
      local id = world.spawn{ hp = 0 }
      world.set(id, { hp = 1.5 })
      return true
    end,
    sealed  = function()
      world.system{ name = "again", stage = "rules", run = function() end }
      return true
    end,
  },
}
"#;

/// 有命令面、但里面一张表都没有：`E_STEP_UNKNOWN_COMMAND`（与握手后的 `E_STATE`）。
const PACK_EMPTY_SURFACE: &str = r#"
world.component{ name = "hp", kind = "i64" }
world.seal()
return { commands = {} }
"#;

/// 没有命令面：入口不返回 `commands` 表（单文件 Mod 的常态）。
const PACK_NO_SURFACE: &str = r#"
world.component{ name = "hp", kind = "i64" }
world.seal()
return {}
"#;

/// 系统体转不动：`E_BUDGET`（指令预算）唯一的长路径。
const PACK_SPIN: &str = r#"
world.component{ name = "hp", kind = "i64" }
world.system{
  name = "spin",
  stage = "rules",
  run = function() while true do end end,
}
world.seal()
return {}
"#;

/// 系统体自己报错：内核把它包成内部状态破坏（`YGG-SIM-STATE`）。
const PACK_SYSTEM_RAISES: &str = r#"
world.component{ name = "hp", kind = "i64" }
world.system{
  name = "boom",
  stage = "rules",
  run = function() error("系统体内的规则错误") end,
}
world.seal()
return {}
"#;

// ---------------------------------------------------------------------------
// 协议面：宿主与调用者之间的六枚 `E_*`。
// ---------------------------------------------------------------------------

const PROTOCOL_CODES: [(&str, Probe); 6] = [
    ("E_PROTOCOL", || {
        // 帧本身不合协议：`type` 不在枚举里，连分派都到不了。
        let err = decode(r#"{"type":"nope"}"#).expect_err("未知 type 必须被协议层拒绝");
        assert_protocol(&err, ErrorCode::EProtocol)
    }),
    ("E_PACK", || {
        // 包不符：握手声明的 `pack_hash` 与装载后的真值不一致。
        let mut session = Session::new(loaded(PACK_NO_SURFACE));
        let reply = session.handle(hello("0".repeat(64)));
        assert_protocol(&protocol_error(reply), ErrorCode::EPack)
    }),
    ("E_STORE_FORMAT", || {
        // 帧格式版本不认识：帧头的 `fmt_version` 是 9，不是当前格式。
        let mut session = handshake(PACK_NO_SURFACE);
        let mut raw = session.snapshot_bytes().expect("握手后应能取快照");
        raw[8..10].copy_from_slice(&9u16.to_le_bytes());
        let reply = session.handle(Message::Open {
            bytes: base64_encode(&raw),
        });
        assert_protocol(&protocol_error(reply), ErrorCode::EStoreFormat)
    }),
    ("E_STATE", || {
        // 状态不符：握手之后发一个命令面里没有的名字。
        let mut session = handshake(PACK_EMPTY_SURFACE);
        let reply = session.handle(command("nope"));
        assert_protocol(&protocol_error(reply), ErrorCode::EState)
    }),
    ("E_RULE", || {
        // 规则层拒绝：命令体正常返回 `false, 理由`。
        let mut session = handshake(PACK_COMMANDS);
        let reply = session.handle(command("refused"));
        assert_protocol(&protocol_error(reply), ErrorCode::ERule)
    }),
    ("E_BUDGET", || {
        // 规则超预算：系统体 `while true do end`，单次入口的指令预算耗尽。
        let mut session = handshake(PACK_SPIN);
        let reply = session.handle(Message::Step { ticks: 1, dt: 1 });
        assert_protocol(&protocol_error(reply), ErrorCode::EBudget)
    }),
];

// ---------------------------------------------------------------------------
// 规则面：`E_STEP_*` 七枚，全部走 Rust 路径（`Loaded::step` / `Loaded::command`）。
// ---------------------------------------------------------------------------

const STEP_CODES: [(&str, Probe); 7] = [
    ("E_STEP_TICKS", || {
        // 宿主传错参数：`ticks = 0` 不是「走了一小步」，是没意义的一步。
        let mut loaded = loaded(PACK_NO_SURFACE);
        let err = step_error(loaded.step(0, 1).expect_err("ticks = 0 必须被拒"));
        assert_step(&err, "E_STEP_TICKS")
    }),
    ("E_STEP_BUDGET", || {
        // 宿主传错参数：单次 `ticks` 越过上限（这不是规则超预算，别混）。
        let mut loaded = loaded(PACK_NO_SURFACE);
        let err = step_error(
            loaded
                .step(STEP_TICK_BUDGET + 1, 1)
                .expect_err("ticks 越界必须被拒"),
        );
        assert_step(&err, "E_STEP_BUDGET")
    }),
    ("E_STEP_NO_COMMANDS", || {
        // 包没导出命令面：入口返回值里没有 `commands` 表。
        let mut loaded = loaded(PACK_NO_SURFACE);
        let err = loaded.command("x", "{}").expect_err("没有命令面必须被拒");
        assert_step(&err, "E_STEP_NO_COMMANDS")
    }),
    ("E_STEP_UNKNOWN_COMMAND", || {
        // 命令面里没这个名字（有命令面，只是没有这一张）。
        let mut loaded = loaded(PACK_EMPTY_SURFACE);
        let err = loaded.command("nope", "{}").expect_err("命令面里没有 nope");
        assert_step(&err, "E_STEP_UNKNOWN_COMMAND")
    }),
    ("E_STEP_REFUSED", || {
        // 规则作者主动拒绝：`return false, 理由`——不是错误，是裁决。
        let mut loaded = loaded(PACK_COMMANDS);
        let err = loaded
            .command("refused", "{}")
            .expect_err("refused 必须被拒");
        assert_step(&err, "E_STEP_REFUSED")
    }),
    ("E_STEP_RAISED", || {
        // 规则自己抛错：Lua 错误上浮成规则失败。
        let mut loaded = loaded(PACK_COMMANDS);
        let err = loaded.command("raised", "{}").expect_err("raised 必须炸");
        assert_step(&err, "E_STEP_RAISED")
    }),
    ("E_STEP_COMMAND_VALUE", || {
        // 命令体的返回值不合契约：`return 1` 既不是 `true` 也不是 `false, 理由`。
        let mut loaded = loaded(PACK_COMMANDS);
        let err = loaded
            .command("value", "{}")
            .expect_err("返回值 1 不合命令契约");
        assert_step(&err, "E_STEP_COMMAND_VALUE")
    }),
];

// ---------------------------------------------------------------------------
// 内核面：`YGG-SIM-*` 八枚。
//
// 七枚走 Rust 路径（`Sandbox::step` / `Loaded::apply` / 坏帧恢复），两枚
// （FIXED、SEALED）只从世界面经 Lua 才可见，因此只能按「码 + 冒号」匹配文本。
// ---------------------------------------------------------------------------

const KERNEL_CODES: [(&str, Probe); 8] = [
    ("YGG-SIM-UNMOUNTED", || {
        // 没有世界：裸沙箱还没 `set_sim` 就步进。
        let mut sandbox = Sandbox::new().expect("裸沙箱必须能建");
        let err = sandbox.step(1, 1).expect_err("没有 Sim 不能步进");
        assert_step(&err, "YGG-SIM-UNMOUNTED")
    }),
    ("YGG-SIM-FIXED", || {
        // 定点越界：只从世界面经 Lua 可见（`world.set` 收到非整数）。
        let mut loaded = loaded(PACK_COMMANDS);
        let err = loaded
            .command("fixed", "{}")
            .expect_err("非整数定点必须被拒");
        from_lua_reason(&err, "YGG-SIM-FIXED")
    }),
    ("YGG-SIM-FRAME", || {
        // 帧损坏：截断末字节——长度不符，读不出尾 digest。
        let raw = {
            let loaded = loaded(PACK_NO_SURFACE);
            let mut raw = loaded.snapshot().expect("装载后应能取快照");
            raw.truncate(raw.len() - 1);
            raw
        };
        let err = must_fail(
            Loaded::restore_from_bundle(&ModBundle::in_memory(PACK_NO_SURFACE), &raw),
            "截断的快照必须被拒",
        );
        assert_step(&err, "YGG-SIM-FRAME")
    }),
    ("YGG-SIM-FORMAT", || {
        // 帧格式不认识：帧头 `fmt_version = 9`（与 `E_STORE_FORMAT` 同源，不同层）。
        let raw = {
            let loaded = loaded(PACK_NO_SURFACE);
            let mut raw = loaded.snapshot().expect("装载后应能取快照");
            raw[8..10].copy_from_slice(&9u16.to_le_bytes());
            raw
        };
        let err = must_fail(
            Loaded::restore_from_bundle(&ModBundle::in_memory(PACK_NO_SURFACE), &raw),
            "未知格式版本必须被拒",
        );
        assert_step(&err, "YGG-SIM-FORMAT")
    }),
    ("YGG-SIM-SCHEMA", || {
        // 世界面与声明不符：写一个没注册过的组件 id。
        let mut loaded = loaded(PACK_NO_SURFACE);
        let err = loaded
            .apply(&[WorldOp::Set {
                ids: vec![1],
                col: 77,
                values: Column::I64(vec![1]),
            }])
            .expect_err("未知组件必须被拒");
        assert_step(&err, "YGG-SIM-SCHEMA")
    }),
    ("YGG-SIM-ENTITY", || {
        // 实体不存在：先造出实体 1，再写一个不存在的 999。
        let mut loaded = loaded(PACK_NO_SURFACE);
        loaded
            .apply(&[WorldOp::Spawn {
                rows: 1,
                cols: vec![(0, Column::I64(vec![0]))],
                tags: Vec::new(),
            }])
            .expect("先造一个实体");
        let err = loaded
            .apply(&[WorldOp::Set {
                ids: vec![999],
                col: 0,
                values: Column::I64(vec![1]),
            }])
            .expect_err("不存在的实体必须被拒");
        assert_step(&err, "YGG-SIM-ENTITY")
    }),
    ("YGG-SIM-STATE", || {
        // 内部状态破坏：系统体的错误被 `run_system` 包成「系统执行失败」上浮。
        let mut loaded = loaded(PACK_SYSTEM_RAISES);
        let err = step_error(loaded.step(1, 1).expect_err("系统体报错必须中断步进"));
        assert_step(&err, "YGG-SIM-STATE")
    }),
    ("YGG-SIM-SEALED", || {
        // 封盘之后不许再改结构：只从世界面经 Lua 可见（`world.system` 二次注册）。
        let mut loaded = loaded(PACK_COMMANDS);
        let err = loaded
            .command("sealed", "{}")
            .expect_err("封盘后不能再加系统");
        from_lua_reason(&err, "YGG-SIM-SEALED")
    }),
];

/// 登记为**豁免**的码（可以有理由地没有触发闭包）。
///
/// 目前为空：`YGG-SIM-STATE` 曾被当成「无触发点」，但 `run_system` 会把系统体
/// 的 Lua 错误包成 `YGG-SIM-STATE: 系统 … 执行失败`（见 `world_facade.rs` 的
/// `system_body_error_names_the_system`），所以它有一条真实路径。
/// 留这个数组是为了让下一个「确实造不出来」的码有地方落脚——但它必须带理由，
/// 且理由要能被下一个人复核（见 [`rows_match_the_implementation`]）。
const KERNEL_EXEMPT: [(&str, &str); 0] = [];

/// 实现有、文档还没有的码。空表示文档与实现同一步；登记进来的每一枚都要
/// 在下一次改 `errors.md` 时补上（这是单向「实现 ⊇ 文档」的登记簿，不是免检牌）。
const UNDOCUMENTED: [&str; 0] = [];

// 编译期闸：协议面行数与 `ErrorCode::ALL` 钉死。新增 `ErrorCode` 变体会同时
// 打破 `ALL` 的长度断言与 `PROTOCOL_CODES` 的定长数组，两处都得改，改不动就编译不过。
const _: () = assert!(PROTOCOL_CODES.len() == ErrorCode::ALL.len());

// ---------------------------------------------------------------------------
// 判据
// ---------------------------------------------------------------------------

/// 协议面的判据：码是枚举值，不是文本。
fn assert_protocol(err: &ProtocolError, want: ErrorCode) -> String {
    assert_eq!(err.code, want, "协议面收到的不是 {want:?}：{err}");
    err.to_string()
}

/// 规则面 / 内核面的判据：`code()` 是产生它的那一层自报的家门。
fn assert_step(err: &StepError, want: &str) -> String {
    assert_eq!(err.code(), want, "层内码不符（期望 {want}）：{err:?}");
    err.to_string()
}

/// 只有经 Lua 才看得见的码：`reason` 是 Lua 错误原文，mlua 可能给它加前缀，
/// 所以只断言「码 + 冒号」出现，再从码处切出证据文本。
///
/// 冒号是判据的一部分：`E_BUDGET` 与 `E_STEP_BUDGET` 互为子串，裸匹配会把
/// 宿主传错参数的 `E_STEP_BUDGET` 认成规则超预算的 `E_BUDGET`。
fn from_lua_reason(err: &StepError, want: &str) -> String {
    let StepError::Raised { reason, .. } = err else {
        panic!("经 Lua 的内核码应以 Raised 上浮，收到 {err:?}");
    };
    let at = format!("{want}:");
    let Some(pos) = reason.find(&at) else {
        panic!("Lua 错误里没有「{at}」：{reason}");
    };
    reason[pos..].to_owned()
}

/// `Display` 的第一段永远是码：这是三族共用的契约，也是本文件的统一复核点。
fn first_segment(text: &str) -> &str {
    text.split(':').next().unwrap_or_default().trim()
}

// ---------------------------------------------------------------------------
// 夹具
// ---------------------------------------------------------------------------

fn loaded(pack: &str) -> Loaded {
    Loaded::from_bundle(&ModBundle::in_memory(pack)).expect("内存包必须能装载")
}

fn hello(pack_hash: String) -> Message {
    Message::Hello {
        protocol: PROTOCOL.to_owned(),
        codec: CODEC.to_owned(),
        pack_id: "matrix".to_owned(),
        pack_hash,
        seed: None,
    }
}

/// 握手：`pack_hash` 用装载后的真值（假值会被 `E_PACK` 挡在 `Fresh`）。
fn handshake(pack: &str) -> Session {
    let loaded = loaded(pack);
    let pack_hash = loaded.manifest_hash().to_owned();
    let mut session = Session::new(loaded);
    let reply = session.handle(hello(pack_hash));
    assert!(
        matches!(reply, Message::Ready { .. }),
        "握手应回 ready，收到 {reply:?}"
    );
    session
}

fn command(name: &str) -> Message {
    Message::Command {
        name: name.to_owned(),
        args: serde_json::Map::new(),
    }
}

fn protocol_error(reply: Message) -> ProtocolError {
    match reply {
        Message::Error(err) => err,
        other => panic!("应回 error 帧，收到 {other:?}"),
    }
}

/// `LoadError` 里取出 `StepError`：`Loaded` 的入口只有这一条路会把码带出来。
fn step_error(err: LoadError) -> StepError {
    match err {
        LoadError::Step(err) => err,
        other => panic!("step 失败应是 StepError，收到 {other:?}"),
    }
}

/// `Loaded` 没有 `Debug`，`expect_err` 用不了；坏帧用例只需要「必须是错」。
fn must_fail(result: Result<Loaded, LoadError>, why: &str) -> StepError {
    match result {
        Ok(_) => panic!("{why}"),
        Err(err) => step_error(err),
    }
}

/// 手写 base64：宿主的编码器是私有模块，协议面只认标准字母表。
const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let triple = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let packed = u32::from_be_bytes([0, triple[0], triple[1], triple[2]]);
        for slot in 0..4 {
            if slot <= chunk.len() {
                let index = (packed >> (18 - 6 * slot)) & 63;
                out.push(BASE64[index as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 闸门
// ---------------------------------------------------------------------------

#[test]
fn every_row_reaches_its_code() {
    check(&PROTOCOL_CODES);
    check(&STEP_CODES);
    check(&KERNEL_CODES);
}

fn check(rows: &[(&str, Probe)]) {
    for (code, probe) in rows {
        let text = probe();
        assert_eq!(
            first_segment(&text),
            *code,
            "「{code}」的证据文本首段必须是码本身：{text}"
        );
    }
}

#[test]
fn rows_match_the_implementation() {
    // 协议面：枚举的 `ALL` 与矩阵行一一对应（长度已由编译期断言钉住）。
    assert_eq!(
        codes(&PROTOCOL_CODES),
        ErrorCode::ALL
            .map(|code| code.as_str())
            .into_iter()
            .collect(),
        "协议面矩阵与 `ErrorCode::ALL` 不是同一组码"
    );
    // 规则面 / 内核面：穷尽 match 给每枚变体编号，最大编号必须等于变体表长度。
    // 新增变体 → 编译期要求补 match 臂；忘了补变体表 → 最大编号小于长度，红。
    assert_eq!(
        step_variants()
            .iter()
            .map(count_step_variants)
            .max()
            .unwrap_or(0) as usize,
        step_variants().len(),
        "`StepError` 新增了变体：去 `step_variants` 与 `count_step_variants` 各补一行"
    );
    // 规则面自有码只算「在这一层声明」的：`InstructionBudget` 借协议面的
    // `E_BUDGET`、`Sim` 借内核码原样上浮，两者各在自己的层里有行（下面统一复核）。
    assert_eq!(
        codes(&STEP_CODES),
        step_own_codes(),
        "规则面矩阵与 `StepError` 自有的码不是同一组"
    );
    assert_eq!(
        sim_variants()
            .iter()
            .map(count_sim_variants)
            .max()
            .unwrap_or(0) as usize,
        sim_variants().len(),
        "`SimError` 新增了变体：去 `sim_variants` 与 `count_sim_variants` 各补一行"
    );
    // 内核面允许「登记为豁免」的码占位，但理由必须非空，否则豁免就是免检牌。
    let mut kernel = codes(&KERNEL_CODES);
    for (code, why) in KERNEL_EXEMPT {
        assert!(!why.trim().is_empty(), "豁免「{code}」必须写清理由");
        kernel.insert(code);
    }
    assert_eq!(
        kernel.clone(),
        sim_variants().into_iter().map(|err| err.code()).collect(),
        "内核面矩阵 + 豁免与 `SimError` 的变体不是同一组码"
    );
    // 借码变体也得有行：`StepError` 每个变体的码都必须落在三张表里，
    // 否则就是「宿主拿得到一个码，矩阵里却没有它的路径」。
    let mut all = codes(&PROTOCOL_CODES);
    all.extend(codes(&STEP_CODES));
    all.extend(kernel);
    let orphans: Vec<&str> = step_variants()
        .into_iter()
        .map(|err| err.code())
        .filter(|code| !all.contains(code))
        .collect();
    assert!(
        orphans.is_empty(),
        "`StepError` 的变体产出三张表都没覆盖的码：{orphans:?}"
    );
}

#[test]
fn rows_match_the_documented_codes() {
    let protocol = documented_codes("协议码");
    let step = documented_codes("规则面码");
    let kernel = documented_codes("内核码");

    assert_documented_is_covered(&protocol, &codes(&PROTOCOL_CODES), "协议码");
    assert_documented_is_covered(&step, &codes(&STEP_CODES), "规则面码");
    assert_documented_is_covered(&kernel, &codes(&KERNEL_CODES), "内核码");

    // 实现 ⊇ 文档（单向）：多出来的每一枚都要登记，不许静默漂移。
    let undocumented: BTreeSet<&str> = UNDOCUMENTED.into_iter().collect();
    let mut implemented = codes(&PROTOCOL_CODES);
    implemented.extend(codes(&STEP_CODES));
    implemented.extend(codes(&KERNEL_CODES));
    implemented.extend(KERNEL_EXEMPT.map(|(code, _)| code));
    let mut documented = protocol;
    documented.extend(step);
    documented.extend(kernel);
    let unregistered: Vec<&&str> = implemented
        .difference(&documented)
        .filter(|code| !undocumented.contains(*code))
        .collect();
    assert!(
        unregistered.is_empty(),
        "实现有、文档没有、也没登记进 `UNDOCUMENTED` 的码：{unregistered:?}"
    );
}

fn assert_documented_is_covered(doc: &BTreeSet<&str>, rows: &BTreeSet<&str>, marker: &str) {
    let uncovered: Vec<&&str> = doc.difference(rows).collect();
    assert!(
        uncovered.is_empty(),
        "文档「{marker}」写了、矩阵里没有触发用例的码：{uncovered:?}"
    );
}

fn codes(rows: &[(&'static str, Probe)]) -> BTreeSet<&'static str> {
    rows.iter().map(|(code, _)| *code).collect()
}

/// 规则面**自有**的码：借码的两枚变体（`InstructionBudget` / `Sim`）不算在内。
fn step_own_codes() -> BTreeSet<&'static str> {
    step_variants()
        .iter()
        .filter_map(|err| match err {
            StepError::InstructionBudget(_) | StepError::Sim(_) => None,
            other => Some(other.code()),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 实现侧全表：两处穷尽 match 是「新增变体编译不过」的落点。
// ---------------------------------------------------------------------------

fn step_variants() -> Vec<StepError> {
    vec![
        StepError::ZeroTicks,
        StepError::TickBudget { ticks: 0 },
        StepError::InstructionBudget(BudgetExhausted { limit: 0 }),
        StepError::Sim(SimError::Unmounted("matrix".to_owned())),
        StepError::NoCommandSurface,
        StepError::UnknownCommand {
            name: "matrix".to_owned(),
        },
        StepError::Refused {
            name: "matrix".to_owned(),
            reason: "matrix".to_owned(),
        },
        StepError::Raised {
            name: "matrix".to_owned(),
            reason: "matrix".to_owned(),
        },
        StepError::CommandValue {
            name: "matrix".to_owned(),
            got: "matrix".to_owned(),
        },
    ]
}

fn count_step_variants(err: &StepError) -> u8 {
    match err {
        StepError::ZeroTicks => 1,
        StepError::TickBudget { .. } => 2,
        StepError::InstructionBudget(_) => 3,
        StepError::Sim(_) => 4,
        StepError::NoCommandSurface => 5,
        StepError::UnknownCommand { .. } => 6,
        StepError::Refused { .. } => 7,
        StepError::Raised { .. } => 8,
        StepError::CommandValue { .. } => 9,
    }
}

fn sim_variants() -> Vec<SimError> {
    vec![
        SimError::Unmounted("matrix".to_owned()),
        SimError::fixed("matrix"),
        SimError::frame("matrix"),
        SimError::format("matrix"),
        SimError::schema("matrix"),
        SimError::entity("matrix"),
        SimError::state("matrix"),
        SimError::sealed("matrix"),
    ]
}

fn count_sim_variants(err: &SimError) -> u8 {
    match err {
        SimError::Unmounted(_) => 1,
        SimError::Fixed(_) => 2,
        SimError::Frame(_) => 3,
        SimError::Format(_) => 4,
        SimError::Schema(_) => 5,
        SimError::Entity(_) => 6,
        SimError::State(_) => 7,
        SimError::Sealed(_) => 8,
    }
}

// ---------------------------------------------------------------------------
// 文档解析：`errors.md` 的码表是唯一事实源。
// ---------------------------------------------------------------------------

const ERRORS_DOC: &str = include_str!("../../../openwiki/contracts/kernel/errors.md");

/// 从 `errors.md` 里抽出某一层的码表首列。
///
/// 只认两件事：小节标题里含 `marker`（如「内核码」）时为当前层，之后以 `| `
/// 开头的行取首列，首列整格是 `\`CODE\`` 才算一枚码。格式走样时取不到码，
/// 于是「文档写了、矩阵没有」会红——宁可红，不要静默漏检。
fn documented_codes(marker: &str) -> BTreeSet<&'static str> {
    let mut inside = false;
    let mut codes = BTreeSet::new();
    for line in ERRORS_DOC.lines() {
        let line = line.trim_end();
        if let Some(title) = line.strip_prefix("## ") {
            inside = title.contains(marker);
            continue;
        }
        if !inside || !line.starts_with("| ") {
            continue;
        }
        let first_cell = line.split('|').nth(1).unwrap_or_default().trim();
        let Some(code) = first_cell
            .strip_prefix('`')
            .and_then(|cell| cell.strip_suffix('`'))
        else {
            continue;
        };
        if !code.is_empty() && !code.contains('`') {
            codes.insert(code);
        }
    }
    codes
}
