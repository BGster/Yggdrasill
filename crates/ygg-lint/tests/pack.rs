//! `--pack` 整包检查回归（r3）：声明形状、模块路径/名字、依赖图（缺失 / 未登记 /
//! 非法名 / 循环 / 不可达）、上限。
//!
//! 读盘由测试注入（内存表），因此这里不碰文件系统——与 `ygg-lint` 的 lib 纪律
//! 一致（零 IO），也让每个反例只差几行源码。

use ygg_lint::diagnostic::{code, Severity};
use ygg_lint::pack::{lint_pack, PackOutcome, PackReport};
use ygg_lint::Diagnostic;

/// 内存文件表 → 检查结果（`pack.json` 单独给：它是声明入口，不是模块）。
fn check(pack: &str, files: &[(&str, &str)]) -> PackReport {
    let files: Vec<(String, String)> = files
        .iter()
        .map(|(path, source)| ((*path).to_owned(), (*source).to_owned()))
        .collect();
    check_owned(pack, files)
}

/// 同上，但文件表是拥有所有权的（长链条反例要现拼源码）。
fn check_owned(pack: &str, files: Vec<(String, String)>) -> PackReport {
    match lint_pack("pack.json", pack, |relative| {
        files
            .iter()
            .find(|(path, _)| path == relative)
            .map(|(_, source)| source.clone())
    }) {
        PackOutcome::Modules(report) => report,
        PackOutcome::SingleFile => panic!("expected a code section"),
    }
}

fn codes(diagnostics: &[Diagnostic]) -> Vec<&'static str> {
    diagnostics.iter().map(|d| d.code).collect()
}

fn only<'a>(report: &'a PackReport, wanted: &str) -> &'a Diagnostic {
    let found: Vec<&Diagnostic> = report
        .diagnostics
        .iter()
        .filter(|d| d.code == wanted)
        .collect();
    assert_eq!(
        found.len(),
        1,
        "expected exactly one {wanted}, got {:?}",
        report.diagnostics
    );
    found[0]
}

/// `code` 段字面量（`entry` + 模块清单）。
fn pack_json(entry: &str, modules: &[&str]) -> String {
    let modules = modules
        .iter()
        .map(|path| format!("\"{path}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{\"code\": {{\"entry\": \"{entry}\", \"modules\": [{modules}]}}}}")
}

#[test]
fn mod_without_code_section_is_single_file_not_an_error() {
    let pack = r#"{"schemaVersion": 1, "entries": [], "schemaFiles": []}"#;
    match lint_pack("pack.json", pack, |_| None) {
        PackOutcome::SingleFile => {}
        PackOutcome::Modules(report) => panic!("a missing code section is not a check: {report:?}"),
    }
}

#[test]
fn clean_multi_file_mod_has_no_diagnostics() {
    let report = check(
        &pack_json("mod.lua", &["src/util.lua"]),
        &[
            (
                "mod.lua",
                "local util = require(\"src.util\")\nreturn util\n",
            ),
            ("src/util.lua", "return { text = \"x\" }\n"),
        ],
    );
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert_eq!(report.modules, 1);
    assert_eq!(report.max_depth, 1);
    assert!(report.total_bytes > 0);
}

#[test]
fn declared_module_without_a_file_is_reported() {
    let report = check(
        &pack_json("mod.lua", &["src/gone.lua"]),
        &[("mod.lua", "return require(\"src.gone\")\n")],
    );
    let diagnostic = only(&report, code::MOD_MISSING);
    assert_eq!(diagnostic.file, "src/gone.lua");
    assert_eq!(diagnostic.severity, Severity::Error);
    // 同一份声明不再叠一条「不可达」（同一问题的回声）。
    assert_eq!(codes(&report.diagnostics), vec![code::MOD_MISSING]);
}

#[test]
fn illegal_module_path_in_the_declaration_is_reported() {
    // 文件名段含点 → 与 src/a/b.lua 撞同一个点分名（解析面拒绝）。
    let report = check(
        &pack_json("mod.lua", &["src/a.b.lua"]),
        &[("mod.lua", "return nil\n"), ("src/a.b.lua", "return {}\n")],
    );
    let diagnostic = only(&report, code::MOD_NAME);
    assert_eq!(diagnostic.file, "pack.json");
    assert!(
        diagnostic.message.contains("src/a.b.lua"),
        "{}",
        diagnostic.message
    );
}

#[test]
fn illegal_require_name_points_at_the_call_site() {
    // 路径形态的 require：装载期会被名字校验拒绝，lint 给正确写法。
    let report = check(
        &pack_json("mod.lua", &["src/util.lua"]),
        &[
            ("mod.lua", "local u = require(\"src/util\")\nreturn u\n"),
            ("src/util.lua", "return {}\n"),
        ],
    );
    let diagnostic = only(&report, code::MOD_NAME);
    assert_eq!(diagnostic.file, "mod.lua");
    assert_eq!(diagnostic.line, 1);
    assert!(
        diagnostic.fix.contains("src.util"),
        "fix must suggest the dotted form: {}",
        diagnostic.fix
    );
}

#[test]
fn undeclared_require_target_is_reported_with_line() {
    let report = check(
        &pack_json("mod.lua", &["src/util.lua"]),
        &[
            (
                "mod.lua",
                "local u = require(\"src.util\")\n\nlocal n = require(\"src.nowhere\")\nreturn u\n",
            ),
            ("src/util.lua", "return {}\n"),
        ],
    );
    let diagnostic = only(&report, code::MOD_UNDECLARED);
    assert_eq!(diagnostic.file, "mod.lua");
    assert_eq!(diagnostic.line, 3);
    assert!(
        diagnostic.fix.contains("src/nowhere.lua"),
        "fix must name the declaration to add: {}",
        diagnostic.fix
    );
}

#[test]
fn cycle_chain_matches_the_loader_wording() {
    let report = check(
        &pack_json("mod.lua", &["src/a.lua", "src/b.lua"]),
        &[
            ("mod.lua", "return require(\"src.a\")\n"),
            ("src/a.lua", "return require(\"src.b\")\n"),
            ("src/b.lua", "return require(\"src.a\")\n"),
        ],
    );
    let diagnostic = only(&report, code::MOD_CYCLE);
    assert!(
        diagnostic
            .message
            .contains("circular require: src.a -> src.b -> src.a"),
        "chain text must come from LoadStack: {}",
        diagnostic.message
    );
    // 定位在闭环的那条边上（b 的 require a），不是入口。
    assert_eq!(diagnostic.file, "src/b.lua");
    assert_eq!(diagnostic.line, 1);
}

#[test]
fn unreachable_module_is_not_reported() {
    // `YGG-MOD-UNUSED` 随事件层退役（M1-E）：死模块只是「多登记了一份字节」，
    // 装载期照样登记、照样不装载，没有可观测差异——逐条提示它噪音大于收益。
    let report = check(
        &pack_json("mod.lua", &["src/util.lua", "src/unused.lua"]),
        &[
            ("mod.lua", "return require(\"src.util\")\n"),
            ("src/util.lua", "return {}\n"),
            ("src/unused.lua", "return {}\n"),
        ],
    );
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
}

#[test]
fn duplicate_declaration_and_entry_overlap_are_rejected() {
    let duplicate = check(
        &pack_json("mod.lua", &["src/a.lua", "src/a.lua"]),
        &[("mod.lua", "return nil\n"), ("src/a.lua", "return {}\n")],
    );
    assert_eq!(only(&duplicate, code::PACK_DECL).severity, Severity::Error);

    let overlap = check(
        &pack_json("mod.lua", &["mod.lua"]),
        &[("mod.lua", "return nil\n")],
    );
    assert!(
        only(&overlap, code::PACK_DECL).message.contains("mod.lua"),
        "{:?}",
        overlap.diagnostics
    );
}

#[test]
fn missing_entry_and_missing_modules_field_are_reported() {
    let missing_entry = check(r#"{"code": {"modules": []}}"#, &[]);
    assert!(only(&missing_entry, code::PACK_DECL)
        .message
        .contains("entry"));

    let missing_modules = check(r#"{"code": {"entry": "mod.lua"}}"#, &[("mod.lua", "")]);
    assert!(only(&missing_modules, code::PACK_DECL)
        .message
        .contains("modules"));
}

#[test]
fn too_many_modules_is_a_budget_error() {
    let paths: Vec<String> = (0..=ygg_modules::MAX_MODULES)
        .map(|index| format!("src/m{index}.lua"))
        .collect();
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let files: Vec<(&str, &str)> = std::iter::once(("mod.lua", "return nil\n"))
        .chain(paths.iter().map(|path| (path.as_str(), "return {}\n")))
        .collect();
    let report = check(&pack_json("mod.lua", &refs), &files);
    let limit = only(&report, code::MOD_BUDGET);
    assert!(
        limit
            .message
            .contains(&ygg_modules::MAX_MODULES.to_string()),
        "{}",
        limit.message
    );
}

#[test]
fn syntax_error_in_a_module_carries_its_path_and_line() {
    let report = check(
        &pack_json("mod.lua", &["src/broken.lua"]),
        &[
            ("mod.lua", "return require(\"src.broken\")\n"),
            ("src/broken.lua", "local x = 1\nlocal y = \nreturn x\n"),
        ],
    );
    let diagnostic = only(&report, code::PARSE);
    assert_eq!(diagnostic.file, "src/broken.lua");
    assert_eq!(diagnostic.severity, Severity::Error);
    assert!(diagnostic.line >= 2, "line must point into the module");
}

#[test]
fn modules_are_parsed_independently_so_locals_do_not_leak() {
    // a.lua 的顶层 `local secret` 在 b.lua 里不可见（Lua 的 chunk 边界）。
    // 若 lint 把模块拼接成一份源码，"secret" 就会在 b.lua 里可解析——
    // 独立 parse 保证静态结论与装载期一致。
    let report = check(
        &pack_json("mod.lua", &["src/a.lua", "src/b.lua"]),
        &[
            (
                "mod.lua",
                "local a = require(\"src.a\")\nlocal b = require(\"src.b\")\nreturn a, b\n",
            ),
            ("src/a.lua", "local secret = 1\nreturn secret\n"),
            ("src/b.lua", "return secret\n"),
        ],
    );
    assert!(
        report.diagnostics.is_empty(),
        "独立 parse 下 b.lua 引用未定义全局是合法 Lua：{:?}",
        report.diagnostics
    );
}

#[test]
fn chain_deeper_than_the_load_limit_is_reported() {
    // 装载器按 MAX_DEPTH 显式判栈（不靠栈溢出兜底）：超过就拒。
    let depth = ygg_modules::MAX_DEPTH + 1;
    let name = |index: usize| format!("src.m{index}");
    let path = |index: usize| format!("src/m{index}.lua");
    let requires_next = |index: usize| {
        if index + 1 < depth {
            format!("return require(\"{}\")\n", name(index + 1))
        } else {
            "return {}\n".to_owned()
        }
    };

    let paths: Vec<String> = (0..depth).map(path).collect();
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let mut files: Vec<(String, String)> = vec![(
        "mod.lua".to_owned(),
        format!("return require(\"{}\")\n", name(0)),
    )];
    for index in 0..depth {
        files.push((path(index), requires_next(index)));
    }

    let report = check_owned(&pack_json("mod.lua", &refs), files);
    let diagnostic = only(&report, code::MOD_BUDGET);
    assert!(
        diagnostic.message.contains("require depth exceeded"),
        "depth rejection must come from the loader's wording: {}",
        diagnostic.message
    );
    assert_eq!(diagnostic.line, 1);
}

// ---------------------------------------------------------------------------
// YGG-MOD-EFFECT（L1 主防线）：模块 chunk 顶层不得触碰有副作用的 host API
//
// 判定口径与装载期影子表共用 `ygg_modules::effects`（清单只有一份）：下面的
// 「共享清单逐条驱动」用例就是这条纪律的可执行版本——内核加一个禁止成员，
// 它自动覆盖，lint 侧不需要同步改测试。
// ---------------------------------------------------------------------------

/// 模块源码 + 一个干净入口（入口只 require 并调用 install）。
fn effect_report(module_source: &str) -> PackReport {
    check(
        &pack_json("mod.lua", &["src/util.lua"]),
        &[
            (
                "mod.lua",
                "local util = require(\"src.util\")\nreturn util.install()\n",
            ),
            ("src/util.lua", module_source),
        ],
    )
}

#[test]
fn module_top_level_effect_call_is_reported_with_position() {
    let report = effect_report(
        "local util = {}\n\
         \n\
         ygg.kv.set(\"probe\", 1)\n\
         \n\
         return util\n",
    );
    let diagnostic = only(&report, code::MOD_EFFECT);
    assert_eq!(diagnostic.file, "src/util.lua");
    assert_eq!(diagnostic.line, 3);
    assert_eq!(diagnostic.column, 1);
    assert_eq!(diagnostic.severity, Severity::Error);
    // 文案要同时说清「做了什么」（顶层调用 ygg.kv.set）/「为什么」（装载期写状态
    // 既不进帧也不进档，还随 require 顺序变化）。
    assert!(
        diagnostic.message.contains("`ygg.kv.set`"),
        "message must name what was touched: {}",
        diagnostic.message
    );
    assert!(
        diagnostic.message.contains("既不进世界帧也不进存档"),
        "message must explain why: {}",
        diagnostic.message
    );
    // 「该怎么做」必须是 `M.install(deps)` 形态（不是「别这么写」）。
    assert!(
        diagnostic.fix.contains("M.install(deps)"),
        "fix must point at the install form: {}",
        diagnostic.fix
    );
}

#[test]
fn effect_inside_a_function_body_is_allowed() {
    // 这正是官方写法：模块只导出，注册集中在 install 里由入口调用。
    // 三类函数节点都要把深度算进去（声明 / local function / 匿名函数）。
    let report = effect_report(
        "local util = {}\n\
         \n\
         function util.install(deps)\n\
         \x20 ygg.kv.set(\"k\", 1)\n\
         \x20 local bytes = ygg.codec.sha256(\"x\")\n\
         end\n\
         \n\
         local function helper()\n\
         \x20 ygg.kv.set(\"k\", 2)\n\
         end\n\
         \n\
         local install_alias = function()\n\
         \x20 ygg.kv.set(\"k\", 3)\n\
         end\n\
         \n\
         return util\n",
    );
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
}

#[test]
fn entry_is_exempt_from_the_effect_rule() {
    // 入口就是装配清单：顶层建组件 / 生成实体 / 写 kv 是它的职责。
    let report = check(
        &pack_json("mod.lua", &["src/util.lua"]),
        &[
            (
                "mod.lua",
                "local util = require(\"src.util\")\n\
                 world.component{ name = \"hp\", kind = \"i64\" }\n\
                 ygg.kv.set(\"probe\", 1)\n\
                 return util\n",
            ),
            ("src/util.lua", "return { install = function() end }\n"),
        ],
    );
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
}

#[test]
fn reference_and_bracket_forms_are_reported() {
    // 取引用也算（顶层拿到写入口的下一步必然是写状态）；
    // 字符串下标形态与点形态同一判定（`ygg["kv"]["set"]` 在 AST 上同形）。
    let report = effect_report(
        "local util = {}\n\
         local write = ygg.kv.set\n\
         local write_bracket = ygg[\"kv\"][\"set\"]\n\
         return util\n",
    );
    let hits: Vec<&Diagnostic> = report
        .diagnostics
        .iter()
        .filter(|d| d.code == code::MOD_EFFECT)
        .collect();
    assert_eq!(hits.len(), 2, "{:?}", report.diagnostics);
    // 两条都定位到取引用的那一行，不是整条语句。
    assert_eq!(hits[0].line, 2);
    assert!(
        hits[0].message.contains("取用"),
        "reference form must read as a reference, not a call: {}",
        hits[0].message
    );
    assert_eq!(hits[1].line, 3);
    assert!(
        hits[1].message.contains("`ygg.kv.set`"),
        "{}",
        hits[1].message
    );
}

#[test]
fn pure_reads_and_unlisted_members_stay_allowed() {
    // 顶层允许的读面（effects::PURE_READ_*）+ 未列入禁止面的值字段。
    let report = effect_report(
        "local util = {}\n\
         local texts = ygg.data(\"ygg:scene/texts\")\n\
         local stage = ygg.kv.get(\"stage\")\n\
         local digest = ygg.codec.sha256(\"x\")\n\
         local version = ygg.stdlib_version\n\
         return util\n",
    );
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
}

#[test]
fn kv_delete_is_reported_at_the_module_top_level_while_keys_stays_allowed() {
    // `delete` 是新的**写**面：它与 `set` 共用 `effects::BANNED_TABLE_MEMBERS`，
    // 所以 lint 自动跟上（下面 `every_name_in_the_shared_ban_list_is_reported`
    // 也会逐条驱动它）。`keys` 只读，顶层调用合法——两条一起钉，免得后来者
    // 把遍历当成写面一起禁掉。
    let report = effect_report(
        "local util = {}\n\
         ygg.kv.delete(\"stage\")\n\
         local names = ygg.kv.keys(\"ai.\")\n\
         return util\n",
    );
    let diagnostic = only(&report, code::MOD_EFFECT);
    assert_eq!(diagnostic.line, 2);
    assert!(
        diagnostic.message.contains("`ygg.kv.delete`"),
        "message must name what was touched: {}",
        diagnostic.message
    );
}

#[test]
fn every_name_in_the_shared_ban_list_is_reported() {
    use ygg_modules::effects;

    // 禁令表在 M1-E 收窄到 `kv.set` 一条：直接成员面为空，子表面不能空——
    // 否则下面两个循环会「全部跳过」而静默通过。
    assert!(effects::BANNED_CALLS.is_empty());
    assert!(!effects::BANNED_TABLE_MEMBERS.is_empty());

    for &name in effects::BANNED_CALLS {
        let report = effect_report(&format!("ygg.{name}(1)\n"));
        let diagnostic = only(&report, code::MOD_EFFECT);
        assert_eq!(diagnostic.line, 1);
        assert!(
            diagnostic.message.contains(&format!("`ygg.{name}`")),
            "{}",
            diagnostic.message
        );
    }
    for &(table, member) in effects::BANNED_TABLE_MEMBERS {
        // 统一走括号形态：点形态与括号形态本是同一条静态路径
        // （`ygg["kv"]["set"]` 与 `ygg.kv.set` 在 AST 上同形）。
        let report = effect_report(&format!("ygg.{table}[\"{member}\"](1)\n"));
        let diagnostic = only(&report, code::MOD_EFFECT);
        assert!(
            diagnostic
                .message
                .contains(&format!("`ygg.{table}.{member}`")),
            "{}",
            diagnostic.message
        );
    }
    for &name in effects::PURE_READ_CALLS {
        let report = effect_report(&format!("ygg.{name}()\n"));
        assert!(
            report.diagnostics.is_empty(),
            "ygg.{name} 是纯读面，不该报：{:?}",
            report.diagnostics
        );
    }
    for &(table, member) in effects::PURE_READ_TABLE_MEMBERS {
        let report = effect_report(&format!("ygg.{table}[\"{member}\"]()\n"));
        assert!(
            report.diagnostics.is_empty(),
            "ygg.{table}.{member} 是纯读面，不该报：{:?}",
            report.diagnostics
        );
    }
}

#[test]
fn alias_escape_is_not_tracked_by_the_ast_walk() {
    // 已知局限（**不是**遗漏）：`local y = ygg` 之后静态不可判 `y` 就是 ygg。
    // 运行时影子表是这一层的兜底——模块执行期间 `ygg.kv.set` 已被换成拒绝桩，
    // 别名拿到的是同一张表上的同一个桩，装载期仍会失败。
    let report =
        effect_report("local util = {}\nlocal y = ygg\ny.kv.set(\"probe\", 1)\nreturn util\n");
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
}

#[test]
fn dynamic_index_is_truncated_instead_of_guessed() {
    // 动态下标（`ygg[key]`，key 非字面量）静态不可判：路径在截断处停下，
    // 不把后续段拼到一个**错的**前缀上（那会把「不知道」伪装成「知道」，
    // 既可能漏报也可能误报）。运行时影子表兜底。
    let report = effect_report(
        "local util = {}\nlocal key = \"kv\"\nlocal use = ygg[key].set\nreturn util\n",
    );
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
}
