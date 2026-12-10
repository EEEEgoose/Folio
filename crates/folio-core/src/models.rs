use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::sync::Visibility;

/// 侧栏全部 13 个导航路由（完整保留教学管理、科研动态 RSS、Zotero 关联等全部外围模块）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum NavRoute {
    // 一、核心模块
    #[default]
    Dashboard,
    Ledger,
    Writings,
    Projects,
    Meetings,
    Teaching,
    // 二、学术底座与治理
    Ideas,
    Feeds,
    Journals,
    Achievements,
    Groups,
    Trash,
    Settings,
}

impl NavRoute {
    pub const PRIMARY_GROUP: &'static [NavRoute] = &[
        Self::Dashboard,
        Self::Ledger,
        Self::Writings,
        Self::Projects,
        Self::Meetings,
        Self::Teaching,
    ];

    pub const GOVERNANCE_GROUP: &'static [NavRoute] = &[
        Self::Ideas,
        Self::Feeds,
        Self::Journals,
        Self::Achievements,
        Self::Groups,
        Self::Trash,
        Self::Settings,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Dashboard => "今日工作台",
            Self::Ledger => "科研总账",
            Self::Writings => "写作管理",
            Self::Projects => "项目管理",
            Self::Meetings => "会议管理",
            Self::Teaching => "教学与培养",
            Self::Ideas => "灵感与科研日志",
            Self::Feeds => "科研动态",
            Self::Journals => "期刊目录",
            Self::Achievements => "成果认定库",
            Self::Groups => "课题组协作",
            Self::Trash => "回收站与审计",
            Self::Settings => "个人设置与 MCP",
        }
    }

    pub fn milestone_badge(self) -> Option<&'static str> {
        // 里程碑 1~4 全部 13 个核心与保留外围模块均已完整就绪
        let _ = self;
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

impl FromStr for ThemeMode {
    type Err = CoreError;

    fn from_str(s: &str) -> CoreResult<Self> {
        match s.trim() {
            "dark" => Ok(Self::Dark),
            _ => Ok(Self::Light),
        }
    }
}

/// 本地学者档案（免注册单机即用，按需绑定 Cloudflare 课题组协同）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScholarProfile {
    pub id: String,
    pub email: String,
    pub name: String,
    pub role: String, // "faculty" | "student"
    pub is_system_admin: bool,
    pub title: String,
    pub education: String,
    pub affiliation: String,
    pub research_interests: String,
}

impl ScholarProfile {
    pub fn role_label_zh(&self) -> &'static str {
        if self.role == "student" {
            "研究生"
        } else {
            "教师"
        }
    }
}

// ============================================================================
// 期刊目录模型与多维毫秒级筛选引擎
// ============================================================================

pub const JOURNAL_TIERS: &[&str] = &["顶尖", "顶级", "一级", "二级", "三级", "核心收录"];

pub const ZH_DIRECTORY_INDEXES: &[(&str, &str)] = &[
    ("校定目录", "校定目录"),
    ("CSSCI来源", "CSSCI 来源版"),
    ("CSSCI扩展", "CSSCI 扩展版"),
    ("北大核心", "北大核心"),
];

pub const EN_DIRECTORY_INDEXES: &[(&str, &str)] = &[
    ("SSCI", "SSCI"),
    ("A&HCI", "A&HCI"),
    ("SCIE", "SCIE"),
    ("ESCI", "ESCI"),
    ("Scopus", "Scopus"),
];

pub fn journal_tier_rank(tier: &str) -> u8 {
    match tier {
        "顶尖" => 0,
        "顶级" => 1,
        "一级" => 2,
        "二级" => 3,
        "三级" => 4,
        "核心收录" => 5,
        _ => 6,
    }
}

/// 标准化 ISSN 为 `XXXX-XXXX`（大写）
pub fn normalize_issn(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'X' || *c == 'x')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if cleaned.len() == 8 {
        format!("{}-{}", &cleaned[..4], &cleaned[4..])
    } else {
        raw.trim().to_uppercase()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisciplineGroup {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalCategory {
    pub id: String,
    #[serde(default)]
    pub order: i32,
    pub name: String,
    pub short: String,
    pub group: String,
    #[serde(default)]
    pub desc: String,
    #[serde(default)]
    pub ranges: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalCatalogVersion {
    pub id: String,
    pub version_code: String,
    pub name: String,
    pub effective_year: i32,
    pub is_default: bool,
    pub notes: String,
    pub groups: Vec<DisciplineGroup>,
    pub categories: Vec<JournalCategory>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalTip {
    pub author_name: String,
    pub date: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct JournalLabIntelligence {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub official_website: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub submission_email: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub anti_scam_note: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub regular_columns: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub focus_topics: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub word_count_preference: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub citation_style: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_initial_review_days: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_peer_review_days: Option<i32>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub page_fee_note: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remuneration_note: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub wechat_account_name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tips: Vec<JournalTip>,
}

impl JournalLabIntelligence {
    pub fn has_any_content(&self) -> bool {
        !self.submission_email.trim().is_empty()
            || !self.anti_scam_note.trim().is_empty()
            || !self.regular_columns.trim().is_empty()
            || !self.focus_topics.trim().is_empty()
            || !self.word_count_preference.trim().is_empty()
            || !self.citation_style.trim().is_empty()
            || self.avg_initial_review_days.is_some()
            || self.avg_peer_review_days.is_some()
            || !self.page_fee_note.trim().is_empty()
            || !self.remuneration_note.trim().is_empty()
            || !self.wechat_account_name.trim().is_empty()
            || !self.tips.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    pub id: String,
    pub catalog_version_id: String,
    pub catalog_seq: i32,
    pub name: String,
    pub name_zh: String,
    pub language: String, // "zh" | "en"
    pub issn: String,
    pub e_issn: String,
    pub publisher: String,
    pub jcr_quartile: String,
    pub cas_partition: String,
    pub official_url: String,
    pub tier: String,
    pub discipline_group_id: String,
    pub discipline_group_name: String,
    pub category_id: String,
    pub category_name: String,
    pub category_short: String,
    pub sub_discipline: String,
    pub cross_categories: Vec<String>,
    pub region: String,
    pub flags: Vec<String>,
    pub external_indexes: Vec<String>,
    pub cnki_url: String,
    pub lab_intelligence: JournalLabIntelligence,
    pub is_favorite: bool,
    pub updated_at: String,
}

impl Journal {
    pub fn is_rep_2025(&self) -> bool {
        self.id.starts_with("rep2025-") || self.external_indexes.iter().any(|x| x == "校定目录")
    }

    pub fn display_badge(&self) -> String {
        if self.language == "en" && self.tier == "核心收录" {
            let idx = self
                .external_indexes
                .first()
                .map(|s| s.as_str())
                .unwrap_or("外文核心");
            if !self.jcr_quartile.is_empty() {
                format!("{idx} {}", self.jcr_quartile)
            } else if !self.cas_partition.is_empty() {
                format!("{idx} {}", self.cas_partition)
            } else {
                idx.to_string()
            }
        } else {
            self.tier.clone()
        }
    }

    pub fn external_target_url(&self) -> Option<String> {
        if !self.lab_intelligence.official_website.trim().is_empty() {
            return Some(self.lab_intelligence.official_website.trim().to_string());
        }
        if !self.official_url.trim().is_empty() {
            return Some(self.official_url.trim().to_string());
        }
        if self.language == "en" {
            let q = if !self.issn.is_empty() {
                &self.issn
            } else {
                &self.name
            };
            return Some(format!(
                "https://www.scimagojr.com/journalsearch.php?q={q}"
            ));
        }
        if !self.cnki_url.trim().is_empty() {
            return Some(self.cnki_url.trim().to_string());
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomJournalInput {
    pub name: String,
    pub name_zh: String,
    pub language: String,
    pub issn: String,
    pub publisher: String,
    pub tier: String,
    pub jcr_quartile: String,
    pub cas_partition: String,
    pub discipline_group_id: String,
    pub discipline_group_name: String,
    pub category_id: String,
    pub category_name: String,
    pub category_short: String,
    pub sub_discipline: String,
    pub official_url: String,
    pub external_indexes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalFilter {
    pub language: String, // "all" | "zh" | "en"
    pub selected_indexes: Vec<String>,
    pub tier: String, // "all" or tier
    pub jcr_quartile: String,
    pub cas_partition: String,
    pub discipline_group_id: String,
    pub category_id: String,
    pub favorites_only: bool,
    pub has_intel_only: bool,
    pub query: String,
}

impl Default for JournalFilter {
    fn default() -> Self {
        Self {
            language: "all".to_string(),
            selected_indexes: Vec::new(),
            tier: "all".to_string(),
            jcr_quartile: "all".to_string(),
            cas_partition: "all".to_string(),
            discipline_group_id: "all".to_string(),
            category_id: "all".to_string(),
            favorites_only: false,
            has_intel_only: false,
            query: String::new(),
        }
    }
}

impl JournalFilter {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// 纯内存毫秒级筛选与排序（排除或包含 tier 过滤，便于实时计算每个级别徽章数量）
fn matches_journal_base(j: &Journal, filter: &JournalFilter, query_lower: &str) -> bool {
    if filter.language != "all" && j.language != filter.language {
        return false;
    }
    if filter.favorites_only && !j.is_favorite {
        return false;
    }
    if filter.has_intel_only && !j.lab_intelligence.has_any_content() {
        return false;
    }
    if !filter.selected_indexes.is_empty()
        && !filter
            .selected_indexes
            .iter()
            .any(|req| j.external_indexes.iter().any(|ext| ext == req))
    {
        return false;
    }
    if filter.jcr_quartile != "all" && j.jcr_quartile != filter.jcr_quartile {
        return false;
    }
    if filter.cas_partition != "all" && j.cas_partition != filter.cas_partition {
        return false;
    }
    if filter.discipline_group_id != "all" && j.discipline_group_id != filter.discipline_group_id {
        return false;
    }
    if filter.category_id != "all"
        && j.category_id != filter.category_id
        && !j.cross_categories.iter().any(|c| c == &filter.category_id)
    {
        return false;
    }
    if !query_lower.is_empty() {
        let hit = j.name.to_lowercase().contains(query_lower)
            || j.name_zh.to_lowercase().contains(query_lower)
            || j.issn.to_lowercase().contains(query_lower)
            || j.e_issn.to_lowercase().contains(query_lower)
            || j.publisher.to_lowercase().contains(query_lower)
            || j.category_name.to_lowercase().contains(query_lower)
            || j.sub_discipline.to_lowercase().contains(query_lower)
            || j.region.to_lowercase().contains(query_lower)
            || j.tier.to_lowercase().contains(query_lower)
            || j.jcr_quartile.to_lowercase().contains(query_lower)
            || j.cas_partition.to_lowercase().contains(query_lower)
            || j.catalog_seq.to_string() == query_lower
            || j.flags.iter().any(|f| f.to_lowercase().contains(query_lower))
            || j.external_indexes
                .iter()
                .any(|idx| idx.to_lowercase().contains(query_lower));
        if !hit {
            return false;
        }
    }
    true
}

pub fn filter_journals<'a>(journals: &'a [Journal], filter: &JournalFilter) -> Vec<&'a Journal> {
    let q = filter.query.trim().to_lowercase();
    let mut matched: Vec<&'a Journal> = journals
        .iter()
        .filter(|j| {
            if filter.tier != "all" && j.tier != filter.tier {
                return false;
            }
            matches_journal_base(j, filter, &q)
        })
        .collect();

    matched.sort_by(|a, b| -> Ordering {
        journal_tier_rank(&a.tier)
            .cmp(&journal_tier_rank(&b.tier))
            .then_with(|| a.catalog_seq.cmp(&b.catalog_seq))
    });
    matched
}

/// 在当前其他过滤条件下实时统计 6 个级别的期刊数量
pub fn compute_tier_counts(journals: &[Journal], filter: &JournalFilter) -> Vec<(String, usize)> {
    let q = filter.query.trim().to_lowercase();
    let mut counts: Vec<(String, usize)> = JOURNAL_TIERS
        .iter()
        .map(|t| ((*t).to_string(), 0usize))
        .collect();

    for j in journals {
        if matches_journal_base(j, filter, &q) {
            if let Some(slot) = counts.iter_mut().find(|(t, _)| t == &j.tier) {
                slot.1 += 1;
            }
        }
    }
    counts
}

// ============================================================================
// 双轨截止待办（Dual-Track Todos）模型
// ============================================================================

/// 双轨截止类型：红标·官方硬截止 vs 蓝标·内部计划节点
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeadlineType {
    /// 红标·官方硬截止（基金结项、期刊退修、征文截稿等不可逾期红线）
    Official,
    /// 蓝标·内部计划节点（个人或组内初稿节奏目标）
    #[default]
    Internal,
}

impl DeadlineType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Official => "official",
            Self::Internal => "internal",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Official => "官方硬截止",
            Self::Internal => "内部计划节点",
        }
    }
}

impl fmt::Display for DeadlineType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for DeadlineType {
    type Err = CoreError;

    fn from_str(s: &str) -> CoreResult<Self> {
        match s.trim() {
            "official" => Ok(Self::Official),
            "internal" => Ok(Self::Internal),
            other => Err(CoreError::Parse(format!("未知截止类型: {other}"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TodoPriority {
    High,
    #[default]
    Medium,
    Low,
}

impl TodoPriority {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::High => "高优",
            Self::Medium => "常规",
            Self::Low => "低优",
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            Self::High => 0,
            Self::Medium => 1,
            Self::Low => 2,
        }
    }
}

impl FromStr for TodoPriority {
    type Err = CoreError;

    fn from_str(s: &str) -> CoreResult<Self> {
        match s.trim() {
            "high" => Ok(Self::High),
            "medium" => Ok(Self::Medium),
            "low" => Ok(Self::Low),
            other => Err(CoreError::Parse(format!("未知待办优先级: {other}"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    #[default]
    Open,
    Done,
}

impl TodoStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Done => "done",
        }
    }
}

impl FromStr for TodoStatus {
    type Err = CoreError;

    fn from_str(s: &str) -> CoreResult<Self> {
        match s.trim() {
            "done" => Ok(Self::Done),
            _ => Ok(Self::Open),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Todo {
    pub id: String,
    pub title: String,
    pub description: String,
    pub module: String,
    pub linked_entity_type: Option<String>,
    pub linked_entity_id: Option<String>,
    pub linked_entity_title: Option<String>,
    pub assignee_id: String,
    pub priority: TodoPriority,
    pub is_today_focus: bool,
    pub planned_date: Option<String>,
    pub due_date: Option<String>,
    pub deadline_type: DeadlineType,
    pub status: TodoStatus,
    pub completed_at: Option<String>,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub tags: Vec<String>,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTodoInput {
    pub title: String,
    pub description: String,
    pub module: String,
    pub priority: TodoPriority,
    pub is_today_focus: bool,
    pub planned_date: Option<String>,
    pub due_date: Option<String>,
    pub deadline_type: DeadlineType,
    pub linked_entity_title: Option<String>,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub tags: Vec<String>,
}

impl Default for NewTodoInput {
    fn default() -> Self {
        Self {
            title: String::new(),
            description: String::new(),
            module: "general".to_string(),
            priority: TodoPriority::Medium,
            is_today_focus: false,
            planned_date: None,
            due_date: None,
            deadline_type: DeadlineType::Internal,
            linked_entity_title: None,
            visibility: Visibility::Private,
            group_id: None,
            tags: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateTodoInput {
    pub title: String,
    pub description: String,
    pub priority: TodoPriority,
    pub is_today_focus: bool,
    pub planned_date: Option<String>,
    pub due_date: Option<String>,
    pub deadline_type: DeadlineType,
    pub visibility: Visibility,
}

// ============================================================================
// 灵感速记（Ideas）与科研日志（Research Logs）模型
// ============================================================================

pub const IDEA_MATURITY_STAGES: &[&str] = &[
    "灵光一现",
    "文献摸底中",
    "框架成型",
    "已立项",
    "已转写作",
    "暂缓归档",
];

pub const IDEA_INTENDED_OUTPUTS: &[&str] = &[
    "期刊论文",
    "国家社科申报选题",
    "智库专报",
    "书籍著作",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeaComment {
    pub id: String,
    pub user_id: String,
    pub user_name: String,
    pub content: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Idea {
    pub id: String,
    pub title: String,
    pub problem_statement: String,
    pub feasibility_note: String,
    pub intended_output: String,
    pub source_note: String,
    pub maturity_stage: String,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub converted_project_id: Option<String>,
    pub converted_writing_id: Option<String>,
    pub comments: Vec<IdeaComment>,
    pub tags: Vec<String>,
    pub is_pinned: bool,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

impl Idea {
    pub fn is_active_pool(&self) -> bool {
        !matches!(
            self.maturity_stage.as_str(),
            "已立项" | "已转写作" | "暂缓归档"
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewIdeaInput {
    pub title: String,
    pub problem_statement: String,
    pub feasibility_note: String,
    pub intended_output: String,
    pub source_note: String,
    pub maturity_stage: String,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub tags: Vec<String>,
}

impl Default for NewIdeaInput {
    fn default() -> Self {
        Self {
            title: String::new(),
            problem_statement: String::new(),
            feasibility_note: String::new(),
            intended_output: "期刊论文".to_string(),
            source_note: String::new(),
            maturity_stage: "灵光一现".to_string(),
            visibility: Visibility::Private,
            group_id: None,
            tags: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateIdeaInput {
    pub title: String,
    pub problem_statement: String,
    pub feasibility_note: String,
    pub intended_output: String,
    pub source_note: String,
    pub maturity_stage: String,
    pub visibility: Visibility,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchLog {
    pub id: String,
    pub log_date: String,
    pub content: String,
    pub word_count_delta: i32,
    pub linked_entity_type: Option<String>,
    pub linked_entity_id: Option<String>,
    pub linked_entity_title: Option<String>,
    pub visibility: Visibility,
    pub group_id: Option<String>,
    pub tags: Vec<String>,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewResearchLogInput {
    pub log_date: String,
    pub content: String,
    pub word_count_delta: i32,
    pub linked_entity_title: Option<String>,
    pub visibility: Visibility,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum QuickCaptureMode {
    #[default]
    Todo,
    Idea,
    ResearchLog,
}

impl QuickCaptureMode {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Todo => "待办事项",
            Self::Idea => "选题灵感",
            Self::ResearchLog => "科研日志",
        }
    }
}

// ============================================================================
// Cmd+K 全局检索与回收站模型
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchEntityKind {
    ModuleNav,
    Journal,
    Todo,
    Idea,
    ResearchLog,
    Project,
    Writing,
    Achievement,
    Meeting,
    Course,
    Student,
}

impl SearchEntityKind {
    pub fn group_label_zh(self) -> &'static str {
        match self {
            Self::ModuleNav => "模块跳转",
            Self::Journal => "期刊目录",
            Self::Todo => "双轨待办",
            Self::Idea => "选题灵感",
            Self::ResearchLog => "科研日志",
            Self::Project => "课题项目",
            Self::Writing => "写作稿件",
            Self::Achievement => "成果认定",
            Self::Meeting => "会议纪要",
            Self::Course => "教学课程",
            Self::Student => "指导学生",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalSearchHit {
    pub id: String,
    pub kind: SearchEntityKind,
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub target_route: NavRoute,
    pub focus_query: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashItem {
    pub id: String,
    pub entity_type: String, // "todo" | "idea" | "research_log"
    pub entity_label_zh: String,
    pub title: String,
    pub deleted_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_journal(seq: i32, name: &str, tier: &str, cat: &str, indexes: &[&str]) -> Journal {
        Journal {
            id: format!("rep2025-{seq}"),
            catalog_version_id: "catalog-rep-2025".to_string(),
            catalog_seq: seq,
            name: name.to_string(),
            name_zh: String::new(),
            language: "zh".to_string(),
            issn: String::new(),
            e_issn: String::new(),
            publisher: String::new(),
            jcr_quartile: String::new(),
            cas_partition: String::new(),
            official_url: String::new(),
            tier: tier.to_string(),
            discipline_group_id: "hum".to_string(),
            discipline_group_name: "人文学科".to_string(),
            category_id: cat.to_string(),
            category_name: "历史学".to_string(),
            category_short: "历史学".to_string(),
            sub_discipline: "中国史".to_string(),
            cross_categories: vec![],
            region: "中国大陆".to_string(),
            flags: vec![],
            external_indexes: indexes.iter().map(|s| (*s).to_string()).collect(),
            cnki_url: String::new(),
            lab_intelligence: JournalLabIntelligence::default(),
            is_favorite: false,
            updated_at: "2026-12-10T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn normalizes_issn_correctly() {
        assert_eq!(normalize_issn("00030554"), "0003-0554");
        assert_eq!(normalize_issn("1537-594x"), "1537-594X");
    }

    #[test]
    fn filters_and_sorts_journals_by_tier_and_union_indexes() {
        let items = vec![
            sample_journal(20, "历史研究", "顶级", "hist", &["校定目录", "CSSCI来源"]),
            sample_journal(1, "中国社会科学", "顶尖", "comp", &["校定目录", "CSSCI来源"]),
            sample_journal(530, "中国地方志", "核心收录", "hist", &["CSSCI扩展", "北大核心"]),
        ];

        let mut filter = JournalFilter {
            selected_indexes: vec!["CSSCI来源".to_string()],
            ..Default::default()
        };
        let res = filter_journals(&items, &filter);
        assert_eq!(res.len(), 2);
        assert_eq!(res[0].name, "中国社会科学");
        assert_eq!(res[1].name, "历史研究");

        filter.query = "地方志".to_string();
        filter.selected_indexes = vec!["CSSCI来源".to_string(), "CSSCI扩展".to_string()];
        let res2 = filter_journals(&items, &filter);
        assert_eq!(res2.len(), 1);
        assert_eq!(res2[0].name, "中国地方志");
    }
}
