use serde::{Deserialize, Serialize};

/// 快速捕手（Quick Capture）行内语法解析结果
/// 支持：
/// - `!YYYY-MM-DD` 或 `!MM-DD`（自动补全当前年份）：截止日期 / 日志日期
/// - `!硬` / `!红` / `!official`：切换为官方硬截止（红标）
/// - `#标签名`：自动提取并绑定个人标签
/// - `@关键词`：提取关联项目/稿件匹配线索
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ParsedShorthand {
    pub clean_text: String,
    pub date: Option<String>,
    pub tags: Vec<String>,
    pub mention: Option<String>,
    pub force_official_deadline: bool,
}

pub fn parse_quick_shorthand(raw: &str, current_year: i32) -> ParsedShorthand {
    let mut kept_tokens = Vec::new();
    let mut date: Option<String> = None;
    let mut tags: Vec<String> = Vec::new();
    let mut mention: Option<String> = None;
    let mut force_official_deadline = false;

    for token in raw.split_whitespace() {
        if let Some(rest) = token.strip_prefix('!') {
            if matches!(rest, "硬" | "红" | "硬截止" | "official" | "hard") {
                force_official_deadline = true;
                continue;
            }
            if let Some(parsed_date) = normalize_shorthand_date(rest, current_year) {
                date = Some(parsed_date);
                continue;
            }
        } else if let Some(tag_raw) = token.strip_prefix('#') {
            let tag = tag_raw
                .trim_matches(|c: char| matches!(c, ',' | '，' | ';' | '；' | '。'))
                .trim();
            if !tag.is_empty() && !tags.iter().any(|t| t == tag) {
                tags.push(tag.to_string());
                continue;
            }
        } else if let Some(mention_raw) = token.strip_prefix('@') {
            let m = mention_raw
                .trim_matches(|c: char| matches!(c, ',' | '，' | ';' | '；' | '。'))
                .trim();
            if !m.is_empty() && mention.is_none() {
                mention = Some(m.to_string());
                continue;
            }
        }
        kept_tokens.push(token);
    }

    ParsedShorthand {
        clean_text: kept_tokens.join(" ").trim().to_string(),
        date,
        tags,
        mention,
        force_official_deadline,
    }
}

fn normalize_shorthand_date(raw: &str, current_year: i32) -> Option<String> {
    let trimmed = raw.trim_matches(|c: char| matches!(c, ',' | '，' | ';' | '；' | '。'));
    let parts: Vec<&str> = trimmed.split('-').collect();
    match parts.as_slice() {
        [y, m, d] if y.len() == 4 => {
            let year: i32 = y.parse().ok()?;
            let month: u32 = m.parse().ok()?;
            let day: u32 = d.parse().ok()?;
            validate_ymd(year, month, day)
        }
        [m, d] => {
            let month: u32 = m.parse().ok()?;
            let day: u32 = d.parse().ok()?;
            validate_ymd(current_year, month, day)
        }
        _ => None,
    }
}

fn validate_ymd(year: i32, month: u32, day: u32) -> Option<String> {
    if !(1970..=2100).contains(&year) || !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    let is_leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => return None,
    };
    if day > max_day {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_date_tags_mention_and_official_flag() {
        let res = parse_quick_shorthand(
            "核对《历史研究》外审修改说明 !12-18 !硬 #清史 #退修 @近代江南赋役",
            2026,
        );
        assert_eq!(res.clean_text, "核对《历史研究》外审修改说明");
        assert_eq!(res.date.as_deref(), Some("2026-12-18"));
        assert_eq!(res.tags, vec!["清史".to_string(), "退修".to_string()]);
        assert_eq!(res.mention.as_deref(), Some("近代江南赋役"));
        assert!(res.force_official_deadline);
    }

    #[test]
    fn ignores_invalid_dates_and_preserves_text() {
        let res = parse_quick_shorthand("整理访谈录音 !2026-02-30 #田野调查", 2026);
        assert_eq!(res.clean_text, "整理访谈录音 !2026-02-30");
        assert_eq!(res.date, None);
        assert_eq!(res.tags, vec!["田野调查".to_string()]);
    }
}
