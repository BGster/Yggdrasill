#!/usr/bin/env node
// 快照解码器的真值检查：用 wasm 产物产生一份真实快照，再用 `hosts/h5/snapshot.js`
// 解码，断言与协议 `ready.components` 对得上。纯 node，无 npm 依赖。
//
// 存在的理由：`snapshot-fields.js` 是生成物，若内核改了布局而生成物或解码器没跟，
// 页面会在首次起屏时静默错位——这条检查把「布局表 / 解码器 / 内核」钉在一起。
//
//   node scripts/h5-decode-check.mjs

import { access } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { decodeSnapshotEntities } from "../hosts/h5/snapshot.js";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const PKG_DIR = path.join(REPO_ROOT, "crates", "ygg-wasm", "pkg");
const ZERO_HASH = "0".repeat(64);

async function loadSession() {
  const glue = path.join(PKG_DIR, "ygg_wasm.js");
  const wasm = path.join(PKG_DIR, "ygg_wasm_bg.wasm");
  try {
    await access(glue);
    await access(wasm);
  } catch {
    return null;
  }
  const { readFile } = await import("node:fs/promises");
  const { default: initWasm, YggSession } = await import(new URL(glue, "file://"));
  await initWasm({ module_or_path: await readFile(wasm) });
  return YggSession;
}

function parse(response) {
  const [message] = JSON.parse(response);
  if (message.type === "error") {
    throw new Error(`${message.code}: ${message.msg}`);
  }
  return message;
}

const YggSession = await loadSession();
if (YggSession === null) {
  console.log("skipped: crates/ygg-wasm/pkg 未构建（跑 scripts/build-wasm.sh）");
  process.exit(0);
}

const { IMAGE } = await import(new URL(path.join(REPO_ROOT, "hosts", "h5", "pack.image.js"), "file://"));
const session = new YggSession(new TextEncoder().encode(JSON.stringify(IMAGE)));
const hello = (hash) =>
  session.handle(
    JSON.stringify({
      type: "hello",
      protocol: "ygg/2",
      codec: "json",
      pack_id: "ygg:example",
      pack_hash: hash,
    }),
  );

const ready = (() => {
  try {
    parse(hello(ZERO_HASH));
  } catch (error) {
    const match = /[0-9a-f]{64}/.exec(error.message);
    if (!match) throw new Error(`错指纹的应答里没有 pack_hash：${error.message}`);
    return parse(hello(match[0]));
  }
  throw new Error("零指纹竟然被接受——包指纹校验失效");
})();

const entities = decodeSnapshotEntities(session.snapshot(), ready.components);
const names = new Map(ready.components.map((component) => [component.id, component.name]));
const problems = [];
if (entities.size !== 10) problems.push(`实体数 ${entities.size}，应为 10`);
for (const [eid, values] of entities) {
  for (const required of ["pos", "hp", "team", "moved"]) {
    const cid = [...names].find(([, name]) => name === required)?.[0];
    if (cid === undefined) problems.push(`ready.components 里没有 ${required}`);
    else if (!values.has(cid)) problems.push(`实体 ${eid} 缺 ${required}`);
  }
  const pos = values.get([...names].find(([, name]) => name === "pos")?.[0]);
  const x = Math.floor(pos / 1000);
  const y = pos % 1000;
  if (pos === undefined || x > 9 || y > 4) {
    problems.push(`实体 ${eid} 的 pos=${pos} 越界`);
  }
}
for (const problem of problems) console.error(`FAIL ${problem}`);
if (problems.length > 0) process.exit(1);
console.log(`ok: 实体 ${entities.size} 个，组件 ${ready.components.length} 个，pos/hp/team/moved 齐全`);
