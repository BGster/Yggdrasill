//! 能力面装载期闸（台账 D-13）：镜像的 `capabilities` 决定装不装 `world` / `kv`。
//!
//! 断言写在 **modSource 里**（`assert`）：`world` / `ygg.kv` 是不是 `nil` 是脚本
//! 可见面的事实，宿主侧拿到的 `Loaded` 看不出「表装没装」。这也正是本项要的口径——
//! 声明里没有的表，脚本**根本看不见**，而不是看见一张空表。
//!
//! 全部走 [`ygg_host::image`]：`pack.json` 的宿主路径是 `Loaded::from_dir`，那是
//! native 独有的读盘能力；wasm / C 两条绑定只有镜像。镜像这一层对了，三条绑定才
//! 都对（`crates/ygg-host/src/image.rs` 的文件头写了同一句话）。

use std::path::PathBuf;

use ygg_host::image;
use ygg_sandbox::modload::Loaded;

/// 手写一份最小镜像：`manifest` 空串 = 无资源路径（与 `ModBundle::in_memory` 同口径）。
///
/// `capabilities` 传 `None` 就**不写这个键**——那是 v1 镜像的形状，也是本组用例里
/// 「缺省 = 全开」那一条的输入。
fn image_json(mod_source: &str, capabilities: Option<&[&str]>) -> Vec<u8> {
    let mut obj = serde_json::Map::new();
    obj.insert("modSource".into(), serde_json::json!(mod_source));
    obj.insert("manifest".into(), serde_json::json!(""));
    if let Some(caps) = capabilities {
        obj.insert("capabilities".into(), serde_json::json!(caps));
    }
    serde_json::to_vec(&serde_json::Value::Object(obj)).expect("镜像 JSON 应可序列化")
}

/// 装一份镜像，返回结果（失败也允许：有的用例要断言装载失败）。
fn try_load(mod_source: &str, caps: Option<&[&str]>) -> Result<Loaded, String> {
    image::load(&image_json(mod_source, caps))
}

/// 装一份镜像并断言成功（防止「断言写在 Lua 里、装载却被别的原因拒掉」）。
fn load_ok(mod_source: &str, caps: Option<&[&str]>) -> Loaded {
    try_load(mod_source, caps).unwrap_or_else(|err| panic!("装载应当成功，实际：{err}"))
}

// ① 旧镜像（连 `capabilities` 键都没有）：全开。
//
// 这条是兼容性的地基：`hosts/h5/pack.image.js` 与所有已发出去的镜像都没有这个键，
// 读成「全关」会让它们一次全黑。
#[test]
fn absent_capabilities_opens_every_table() {
    let loaded = load_ok(
        r#"
        assert(type(world) == "table", "旧镜像应当有 world")
        assert(type(ygg.kv) == "table", "旧镜像应当有 ygg.kv")
        assert(type(world.kv) == "table", "world.kv 与 ygg.kv 是同一张表")
        "#,
        None,
    );
    assert!(loaded.load_notes().is_empty(), "{:?}", loaded.load_notes());
}

// ② 声明只有 `world`：`kv` 表**不存在**，`world.kv` 也跟着不存在。
//
// `world.kv` 那一行如果还无条件 `raw_get("kv")`，这里不是「多一张表」而是**整包
// 装载失败**（`raw_get::<Table>` 在键缺失时是错误）——所以这一条同时钉死了
// `crates/ygg-sandbox/src/host_api/world/install.rs` 里那个 `with_kv` 分支。
#[test]
fn world_only_leaves_kv_absent() {
    let loaded = load_ok(
        r#"
        assert(type(world) == "table", "world 已声明，应当装上")
        assert(ygg.kv == nil, "kv 未声明，ygg.kv 不该存在")
        assert(world.kv == nil, "kv 未声明，world.kv 不该存在")
        "#,
        Some(&["world"]),
    );
    let notes = loaded.load_notes();
    // 没要 kv 不是异常：诊断行为空。宿主看 `denied()` 就知道闸掉了哪张表。
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(loaded.bundle().capabilities.denied(), ["kv"]);
    assert_eq!(
        loaded.bundle().capabilities.denial_line().as_deref(),
        Some("capability: pack 声明 [world]，未装 [kv]")
    );
}

// ③ 用 kv 的包在 `["world"]` 下**能装载**，但真去写 kv 时报错。
//
// 这是「不装表 ≠ 装载失败」那条口径的活样本：装载期只做「装不装」，用不用得上
// 由运行期决定；报错发生在真实调用点，作者一眼就能定位到自己的那一行。
#[test]
fn kv_using_pack_loads_then_fails_at_the_call_site() {
    let mut loaded = load_ok(
        r#"
        world.component{ name = "hp", kind = "i64" }
        world.seal()
        return {
          commands = {
            touch = function() return ygg.kv.set("k", "v") end,
          },
        }
        "#,
        Some(&["world"]),
    );
    let err = loaded
        .command("touch", "{}")
        .expect_err("kv 未声明，调用点必须报错");
    let text = err.to_string();
    assert!(text.contains("kv"), "错误文本要指向被闸掉的那张表：{text}");
}

// ④ 显式空数组 = 全关：两张表都不装；入口 chunk 再碰它们时，失败文案里带着
// 声明全貌（"capability:" 前缀行）——这是写包的人在 traceback 里看到的唯一线索。
#[test]
fn empty_capabilities_installs_nothing() {
    let loaded = load_ok(
        r#"
        assert(world == nil, "world 未声明，不该装")
        assert(ygg.kv == nil, "kv 未声明，不该装")
        "#,
        Some(&[]),
    );
    assert_eq!(loaded.bundle().capabilities.denied(), ["world", "kv"]);
    assert!(loaded.load_notes().is_empty(), "{:?}", loaded.load_notes());

    // 拿 `[]` 去写一个用 world 的包：装载失败，且第一行就是能力面缺口。
    let err = match try_load(r#"world.component{ name = "hp", kind = "i64" }"#, Some(&[])) {
        Ok(_) => panic!("world 未装，入口 chunk 必须失败"),
        Err(err) => err,
    };
    assert!(
        err.contains("capability: pack 声明 []，未装 [world, kv]"),
        "失败文案要带声明全貌：{err}"
    );
}

// ⑤ 未知名字：装载照常成功（不拒），留一行诊断。
//
// 为什么不在装载期拒：能力名是**向后兼容的输入**，未来版本会多出新的表名；今天的
// 内核读到明天的新名字应当是「这一面我不认识」而不是「这个包装不上」。
#[test]
fn unknown_capability_is_a_note_not_a_failure() {
    let loaded = load_ok(
        r#"
        assert(world == nil, "只有未知名字，world 不该被顺带装上")
        return { }
        "#,
        Some(&["nope"]),
    );
    let notes = loaded.load_notes();
    assert_eq!(notes[0], "capability: nope 未知");
}

// ⑥ 参考包 `packs/example` 只声明 `world`：目录路径与镜像路径装出同一份能力面。
//
// 「行为不变」的证据链：声明单 → 装载后诊断为空（没有缺口）→ 镜像写出的
// `capabilities` 就是 `["world"]` → 镜像再装一遍还是 `["world"]`。
#[test]
fn reference_pack_declares_world_only_and_survives_the_image() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/example");
    let loaded = Loaded::from_dir(&dir).expect("参考包应装载");
    assert_eq!(loaded.bundle().capabilities.granted(), vec!["world"]);
    assert!(loaded.load_notes().is_empty(), "{:?}", loaded.load_notes());

    let text = image::to_image(&loaded).expect("镜像应可生成");
    let value: serde_json::Value = serde_json::from_str(&text).expect("镜像应是合法 JSON");
    assert_eq!(value["capabilities"], serde_json::json!(["world"]));

    let reloaded = image::load(text.as_bytes()).expect("镜像应可装载");
    assert_eq!(reloaded.bundle().capabilities.granted(), vec!["world"]);
    assert!(
        reloaded.load_notes().is_empty(),
        "{:?}",
        reloaded.load_notes()
    );
}
