//! 能力面（台账 D-13）：`pack.json` / 包镜像声明的 `capabilities` → 这次**真的装哪些表**。
//!
//! # 为什么需要这一层
//!
//! 在此之前 `capabilities` 只是一段声明：schema 校验过它，没有任何装载期或调用期
//! 的拒绝，越界用面只能靠作者自律。一个声称 `["world"]` 的包照样能写 `ygg.kv`，
//! 宿主无从分辨「这个包真的只用 world」——声明因此退化成注释。
//!
//! # 四条口径（为什么是这样，而不是别的）
//!
//! 1. **粒度到表**：名字允许 `表.方法` 两级写法，首版只判表级。方法级要给 17 个
//!    `world.*` 键逐个记「它属于哪个能力」，成本落在装载期与每一处新增键，收益却
//!    是零——今天没有任何包只要 `world.spawn` 而不要 `world.component`。
//! 2. **缺省全开，显式 `[]` 才是全关**：v1 包与旧镜像里没有这个字段；缺省若按全关
//!    解释，闸一落地就把所有存量包打进不可用。向后兼容靠缺省值承载，不靠迁移批次。
//! 3. **不装表、不失败**：内核不知道一个包会不会走到某段死代码（`if cond then
//!    ygg.kv.set(...) end`），装载期直接失败是替作者猜语义。表不装，症状落在真正
//!    用到它的那一行（Lua 的 nil-index），比「整包被拒」更精确。
//! 4. **诊断，而不是新错误码**：宿主的反应都是「换包 / 换构建」，复用 `E_PACK`；
//!    新开 `E_CAPABILITY` 会动 closed enum + schema + 三处码表，旧宿主读到未知码
//!    直接反序列化失败。诊断行统一以 `capability: ` 起头，宿主原样透传即可。

use serde_json::Value as Json;

/// 首版能力面 = 两张表。
///
/// `world` 是内核本体面（组件 / 实体 / 系统 / 日志），`kv` 是即席状态面
/// （`ygg.kv.*` 与 `world.kv.*` 是同一张表的两个名字）。`ygg.codec` 不在首版
/// 能力面里：它无状态、无实例，没有任何「用不到却付代价」的一面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    /// `world.*` 全局表。
    World,
    /// `ygg.kv.*` 与 `world.kv.*`。
    Kv,
}

impl Capability {
    /// 全部能力，顺序 = 诊断文案与镜像写出的固定序（`world` 在前：它是本体面）。
    pub const ALL: [Capability; 2] = [Capability::World, Capability::Kv];

    /// 声明面上写的名字（与 `pack.json` / 镜像 `capabilities` 数组的元素逐字符相同）。
    pub fn name(self) -> &'static str {
        match self {
            Self::World => "world",
            Self::Kv => "kv",
        }
    }

    /// 名字 → 能力（**精确匹配**：不做大小写折叠、不做前缀近似）。
    ///
    /// 近似是闸的天敌：把 `World` 读成 `world` 会让作者以为闸生效了，实际声明
    /// 写错了却仍然装表。
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|cap| cap.name() == name)
    }

    /// 位图下标（两表首版：位运算比集合便宜，且 [`Capabilities`] 不必分配）。
    const fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// 一份**已解析**的能力面：真的装哪些表 + 解析期留下的诊断行。
///
/// 诊断跟着值走（而不是在 `host_api::install` 里另算一遍），是为了让「判定」
/// 与「解释」只有一个来源：装载期按 [`has`](Self::has) 装表，宿主按
/// [`notes`](Self::notes) 回报，两者永远说的是同一件事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    /// 已授予能力的位图（首版两表，`u8` 够用）。
    bits: u8,
    /// 解析期诊断行（每条以 `capability: ` 起头，宿主原样透传）。
    notes: Vec<String>,
}

impl Capabilities {
    /// 全开（缺省语义：v1 包 / 旧镜像没有 `capabilities` 字段时走这条）。
    pub fn all() -> Self {
        Self {
            bits: Capability::ALL.iter().fold(0, |bits, cap| bits | cap.bit()),
            notes: Vec::new(),
        }
    }

    /// 全关（显式 `[]`；只有镜像侧会出现——`pack.json` 的 v2 schema 要求至少一条）。
    pub fn none() -> Self {
        Self {
            bits: 0,
            notes: Vec::new(),
        }
    }

    /// 这张表这次装不装。
    pub fn has(&self, capability: Capability) -> bool {
        self.bits & capability.bit() != 0
    }

    /// 解析期诊断（空 = 声明与宿主认识的能力面完全一致）。
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// 已授予能力的名字（固定序，供诊断文案使用）。
    pub fn granted(&self) -> Vec<&'static str> {
        Capability::ALL
            .iter()
            .filter(|cap| self.has(**cap))
            .map(|cap| cap.name())
            .collect()
    }

    /// 因为**没声明**所以这次不装的表（固定序）。
    ///
    /// 这是宿主回答「哪些表被闸掉了」的**唯一**答案：`notes()` 只装真正意外的
    /// 事实（声明了但我不认识的名字），不装表是**正常结果**（`[]` 是合法声明），
    /// 把它也写成诊断行会让每个包都背一行噪声。
    pub fn denied(&self) -> Vec<&'static str> {
        Capability::ALL
            .iter()
            .filter(|cap| !self.has(**cap))
            .map(|cap| cap.name())
            .collect()
    }

    /// 装载失败文案的前缀行（全开时 `None`）。
    ///
    /// 只在失败时说得出口：包正常跑的时候「有张表没装」不是问题，只有它真去用
    /// 那张表的时候才成为问题——而那一刻的出口是装载错误的 traceback。
    pub fn denial_line(&self) -> Option<String> {
        let denied = self.denied();
        if denied.is_empty() {
            return None;
        }
        let list = |names: &[&str]| names.join(", ");
        Some(format!(
            "capability: pack 声明 [{}]，未装 [{}]",
            list(&self.granted()),
            list(&denied)
        ))
    }

    /// 给一份下游失败文案前置能力面缺口（无缺口时原样返回）。
    ///
    /// 用户是**写包的人**：入口 chunk 失败正好是他回头查包的时刻，而「表没装」
    /// 这件事只有在这里才说得出口（见 [`denial_line`](Self::denial_line)）。
    pub fn annotate(&self, detail: &str) -> String {
        let mut text = String::new();
        if let Some(line) = self.denial_line() {
            text.push_str(&line);
            text.push('\n');
        }
        for note in &self.notes {
            text.push_str(note);
            text.push('\n');
        }
        text.push_str(detail);
        text
    }

    /// 声明名列表 → 能力面 + 诊断。
    ///
    /// 未知名字**不失败**：它可能是未来版本的能力（本内核不认识），也可能是拼错。
    /// 两种都不该让装载失败——前者的包本来就该在旧宿主上降级跑，后者的症状会在
    /// 用到那张表的第一行暴露，而这行诊断就是那一刻要找的答案。
    pub fn from_declared<I, S>(names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut bits = 0u8;
        let mut notes: Vec<String> = Vec::new();
        for name in names {
            let name = name.as_ref();
            match Capability::parse(name) {
                Some(cap) => bits |= cap.bit(),
                None => notes.push(unknown_note(name)),
            }
        }
        Self { bits, notes }
    }

    /// `pack.json` / 镜像 JSON 里的 `capabilities` 字段 → 能力面。
    ///
    /// `None`（字段缺省）= 全开，见模块头口径 2；形状错误（非数组 / 元素非字符串）
    /// 是**声明面坏**，与「声明了一个我不认识的名字」不同类：前者没有可解释的
    /// 语义，必须在装载期报出来（由调用方带上文件路径包装）。
    pub fn from_json(value: Option<&Json>) -> Result<Self, String> {
        let Some(value) = value else {
            return Ok(Self::all());
        };
        let items = value
            .as_array()
            .ok_or("capabilities 必须是字符串数组（缺省 = 全开，显式 [] = 全关）")?;
        let mut names = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let name = item
                .as_str()
                .ok_or_else(|| format!("capabilities[{index}] 不是字符串"))?;
            names.push(name);
        }
        Ok(Self::from_declared(names))
    }
}

/// 「声明了但我不认识」的诊断行。
fn unknown_note(name: &str) -> String {
    if name.contains('.') {
        // 两级名字是**允许的写法**，但首版没有方法级判定。近似成表级会让
        // `world.kv` 被静默读成「要 world」——作者以为闸到了 kv，实际没有。
        format!("capability: {name} 未知（首版只判到表级，按未知处理）")
    } else {
        format!("capability: {name} 未知")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Capabilities {
        Capabilities::from_declared(list.iter().copied())
    }

    #[test]
    fn explicit_declaration_decides_per_table() {
        let caps = names(&["world"]);
        assert!(caps.has(Capability::World));
        assert!(!caps.has(Capability::Kv));
        assert_eq!(caps.granted(), ["world"]);
        // 没声明 = 没要，不是异常：诊断行里不出现（否的话每个包都背一行噪声）。
        assert!(caps.notes().is_empty(), "{:?}", caps.notes());
        assert_eq!(caps.denied(), ["kv"]);
        assert_eq!(
            caps.denial_line().as_deref(),
            Some("capability: pack 声明 [world]，未装 [kv]")
        );
    }

    #[test]
    fn absent_field_opens_everything_and_empty_array_closes_everything() {
        let open = Capabilities::from_json(None).unwrap();
        assert_eq!(open, Capabilities::all());
        assert!(open.notes().is_empty());

        let closed = Capabilities::from_json(Some(&serde_json::json!([]))).unwrap();
        assert!(!closed.has(Capability::World) && !closed.has(Capability::Kv));
        // `[]` 不是错误：镜像侧的「什么都不装」是合法声明（宿主注入的最小镜像）。
        assert_eq!(closed.denied(), ["world", "kv"]);
        assert!(closed.notes().is_empty());
        assert_eq!(open.denial_line(), None);

        assert!(Capabilities::from_json(Some(&serde_json::json!("world"))).is_err());
        assert!(Capabilities::from_json(Some(&serde_json::json!(["world", 1]))).is_err());
    }

    #[test]
    fn unknown_names_are_reported_not_fatal() {
        let caps = names(&["world", "kv", "nope"]);
        assert!(caps.has(Capability::World) && caps.has(Capability::Kv));
        assert_eq!(caps.notes(), ["capability: nope 未知"]);

        // 方法级名字首版按未知处理，不许近似成表级。
        let nested = names(&["world.kv"]);
        assert!(!nested.has(Capability::World) && !nested.has(Capability::Kv));
        assert_eq!(
            nested.notes()[0],
            "capability: world.kv 未知（首版只判到表级，按未知处理）"
        );
    }

    #[test]
    fn names_are_matched_exactly() {
        // 大小写与空白都不折叠：拼错的声明必须留下痕迹。
        let caps = names(&["World", " kv", ""]);
        assert_eq!(caps.granted(), Vec::<&str>::new());
        assert_eq!(
            caps.notes()
                .iter()
                .filter(|note| note.contains("未知"))
                .count(),
            3
        );
    }
}
