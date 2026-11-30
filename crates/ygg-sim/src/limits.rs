//! 世界侧两条固定硬上限（契约：`openwiki/contracts/kernel/world.md` §7）。上限必须是
//! 内核常量而不是宿主自觉：Lua 里一句 `for i = 1, 1e9 do world.spawn() end` 让进程在
//! 分配中途 abort，而 abort 不可回滚，快照/日志/回放的确定性保证会一起失效。
//!
//! 数值依据：参考包 10k 实体快照 ≈ 5557 KiB（≈ 569 B/实体），128 MiB 的字节上限因此
//! 在 ≈ 236k 实体处先于实体上限触发——两条都有效，各挡一类洪水。

use crate::error::{SimError, SimResult};

pub const MAX_ENTITIES: usize = 262_144;
pub const MAX_COMPONENT_BYTES: usize = 128 << 20;
/// 实体索引每项的保守估计（`BTreeMap<u64, (u32, u32)>` 含节点与对齐开销）。
pub const ENTITY_INDEX_BYTES: usize = 16;

/// 一对上限；`Default` = 硬顶。只能收紧：`clamp` 把更大的请求压回硬顶。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub entities: usize,
    pub bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self::hard()
    }
}

impl Limits {
    pub const fn hard() -> Self {
        Self {
            entities: MAX_ENTITIES,
            bytes: MAX_COMPONENT_BYTES,
        }
    }

    pub const fn new(entities: usize, bytes: usize) -> Self {
        Self {
            entities: if entities < MAX_ENTITIES {
                entities
            } else {
                MAX_ENTITIES
            },
            bytes: if bytes < MAX_COMPONENT_BYTES {
                bytes
            } else {
                MAX_COMPONENT_BYTES
            },
        }
    }

    pub const fn clamp(self) -> Self {
        Self::new(self.entities, self.bytes)
    }

    /// 超上限即 `SimError::state`（线上码 `E_STATE`）；错误文本带实际值与撞的是哪条。
    pub fn check(&self, entities: usize, bytes: usize) -> SimResult<()> {
        if entities > self.entities {
            return Err(SimError::state(format!(
                "实体数 {entities} 超出世界配额 {}（world.md §7 实体上限）",
                self.entities
            )));
        }
        if bytes > self.bytes {
            return Err(SimError::state(format!(
                "世界占用 {bytes} 字节超出配额 {} 字节（world.md §7 字节上限）",
                self.bytes
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_caps_cannot_be_raised() {
        let raised = Limits::new(usize::MAX, usize::MAX);
        assert_eq!(raised, Limits::hard());
        assert_eq!(Limits::new(1, 2).clamp(), Limits::new(1, 2));
    }

    #[test]
    fn checks_report_which_cap_was_hit() {
        let limits = Limits::new(2, 32);
        let err = limits.check(3, 0).expect_err("越界必须被拒").to_string();
        assert!(err.contains("实体数 3"), "{err}");
        let err = limits.check(1, 33).expect_err("越界必须被拒").to_string();
        assert!(err.contains("世界占用 33 字节"), "{err}");
        assert!(limits.check(2, 32).is_ok(), "边界值本身不算超");
    }
}
