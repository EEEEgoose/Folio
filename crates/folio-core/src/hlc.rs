use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};

/// 混合逻辑时钟（Hybrid Logical Clock）
/// 编码格式：`{wall_ms:015}-{counter:04x}-{node_id}`
/// 15 位毫秒时间戳支持字典序直接比较，保证本地与 Cloudflare D1 字段级 LWW 严格全序。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hlc {
    pub wall_ms: u64,
    pub counter: u16,
    pub node_id: String,
}

impl Hlc {
    pub fn new(wall_ms: u64, counter: u16, node_id: impl Into<String>) -> Self {
        let raw = node_id.into();
        let clean = raw
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(24)
            .collect::<String>();
        Self {
            wall_ms,
            counter,
            node_id: if clean.is_empty() {
                "local".to_string()
            } else {
                clean
            },
        }
    }

    pub fn genesis(node_id: impl Into<String>) -> Self {
        Self::new(0, 0, node_id)
    }

    /// 本地产生新事件时推进 HLC
    pub fn tick(&self, now_ms: u64) -> Self {
        if now_ms > self.wall_ms {
            Self {
                wall_ms: now_ms,
                counter: 0,
                node_id: self.node_id.clone(),
            }
        } else {
            Self {
                wall_ms: self.wall_ms,
                counter: self.counter.saturating_add(1),
                node_id: self.node_id.clone(),
            }
        }
    }

    /// 收到远端事件时合并推进本地 HLC
    pub fn receive(&self, now_ms: u64, remote: &Hlc) -> Self {
        let max_wall = now_ms.max(self.wall_ms).max(remote.wall_ms);
        let next_counter = if max_wall == self.wall_ms && max_wall == remote.wall_ms {
            self.counter.max(remote.counter).saturating_add(1)
        } else if max_wall == self.wall_ms {
            self.counter.saturating_add(1)
        } else if max_wall == remote.wall_ms {
            remote.counter.saturating_add(1)
        } else {
            0
        };
        Self {
            wall_ms: max_wall,
            counter: next_counter,
            node_id: self.node_id.clone(),
        }
    }

    pub fn encode(&self) -> String {
        format!("{:015}-{:04x}-{}", self.wall_ms, self.counter, self.node_id)
    }
}

impl Ord for Hlc {
    fn cmp(&self, other: &Self) -> Ordering {
        self.wall_ms
            .cmp(&other.wall_ms)
            .then_with(|| self.counter.cmp(&other.counter))
            .then_with(|| self.node_id.cmp(&other.node_id))
    }
}

impl PartialOrd for Hlc {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Hlc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.encode())
    }
}

impl FromStr for Hlc {
    type Err = CoreError;

    fn from_str(s: &str) -> CoreResult<Self> {
        let mut parts = s.splitn(3, '-');
        let wall_str = parts
            .next()
            .ok_or_else(|| CoreError::Parse(format!("无效 HLC 缺少时间戳: {s}")))?;
        let counter_str = parts
            .next()
            .ok_or_else(|| CoreError::Parse(format!("无效 HLC 缺少计数器: {s}")))?;
        let node_id = parts
            .next()
            .ok_or_else(|| CoreError::Parse(format!("无效 HLC 缺少节点 ID: {s}")))?;

        let wall_ms = wall_str
            .parse::<u64>()
            .map_err(|_| CoreError::Parse(format!("无效 HLC 时间戳: {wall_str}")))?;
        let counter = u16::from_str_radix(counter_str, 16)
            .map_err(|_| CoreError::Parse(format!("无效 HLC 计数器: {counter_str}")))?;

        Ok(Self::new(wall_ms, counter, node_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hlc_monotonic_tick_and_lexicographical_order() {
        let c0 = Hlc::new(1_733_800_000_000, 0, "mac01");
        let c1 = c0.tick(1_733_800_000_000); // 同一毫秒内自增 counter
        let c2 = c1.tick(1_733_799_999_500); // 系统时钟回拨仍保持单调递增
        let c3 = c2.tick(1_733_800_000_005); // 时钟前进重置 counter

        assert!(c0 < c1);
        assert!(c1 < c2);
        assert!(c2 < c3);
        assert!(c0.encode() < c1.encode());
        assert!(c1.encode() < c2.encode());
        assert!(c2.encode() < c3.encode());

        let parsed: Hlc = c2.encode().parse().expect("parse hlc");
        assert_eq!(parsed, c2);
    }

    #[test]
    fn hlc_receive_merges_remote_future_clock() {
        let local = Hlc::new(1_000, 2, "nodeA");
        let remote = Hlc::new(2_500, 7, "nodeB");
        let merged = local.receive(1_200, &remote);

        assert_eq!(merged.wall_ms, 2_500);
        assert_eq!(merged.counter, 8);
        assert_eq!(merged.node_id, "nodeA");
        assert!(merged > remote);
    }
}
