// 生成物，勿手改：cargo run -q --example snapshot_fields -p ygg-sim -- hosts/h5/snapshot-fields.js
// 布局定义在 crates/ygg-sim/src/{canonical,snapshot}.rs。
export const SNAPSHOT = Object.freeze({
  magic: Object.freeze([89, 71, 71, 83, 73, 77, 0, 1]),
  fmtVersion: 2,
  flags: 0,
  fixed: Object.freeze({
    tick: 8,
    nextEntity: 8,
    count: 4,
    compNameLen: 2,
    compType: 1,
    compFracBits: 1,
    resPair: 16,
    rngSeed: 8,
    rngWords: 16,
    archCompCount: 2,
    archCompIdx: 2,
    archRows: 4,
    entityId: 8,
    bytesLen: 4,
  }),
  typeTag: Object.freeze({ number: 1, string: 2, boolean: 3, ref: 4, tag: 5, f64Bits: 6 }),
  column: Object.freeze({
    1: Object.freeze({ fixed: 8 }),
    2: Object.freeze({ fixed: 0, lenPrefix: 4 }),
    3: Object.freeze({ fixed: 1 }),
    4: Object.freeze({ fixed: 8 }),
    5: Object.freeze({ fixed: 0 }),
    6: Object.freeze({ fixed: 8 }),
  }),
});
