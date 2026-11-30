//! `ygg.kv.delete` / `ygg.kv.keys` 的 Lua 端 e2e：删键返回值、`revision` 口径、
//! 千键遍历序、前缀边界。
//!
//! 断言以**Lua 侧可见的东西**为准（`delete` 的返回值、`get` 的读回、`keys` 的
//! 元素与顺序）；`revision` 是宿主侧事实，从 `HostApi::kv()` 现取。
//!
//! 为什么单独钉住排序：`keys` 的过滤与保序**都在 Rust 侧**（`BTreeMap` 迭代序 =
//! UTF-8 字节序），Lua 侧再 `table.sort` 一次会走 `strcoll`、受 locale 影响，
//! native 与 wasm 因此分叉。本文件的期望序在 Rust 侧独立算出，不引用实现。

use std::cell::RefCell;
use std::rc::Rc;

use mlua::Table;
use ygg_core::kv::KvStore;
use ygg_sandbox::capability::Capabilities;
use ygg_sandbox::host_api::{self, HostApi, HostHandles};
use ygg_sandbox::sandbox::Sandbox;
use ygg_sim::sim::Sim;

/// 装一个「真宿主面 + 已挂载内核」的沙箱（与 `world_facade` 同构：`restore`
/// 用例要走真 `Sim`，所以内核必须挂上）。
fn fixture(seed: u64) -> (Sandbox, HostApi) {
    let sandbox = Sandbox::new().expect("沙箱构造");
    let api = host_api::install(
        sandbox.lua(),
        HostHandles::new(Rc::new(RefCell::new(KvStore::new()))),
        sandbox.sim_handle(),
        &Capabilities::all(),
    )
    .expect("host API 必须可装");
    api.set_sim(Some(Box::new(Sim::new(seed))));
    (sandbox, api)
}

/// 跑一段 Lua 并取回它的表（脚本自身必须以 `return { ... }` 收尾）。
fn run(sandbox: &Sandbox, script: &str) -> Table {
    sandbox
        .lua()
        .load(script)
        .eval::<Table>()
        .expect("Lua 脚本必须跑通")
}

fn text(table: &Table, key: &str) -> String {
    table.get::<String>(key).expect("字段必须是字符串")
}

/// 只执行、不求返回值（写 KV 的脚手架：脚本没有 `return`，不能走 [`run`]）。
fn exec(sandbox: &Sandbox, script: &str) {
    sandbox.lua().load(script).exec().expect("Lua 脚本必须跑通")
}

/// 把返回表里的一个数组字段读成 `Vec<String>`（1 基序列，顺序原样）。
fn list(table: &Table, key: &str) -> Vec<String> {
    table.get::<Vec<String>>(key).expect("字段必须是字符串数组")
}

/// Rust 字符串 → Lua 短字符串字面量（只转义引号 / 反斜杠 / 换行；键里会出现
/// 多字节字符，必须原样留在 UTF-8 里）。
fn lua_str(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

#[test]
fn delete_returns_the_old_value_and_the_key_is_gone() {
    let (sandbox, _api) = fixture(1);
    let out = run(
        &sandbox,
        r#"
ygg.kv.set("gold", 30)
ygg.kv.set("flag", false)
return {
  gold = ygg.kv.delete("gold"),
  gold_after = tostring(ygg.kv.get("gold")),
  flag = tostring(ygg.kv.delete("flag")),
  flag_after = tostring(ygg.kv.get("flag")),
  missing = tostring(ygg.kv.delete("never")),
}
"#,
    );
    assert_eq!(out.get::<i64>("gold").expect("旧值"), 30);
    assert_eq!(text(&out, "gold_after"), "nil");
    // `false` 是合法存储值：返回 bool 就分不出「删掉一个 false」与「本来没有」。
    assert_eq!(text(&out, "flag"), "false", "删除必须返回被删值本身");
    assert_eq!(text(&out, "flag_after"), "nil");
    assert_eq!(text(&out, "missing"), "nil", "未命中 = nil");
}

#[test]
fn deleting_a_missing_key_leaves_revision_alone() {
    let (sandbox, api) = fixture(1);
    exec(&sandbox, "ygg.kv.set(\"gold\", 30)");
    let before = api.kv().borrow().revision();

    let out = run(
        &sandbox,
        "return { gone = tostring(ygg.kv.delete(\"never\")) }",
    );
    assert_eq!(text(&out, "gone"), "nil");
    assert_eq!(
        api.kv().borrow().revision(),
        before,
        "未命中的删除没有改变任何状态，不能推进 revision"
    );

    exec(&sandbox, "ygg.kv.delete(\"gold\")");
    assert_eq!(
        api.kv().borrow().revision(),
        before + 1,
        "命中才推进 revision（与 remove 的口径一致）"
    );
}

#[test]
fn delete_then_rewriting_the_same_value_bumps_revision_exactly_once() {
    let (sandbox, api) = fixture(1);
    exec(&sandbox, "ygg.kv.set(\"gold\", 30)");
    let after_first_set = api.kv().borrow().revision();

    exec(&sandbox, "ygg.kv.delete(\"gold\")");
    assert_eq!(api.kv().borrow().revision(), after_first_set + 1);

    // 删掉之后同值写回是**真变更**（不是幂等写）——恰 +1。
    exec(&sandbox, "ygg.kv.set(\"gold\", 30)");
    assert_eq!(api.kv().borrow().revision(), after_first_set + 2);

    // 再写一次同值：幂等，不计（钉住 set 的口径没被 delete 改动）。
    exec(&sandbox, "ygg.kv.set(\"gold\", 30)");
    assert_eq!(api.kv().borrow().revision(), after_first_set + 2);
}

#[test]
fn empty_prefix_and_no_prefix_are_the_same_call() {
    let (sandbox, _api) = fixture(1);
    let names = ["a", "A", "ai", "ai.", "ai.β", "zeta", ""];
    let mut script = String::new();
    for (i, name) in names.iter().enumerate() {
        script.push_str(&format!("ygg.kv.set({}, {})\n", lua_str(name), i));
    }
    script.push_str(
        r#"
local all = ygg.kv.keys()
local empty = ygg.kv.keys("")
local same = (#all == #empty)
for i = 1, #all do
  if all[i] ~= empty[i] then same = false end
end
return { same = same, all = all }
"#,
    );
    let out = run(&sandbox, &script);
    assert!(
        out.get::<bool>("same").expect("布尔字段"),
        "keys() 与 keys(\"\") 必须逐元素相等"
    );
    let all = list(&out, "all");
    assert_eq!(all.len(), names.len(), "空前缀 = 全集，一个键都不能漏");
    // 期望序独立算：Rust `str` 的 Ord 就是 UTF-8 字节序，与 `BTreeMap` 同一序。
    let mut expected: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
    expected.sort();
    assert_eq!(all, expected);
}

#[test]
fn a_thousand_wild_keys_come_back_in_byte_order_and_survive_restore() {
    // 千键 + 边界样本：大小写（'A'(0x41) < 'a'(0x61)）、前缀与被前缀
    // （"ai" / "ai."）、多字节（"β" = 0xCE 0xB2，排在全部 ASCII 之后）。
    let mut keys: Vec<String> = ["a", "A", "ai.", "ai.β", "ai", "AI", "ai..", "a.b"]
        .iter()
        .map(|k| (*k).to_owned())
        .collect();
    for i in 0..992 {
        keys.push(format!("k/{i:04}"));
    }
    assert_eq!(keys.len(), 1000);

    // 确定性乱序（LCG）：插入序与字典序无关，才测得出「返回序 ≠ 插入序」。
    let mut order = keys.clone();
    let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
    for i in (1..order.len()).rev() {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let j = (rng >> 33) as usize % (i + 1);
        order.swap(i, j);
    }
    assert_ne!(order, keys, "乱序必须真的打乱，否则用例测不到排序");

    let mut script = String::new();
    for (i, key) in order.iter().enumerate() {
        script.push_str(&format!("ygg.kv.set({}, {})\n", lua_str(key), i));
    }
    script.push_str("return { all = ygg.kv.keys() }\n");

    let mut expected = keys.clone();
    expected.sort();

    let (mut sandbox, _api) = fixture(1);
    assert_eq!(list(&run(&sandbox, &script), "all"), expected);

    // KV 不进快照：restore 只换世界状态，不动 KV（同一进程内它既不回滚也不清空；
    // 换进程装载存档时 KV 自然是空的装载期态）。顺序因此必须原样还在。
    let frame = sandbox.snapshot().expect("挂载内核后必须能快照");
    sandbox.restore(&frame).expect("快照必须可恢复");
    assert_eq!(
        list(&run(&sandbox, "return { all = ygg.kv.keys() }"), "all"),
        expected,
        "restore 不碰 KV，遍历序必须与恢复前一致"
    );
}

#[test]
fn prefix_is_a_byte_prefix_not_a_segment_match() {
    let (sandbox, _api) = fixture(1);
    let out = run(
        &sandbox,
        r#"
for i, name in ipairs({ "ai", "ai.", "ai.x", "a", "A" }) do
  ygg.kv.set(name, i)
end
return {
  dotted = ygg.kv.keys("ai."),
  bare = ygg.kv.keys("ai"),
  none = ygg.kv.keys("b"),
}
"#,
    );
    assert_eq!(
        list(&out, "dotted"),
        ["ai.", "ai.x"],
        "`ai.` 不能匹配 `ai`（前缀是字节前缀，但没有回退路径）"
    );
    assert_eq!(
        list(&out, "bare"),
        ["ai", "ai.", "ai.x"],
        "`ai` 是字节前缀，`ai` 与 `ai.` 都命中"
    );
    assert!(list(&out, "none").is_empty(), "无命中必须是空表，不是 nil");
}
