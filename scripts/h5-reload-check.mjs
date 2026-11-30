#!/usr/bin/env node
// 热重载的真值检查：跑 `packs/reload-demo`，先让伤害 = 1 走一步，再把镜像里的
// `local DAMAGE = 1` 改成 2 发 `reload`，断言「世界不动、规则已换」。
//
// 存在的理由：`reload` 的语义是「换 epoch 不换世界」，而 H5 页面上的按钮不能证明它；
// 这条脚本用 wasm 产物在 node 里把三个断言钉死：tick/hash 不变、伤害 1 生效在重载前、
// 伤害 2 生效在重载后。纯 node，无 npm 依赖。
//
//   node scripts/h5-reload-check.mjs

import { access, readFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { decodeSnapshotEntities } from "../hosts/h5/snapshot.js";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const PKG_DIR = path.join(REPO_ROOT, "crates", "ygg-wasm", "pkg");
const PACK_IMAGE = path.join(REPO_ROOT, "packs", "reload-demo", "pack.image.js");
const ZERO_HASH = "0".repeat(64);
const SEED = 24301;

async function loadSession() {
  const glue = path.join(PKG_DIR, "ygg_wasm.js");
  const wasm = path.join(PKG_DIR, "ygg_wasm_bg.wasm");
  try {
    await access(glue);
    await access(wasm);
  } catch {
    return null;
  }
  const { default: initWasm, YggSession } = await import(new URL(glue, "file://"));
  await initWasm({ module_or_path: await readFile(wasm) });
  return YggSession;
}

/** 帧流的最后一条错误直接抛出；返回全部帧 + 原始 hash 字面量。 */
function framesOf(raw) {
  const frames = JSON.parse(raw);
  const error = frames.find((frame) => frame.type === "error");
  if (error) throw new Error(`${error.code}: ${error.msg}`);
  const literal = /"hash":([0-9]+)/.exec(raw);
  return { frames, hashLiteral: literal ? literal[1] : null };
}

function hpOf(session, components) {
  const entities = decodeSnapshotEntities(session.snapshot(), components);
  const hp = components.find((component) => component.name === "hp")?.id;
  if (hp === undefined) throw new Error("ready.components 里没有 hp");
  const values = [...entities.values()].map((columns) => columns.get(hp));
  if (values.some((value) => typeof value !== "number")) {
    throw new Error(`有的实体没有 hp：${JSON.stringify(values)}`);
  }
  return values.sort((a, b) => a - b);
}

const YggSession = await loadSession();
if (YggSession === null) {
  console.log("skipped: crates/ygg-wasm/pkg 未构建（跑 scripts/build-wasm.sh）");
  process.exit(0);
}

const moduleText = await readFile(PACK_IMAGE, "utf8");
const imageSource = moduleText.slice(moduleText.indexOf("export const IMAGE = ") + "export const IMAGE = ".length);
const IMAGE = JSON.parse(imageSource.trim().replace(/;$/, ""));

const session = new YggSession(new TextEncoder().encode(JSON.stringify(IMAGE)));
const hello = (hash) =>
  session.handle(
    JSON.stringify({
      type: "hello",
      protocol: "ygg/2",
      codec: "json",
      pack_id: "ygg:reload-demo",
      pack_hash: hash,
      seed: SEED,
    }),
  );

const ready = (() => {
  try {
    framesOf(hello(ZERO_HASH));
  } catch (error) {
    const match = /[0-9a-f]{64}/.exec(error.message);
    if (!match) throw new Error(`错指纹的应答里没有 pack_hash：${error.message}`);
    return framesOf(hello(match[0])).frames.at(-1);
  }
  throw new Error("零指纹竟然被接受——包指纹校验失效");
})();

const problems = [];
const before = hpOf(session, ready.components);
if (JSON.stringify(before) !== JSON.stringify([100, 100])) {
  problems.push(`重载前的初始 hp ${JSON.stringify(before)}，应为 [100,100]`);
}

const first = framesOf(session.handle(JSON.stringify({ type: "step", ticks: 1, dt: 1 })));
const events = first.frames.find((frame) => frame.type === "events");
const tickBefore = events?.tick;
const hashBefore = first.hashLiteral ?? String(events?.hash);
const afterOne = hpOf(session, ready.components);
if (JSON.stringify(afterOne) !== JSON.stringify([99, 99])) {
  problems.push(`伤害 1 走一步后 hp ${JSON.stringify(afterOne)}，应为 [99,99]`);
}

const source = IMAGE.modSource;
if (typeof source !== "string" || !source.includes("local DAMAGE = 1")) {
  throw new Error("镜像里没有 `local DAMAGE = 1`，无法演示热重载");
}
const patched = { ...IMAGE, modSource: source.replace("local DAMAGE = 1", "local DAMAGE = 2") };
const reloaded = framesOf(
  session.handle(JSON.stringify({ type: "reload", image: JSON.stringify(patched) })),
);
const reloadReady = reloaded.frames.at(-1);
if (reloadReady.type !== "ready") {
  throw new Error(`reload 应回 ready，收到 ${reloadReady.type}`);
}
const hashAfterReload = reloaded.hashLiteral ?? String(reloadReady.hash);
if (reloadReady.tick !== tickBefore || hashAfterReload !== hashBefore) {
  problems.push(
    `重载动了世界：tick ${tickBefore}→${reloadReady.tick}，hash ${hashBefore}→${hashAfterReload}`,
  );
}
const afterReload = hpOf(session, reloadReady.components);
if (JSON.stringify(afterReload) !== JSON.stringify([99, 99])) {
  problems.push(`重载后 hp 应保持 ${JSON.stringify([99, 99])}，实际 ${JSON.stringify(afterReload)}`);
}

framesOf(session.handle(JSON.stringify({ type: "step", ticks: 1, dt: 1 })));
const afterTwo = hpOf(session, reloadReady.components);
if (JSON.stringify(afterTwo) !== JSON.stringify([97, 97])) {
  problems.push(`伤害 2 走一步后 hp ${JSON.stringify(afterTwo)}，应为 [97,97]`);
}

for (const problem of problems) console.error(`FAIL ${problem}`);
if (problems.length > 0) process.exit(1);
console.log(
  `ok: hp ${JSON.stringify(before)} → ${JSON.stringify(afterOne)} → reload（tick ${tickBefore} / hash ${hashBefore} 未变）→ ${JSON.stringify(afterTwo)}`,
);
