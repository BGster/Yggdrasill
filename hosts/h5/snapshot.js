// 快照二进制 → 实体/列值。布局来自生成物 `snapshot-fields.js`（`cargo run -q --example
// snapshot_fields -p ygg-sim -- hosts/h5/snapshot-fields.js`），这里不手抄偏移。
// 纯函数、无 DOM：`scripts/h5-decode-check.mjs` 在 node 里直接复用它。

import { SNAPSHOT } from "./snapshot-fields.js";

/**
 * @param {Uint8Array} bytes 快照帧的字节
 * @param {Array<{ id: number, name: string, kind: string }>} components `ready.components`
 * @returns {Map<number, Map<number, unknown>>}
 */
export function decodeSnapshotEntities(bytes, components) {
  const fixed = SNAPSHOT.fixed;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const dec = new TextDecoder();
  if (!SNAPSHOT.magic.every((byte, i) => bytes[i] === byte)) {
    throw new Error("快照魔数不符");
  }
  if (view.getUint16(SNAPSHOT.magic.length, true) !== SNAPSHOT.fmtVersion) {
    throw new Error("快照格式版本不符");
  }
  let off = SNAPSHOT.magic.length + 2 + 2; // magic + fmt + flags
  off += fixed.tick + fixed.nextEntity;

  const compN = view.getUint32(off, true);
  off += fixed.count;
  const snapComps = [];
  for (let i = 0; i < compN; i++) {
    const nlen = view.getUint16(off, true);
    off += fixed.compNameLen;
    const name = dec.decode(bytes.subarray(off, off + nlen));
    off += nlen;
    const ty = view.getUint8(off);
    off += fixed.compType + fixed.compFracBits;
    snapComps.push({ name, ty });
  }

  const resN = view.getUint32(off, true);
  off += fixed.count + resN * fixed.resPair;
  off += fixed.rngSeed;
  const rngN = view.getUint32(off, true);
  off += fixed.count;
  for (let i = 0; i < rngN; i++) {
    const nlen = view.getUint16(off, true);
    off += fixed.compNameLen + nlen + fixed.rngWords;
  }

  const cidByName = new Map(components.map((c) => [c.name, c.id]));
  const archN = view.getUint32(off, true);
  off += fixed.count;
  /** @type {Map<number, Map<number, unknown>>} */
  const entities = new Map();

  for (let a = 0; a < archN; a++) {
    const compCnt = view.getUint16(off, true);
    off += fixed.archCompCount;
    const idxs = [];
    for (let k = 0; k < compCnt; k++) {
      idxs.push(view.getUint16(off, true));
      off += fixed.archCompIdx;
    }
    const rowN = view.getUint32(off, true);
    off += fixed.archRows;
    const ids = [];
    for (let r = 0; r < rowN; r++) {
      const eid = Number(view.getBigUint64(off, true));
      ids.push(eid);
      if (!entities.has(eid)) entities.set(eid, new Map());
      off += fixed.entityId;
    }
    for (const idx of idxs) {
      const { name, ty } = snapComps[idx];
      const cid = cidByName.get(name);
      const layout = SNAPSHOT.column[ty];
      if (!layout) throw new Error(`快照里有未知列型 ${ty}`);
      if (ty === SNAPSHOT.typeTag.tag) continue; // Tag 无列
      for (let r = 0; r < rowN; r++) {
        let val;
        if (ty === SNAPSHOT.typeTag.number) {
          val = Number(view.getBigInt64(off, true));
          off += layout.fixed;
        } else if (ty === SNAPSHOT.typeTag.boolean) {
          val = view.getUint8(off) !== 0;
          off += layout.fixed;
        } else if (ty === SNAPSHOT.typeTag.string) {
          const len = view.getUint32(off, true);
          off += layout.lenPrefix;
          val = dec.decode(bytes.subarray(off, off + len));
          off += len;
        } else {
          val = Number(view.getBigUint64(off, true));
          off += layout.fixed;
        }
        if (cid !== undefined) entities.get(ids[r]).set(cid, val);
      }
    }
  }
  return entities;
}
