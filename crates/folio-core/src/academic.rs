use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::models::{DeadlineType, TodoPriority};
use crate::sync::Visibility;

// ============================================================================
// 1. 科研总账时间轴事件与研究主线模型
// ============================================================================

pub const TIMELINE_EVENT_KINDS: &[&str] = &["开始", "投出", "进展", "退稿", "录用", "节点", "结束"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineNodeReminder {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_lead_days")]
    pub lead_days: Vec<i32>,
    #[serde(default = "default_notify_time")]
    pub notify_time: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deadline_type: Option<DeadlineType>,
}

fn default_lead_days() -> Vec<i32> {
    vec![3, 0]
}

fn default_notify_time() -> String {
    "09:00".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerTimelineEvent {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// 日期：支持 `YYYY`、`YYYY-MM` 或 `YYYY-MM-DD`
    pub d: String,
    /// 节点类型：开始 / 投出 / 进展 / 退稿 / 录用 / 节点 / 结束
    #[serde(default = "default_event_kind")]
    pub k: String,
    /// 节点说明
    #[serde(default)]
    pub t: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reminder: Option<TimelineNodeReminder>,
}

fn default_event_kind() -> String {
    "进展".to_string()
}

/// 解析弹性日期字符串（`YYYY-MM-DD` / `YYYY-MM` -> 15日 / `YYYY` -> 06-15）为 `(year, month, day)`
pub fn parse_flexible_ymd(raw: &str) -> Option<(i32, u32, u32)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let parts: Vec<&str> = s.split('-').collect();
    match parts.as_slice() {
        [y] if y.len() == 4 => {
            let year: i32 = y.parse().ok()?;
            Some((year, 6, 15))
        }
        [y, m] if y.len() == 4 => {
            let year: i32 = y.parse().ok()?;
            let month: u32 = m.parse().ok()?;
            if (1..=12).contains(&month) {
                Some((year, month, 15))
            } else {
                None
            }
        }
        [y, m, d] if y.len() == 4 => {
            let year: i32 = y.parse().ok()?;
            let month: u32 = m.parse().ok()?;
            let day_clean: String = d.chars().take_while(|c| c.is_ascii_digit()).collect();
            let day: u32 = day_clean.parse().ok()?;
            if (1..=12).contains(&month) && (1..=31).contains(&day) {
                Some((year, month, day))
            } else {
                None
            }
        }
        _ => None,
    }
}

pub fn sort_timeline_events(events: &mut [LedgerTimelineEvent]) {
    events.sort_by_key(|e| parse_flexible_ymd(&e.d).unwrap_or((0, 0, 0)));
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchLineDef {
    pub id: String,
    pub name: String,
    #[serde(default = "default_line_color")]
    pub color: String,
}

fn default_line_color() -> String {
    "#9e5256".to_string()
}

pub fn parse_related_codes(raw: &str) -> Vec<String> {
    raw.split([',', '，', ';', '；', ' ', '\t', '、'])
        .map(|s| s.trim().to_uppercase())
        .filter(|s| !s.is_empty())
        .collect()
}

// ============================================================================
// 2. 课题项目（Projects）与结项硬指标自动核验引擎
// ============================================================================

pub const PROJECT_STATUSES: &[&str] = &[
    "选题储备",
    "申报书打磨",
    "已申报待立项",
    "未立项沉淀",
    "在研推进",
    "中期检查",
    "结项准备",
    "结项审核中",
    "已结项归档",
];

pub const PROJECT_LEVELS: &[&str] = &["国家级", "省部级", "市厅与校级", "横向与智库"];

pub const PROJECT_CATEGORIES: &[&str] = &[
    "国家社科基金重大项目",
    "国家社科基金重点项目",
    "国家社科基金一般项目",
    "国家社科基金青年项目",
    "国家社科基金西部项目",
    "国家社科基金后期资助项目",
    "国家社科基金中华学术外译项目",
    "国社科社团项目",
    "全国教育科学规划国家级项目",
    "教育部人文社科规划基金",
    "教育部人文社科青年基金",
    "教育部人文社科专项任务",
    "省级社科基金项目",
    "省专项",
    "省高校哲社重大/重点项目",
    "市社科联课题",
    "校级人文社科培育基金",
    "教改课题",
    "政府决策咨询委托课题",
    "企事业单位横向课题",
];

pub const EVALUATION_GRADES: &[&str] = &["", "优秀", "良好", "合格", "免于鉴定"];
pub const PROJECT_SUBTASK_STATUSES: &[&str] = &["待启动", "进行中", "已完成"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMember {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    pub name: String,
    #[serde(default = "default_member_role")]
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtopic: Option<String>,
}

fn default_member_role() -> String {
    "课题组成员".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectClosingRequirement {
    pub id: String,
    pub label: String,
    #[serde(default = "default_any")]
    pub min_tier: String,
    #[serde(default = "default_any")]
    pub achievement_type: String,
    #[serde(default = "default_one")]
    pub required_count: i32,
    #[serde(default)]
    pub require_first_funding: bool,
    #[serde(default)]
    pub notes: String,
}

fn default_any() -> String {
    "any".to_string()
}

fn default_one() -> i32 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BudgetBreakdownItem {
    pub category: String,
    pub allocated: f64,
    pub spent: f64,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectFundingOverview {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_budget: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direct_budget: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indirect_budget: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub received_amount: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spent_amount: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub budget_breakdown: Vec<BudgetBreakdownItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_spending_reminder: Option<String>,
}

impl ProjectFundingOverview {
    pub fn execution_rate_pct(&self) -> Option<i32> {
        let total = self.total_budget?;
        let spent = self.spent_amount?;
        if total > 0.0 {
            Some(((spent / total) * 100.0).round() as i32)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectProposalIteration {
    pub year: i32,
    pub version_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_limit: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_feedback: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSubtask {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub assignee_id: Option<String>,
    pub assignee_name: String,
    pub status: String,
    pub due_date: Option<String>,
    pub notes: String,
    pub sort_order: i32,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub title: String,
    pub approval_number: String,
    pub category: String,
    pub level: String,
    pub discipline: String,
    pub status: String,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub pi_user_id: Option<String>,
    pub pi_name: String,
    pub members: Vec<ProjectMember>,
    pub proposal_year: Option<i32>,
    pub start_date: Option<String>,
    pub official_end_date: Option<String>,
    pub is_extended: bool,
    pub extended_end_date: Option<String>,
    pub core_question: String,
    pub framework_summary: String,
    pub expected_output_form: String,
    pub exemption_rule_note: String,
    pub closing_requirements: Vec<ProjectClosingRequirement>,
    pub proposal_history: Vec<ProjectProposalIteration>,
    pub funding_overview: ProjectFundingOverview,
    pub source_idea_id: Option<String>,
    pub zotero_collection_key: String,
    pub evaluation_grade: String,
    pub short_code: String,
    pub research_line: String,
    pub assessment_points: i32,
    pub points_confirmed: bool,
    pub related_codes: String,
    pub events: Vec<LedgerTimelineEvent>,
    pub is_pinned: bool,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

impl Project {
    pub fn effective_end_date(&self) -> Option<&str> {
        if self.is_extended {
            self.extended_end_date
                .as_deref()
                .or(self.official_end_date.as_deref())
        } else {
            self.official_end_date.as_deref()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewProjectInput {
    pub short_code: String,
    pub title: String,
    pub approval_number: String,
    pub category: String,
    pub level: String,
    pub discipline: String,
    pub status: String,
    pub proposal_year: Option<i32>,
    pub start_date: Option<String>,
    pub official_end_date: Option<String>,
    pub core_question: String,
    pub framework_summary: String,
    pub expected_output_form: String,
    pub exemption_rule_note: String,
    pub closing_requirements: Vec<ProjectClosingRequirement>,
    pub funding_overview: ProjectFundingOverview,
    pub members: Vec<ProjectMember>,
    pub research_line: String,
    pub assessment_points: i32,
    pub points_confirmed: bool,
    pub related_codes: String,
    pub events: Vec<LedgerTimelineEvent>,
    pub visibility: Visibility,
}

impl Default for NewProjectInput {
    fn default() -> Self {
        Self {
            short_code: String::new(),
            title: String::new(),
            approval_number: String::new(),
            category: "省级社科基金项目".to_string(),
            level: "省部级".to_string(),
            discipline: String::new(),
            status: "在研推进".to_string(),
            proposal_year: Some(2026),
            start_date: None,
            official_end_date: None,
            core_question: String::new(),
            framework_summary: String::new(),
            expected_output_form: "系列论文".to_string(),
            exemption_rule_note: String::new(),
            closing_requirements: Vec::new(),
            funding_overview: ProjectFundingOverview::default(),
            members: Vec::new(),
            research_line: String::new(),
            assessment_points: 0,
            points_confirmed: false,
            related_codes: String::new(),
            events: Vec::new(),
            visibility: Visibility::Private,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectAchievementLink {
    pub id: String,
    pub project_id: String,
    pub achievement_id: String,
    pub funding_rank: i32,
    pub note: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosingRequirementCheck {
    pub requirement: ProjectClosingRequirement,
    pub matched_published: usize,
    pub matched_in_review: usize,
    pub matched_drafting: usize,
    pub shortfall: i32,
    pub met: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectClosingEvaluation {
    pub project_id: String,
    pub published_count: usize,
    pub in_review_count: usize,
    pub drafting_count: usize,
    pub total_required: i32,
    pub total_met: i32,
    pub progress_pct: i32,
    pub all_met: bool,
    pub checks: Vec<ClosingRequirementCheck>,
}

fn strict_tier_order(tier: &str) -> Option<u8> {
    match tier.trim() {
        "顶尖" => Some(0),
        "顶级" => Some(1),
        "一级" => Some(2),
        "二级" => Some(3),
        "三级" => Some(4),
        "核心收录" => Some(5),
        _ => None,
    }
}

/// 严格对齐 `projects.ts` 的级别达标判断
pub fn tier_meets_requirement(actual_tier: &str, min_tier: &str) -> bool {
    let min_t = min_tier.trim();
    if min_t.is_empty() || min_t == "any" {
        return true;
    }
    let act_t = actual_tier.trim();
    if act_t.is_empty() {
        return false;
    }
    match (strict_tier_order(act_t), strict_tier_order(min_t)) {
        (Some(a), Some(m)) => a <= m,
        _ => false,
    }
}

/// 课题结项硬指标自动核验引擎（严格复刻 `evaluateProjectClosingStatus`）
pub fn evaluate_project_closing(
    project: &Project,
    linked_achievements: &[(ProjectAchievementLink, Achievement)],
    linked_writings: &[Writing],
    rounds_by_writing: &BTreeMap<String, Vec<SubmissionRound>>,
) -> ProjectClosingEvaluation {
    let mut latest_tier_by_writing: BTreeMap<String, String> = BTreeMap::new();
    for (wid, rounds) in rounds_by_writing {
        for r in rounds {
            if !r.journal_tier_snapshot.trim().is_empty() {
                latest_tier_by_writing.insert(wid.clone(), r.journal_tier_snapshot.clone());
            }
        }
    }

    let published_count = linked_achievements.len();
    let in_review_count = linked_writings
        .iter()
        .filter(|w| {
            matches!(
                w.status.as_str(),
                "审稿中"
                    | "退修"
                    | "录用待刊"
                    | "渠道报送"
                    | "采纳/批示跟踪"
                    | "出版社三审三校"
            )
        })
        .count();
    let drafting_count = linked_writings
        .iter()
        .filter(|w| {
            !matches!(
                w.status.as_str(),
                "审稿中"
                    | "退修"
                    | "录用待刊"
                    | "正式发表"
                    | "付印出版"
                    | "认定归档"
                    | "终稿归档"
                    | "暂缓搁置"
            )
        })
        .count();

    let mut checks = Vec::with_capacity(project.closing_requirements.len());
    for req in &project.closing_requirements {
        let matched_published = linked_achievements
            .iter()
            .filter(|(link, ach)| {
                if req.require_first_funding && link.funding_rank != 1 {
                    return false;
                }
                if !req.achievement_type.is_empty()
                    && req.achievement_type != "any"
                    && ach.achievement_type != req.achievement_type
                {
                    return false;
                }
                tier_meets_requirement(&ach.journal_tier_snapshot, &req.min_tier)
            })
            .count();

        let matched_in_review = linked_writings
            .iter()
            .filter(|w| {
                if !matches!(w.status.as_str(), "审稿中" | "退修" | "录用待刊") {
                    return false;
                }
                let funding = w.funding_links.iter().find(|f| f.project_id == project.id);
                if req.require_first_funding && funding.map(|f| f.rank) != Some(1) {
                    return false;
                }
                if !req.min_tier.is_empty() && req.min_tier != "any" {
                    if let Some(t) = latest_tier_by_writing.get(&w.id) {
                        if !t.is_empty() && !tier_meets_requirement(t, &req.min_tier) {
                            return false;
                        }
                    }
                }
                true
            })
            .count();

        let matched_drafting = linked_writings
            .iter()
            .filter(|w| {
                matches!(
                    w.status.as_str(),
                    "选题与文献准备"
                        | "提纲论证"
                        | "初稿撰写"
                        | "组内讨论修改"
                        | "投稿选刊"
                )
            })
            .count();

        let shortfall = (req.required_count - matched_published as i32).max(0);
        let met = shortfall == 0;
        checks.push(ClosingRequirementCheck {
            requirement: req.clone(),
            matched_published,
            matched_in_review,
            matched_drafting,
            shortfall,
            met,
        });
    }

    let total_required: i32 = checks.iter().map(|c| c.requirement.required_count).sum();
    let total_met: i32 = checks
        .iter()
        .map(|c| (c.matched_published as i32).min(c.requirement.required_count))
        .sum();
    let progress_pct = if total_required > 0 {
        ((total_met as f64 / total_required as f64) * 100.0).round() as i32
    } else {
        100
    };
    let all_met = checks.iter().all(|c| c.met);

    ProjectClosingEvaluation {
        project_id: project.id.clone(),
        published_count,
        in_review_count,
        drafting_count,
        total_required,
        total_met,
        progress_pct,
        all_met,
        checks,
    }
}

// ============================================================================
// 3. 写作管理（Writings，全 6 类 GB/T 7714 文体 + 投审稿轮次 + 专著章节 + 话题想法流）
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WritingType {
    #[default]
    JournalPaper,
    Newspaper,
    Book,
    PolicyReport,
    Thesis,
    ConferencePaper,
}

impl WritingType {
    pub const ALL: &'static [WritingType] = &[
        Self::JournalPaper,
        Self::Newspaper,
        Self::Book,
        Self::PolicyReport,
        Self::Thesis,
        Self::ConferencePaper,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::JournalPaper => "journal_paper",
            Self::Newspaper => "newspaper",
            Self::Book => "book",
            Self::PolicyReport => "policy_report",
            Self::Thesis => "thesis",
            Self::ConferencePaper => "conference_paper",
        }
    }

    pub fn gbt_code(self) -> &'static str {
        match self {
            Self::JournalPaper => "J",
            Self::Newspaper => "N",
            Self::Book => "M",
            Self::PolicyReport => "R",
            Self::Thesis => "D",
            Self::ConferencePaper => "C",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::JournalPaper => "期刊论文",
            Self::Newspaper => "报纸理论文章",
            Self::Book => "图书与译著",
            Self::PolicyReport => "资政与研究报告",
            Self::Thesis => "学位论文",
            Self::ConferencePaper => "会议论文",
        }
    }

    pub fn default_target_words(self) -> i32 {
        match self {
            Self::JournalPaper => 15_000,
            Self::Newspaper => 3_000,
            Self::Book => 150_000,
            Self::PolicyReport => 3_500,
            Self::Thesis => 50_000,
            Self::ConferencePaper => 8_000,
        }
    }

    pub fn statuses(self) -> &'static [&'static str] {
        match self {
            Self::JournalPaper => &[
                "选题与文献准备",
                "提纲论证",
                "初稿撰写",
                "组内讨论修改",
                "投稿选刊",
                "审稿中",
                "退修",
                "录用待刊",
                "正式发表",
                "暂缓搁置",
            ],
            Self::Newspaper => &[
                "选题构思",
                "初稿撰写",
                "投稿待审",
                "审稿中",
                "拟刊发",
                "正式发表",
                "暂缓搁置",
            ],
            Self::Book => &[
                "选题策划与立项",
                "全书大纲审定",
                "分章撰写",
                "统稿与引注体例统一",
                "出版社三审三校",
                "书号下达与清样核红",
                "付印出版",
                "暂缓搁置",
            ],
            Self::PolicyReport => &[
                "选题/委托命题",
                "调研与资料整编",
                "初稿撰写",
                "专家内审打磨",
                "渠道报送",
                "采纳/批示跟踪",
                "认定归档",
                "暂缓搁置",
            ],
            Self::Thesis => &[
                "选题酝酿",
                "开题报告",
                "史料/田野/实证推进",
                "章节初稿",
                "中期考核",
                "全文统稿与查重预答辩",
                "匿名送审（盲审）",
                "盲审意见修改",
                "正式答辩",
                "终稿归档",
            ],
            Self::ConferencePaper => &[
                "选题构思",
                "摘要投稿",
                "全文撰写",
                "会议审稿中",
                "录用待宣读",
                "已宣读/收入论文集",
                "暂缓搁置",
            ],
        }
    }

    pub fn terminal_status(self) -> &'static str {
        match self {
            Self::Book => "付印出版",
            Self::PolicyReport => "认定归档",
            Self::Thesis => "终稿归档",
            Self::ConferencePaper => "已宣读/收入论文集",
            Self::JournalPaper | Self::Newspaper => "正式发表",
        }
    }

    pub fn default_achievement_type(self) -> &'static str {
        match self {
            Self::JournalPaper => "期刊论文",
            Self::Newspaper => "报纸理论文章",
            Self::Book => "学术专著",
            Self::PolicyReport => "资政采纳与批示",
            Self::Thesis => "学位论文",
            Self::ConferencePaper => "学术会议报告",
        }
    }
}

impl fmt::Display for WritingType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WritingType {
    type Err = CoreError;

    fn from_str(s: &str) -> CoreResult<Self> {
        match s.trim() {
            "journal_paper" => Ok(Self::JournalPaper),
            "newspaper" => Ok(Self::Newspaper),
            "book" => Ok(Self::Book),
            "policy_report" => Ok(Self::PolicyReport),
            "thesis" => Ok(Self::Thesis),
            "conference_paper" => Ok(Self::ConferencePaper),
            other => Err(CoreError::Parse(format!("未知写作类型: {other}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WritingAuthorEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    pub name: String,
    #[serde(default = "default_one")]
    pub order: i32,
    #[serde(default)]
    pub is_corresponding: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contribution: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WritingFundingLink {
    pub project_id: String,
    pub project_title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_number: Option<String>,
    #[serde(default = "default_one")]
    pub rank: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WritingOutlineItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub done: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlindReviewScore {
    pub reviewer_label: String,
    pub grade: String,
    #[serde(default)]
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefenseChecklistItem {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WritingTypeMeta {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor_contact: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contract_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publication_fund: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commissioning_org: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_channel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submission_batch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submission_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_limit_note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adoption_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adoption_department_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instruction_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instruction_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thesis_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub student_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub degree_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pre_defense_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blind_review_deadline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub defense_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plagiarism_rate: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blind_review_scores: Vec<BlindReviewScore>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub defense_revision_checklist: Vec<DefenseChecklistItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Writing {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub writing_type: WritingType,
    pub status: String,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub language: String,
    pub target_words: i32,
    pub current_words: i32,
    pub lead_author_id: Option<String>,
    pub lead_author_name: String,
    pub co_authors: Vec<WritingAuthorEntry>,
    pub funding_links: Vec<WritingFundingLink>,
    pub source_idea_id: Option<String>,
    pub zotero_collection_key: String,
    pub abstract_draft: String,
    pub outline_items: Vec<WritingOutlineItem>,
    pub current_blocker: String,
    pub next_action: String,
    pub internal_target_date: Option<String>,
    pub official_deadline: Option<String>,
    pub external_doc_url: String,
    pub type_meta: WritingTypeMeta,
    pub promoted_achievement_id: Option<String>,
    pub short_code: String,
    pub research_line: String,
    pub is_active_focus: bool,
    pub estimated_weeks: i32,
    pub assessment_points: i32,
    pub points_confirmed: bool,
    pub related_codes: String,
    pub venue_tier_note: String,
    pub events: Vec<LedgerTimelineEvent>,
    pub is_pinned: bool,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewWritingInput {
    pub short_code: String,
    pub title: String,
    pub subtitle: String,
    pub writing_type: WritingType,
    pub status: String,
    pub language: String,
    pub target_words: i32,
    pub current_words: i32,
    pub co_authors: Vec<WritingAuthorEntry>,
    pub funding_links: Vec<WritingFundingLink>,
    pub abstract_draft: String,
    pub current_blocker: String,
    pub next_action: String,
    pub internal_target_date: Option<String>,
    pub official_deadline: Option<String>,
    pub type_meta: WritingTypeMeta,
    pub research_line: String,
    pub is_active_focus: bool,
    pub estimated_weeks: i32,
    pub assessment_points: i32,
    pub points_confirmed: bool,
    pub related_codes: String,
    pub venue_tier_note: String,
    pub events: Vec<LedgerTimelineEvent>,
    pub visibility: Visibility,
}

impl Default for NewWritingInput {
    fn default() -> Self {
        let wt = WritingType::JournalPaper;
        Self {
            short_code: String::new(),
            title: String::new(),
            subtitle: String::new(),
            writing_type: wt,
            status: wt.statuses()[0].to_string(),
            language: "中文".to_string(),
            target_words: wt.default_target_words(),
            current_words: 0,
            co_authors: Vec::new(),
            funding_links: Vec::new(),
            abstract_draft: String::new(),
            current_blocker: String::new(),
            next_action: String::new(),
            internal_target_date: None,
            official_deadline: None,
            type_meta: WritingTypeMeta::default(),
            research_line: String::new(),
            is_active_focus: false,
            estimated_weeks: 0,
            assessment_points: 0,
            points_confirmed: false,
            related_codes: String::new(),
            venue_tier_note: String::new(),
            events: Vec::new(),
            visibility: Visibility::Private,
        }
    }
}

pub const SUBMISSION_STAGES: &[&str] = &["收稿确认", "初审", "外审", "主编终审"];
pub const SUBMISSION_RESULTS: &[&str] = &[
    "审稿中",
    "外审大修",
    "外审小修",
    "拟录用",
    "正式录用",
    "退稿",
    "自行撤稿",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmissionRound {
    pub id: String,
    pub writing_id: String,
    pub round_number: i32,
    pub journal_id: Option<String>,
    pub journal_name: String,
    pub journal_tier_snapshot: String,
    pub target_column: String,
    pub submitted_at: Option<String>,
    pub submission_channel: String,
    pub manuscript_code: String,
    pub review_stage: String,
    pub peer_reviewer_count: Option<i32>,
    pub result: String,
    pub revision_deadline: Option<String>,
    pub decision_date: Option<String>,
    pub reviewer_comments: String,
    pub response_letter: String,
    pub fee_note: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct NewSubmissionRoundInput {
    pub journal_id: Option<String>,
    pub journal_name: String,
    pub journal_tier_snapshot: String,
    pub target_column: String,
    pub submitted_at: Option<String>,
    pub submission_channel: String,
    pub manuscript_code: String,
    pub review_stage: String,
    pub result: String,
    pub revision_deadline: Option<String>,
    pub decision_date: Option<String>,
    pub reviewer_comments: String,
    pub response_letter: String,
}

pub const BOOK_CHAPTER_STATUSES: &[&str] = &["未开始", "初稿", "已统稿", "已定稿"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookChapter {
    pub id: String,
    pub writing_id: String,
    pub chapter_number: i32,
    pub title: String,
    pub author_name: String,
    pub planned_words: i32,
    pub actual_words: i32,
    pub status: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewBookChapterInput {
    pub chapter_number: i32,
    pub title: String,
    pub author_name: String,
    pub planned_words: i32,
    pub actual_words: i32,
    pub status: String,
}

// 话题想法流（entity_topic_notes）
pub const WRITING_TOPIC_PRESETS: &[&str] = &[
    "核心论点补强",
    "史料与案例补充",
    "文献对话与理论",
    "审稿潜在追问",
    "结构与结尾打磨",
];

pub const PROJECT_TOPIC_PRESETS: &[&str] = &[
    "核心问题深化",
    "子课题衔接构想",
    "新史料与调研线索",
    "创新点与框架提炼",
    "延伸论文选题",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicNote {
    pub id: String,
    pub entity_type: String, // "writing" | "project"
    pub entity_id: String,
    pub topic: String,
    pub content: String,
    pub is_adopted: bool,
    pub promoted_idea_id: Option<String>,
    pub author_id: String,
    pub author_name: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicNoteGroup {
    pub topic: String,
    pub notes: Vec<TopicNote>,
    pub adopted_count: usize,
    pub latest_activity: String,
}

pub fn group_topic_notes(notes: Vec<TopicNote>) -> Vec<TopicNoteGroup> {
    let mut map: BTreeMap<String, Vec<TopicNote>> = BTreeMap::new();
    for n in notes {
        map.entry(n.topic.clone()).or_default().push(n);
    }
    let mut groups: Vec<TopicNoteGroup> = map
        .into_iter()
        .map(|(topic, mut items)| {
            items.sort_by(|a, b| a.created_at.cmp(&b.created_at));
            let adopted_count = items.iter().filter(|n| n.is_adopted).count();
            let latest_activity = items
                .iter()
                .map(|n| {
                    if n.updated_at > n.created_at {
                        n.updated_at.clone()
                    } else {
                        n.created_at.clone()
                    }
                })
                .max()
                .unwrap_or_default();
            TopicNoteGroup {
                topic,
                notes: items,
                adopted_count,
                latest_activity,
            }
        })
        .collect();
    groups.sort_by(|a, b| b.latest_activity.cmp(&a.latest_activity));
    groups
}

// ============================================================================
// 4. 成果认定库（Achievements，9 类成果 + 多体例引文格式化）
// ============================================================================

pub const ACHIEVEMENT_TYPES: &[&str] = &[
    "期刊论文",
    "学术专著",
    "编著译著",
    "教材",
    "资政采纳与批示",
    "科研教学获奖",
    "学术会议报告",
    "报纸理论文章",
    "学位论文",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Achievement {
    pub id: String,
    pub title: String,
    pub achievement_type: String,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub authors_text: String,
    pub first_affiliation: String,
    pub journal_id: Option<String>,
    pub venue_name: String,
    pub journal_tier_snapshot: String,
    pub published_date: Option<String>,
    pub published_year: Option<i32>,
    pub volume_issue_pages: String,
    pub doi: String,
    pub notes: String,
    pub source_writing_id: Option<String>,
    pub short_code: String,
    pub research_line: String,
    pub assessment_points: i32,
    pub points_confirmed: bool,
    pub related_codes: String,
    pub events: Vec<LedgerTimelineEvent>,
    pub project_links: Vec<(String, String, i32)>, // (project_id, project_title, funding_rank)
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAchievementInput {
    pub short_code: String,
    pub title: String,
    pub achievement_type: String,
    pub authors_text: String,
    pub first_affiliation: String,
    pub journal_id: Option<String>,
    pub venue_name: String,
    pub journal_tier_snapshot: String,
    pub published_date: Option<String>,
    pub published_year: Option<i32>,
    pub volume_issue_pages: String,
    pub doi: String,
    pub notes: String,
    pub research_line: String,
    pub assessment_points: i32,
    pub points_confirmed: bool,
    pub related_codes: String,
    pub events: Vec<LedgerTimelineEvent>,
    pub project_funding_links: Vec<(String, i32)>, // (project_id, funding_rank)
    pub visibility: Visibility,
}

impl Default for NewAchievementInput {
    fn default() -> Self {
        Self {
            short_code: String::new(),
            title: String::new(),
            achievement_type: "期刊论文".to_string(),
            authors_text: String::new(),
            first_affiliation: "示例高校".to_string(),
            journal_id: None,
            venue_name: String::new(),
            journal_tier_snapshot: String::new(),
            published_date: None,
            published_year: Some(2026),
            volume_issue_pages: String::new(),
            doi: String::new(),
            notes: String::new(),
            research_line: String::new(),
            assessment_points: 0,
            points_confirmed: false,
            related_codes: String::new(),
            events: Vec::new(),
            project_funding_links: Vec::new(),
            visibility: Visibility::Private,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CitationStyle {
    #[default]
    Gbt7714,
    HistoryFootnote,
    Apa,
}

pub fn format_achievement_citation(a: &Achievement, style: CitationStyle) -> String {
    let year_str = a
        .published_year
        .map(|y| y.to_string())
        .or_else(|| a.published_date.as_ref().map(|d| d.chars().take(4).collect()))
        .unwrap_or_else(|| "n.d.".to_string());

    match style {
        CitationStyle::Gbt7714 => {
            let code = match a.achievement_type.as_str() {
                "期刊论文" => "[J]",
                "学术专著" | "编著译著" | "教材" => "[M]",
                "报纸理论文章" => "[N]",
                "学位论文" => "[D]",
                "学术会议报告" => "[C]",
                _ => "[R]",
            };
            let tail = if !a.volume_issue_pages.trim().is_empty() {
                a.volume_issue_pages.trim().to_string()
            } else {
                year_str
            };
            let doi_part = if !a.doi.trim().is_empty() {
                format!(" DOI:{}.", a.doi.trim())
            } else {
                String::new()
            };
            format!(
                "{}. {}{}. {}, {}.{}",
                a.authors_text, a.title, code, a.venue_name, tail, doi_part
            )
        }
        CitationStyle::HistoryFootnote => {
            let tail = if !a.volume_issue_pages.trim().is_empty() {
                a.volume_issue_pages.trim().to_string()
            } else {
                format!("{year_str}年")
            };
            format!("{}：《{}》，《{}》{}。", a.authors_text, a.title, a.venue_name, tail)
        }
        CitationStyle::Apa => {
            let vol = if !a.volume_issue_pages.trim().is_empty() {
                format!(", {}", a.volume_issue_pages.trim())
            } else {
                String::new()
            };
            let doi_part = if !a.doi.trim().is_empty() {
                format!(" https://doi.org/{}", a.doi.trim())
            } else {
                String::new()
            };
            format!(
                "{} ({}). {}. {}{}.{}",
                a.authors_text, year_str, a.title, a.venue_name, vol, doi_part
            )
        }
    }
}

// ============================================================================
// 5. 科研总账五阶段映射、考核画像与三段式计分引擎
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerEntityType {
    Project,
    Writing,
    Achievement,
}

impl LedgerEntityType {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Project => "课题项目",
            Self::Writing => "写作稿件",
            Self::Achievement => "已发成果",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerStage {
    Done,
    Wait,
    Todo,
    Plan,
    Hold,
}

impl LedgerStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Wait => "wait",
            Self::Todo => "todo",
            Self::Plan => "plan",
            Self::Hold => "hold",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Done => "已完成/发表",
            Self::Wait => "外审/报送等待",
            Self::Todo => "在写/在研主攻",
            Self::Plan => "选题/策划储备",
            Self::Hold => "暂缓/搁置",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScoreBucket {
    Sure,
    Pending,
    Hope,
    None,
}

impl ScoreBucket {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Sure => "已认定",
            Self::Pending => "待认定",
            Self::Hope => "预估潜力",
            Self::None => "不计分",
        }
    }
}

pub fn map_project_stage(status: &str) -> LedgerStage {
    match status.trim() {
        "已结项" | "已结项归档" => LedgerStage::Done,
        "在研推进" | "中期检查" | "结项准备" | "延期中" | "已立项" => LedgerStage::Todo,
        "已申报待立项" | "已提交待评" | "结项审核中" => LedgerStage::Wait,
        "选题储备" | "申报书打磨" => LedgerStage::Plan,
        "未立项沉淀" | "未中复盘" => LedgerStage::Hold,
        _ => LedgerStage::Plan,
    }
}

pub fn map_writing_stage(status: &str) -> LedgerStage {
    match status.trim() {
        "正式发表"
        | "付印出版"
        | "认定归档"
        | "终稿归档"
        | "已获批示"
        | "已宣读/收入论文集" => LedgerStage::Done,
        "审稿中"
        | "会议审稿中"
        | "已投稿待审"
        | "投稿待审"
        | "渠道报送"
        | "采纳/批示跟踪"
        | "已报送待反馈"
        | "已采纳"
        | "匿名送审（盲审）"
        | "盲审中"
        | "录用待刊"
        | "录用待宣读"
        | "拟刊发"
        | "出版社三审三校"
        | "书号下达与清样核红" => LedgerStage::Wait,
        "选题与文献准备"
        | "提纲论证"
        | "选题构思"
        | "提纲文献"
        | "选题大纲"
        | "选题策划"
        | "选题策划与立项"
        | "全书大纲审定"
        | "选题/委托命题"
        | "选题酝酿"
        | "开题报告"
        | "开题" => LedgerStage::Plan,
        "暂缓搁置" | "暂搁" | "搁置" | "放弃" => LedgerStage::Hold,
        _ => LedgerStage::Todo,
    }
}

/// 三段式考核分值分桶（严格复刻 `ledger.ts` `computeScoreBucket`）
pub fn compute_score_bucket(
    entity_type: LedgerEntityType,
    status: &str,
    stage: LedgerStage,
    points: i32,
    points_confirmed: bool,
) -> ScoreBucket {
    if points <= 0 || stage == LedgerStage::Hold {
        return ScoreBucket::None;
    }
    if points_confirmed {
        return ScoreBucket::Sure;
    }
    if stage == LedgerStage::Done {
        return ScoreBucket::Pending;
    }
    if entity_type == LedgerEntityType::Project
        && matches!(
            status.trim(),
            "已立项" | "在研推进" | "中期检查" | "结项准备" | "延期中"
        )
    {
        return ScoreBucket::Pending;
    }
    if entity_type == LedgerEntityType::Writing
        && matches!(status.trim(), "录用待刊" | "已采纳" | "已获批示")
    {
        return ScoreBucket::Pending;
    }
    ScoreBucket::Hope
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssessmentScoringRule {
    #[serde(default)]
    pub id: String,
    pub label: String,
    #[serde(default = "default_any")]
    pub entity_type: String,
    #[serde(default)]
    pub match_tier_or_level: String,
    #[serde(default)]
    pub points: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_count: Option<i32>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssessmentHardCondition {
    #[serde(default)]
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub met: bool,
    #[serde(default)]
    pub linked_code: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssessmentProfile {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub is_active: bool,
    pub metric_unit: String,
    pub pass_threshold: i32,
    pub good_threshold: i32,
    pub deadline_date: String,
    pub deadline_label: String,
    pub period_end_date: String,
    pub rule_summary: String,
    pub scoring_rules: Vec<AssessmentScoringRule>,
    pub hard_conditions: Vec<AssessmentHardCondition>,
    pub configured_by: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerItem {
    pub id: String,
    pub entity_type: LedgerEntityType,
    pub short_code: String,
    pub title: String,
    pub sub_type_label: String,
    pub status: String,
    pub stage: LedgerStage,
    pub research_line: String,
    pub tier_label: String,
    pub venue_note: String,
    pub assessment_points: i32,
    pub points_confirmed: bool,
    pub score_bucket: ScoreBucket,
    pub is_active_focus: bool,
    pub estimated_weeks: i32,
    pub related_codes: Vec<String>,
    pub next_action: String,
    pub official_deadline: Option<String>,
    pub submitted_at: Option<String>,
    pub wait_days: Option<i64>,
    pub need_follow_up: bool,
    pub missing_submission_date: bool,
    pub events: Vec<LedgerTimelineEvent>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectTimeCard {
    pub id: String,
    pub short_code: String,
    pub title: String,
    pub approval_number: String,
    pub level: String,
    pub category: String,
    pub status: String,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub elapsed_pct: Option<i32>,
    pub remaining_weeks: Option<i64>,
    pub is_overdue: bool,
    pub assessment_points: i32,
    pub points_confirmed: bool,
    pub closing_progress_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ScoreSummary {
    pub has_profile: bool,
    pub profile_name: String,
    pub metric_unit: String,
    pub pass_threshold: i32,
    pub good_threshold: i32,
    pub sure: i32,
    pub pending: i32,
    pub hope: i32,
    pub confirmed_plus_pending: i32,
    pub total_potential: i32,
    pub pass_gap_confirmed: i32,
    pub good_gap_confirmed: i32,
    pub pass_gap_with_pending: i32,
    pub good_gap_with_pending: i32,
    pub deadline_date: String,
    pub deadline_label: String,
    pub period_end_date: String,
    pub rule_summary: String,
    pub days_to_deadline: Option<i64>,
    pub remaining_weeks: Option<i64>,
    pub total_effort_weeks: i32,
    pub active_effort_weeks: i32,
    pub hard_conditions_total: usize,
    pub hard_conditions_met: usize,
    pub hard_conditions_met_all: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerOverview {
    pub items: Vec<LedgerItem>,
    pub project_time_cards: Vec<ProjectTimeCard>,
    pub research_lines: Vec<ResearchLineDef>,
    pub active_profile: Option<AssessmentProfile>,
    pub score_summary: ScoreSummary,
}

// ============================================================================
// 6. 总账无损导入/导出 Bundle Schema（100% 兼容 workstation-ledger-bundle-v1）
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkstationLedgerBundle {
    #[serde(default = "default_bundle_version")]
    pub version: String,
    #[serde(default)]
    pub meta: BundleMeta,
    #[serde(default)]
    pub assessment_profile: Option<BundleAssessmentProfile>,
    #[serde(default)]
    pub research_lines: Vec<ResearchLineDef>,
    #[serde(default)]
    pub custom_project_categories: Vec<String>,
    #[serde(default)]
    pub projects: Vec<BundleProject>,
    #[serde(default)]
    pub writings: Vec<BundleWriting>,
    #[serde(default)]
    pub todos: Vec<BundleTodo>,
}

fn default_bundle_version() -> String {
    "workstation-ledger-bundle-v1".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BundleMeta {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
    pub title: String,
    pub description: String,
    pub target_email: String,
    pub author_self_dynamic: bool,
    pub source_file: String,
    pub generated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleAssessmentProfile {
    pub name: String,
    #[serde(default = "default_true")]
    pub is_active: bool,
    #[serde(default = "default_metric_unit")]
    pub metric_unit: String,
    #[serde(default)]
    pub pass_threshold: i32,
    #[serde(default)]
    pub good_threshold: i32,
    #[serde(default)]
    pub deadline_date: String,
    #[serde(default = "default_deadline_label")]
    pub deadline_label: String,
    #[serde(default)]
    pub period_end_date: String,
    #[serde(default)]
    pub rule_summary: String,
    #[serde(default)]
    pub scoring_rules: Vec<AssessmentScoringRule>,
    #[serde(default)]
    pub hard_conditions: Vec<AssessmentHardCondition>,
}

fn default_true() -> bool {
    true
}

fn default_metric_unit() -> String {
    "分".to_string()
}

fn default_deadline_label() -> String {
    "考核材料提交".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleProject {
    #[serde(default)]
    pub short_code: String,
    pub title: String,
    #[serde(default)]
    pub approval_number: String,
    #[serde(default)]
    pub category: String,
    #[serde(default = "default_project_level")]
    pub level: String,
    #[serde(default)]
    pub discipline: String,
    #[serde(default = "default_project_status")]
    pub status: String,
    pub proposal_year: Option<i32>,
    pub start_date: Option<String>,
    pub official_end_date: Option<String>,
    #[serde(default)]
    pub core_question: String,
    #[serde(default)]
    pub framework_summary: String,
    #[serde(default = "default_output_form")]
    pub expected_output_form: String,
    #[serde(default)]
    pub exemption_rule_note: String,
    #[serde(default)]
    pub members: Vec<ProjectMember>,
    #[serde(default)]
    pub closing_requirements: Vec<ProjectClosingRequirement>,
    #[serde(default)]
    pub funding_overview: ProjectFundingOverview,
    #[serde(default)]
    pub research_line: String,
    #[serde(default)]
    pub assessment_points: i32,
    #[serde(default)]
    pub points_confirmed: bool,
    #[serde(default)]
    pub related_codes: String,
    #[serde(default)]
    pub events: Vec<LedgerTimelineEvent>,
}

fn default_project_level() -> String {
    "省部级".to_string()
}

fn default_project_status() -> String {
    "在研推进".to_string()
}

fn default_output_form() -> String {
    "系列论文".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleSubmissionRound {
    pub journal_name: String,
    #[serde(default)]
    pub journal_tier_snapshot: String,
    #[serde(default)]
    pub target_column: String,
    pub submitted_at: Option<String>,
    #[serde(default = "default_review_stage")]
    pub review_stage: String,
    #[serde(default = "default_round_result")]
    pub result: String,
    pub revision_deadline: Option<String>,
    pub decision_date: Option<String>,
    #[serde(default)]
    pub reviewer_comments: String,
}

fn default_review_stage() -> String {
    "收稿确认".to_string()
}

fn default_round_result() -> String {
    "审稿中".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundlePromotion {
    pub achievement_type: String,
    pub venue_name: String,
    #[serde(default)]
    pub journal_tier_snapshot: String,
    pub published_date: Option<String>,
    pub published_year: Option<i32>,
    #[serde(default)]
    pub volume_issue_pages: String,
    #[serde(default)]
    pub doi: String,
    #[serde(default = "default_affiliation")]
    pub first_affiliation: String,
    #[serde(default)]
    pub notes: String,
}

fn default_affiliation() -> String {
    "示例高校".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleWriting {
    #[serde(default)]
    pub short_code: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    pub writing_type: WritingType,
    pub status: String,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_target_words")]
    pub target_words: i32,
    #[serde(default)]
    pub current_words: i32,
    #[serde(default)]
    pub co_authors: Vec<String>,
    #[serde(default)]
    pub funded_by_codes: Vec<String>,
    #[serde(default)]
    pub abstract_draft: String,
    #[serde(default)]
    pub current_blocker: String,
    #[serde(default)]
    pub next_action: String,
    pub internal_target_date: Option<String>,
    pub official_deadline: Option<String>,
    #[serde(default)]
    pub type_meta: WritingTypeMeta,
    #[serde(default)]
    pub research_line: String,
    #[serde(default)]
    pub is_active_focus: bool,
    #[serde(default)]
    pub estimated_weeks: f64,
    #[serde(default)]
    pub assessment_points: i32,
    #[serde(default)]
    pub points_confirmed: bool,
    #[serde(default)]
    pub related_codes: String,
    #[serde(default)]
    pub venue_tier_note: String,
    #[serde(default)]
    pub events: Vec<LedgerTimelineEvent>,
    #[serde(default)]
    pub submission_rounds: Vec<BundleSubmissionRound>,
    pub promote_to_achievement: Option<BundlePromotion>,
}

fn default_language() -> String {
    "中文".to_string()
}

fn default_target_words() -> i32 {
    12_000
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleTodo {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_todo_module")]
    pub module: String,
    #[serde(default)]
    pub linked_code: String,
    #[serde(default)]
    pub priority: TodoPriority,
    #[serde(default)]
    pub is_today_focus: bool,
    pub due_date: Option<String>,
    #[serde(default)]
    pub deadline_type: DeadlineType,
}

fn default_todo_module() -> String {
    "general".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportLedgerCounts {
    pub projects_created: usize,
    pub projects_updated: usize,
    pub writings_created: usize,
    pub writings_updated: usize,
    pub submission_rounds_synced: usize,
    pub achievements_created: usize,
    pub achievements_updated: usize,
    pub project_funding_links_synced: usize,
    pub todos_created: usize,
    pub todos_skipped_existing: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportScoreVerification {
    pub sure: i32,
    pub pending: i32,
    pub confirmed_plus_pending: i32,
    pub hope: i32,
    pub total_potential: i32,
    pub pass_threshold: i32,
    pub good_threshold: i32,
    pub active_effort_weeks: i32,
    pub total_effort_weeks: i32,
    pub total_ledger_items: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportLedgerReport {
    pub bundle_title: String,
    pub counts: ImportLedgerCounts,
    pub verification: ImportScoreVerification,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotInfo {
    pub file_name: String,
    pub full_path: String,
    pub size_bytes: u64,
    pub modified_at: String,
}

pub fn strip_book_marks(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('《')
        .trim_end_matches('》')
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier_requirement_check_matches_hierarchy() {
        assert!(tier_meets_requirement("顶尖", "顶级"));
        assert!(tier_meets_requirement("一级", "一级"));
        assert!(!tier_meets_requirement("三级", "一级"));
        assert!(!tier_meets_requirement("", "三级"));
        assert!(tier_meets_requirement("", "any"));
    }

    #[test]
    fn score_bucket_follows_three_tier_rules() {
        assert_eq!(
            compute_score_bucket(
                LedgerEntityType::Project,
                "在研推进",
                LedgerStage::Todo,
                500,
                true
            ),
            ScoreBucket::Sure
        );
        assert_eq!(
            compute_score_bucket(
                LedgerEntityType::Project,
                "在研推进",
                LedgerStage::Todo,
                500,
                false
            ),
            ScoreBucket::Pending
        );
        assert_eq!(
            compute_score_bucket(
                LedgerEntityType::Project,
                "已申报待立项",
                LedgerStage::Wait,
                800,
                false
            ),
            ScoreBucket::Hope
        );
        assert_eq!(
            compute_score_bucket(
                LedgerEntityType::Writing,
                "暂缓搁置",
                LedgerStage::Hold,
                400,
                true
            ),
            ScoreBucket::None
        );
    }
}
