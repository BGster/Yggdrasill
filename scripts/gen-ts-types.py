#!/usr/bin/env python3
"""把 `packages/schema/protocol/ygg-1.schema.json` 生成成 TypeScript 声明。

自研而不是 `json-schema-to-typescript`：schema 只用到六种构造，生成器不到 200 行；
引 npm 要在 CI 里多一条 node 链路和一个 lock 文件。

    python3 scripts/gen-ts-types.py            # 写入
    python3 scripts/gen-ts-types.py --check    # 零 diff 校验（CI 用）

命名：`$defs` 原样 PascalCase；判别式分支按判别值起名（`op.spawn` → `OpSpawn`）。
生成物是协议对所有宿主的公开面，改名等于破坏性变更。
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROTOCOL_DIR = ROOT / "packages/schema/protocol"
TARGETS = [
    (PROTOCOL_DIR / "ygg-1.schema.json", PROTOCOL_DIR / "ygg-1.d.ts"),
    (PROTOCOL_DIR / "ygg-2.schema.json", PROTOCOL_DIR / "ygg-2.d.ts"),
]


def header_for(schema_path: Path) -> str:
    return (
        f"// 由 scripts/gen-ts-types.py 从 {schema_path.name} 生成——**不要手改**。\n"
        "// 改协议请改 schema（那是唯一权威），再跑一次生成器；CI 用 `--check` 钉住零 diff。\n"
    )

INDENT = "  "


def pascal(name: str) -> str:
    return "".join(part[:1].upper() + part[1:] for part in name.replace("-", "_").split("_"))


def doc_lines(description: str | None, indent: str = "") -> list[str]:
    """把 schema 的 description 变成 TS 注释（逐行 `// `）。"""
    if not description:
        return []
    lines = [" ".join(line.split()) for line in description.splitlines()]
    return [f"{indent}// {line}".rstrip() for line in lines if line]


def ref_name(ref: str) -> str:
    prefix = "#/$defs/"
    if not ref.startswith(prefix):
        raise SystemExit(f"只支持 #/$defs 引用，遇到 {ref}")
    return pascal(ref[len(prefix) :])


def discriminant(node: dict) -> str | None:
    """判别字段的常量值（`{"properties": {"op": {"const": "spawn"}}}` → `spawn`）。"""
    values = consts(node)
    return values[0] if values else None


def consts(node: dict) -> list[str]:
    """对象里全部字符串常量字段的值（按 schema 序）——用于给联合分支起不重名的名字。"""
    return [
        prop["const"]
        for prop in (node.get("properties") or {}).values()
        if isinstance(prop.get("const"), str)
    ]


def branch_alias(owner: str, node: dict, fallback_index: int) -> str:
    """`owner` + 分支自己的常量标签；与 owner 同名的标签（`snapshot.type = "snapshot"`）跳过。"""
    parts = [value for value in consts(node) if pascal(value) != owner]
    suffix = "".join(pascal(value) for value in parts)
    return f"{owner}{suffix}" if suffix else f"{owner}Alt{fallback_index}"


def literal(value: object) -> str:
    if value is True:
        return "true"
    if value is False:
        return "false"
    if value is None:
        return "null"
    return json.dumps(value, ensure_ascii=False)


def type_lines(node: dict, indent: str) -> list[str]:
    """渲染一个类型表达式：返回若干行，第一行在 `indent` 处开始。"""
    if "$ref" in node:
        return [f"{indent}{ref_name(node['$ref'])}"]

    if "const" in node:
        return [f"{indent}{literal(node['const'])}"]
    if "enum" in node:
        return [f"{indent}" + " | ".join(literal(v) for v in node["enum"])]

    kind = node.get("type")
    if kind in ("string", "integer", "number", "boolean", "null"):
        ts = {"string": "string", "boolean": "boolean", "null": "null"}.get(kind, "number")
        return [f"{indent}{ts}"]

    if kind == "array":
        inner = type_lines(node.get("items") or {}, indent)
        if len(inner) == 1:
            return [f"{indent}{inner[0].strip()}[]"]
        # 复杂元素类型用 `Array<…>`（括号内多行），避免 `(...)[]` 的歧义。
        nested = [line[len(indent) :] for line in inner]
        if len(nested) == 1:
            return [f"{indent}Array<{nested[0].strip()}>"]
        return [f"{indent}Array<"] + [f"{indent}{INDENT}{line}" for line in nested] + [f"{indent}>"]

    if "oneOf" in node:
        lines: list[str] = []
        for branch in node["oneOf"]:
            rendered = type_lines(branch, indent + INDENT)
            first = rendered[0].strip()
            lines.append(f"{indent}{INDENT}| {first}")
            lines.extend(rendered[1:])
        return lines

    if kind == "object" or "properties" in node or "additionalProperties" in node:
        return [f"{indent}{{"] + member_lines(node, indent + INDENT) + [f"{indent}}}"]

    raise SystemExit(f"渲染不支持的构造：{json.dumps(node, ensure_ascii=False)[:200]}")


def member_lines(node: dict, indent: str) -> list[str]:
    """对象成员：属性按 schema 序，非 required 的加 `?`。"""
    properties = node.get("properties") or {}
    required = set(node.get("required") or [])
    if not properties:
        if node.get("additionalProperties") is False:
            return [f"{indent}// （空对象）"]
        return [f"{indent}[key: string]: unknown"]

    lines: list[str] = []
    for name, prop in properties.items():
        lines.extend(doc_lines(prop.get("description"), indent))
        value = type_lines(prop, indent)
        optional = "" if name in required else "?"
        if len(value) == 1:
            lines.append(f"{indent}{name}{optional}: {value[0].strip()};")
        else:
            lines.append(f"{indent}{name}{optional}: {value[0].strip()}")
            lines.extend(value[1:])
            lines[-1] = lines[-1] + ";"
    if node.get("additionalProperties") is True:
        lines.append(f"{indent}[key: string]: unknown;")
    return lines


def emit_alias(out: list[str], name: str, node: dict) -> None:
    """`export type Name = …;`（单行或多行；联合的首行以 `|` 开头时改行写）。"""
    body = type_lines(node, "")
    if len(body) == 1 and not body[0].strip().startswith("|"):
        out.append(f"export type {name} = {body[0].strip()};")
        return
    if body[0].strip().startswith("|"):
        out.append(f"export type {name} =")
        out.extend(body)
        out[-1] = out[-1] + ";"
        return
    out.append(f"export type {name} = {body[0].strip()}")
    out.extend(body[1:-1])
    out.append(f"{body[-1]};")



def generate(schema: dict, header: str) -> str:
    defs: dict[str, dict] = schema["$defs"]
    out: list[str] = [header]

    for name, node in defs.items():
        ts_name = pascal(name)
        out.extend(doc_lines(node.get("description")))
        branches = node.get("oneOf") or []
        # 判别式联合（每条分支自带 `const` 标签）：先给每条分支起名，再合成联合。
        if branches and all("$ref" not in b and consts(b) for b in branches):
            aliases: list[str] = []
            for i, branch in enumerate(branches, start=1):
                alias = branch_alias(ts_name, branch, i)
                if alias in aliases:
                    raise SystemExit(f"联合分支名重复：{alias}（{ts_name}）")
                out.extend(doc_lines(branch.get("description")))
                emit_alias(out, alias, branch)
                out.append("")
                aliases.append(alias)
            out.append(f"export type {ts_name} = " + " | ".join(aliases) + ";")
            out.append("")
            continue

        emit_alias(out, ts_name, node)
        out.append("")

    top = [ref_name(b["$ref"]) for b in schema.get("oneOf", []) if "$ref" in b]
    out.append("/// 一条线上消息：`type` 是判别式。")
    out.append("export type Message = " + " | ".join(top) + ";")
    return "\n".join(out).rstrip("\n") + "\n" + "\n"


def load_schema(schema_path: Path) -> dict:
    try:
        return json.loads(schema_path.read_text(encoding="utf-8"))
    except OSError as err:
        raise SystemExit(f"读不到 {schema_path}：{err}") from err
    except json.JSONDecodeError as err:
        raise SystemExit(f"{schema_path} 不是合法 JSON：{err}") from err


def main(argv: list[str]) -> int:
    check = "--check" in argv
    failed = 0
    for schema_path, output in TARGETS:
        rendered = generate(load_schema(schema_path), header_for(schema_path))
        if check:
            try:
                current = output.read_text(encoding="utf-8")
            except OSError:
                current = ""
            if current != rendered:
                print(f"生成物与 schema 不一致：{output.relative_to(ROOT)}（跑一次生成器）")
                failed += 1
            else:
                print(f"ok: {output.relative_to(ROOT)}（{len(rendered)} 字节，零 diff）")
            continue
        output.write_text(rendered, encoding="utf-8")
        print(f"写出 {output.relative_to(ROOT)}（{len(rendered)} 字节）")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
