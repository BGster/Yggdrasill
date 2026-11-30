#!/usr/bin/env python3
"""MSRV 声明自检：`Cargo.toml` 的 `rust-version` 必须存在、逐包一致、且不高于当前工具链。

为什么需要这个脚本：`rust-version` 只是元数据，写错不会让任何构建失败——
写小了等于对外承诺一个没测过的编译器版本，写大了等于白白劝退用户。
所以把它做成一条**可执行**的断言，CI 每跑一次都在核对这件事。

CI 另有一个 `msrv` job 用声明版本实跑 `cargo check --workspace --all-targets`：
本脚本管「声明说的一致」，那个 job 管「声明是真的」。
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def parse_version(text: str) -> tuple[int, int, int] | None:
    """把 `1.85.0` / `1.85` 化成三段；非版本串返回 `None`（调用方决定怎么报）。"""
    try:
        parts = [int(part) for part in re.findall(r"\d+", text)[:3]]
    except ValueError:
        return None
    while len(parts) < 3:
        parts.append(0)
    return parts[0], parts[1], parts[2]


def main() -> int:
    try:
        raw = subprocess.check_output(
            ["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=ROOT
        )
    except (OSError, subprocess.CalledProcessError) as err:
        print(f"跑不起来 `cargo metadata`：{err}")
        return 1
    try:
        metadata = json.loads(raw)
    except json.JSONDecodeError as err:
        print(f"`cargo metadata` 的输出不是 JSON：{err}")
        return 1
    packages = list(metadata["packages"])
    missing = [package["name"] for package in packages if not package.get("rust_version")]
    if missing:
        print(f"这些包没有继承 rust-version：{missing}")
        return 1

    declared = {package["rust_version"] for package in packages}
    if len(declared) != 1:
        print(f"各包 rust-version 不一致：{sorted(declared)}")
        return 1

    msrv = declared.pop()
    try:
        toolchain = subprocess.check_output(["rustc", "--version"], text=True).split()[1]
    except (OSError, subprocess.CalledProcessError, IndexError) as err:
        print(f"跑不起来 `rustc --version`：{err}")
        return 1
    have, want = parse_version(toolchain), parse_version(msrv)
    if have is None or want is None:
        print(f"版本串解析不了：toolchain={toolchain!r} msrv={msrv!r}")
        return 1
    if have < want:
        print(f"工具链 {toolchain} 低于声明的 MSRV {msrv}")
        return 1

    print(f"msrv={msrv};toolchain={toolchain};packages={len(packages)};ok=1")
    return 0


if __name__ == "__main__":
    sys.exit(main())
