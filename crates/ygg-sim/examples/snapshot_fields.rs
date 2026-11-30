//! 快照二进制布局的**单一来源** → `hosts/h5/snapshot-fields.js` 与
//! `hosts/godot/project/snapshot_fields.gd`（D-25；后缀决定输出方言）。
//!
//! 布局定义在 `crates/ygg-sim/src/canonical.rs`（`MAGIC` / `FMT_VERSION`）与
//! `crates/ygg-sim/src/snapshot.rs`（字段序）；这里只把这些常量摊平成 JS 表，避免
//! 宿主侧手抄偏移。生成物里没有「推导」，改布局必须改内核再重生成——CI 的
//! `--check` 就是这条约束。
//!
//! ```bash
//! cargo run -q --example snapshot_fields -p ygg-sim -- hosts/h5/snapshot-fields.js
//! cargo run -q --example snapshot_fields -p ygg-sim -- hosts/godot/project/snapshot_fields.gd
//! cargo run -q --example snapshot_fields -p ygg-sim -- --check <上述任一路径>
//! ```

use std::fs;
use std::process::exit;

use ygg_sim::canonical::{FMT_VERSION, MAGIC};
use ygg_sim::component::AttrType;

fn generate_js() -> String {
    let magic = MAGIC
        .iter()
        .map(|byte| byte.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let tags = [
        ("number", AttrType::Number { frac_bits: 0 }),
        ("string", AttrType::Str),
        ("boolean", AttrType::Bool),
        ("ref", AttrType::Ref),
        ("tag", AttrType::Tag),
        ("f64Bits", AttrType::F64Bits),
    ]
    .iter()
    .map(|(name, ty)| format!("{name}: {}", ty.wire_tag()))
    .collect::<Vec<_>>()
    .join(", ");

    format!(
        "// 生成物，勿手改：cargo run -q --example snapshot_fields -p ygg-sim -- hosts/h5/snapshot-fields.js\n\
         // 布局定义在 crates/ygg-sim/src/{{canonical,snapshot}}.rs。\n\
         export const SNAPSHOT = Object.freeze({{\n\
         \x20 magic: Object.freeze([{magic}]),\n\
         \x20 fmtVersion: {FMT_VERSION},\n\
         \x20 flags: 0,\n\
         \x20 fixed: Object.freeze({{\n\
         \x20   tick: 8,\n\
         \x20   nextEntity: 8,\n\
         \x20   count: 4,\n\
         \x20   compNameLen: 2,\n\
         \x20   compType: 1,\n\
         \x20   compFracBits: 1,\n\
         \x20   resPair: 16,\n\
         \x20   rngSeed: 8,\n\
         \x20   rngWords: 16,\n\
         \x20   archCompCount: 2,\n\
         \x20   archCompIdx: 2,\n\
         \x20   archRows: 4,\n\
         \x20   entityId: 8,\n\
         \x20   bytesLen: 4,\n\
         \x20 }}),\n\
         \x20 typeTag: Object.freeze({{ {tags} }}),\n\
         \x20 column: Object.freeze({{\n\
         \x20   1: Object.freeze({{ fixed: 8 }}),\n\
         \x20   2: Object.freeze({{ fixed: 0, lenPrefix: 4 }}),\n\
         \x20   3: Object.freeze({{ fixed: 1 }}),\n\
         \x20   4: Object.freeze({{ fixed: 8 }}),\n\
         \x20   5: Object.freeze({{ fixed: 0 }}),\n\
         \x20   6: Object.freeze({{ fixed: 8 }}),\n\
         \x20 }}),\n\
         }});\n"
    )
}

/// GDScript 方言：同一组常量，给第二宿主（Godot）用，避免它手抄偏移。
fn generate_gd() -> String {
    let magic = MAGIC
        .iter()
        .map(|byte| byte.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let tags = [
        ("number", AttrType::Number { frac_bits: 0 }),
        ("string", AttrType::Str),
        ("boolean", AttrType::Bool),
        ("ref", AttrType::Ref),
        ("tag", AttrType::Tag),
        ("f64Bits", AttrType::F64Bits),
    ]
    .iter()
    .map(|(name, ty)| format!("\"{name}\": {}", ty.wire_tag()))
    .collect::<Vec<_>>()
    .join(", ");

    format!(
        "# 生成物，勿手改：cargo run -q --example snapshot_fields -p ygg-sim -- hosts/godot/project/snapshot_fields.gd\n\
         # 布局定义在 crates/ygg-sim/src/{{canonical,snapshot}}.rs。\n\
         const MAGIC: Array[int] = [{magic}]\n\
         const FMT_VERSION := {FMT_VERSION}\n\
         const FLAGS := 0\n\
         const FIXED := {{\n\
         \t\"tick\": 8,\n\
         \t\"nextEntity\": 8,\n\
         \t\"count\": 4,\n\
         \t\"compNameLen\": 2,\n\
         \t\"compType\": 1,\n\
         \t\"compFracBits\": 1,\n\
         \t\"resPair\": 16,\n\
         \t\"rngSeed\": 8,\n\
         \t\"rngWords\": 16,\n\
         \t\"archCompCount\": 2,\n\
         \t\"archCompIdx\": 2,\n\
         \t\"archRows\": 4,\n\
         \t\"entityId\": 8,\n\
         \t\"bytesLen\": 4,\n\
         }}\n\
         const TYPE_TAG := {{ {tags} }}\n\
         const COLUMN := {{\n\
         \t1: {{\"fixed\": 8}},\n\
         \t2: {{\"fixed\": 0, \"lenPrefix\": 4}},\n\
         \t3: {{\"fixed\": 1}},\n\
         \t4: {{\"fixed\": 8}},\n\
         \t5: {{\"fixed\": 0}},\n\
         \t6: {{\"fixed\": 8}},\n\
         }}\n"
    )
}

fn generate(target: &str) -> String {
    if target.ends_with(".gd") {
        generate_gd()
    } else {
        generate_js()
    }
}

fn main() {
    let mut target: Option<String> = None;
    let mut check = false;
    for arg in std::env::args().skip(1) {
        if arg == "--check" {
            check = true;
        } else {
            target = Some(arg);
        }
    }
    let Some(target) = target else {
        eprintln!("用法：snapshot_fields <输出路径> [--check]");
        exit(2);
    };
    let text = generate(&target);
    if check {
        match fs::read_to_string(&target) {
            Ok(existing) if existing == text => println!("ok: {target}（{} 字节）", text.len()),
            Ok(_) => {
                eprintln!("生成物与内核布局不一致：{target}（跑一次生成器）");
                exit(1);
            }
            Err(err) => {
                eprintln!("读不到 {target}：{err}");
                exit(1);
            }
        }
        return;
    }
    if let Err(err) = fs::write(&target, &text) {
        eprintln!("写不进 {target}：{err}");
        exit(1);
    }
    println!("写出 {target}（{} 字节）", text.len());
}
