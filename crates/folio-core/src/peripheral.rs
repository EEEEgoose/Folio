use serde::{Deserialize, Serialize};

use crate::academic::LedgerTimelineEvent;
use crate::sync::Visibility;

// ============================================================================
// 1. 会议管理（四类/五类会议：课题组例会、讲座沙龙、外部学术会议、课题论证会、教学事务会）
// ============================================================================

pub const MEETING_TYPES: &[(&str, &str)] = &[
    ("lab_meeting", "课题组例会"),
    ("lecture_salon", "讲座与读书沙龙"),
    ("academic_conference", "外部学术会议"),
    ("project_review", "课题论证/评审会"),
    ("teaching_admin", "教学与院务会议"),
];

pub const MEETING_STATUSES: &[&str] = &["筹备中", "已安排", "进行中", "已完成", "已取消"];

pub fn meeting_type_label_zh(code: &str) -> &'static str {
    MEETING_TYPES
        .iter()
        .find(|(k, _)| *k == code)
        .map(|(_, v)| *v)
        .unwrap_or("学术会议")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MeetingAgendaItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub presenter_name: String,
    #[serde(default)]
    pub linked_entity_type: Option<String>,
    #[serde(default)]
    pub linked_entity_id: Option<String>,
    #[serde(default)]
    pub linked_entity_title: Option<String>,
    #[serde(default)]
    pub zotero_item_key: Option<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MeetingActionItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub assignee_id: Option<String>,
    #[serde(default)]
    pub assignee_name: String,
    #[serde(default)]
    pub due_date: Option<String>,
    #[serde(default)]
    pub extracted_todo_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MeetingTypeMeta {
    #[serde(default)]
    pub series_number: String,
    #[serde(default)]
    pub host_name: String,
    #[serde(default)]
    pub material_deadline: Option<String>,
    #[serde(default)]
    pub organizer: String,
    #[serde(default)]
    pub cfp_deadline: Option<String>,
    #[serde(default)]
    pub paper_submission_status: String,
    #[serde(default)]
    pub linked_writing_id: Option<String>,
    #[serde(default)]
    pub linked_writing_title: Option<String>,
    #[serde(default)]
    pub participation_role: String,
    #[serde(default)]
    pub linked_project_id: Option<String>,
    #[serde(default)]
    pub linked_project_title: Option<String>,
    #[serde(default)]
    pub invited_experts: String,
    #[serde(default)]
    pub speaker_name: String,
    #[serde(default)]
    pub speaker_affiliation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meeting {
    pub id: String,
    pub title: String,
    pub meeting_type: String,
    pub status: String,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub start_time: String,
    pub end_time: Option<String>,
    pub timezone: String,
    pub location: String,
    pub online_url: String,
    pub agenda_items: Vec<MeetingAgendaItem>,
    pub notes: String,
    pub minutes: String,
    pub action_items: Vec<MeetingActionItem>,
    pub type_meta: MeetingTypeMeta,
    pub events: Vec<LedgerTimelineEvent>,
    pub is_pinned: bool,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewMeetingInput {
    pub title: String,
    pub meeting_type: String,
    pub status: String,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub start_time: String,
    pub end_time: Option<String>,
    pub location: String,
    pub online_url: String,
    pub notes: String,
    pub minutes: String,
    pub agenda_items: Vec<MeetingAgendaItem>,
    pub action_items: Vec<MeetingActionItem>,
    pub type_meta: MeetingTypeMeta,
    pub events: Vec<LedgerTimelineEvent>,
}

impl Default for NewMeetingInput {
    fn default() -> Self {
        Self {
            title: String::new(),
            meeting_type: "lab_meeting".to_string(),
            status: "已安排".to_string(),
            visibility: Visibility::Private,
            group_id: None,
            start_time: String::new(),
            end_time: None,
            location: String::new(),
            online_url: String::new(),
            notes: String::new(),
            minutes: String::new(),
            agenda_items: Vec::new(),
            action_items: Vec::new(),
            type_meta: MeetingTypeMeta::default(),
            events: Vec::new(),
        }
    }
}

// ============================================================================
// 2. 保留外围模块 1：教学排课、节假日调休推算与硕博研究生培养指导档案
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HolidayAdjustmentRule {
    pub date: String,
    /// `"holiday_off"`（停课放假）或 `"makeup_class"`（调休补课）
    pub kind: String,
    pub label: String,
    #[serde(default)]
    pub makeup_weekday: Option<i32>,
    #[serde(default)]
    pub makeup_week_number: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Semester {
    pub id: String,
    pub name: String,
    pub first_monday_date: String,
    pub total_weeks: i32,
    pub is_current: bool,
    pub adjustments: Vec<HolidayAdjustmentRule>,
    pub created_by: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CourseAssessmentNode {
    pub id: String,
    pub label: String,
    pub due_date: String,
    #[serde(default)]
    pub weight: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Course {
    pub id: String,
    pub semester_id: String,
    pub name: String,
    pub course_code: String,
    pub target_audience: String,
    pub course_type: String,
    pub credits: f64,
    pub total_hours: i32,
    pub start_week: i32,
    pub end_week: i32,
    /// `"all"` | `"odd"` | `"even"`
    pub week_parity: String,
    /// `1` = 周一 .. `7` = 周日
    pub weekday: i32,
    pub time_slot: String,
    pub classroom: String,
    pub instructors_text: String,
    pub assessment_method: String,
    pub assessment_nodes: Vec<CourseAssessmentNode>,
    pub zotero_collection_key: String,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub session_count: usize,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewCourseInput {
    pub semester_id: String,
    pub name: String,
    pub course_code: String,
    pub target_audience: String,
    pub course_type: String,
    pub credits: f64,
    pub total_hours: i32,
    pub start_week: i32,
    pub end_week: i32,
    pub week_parity: String,
    pub weekday: i32,
    pub time_slot: String,
    pub classroom: String,
    pub instructors_text: String,
    pub assessment_method: String,
    pub zotero_collection_key: String,
    pub visibility: Visibility,
}

impl Default for NewCourseInput {
    fn default() -> Self {
        Self {
            semester_id: String::new(),
            name: String::new(),
            course_code: String::new(),
            target_audience: "本科生".to_string(),
            course_type: "专业核心课".to_string(),
            credits: 2.0,
            total_hours: 32,
            start_week: 1,
            end_week: 16,
            week_parity: "all".to_string(),
            weekday: 1,
            time_slot: "08:30-10:05".to_string(),
            classroom: String::new(),
            instructors_text: String::new(),
            assessment_method: "平时 40% + 期末论文 60%".to_string(),
            zotero_collection_key: String::new(),
            visibility: Visibility::Private,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseSession {
    pub id: String,
    pub course_id: String,
    pub week_number: i32,
    pub topic: String,
    pub objectives: String,
    pub readings_note: String,
    pub reflection_log: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SemesterDaySchedule {
    pub date: String,
    pub semester_name: String,
    pub week_number: Option<i32>,
    pub natural_weekday: i32,
    pub effective_weekday: i32,
    pub is_holiday_off: bool,
    pub adjustment_label: Option<String>,
    pub courses_today: Vec<Course>,
}

pub fn weekday_label_zh(weekday: i32) -> &'static str {
    match weekday {
        1 => "周一",
        2 => "周二",
        3 => "周三",
        4 => "周四",
        5 => "周五",
        6 => "周六",
        7 => "周日",
        _ => "未知",
    }
}

/// 纯 Rust 无外部日历依赖的 YYYY-MM-DD 公历天数序号（Howard Hinnant civil_from_days 逆运算）
fn parse_ymd_to_days(ymd: &str) -> Option<i64> {
    let clean = ymd.trim();
    if clean.len() < 10 {
        return None;
    }
    let y: i64 = clean.get(0..4)?.parse().ok()?;
    let m: i64 = clean.get(5..7)?.parse().ok()?;
    let d: i64 = clean.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y_adj = y - if m <= 2 { 1 } else { 0 };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = y_adj - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146097 + doe - 719468)
}

/// 根据学期首周一基准日、总教学周数与节假日调休规则推算任意日期的教学周次与当日应授课程
pub fn compute_semester_schedule_for_date(
    semester: &Semester,
    courses: &[Course],
    target_ymd: &str,
) -> Option<SemesterDaySchedule> {
    let base_days = parse_ymd_to_days(&semester.first_monday_date)?;
    let target_days = parse_ymd_to_days(target_ymd)?;
    let diff = target_days - base_days;

    // 1970-01-01 为周四 (4)；计算自然星期 1..=7
    let natural_weekday = (((target_days + 3).rem_euclid(7)) + 1) as i32;
    let raw_week = if diff >= 0 {
        Some((diff / 7) as i32 + 1)
    } else {
        None
    };
    let in_range_week = raw_week.filter(|w| *w >= 1 && *w <= semester.total_weeks);

    let matched_rule = semester
        .adjustments
        .iter()
        .find(|r| r.date.trim() == target_ymd.trim());

    if let Some(rule) = matched_rule {
        if rule.kind == "holiday_off" {
            return Some(SemesterDaySchedule {
                date: target_ymd.to_string(),
                semester_name: semester.name.clone(),
                week_number: in_range_week,
                natural_weekday,
                effective_weekday: natural_weekday,
                is_holiday_off: true,
                adjustment_label: Some(rule.label.clone()),
                courses_today: Vec::new(),
            });
        }
    }

    let effective_week = matched_rule
        .and_then(|r| r.makeup_week_number)
        .or(in_range_week);
    let effective_weekday = matched_rule
        .and_then(|r| r.makeup_weekday)
        .unwrap_or(natural_weekday);

    let mut courses_today = Vec::new();
    if let Some(wk) = effective_week {
        for c in courses {
            if c.semester_id != semester.id || c.deleted_at.is_some() {
                continue;
            }
            if wk < c.start_week || wk > c.end_week || c.weekday != effective_weekday {
                continue;
            }
            let parity_ok = match c.week_parity.as_str() {
                "odd" => wk % 2 == 1,
                "even" => wk % 2 == 0,
                _ => true,
            };
            if parity_ok {
                courses_today.push(c.clone());
            }
        }
        courses_today.sort_by(|a, b| a.time_slot.cmp(&b.time_slot));
    }

    Some(SemesterDaySchedule {
        date: target_ymd.to_string(),
        semester_name: semester.name.clone(),
        week_number: effective_week,
        natural_weekday,
        effective_weekday,
        is_holiday_off: false,
        adjustment_label: matched_rule.map(|r| r.label.clone()),
        courses_today,
    })
}

pub const STUDENT_MILESTONE_STEPS: &[&str] = &[
    "文献综述与选题定向",
    "开题报告答辩",
    "核心章节初稿",
    "中期考核",
    "学位论文统稿",
    "院内预答辩",
    "双盲评审与修改",
    "正式答辩与学位授予",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentMilestone {
    pub step: String,
    pub done: bool,
    #[serde(default)]
    pub target_date: Option<String>,
    #[serde(default)]
    pub completed_date: Option<String>,
    #[serde(default)]
    pub note: String,
}

pub fn default_student_milestones() -> Vec<StudentMilestone> {
    STUDENT_MILESTONE_STEPS
        .iter()
        .map(|s| StudentMilestone {
            step: (*s).to_string(),
            done: false,
            target_date: None,
            completed_date: None,
            note: String::new(),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Student {
    pub id: String,
    pub name: String,
    pub student_number: String,
    pub enrollment_year: i32,
    /// `"学硕"` | `"专硕"` | `"博士"` | `"本科毕设"`
    pub program_type: String,
    pub advisor_name: String,
    pub research_direction: String,
    pub expected_graduation: String,
    pub current_status: String,
    pub linked_thesis_writing_id: Option<String>,
    pub milestones: Vec<StudentMilestone>,
    pub faculty_only_memo: String,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub supervision_count: usize,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewStudentInput {
    pub name: String,
    pub student_number: String,
    pub enrollment_year: i32,
    pub program_type: String,
    pub research_direction: String,
    pub expected_graduation: String,
    pub current_status: String,
    pub linked_thesis_writing_id: Option<String>,
    pub faculty_only_memo: String,
    pub visibility: Visibility,
}

impl Default for NewStudentInput {
    fn default() -> Self {
        Self {
            name: String::new(),
            student_number: String::new(),
            enrollment_year: 2026,
            program_type: "学硕".to_string(),
            research_direction: String::new(),
            expected_graduation: "2029-06".to_string(),
            current_status: "在读".to_string(),
            linked_thesis_writing_id: None,
            faculty_only_memo: String::new(),
            visibility: Visibility::Private,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupervisionRecord {
    pub id: String,
    pub student_id: String,
    pub record_date: String,
    pub record_kind: String,
    pub student_progress: String,
    pub advisor_feedback: String,
    pub next_submission_date: Option<String>,
    pub created_by: String,
    pub created_by_name: String,
    pub created_at: String,
}

// ============================================================================
// 3. 保留外围模块 2：RSS / Atom / Crossref ISSN 学术动态订阅轮询
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedSource {
    pub id: String,
    pub name: String,
    /// `"rss"` | `"crossref"`
    pub source_type: String,
    pub feed_url: String,
    pub issn: String,
    pub category: String,
    pub linked_journal_id: Option<String>,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub is_active: bool,
    pub poll_interval_hours: i32,
    pub last_fetched_at: Option<String>,
    pub last_error: String,
    pub item_count: usize,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewFeedSourceInput {
    pub name: String,
    pub source_type: String,
    pub feed_url: String,
    pub issn: String,
    pub category: String,
    pub linked_journal_id: Option<String>,
    pub visibility: Visibility,
}

impl Default for NewFeedSourceInput {
    fn default() -> Self {
        Self {
            name: String::new(),
            source_type: "rss".to_string(),
            feed_url: String::new(),
            issn: String::new(),
            category: "期刊最新目录".to_string(),
            linked_journal_id: None,
            visibility: Visibility::Private,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedItem {
    pub id: String,
    pub source_id: String,
    pub source_name: String,
    pub source_category: String,
    pub external_guid: String,
    pub title: String,
    pub url: String,
    pub authors: String,
    pub summary: String,
    pub published_at: Option<String>,
    pub doi: String,
    pub is_recommended: bool,
    pub recommended_by_name: String,
    pub recommend_note: String,
    pub promoted_idea_id: Option<String>,
    pub is_read: bool,
    pub is_starred: bool,
    pub annotation: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ParsedFeedEntry {
    pub guid: String,
    pub title: String,
    pub url: String,
    pub authors: String,
    pub summary: String,
    pub published_at: Option<String>,
    pub doi: String,
}

/// 纯 Rust 轻量 RSS 2.0 (`<item>`) 与 Atom (`<entry>`) 解析器（支持 CDATA 与常见 HTML 实体反转义）
pub fn parse_rss_or_atom_xml(xml: &str) -> Vec<ParsedFeedEntry> {
    let mut items = Vec::new();
    let tag = if xml.contains("<item") {
        "item"
    } else if xml.contains("<entry") {
        "entry"
    } else {
        return items;
    };

    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let mut cursor = xml;

    while let Some(start_idx) = cursor.find(&open_pat) {
        let after_open = &cursor[start_idx..];
        let Some(tag_end) = after_open.find('>') else {
            break;
        };
        let inner_start = &after_open[tag_end + 1..];
        let Some(end_idx) = inner_start.find(&close_pat) else {
            break;
        };
        let block = &inner_start[..end_idx];
        cursor = &inner_start[end_idx + close_pat.len()..];

        let title = clean_xml_text(&extract_xml_tag(block, "title").unwrap_or_default());
        if title.is_empty() {
            continue;
        }
        let link = extract_atom_href(block)
            .or_else(|| extract_xml_tag(block, "link"))
            .map(|s| clean_xml_text(&s))
            .unwrap_or_default();
        let guid = extract_xml_tag(block, "guid")
            .or_else(|| extract_xml_tag(block, "id"))
            .map(|s| clean_xml_text(&s))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if !link.is_empty() {
                    link.clone()
                } else {
                    title.clone()
                }
            });
        let authors = extract_xml_tag(block, "dc:creator")
            .or_else(|| extract_xml_tag(block, "author"))
            .map(|s| clean_xml_text(&strip_html_tags(&unwrap_cdata(&s))))
            .unwrap_or_default();
        let summary_raw = extract_xml_tag(block, "description")
            .or_else(|| extract_xml_tag(block, "summary"))
            .or_else(|| extract_xml_tag(block, "content:encoded"))
            .or_else(|| extract_xml_tag(block, "content"))
            .unwrap_or_default();
        let summary = truncate_chars(
            &clean_xml_text(&strip_html_tags(&unwrap_cdata(&summary_raw))),
            320,
        );
        let pub_date = extract_xml_tag(block, "pubDate")
            .or_else(|| extract_xml_tag(block, "published"))
            .or_else(|| extract_xml_tag(block, "updated"))
            .or_else(|| extract_xml_tag(block, "dc:date"))
            .map(|s| clean_xml_text(&s))
            .filter(|s| !s.is_empty());
        let doi = extract_xml_tag(block, "prism:doi")
            .or_else(|| extract_xml_tag(block, "dc:identifier"))
            .map(|s| clean_xml_text(&s))
            .filter(|s| s.contains("10."))
            .unwrap_or_default();

        items.push(ParsedFeedEntry {
            guid,
            title,
            url: link,
            authors,
            summary,
            published_at: pub_date,
            doi,
        });
    }
    items
}

/// 解析 Crossref `journals/{issn}/works` JSON 响应
pub fn parse_crossref_works_json(raw_json: &str) -> Vec<ParsedFeedEntry> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(raw_json) else {
        return Vec::new();
    };
    let Some(arr) = root
        .get("message")
        .and_then(|m| m.get("items"))
        .and_then(|i| i.as_array())
    else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in arr {
        let title = item
            .get("title")
            .and_then(|t| t.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }
        let doi = item
            .get("DOI")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let url = item
            .get("URL")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                if !doi.is_empty() {
                    format!("https://doi.org/{doi}")
                } else {
                    String::new()
                }
            });
        let authors = item
            .get("author")
            .and_then(|a| a.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|au| {
                        let given = au.get("given").and_then(|v| v.as_str()).unwrap_or("");
                        let family = au.get("family").and_then(|v| v.as_str()).unwrap_or("");
                        let full = format!("{given} {family}").trim().to_string();
                        if full.is_empty() {
                            None
                        } else {
                            Some(full)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let abstract_txt = item
            .get("abstract")
            .and_then(|v| v.as_str())
            .map(|s| truncate_chars(&clean_xml_text(&strip_html_tags(s)), 320))
            .unwrap_or_default();
        let pub_ymd = item
            .pointer("/published/date-parts/0")
            .and_then(|dp| dp.as_array())
            .and_then(|parts| {
                let y = parts.first()?.as_i64()?;
                let m = parts.get(1).and_then(|v| v.as_i64()).unwrap_or(1);
                let d = parts.get(2).and_then(|v| v.as_i64()).unwrap_or(1);
                Some(format!("{y:04}-{m:02}-{d:02}"))
            });

        out.push(ParsedFeedEntry {
            guid: if !doi.is_empty() {
                doi.clone()
            } else {
                title.clone()
            },
            title,
            url,
            authors,
            summary: abstract_txt,
            published_at: pub_ymd,
            doi,
        });
    }
    out
}

fn extract_xml_tag(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start = block.find(&open)?;
    let rest = &block[start + open.len()..];
    let gt = rest.find('>')?;
    // 自闭合标签无内部文本
    if rest[..gt].trim_end().ends_with('/') {
        return None;
    }
    let content_start = &rest[gt + 1..];
    let end = content_start.find(&close)?;
    Some(content_start[..end].to_string())
}

fn extract_atom_href(block: &str) -> Option<String> {
    let idx = block.find("<link")?;
    let rest = &block[idx..];
    let gt = rest.find('>')?;
    let tag_head = &rest[..gt];
    let href_pos = tag_head.find("href=")?;
    let after = &tag_head[href_pos + 5..];
    let quote = after.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = &after[1..];
    let end_q = inner.find(quote)?;
    Some(inner[..end_q].to_string())
}

fn unwrap_cdata(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(stripped) = trimmed
        .strip_prefix("<![CDATA[")
        .and_then(|r| r.strip_suffix("]]>"))
    {
        stripped.to_string()
    } else {
        trimmed.replace("<![CDATA[", "").replace("]]>", "")
    }
}

fn clean_xml_text(raw: &str) -> String {
    unwrap_cdata(raw)
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_html_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let head: String = s.chars().take(max_chars).collect();
        format!("{head}…")
    }
}

// ============================================================================
// 4. 保留外围模块 3：Zotero 文献库本地凭据与集合/条目快照关联
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ZoteroConfig {
    pub user_library_id: String,
    pub group_library_id: String,
    pub group_library_name: String,
    /// 纯本机只读 API Key，严格留存本机 SQLite，绝不进入 sync_outbox
    pub api_key_readonly: String,
    /// `"user"` | `"group"`
    pub default_library_type: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoteroLink {
    pub id: String,
    pub entity_type: String,
    pub entity_id: String,
    /// `"item"` | `"collection"`
    pub link_kind: String,
    /// `"user"` | `"group"`
    pub library_type: String,
    pub library_id: String,
    pub zotero_key: String,
    pub title: String,
    pub authors: String,
    pub year: String,
    pub publication_title: String,
    pub doi: String,
    pub note: String,
    pub created_by: String,
    pub created_at: String,
}

impl ZoteroLink {
    /// 生成一键唤起本地 Zotero 桌面客户端的 `zotero://select/...` 协议深链接
    pub fn desktop_open_uri(&self) -> String {
        let key = self.zotero_key.trim();
        let target = if self.link_kind == "collection" {
            "collections"
        } else {
            "items"
        };
        if self.library_type == "group" && !self.library_id.trim().is_empty() {
            format!(
                "zotero://select/groups/{}/{target}/{key}",
                self.library_id.trim()
            )
        } else {
            format!("zotero://select/library/{target}/{key}")
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewZoteroLinkInput {
    pub entity_type: String,
    pub entity_id: String,
    pub link_kind: String,
    pub library_type: String,
    pub library_id: String,
    pub zotero_key: String,
    pub title: String,
    pub authors: String,
    pub year: String,
    pub publication_title: String,
    pub doi: String,
    pub note: String,
}

impl Default for NewZoteroLinkInput {
    fn default() -> Self {
        Self {
            entity_type: String::new(),
            entity_id: String::new(),
            link_kind: "item".to_string(),
            library_type: "user".to_string(),
            library_id: String::new(),
            zotero_key: String::new(),
            title: String::new(),
            authors: String::new(),
            year: String::new(),
            publication_title: String::new(),
            doi: String::new(),
            note: String::new(),
        }
    }
}

// ============================================================================
// 5. 原生 MCP Server 令牌治理、高危操作待审批单与本地定时到期预警
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpTokenRecord {
    pub id: String,
    pub name: String,
    pub token_prefix: String,
    pub scopes: Vec<String>,
    pub expires_at: Option<String>,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpPendingAction {
    pub id: String,
    pub token_name: String,
    pub tool_name: String,
    pub risk_reason: String,
    pub preview_summary: String,
    pub payload_json: String,
    pub confirmation_code: String,
    /// `"pending"` | `"approved"` | `"rejected"`
    pub status: String,
    pub execution_result: String,
    pub resolved_at: Option<String>,
    pub expires_at: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalDeadlineAlert {
    pub key: String,
    pub title: String,
    pub module_zh: String,
    pub due_date: String,
    pub days_left: i64,
    pub is_official: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semester_schedule_handles_parity_holiday_off_and_makeup_class() {
        let sem = Semester {
            id: "sem-2026-fall".to_string(),
            name: "2026-2027 学年第一学期".to_string(),
            first_monday_date: "2026-09-07".to_string(), // 周一
            total_weeks: 18,
            is_current: true,
            adjustments: vec![
                HolidayAdjustmentRule {
                    date: "2026-10-01".to_string(), // 第 4 周周四：国庆停课
                    kind: "holiday_off".to_string(),
                    label: "国庆节放假停课".to_string(),
                    makeup_weekday: None,
                    makeup_week_number: None,
                },
                HolidayAdjustmentRule {
                    date: "2026-10-10".to_string(), // 第 5 周周六：补第 4 周周四课
                    kind: "makeup_class".to_string(),
                    label: "国庆调休补第4周周四课".to_string(),
                    makeup_weekday: Some(4),
                    makeup_week_number: Some(4),
                },
            ],
            created_by: "u1".to_string(),
            created_at: "2026-09-01".to_string(),
        };

        let even_thursday_course = Course {
            id: "crs-1".to_string(),
            semester_id: sem.id.clone(),
            name: "中国近现代社会经济史专题".to_string(),
            course_code: "HIST302".to_string(),
            target_audience: "硕士生".to_string(),
            course_type: "专业核心课".to_string(),
            credits: 2.0,
            total_hours: 32,
            start_week: 1,
            end_week: 16,
            week_parity: "even".to_string(), // 双周周四上课
            weekday: 4,
            time_slot: "14:00-15:35".to_string(),
            classroom: "瘦西湖校区文科楼 305".to_string(),
            instructors_text: "王教授".to_string(),
            assessment_method: "读书报告 + 期末论文".to_string(),
            assessment_nodes: Vec::new(),
            zotero_collection_key: String::new(),
            visibility: Visibility::Private,
            group_id: None,
            session_count: 0,
            created_by: "u1".to_string(),
            created_at: String::new(),
            updated_at: String::new(),
            deleted_at: None,
        };

        let courses = vec![even_thursday_course];

        // 1. 第 1 周周四 (2026-09-10)：单周，双周课不上
        let w1 = compute_semester_schedule_for_date(&sem, &courses, "2026-09-10").unwrap();
        assert_eq!(w1.week_number, Some(1));
        assert_eq!(w1.natural_weekday, 4);
        assert!(w1.courses_today.is_empty());

        // 2. 第 2 周周四 (2026-09-17)：双周，正常排课
        let w2 = compute_semester_schedule_for_date(&sem, &courses, "2026-09-17").unwrap();
        assert_eq!(w2.week_number, Some(2));
        assert_eq!(w2.courses_today.len(), 1);

        // 3. 第 4 周周四 (2026-10-01)：虽是双周周四，但命中 holiday_off 国庆停课
        let oct1 = compute_semester_schedule_for_date(&sem, &courses, "2026-10-01").unwrap();
        assert!(oct1.is_holiday_off);
        assert!(oct1.courses_today.is_empty());

        // 4. 第 5 周周六 (2026-10-10)：命中 makeup_class 补第 4 周（双周）周四课！
        let oct10 = compute_semester_schedule_for_date(&sem, &courses, "2026-10-10").unwrap();
        assert_eq!(oct10.natural_weekday, 6);
        assert_eq!(oct10.effective_weekday, 4);
        assert_eq!(oct10.week_number, Some(4));
        assert_eq!(oct10.courses_today.len(), 1);
    }

    #[test]
    fn parses_rss_and_atom_feeds_and_zotero_deep_links() {
        let rss = r#"
            <?xml version="1.0" encoding="UTF-8"?>
            <rss version="2.0">
              <channel>
                <title>历史研究最新目录</title>
                <item>
                  <title><![CDATA[清代江南市镇牙行与商税演变]]></title>
                  <link>https://example.org/articles/101</link>
                  <guid>art-101</guid>
                  <dc:creator>王明</dc:creator>
                  <description><![CDATA[<p>本文利用新出碑刻与契约文书探讨清代牙行制度。</p>]]></description>
                  <pubDate>2026-11-20</pubDate>
                </item>
              </channel>
            </rss>
        "#;
        let items = parse_rss_or_atom_xml(rss);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "清代江南市镇牙行与商税演变");
        assert_eq!(items[0].authors, "王明");
        assert_eq!(
            items[0].summary,
            "本文利用新出碑刻与契约文书探讨清代牙行制度。"
        );

        let link = ZoteroLink {
            id: "zl-1".to_string(),
            entity_type: "writing".to_string(),
            entity_id: "w-1".to_string(),
            link_kind: "item".to_string(),
            library_type: "group".to_string(),
            library_id: "518290".to_string(),
            zotero_key: "ABCD1234".to_string(),
            title: "江南市镇史料汇编".to_string(),
            authors: String::new(),
            year: "2024".to_string(),
            publication_title: String::new(),
            doi: String::new(),
            note: String::new(),
            created_by: "u1".to_string(),
            created_at: String::new(),
        };
        assert_eq!(
            link.desktop_open_uri(),
            "zotero://select/groups/518290/items/ABCD1234"
        );
    }
}
