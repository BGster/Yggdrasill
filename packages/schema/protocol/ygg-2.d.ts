// 由 scripts/gen-ts-types.py 从 ygg-2.schema.json 生成——**不要手改**。
// 改协议请改 schema（那是唯一权威），再跑一次生成器；CI 用 `--check` 钉住零 diff。

export type U32 = number;

export type U64 = number;

export type I64 = number;

// base64；协议层不解码，只搬运。长度是否是 4 的倍数由解码方判定。
export type Base64 = string;

export type ComponentName = string;

export type EntityId = U64;

export type ComponentId = U32;

// tick 序号（v2 起为十进制字符串）
export type Tick = string;

// state hash（v2 起为十进制字符串）
export type Hash = string;

// 与 ygg-sim 的 AttrType::label 逐字相同：宿主据它决定用哪种编码写值。
export type ComponentKind = "number" | "string" | "boolean" | "ref" | "tag" | "f64bits";

// 序即执行序：pre → rules → post。
export type Stage = "pre" | "rules" | "post";

export type LogLevel = "debug" | "info" | "warn" | "error";

export type ErrorCode = "E_PROTOCOL" | "E_PACK" | "E_BUDGET" | "E_RULE" | "E_STATE" | "E_STORE_FORMAT";

export type Component = {
  id: ComponentId;
  name: ComponentName;
  kind: ComponentKind;
};

export type SystemInfo = {
  name: string;
  stage: Stage;
};

export type LogLine = {
  level: LogLevel;
  text: string;
};

export type ProtocolError = {
  code: ErrorCode;
  msg: string;
};

// 一格世界值。没有浮点变体（不变式 1）；四个变体按列宽分类，类型语义由 componentKind 补足。外部标签：一个键既是判别式又是载荷。
export type Value =
  | {
    int: I64;
  }
  | {
    uint: U64;
  }
  | {
    str: string;
  }
  | {
    bool: boolean;
  };

export type ComponentValues = {
  cid: ComponentId;
  // 逐列值，列序 = 组件声明序；tag 组件为空数组。长度是否等于该组件的列数由内核判定（E_STATE）。
  values: Value[];
};

// 一条世界变更操作。判别键是 op（不是 type）：一个对象里只允许一条判别轴。
export type OpSpawn = {
  op: "spawn";
  n: number;
  comps: ComponentValues[];
};

export type OpDespawn = {
  op: "despawn";
  ids: EntityId[];
};

export type OpSet = {
  op: "set";
  id: EntityId;
  comps: ComponentValues[];
};

export type OpInsert = {
  op: "insert";
  id: EntityId;
  comps: ComponentValues[];
};

export type OpRemove = {
  op: "remove";
  id: EntityId;
  cids: ComponentId[];
};

export type Op = OpSpawn | OpDespawn | OpSet | OpInsert | OpRemove;

export type Changed = {
  eid: EntityId;
  // 只列本步被写过的组件，不是全部组件。
  comps: ComponentValues[];
};

export type Frame = {
  tick: Tick;
  dt: U32;
  ops: Op[];
  hash: Hash;
};

export type LogHeader = {
  seed: U64;
  // 回放起点：0 = 从创世，否则 = 快照所在 tick。
  start_tick: Tick;
};

export type Log = {
  header: LogHeader;
  frames: Frame[];
};

export type Hello = {
  type: "hello";
  protocol: "ygg/2";
  codec: "json";
  pack_id: string;
  // 包内容摘要（与 manifest 的内容寻址同口径）。不符即拒：防 A 包存档进 B 包。
  pack_hash: string;
  // 可选：创世随机流种子；缺省沿用内核默认种子，显式提供则在进入 ready 前按该种子重建干净世界谱系。
  seed?: U64;
};

export type Ready = {
  type: "ready";
  tick: Tick;
  hash: Hash;
  sealed: boolean;
  components: Component[];
  systems: SystemInfo[];
};

export type Open = {
  type: "open";
  bytes: Base64;
};

// 热重载：换规则面而不动世界（注册表必须一致）
export type Reload = {
  type: "reload";
  image: string;
};

export type Submit = {
  type: "submit";
  ops: Op[];
};

export type Command = {
  type: "command";
  name: string;
  // 命令参数：任意 JSON 对象，原样转成 Lua 表递交命令函数。键与值都是包的词汇：信封与内核都不解释，也不读其中任何键。
  args: {
    [key: string]: unknown
  };
};

export type Step = {
  type: "step";
  ticks: number;
  dt: U32;
};

export type Events = {
  type: "events";
  tick: Tick;
  hash: Hash;
  log: LogLine[];
  errors: ProtocolError[];
};

export type Delta = {
  type: "delta";
  tick: Tick;
  changed: Changed[];
};

// 双向同名消息：请求无载荷，回执带 tick/hash/bytes。两支各自 additionalProperties:false，所以「请求带字节」两侧都拒。
export type SnapshotRequest = {
  type: "snapshot";
  direction: "request";
};

export type SnapshotReply = {
  type: "snapshot";
  direction: "reply";
  tick: Tick;
  hash: Hash;
  bytes: Base64;
};

export type Snapshot = SnapshotRequest | SnapshotReply;

export type Replay = {
  type: "replay";
  log: Log;
};

export type ReplayResult = {
  type: "replay_result";
  ok: boolean;
  // 首个不符的 tick；ok 为真时整个字段缺省（不写 null）。
  first_bad_tick?: Tick;
};

export type Error = {
  type: "error";
  code: ErrorCode;
  msg: string;
};

/// 一条线上消息：`type` 是判别式。
export type Message = Hello | Ready | Open | Reload | Submit | Command | Step | Events | Delta | Snapshot | Replay | ReplayResult | Error;

