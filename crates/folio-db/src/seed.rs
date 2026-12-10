use chrono::Utc;
use folio_core::{DisciplineGroup, JournalCategory, JournalLabIntelligence, JournalTip};
use rusqlite::{params, Connection};
use serde::Deserialize;

use crate::error::DbResult;

pub const DEFAULT_LOCAL_USER_ID: &str = "user-local-01";
pub const DEFAULT_CATALOG_ID: &str = "catalog-rep-2025";

const REP_2025_JSON: &str = include_str!("../../../data/seeds/rep-journals-2025.json");
const CSSCI_SUPP_JSON: &str = include_str!("../../../data/seeds/cssci-pku-supplement.json");
const FOREIGN_CORE_JSON: &str = include_str!("../../../data/seeds/foreign-journals-core.json");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedReport {
    pub rep_inserted: usize,
    pub supplement_inserted: usize,
    pub foreign_inserted: usize,
    pub total_journals_in_db: usize,
    pub rep_journals_in_db: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRepCatalog {
    version_code: String,
    version_name: String,
    effective_year: i32,
    #[serde(default)]
    notes: String,
    groups: Vec<DisciplineGroup>,
    categories: Vec<JournalCategory>,
    journals: Vec<RawRepJournal>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRepJournal {
    catalog_seq: i32,
    name: String,
    tier: String,
    discipline_group_id: String,
    discipline_group_name: String,
    category_id: String,
    category_name: String,
    category_short: String,
    #[serde(default)]
    sub_discipline: String,
    #[serde(default)]
    cross_categories: Vec<String>,
    #[serde(default = "default_region")]
    region: String,
    #[serde(default)]
    flags: Vec<String>,
    #[serde(default)]
    cnki_url: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSupplementJournal {
    catalog_seq: i32,
    name: String,
    tier: String,
    discipline_group_id: String,
    discipline_group_name: String,
    category_id: String,
    category_name: String,
    category_short: String,
    #[serde(default)]
    sub_discipline: String,
    #[serde(default)]
    cross_categories: Vec<String>,
    #[serde(default = "default_region")]
    region: String,
    #[serde(default)]
    flags: Vec<String>,
    #[serde(default)]
    external_indexes: Vec<String>,
    #[serde(default)]
    cnki_url: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawForeignJournal {
    catalog_seq: i32,
    name: String,
    #[serde(default)]
    name_zh: String,
    #[serde(default = "default_en_lang")]
    language: String,
    #[serde(default)]
    issn: String,
    #[serde(default)]
    e_issn: String,
    #[serde(default)]
    publisher: String,
    #[serde(default)]
    jcr_quartile: String,
    #[serde(default)]
    cas_partition: String,
    #[serde(default)]
    official_url: String,
    tier: String,
    discipline_group_id: String,
    discipline_group_name: String,
    category_id: String,
    category_name: String,
    category_short: String,
    #[serde(default)]
    sub_discipline: String,
    #[serde(default)]
    cross_categories: Vec<String>,
    #[serde(default)]
    region: String,
    #[serde(default)]
    external_indexes: Vec<String>,
}

fn default_region() -> String {
    "中国大陆".to_string()
}

fn default_en_lang() -> String {
    "en".to_string()
}

fn derive_rep_external_indexes(tier: &str, flags: &[String]) -> Vec<String> {
    let is_special_region_or_newspaper = flags.iter().any(|f| {
        matches!(
            f.as_str(),
            "中国台湾" | "中国香港" | "中国澳门" | "报纸理论版"
        )
    });
    if is_special_region_or_newspaper {
        vec!["校定目录".to_string()]
    } else if matches!(tier, "顶尖" | "顶级" | "一级" | "二级") {
        vec![
            "校定目录".to_string(),
            "CSSCI来源".to_string(),
            "北大核心".to_string(),
        ]
    } else {
        vec![
            "校定目录".to_string(),
            "CSSCI扩展".to_string(),
            "北大核心".to_string(),
        ]
    }
}

fn starter_lab_intelligence(name: &str) -> JournalLabIntelligence {
    match name {
        "历史研究" => JournalLabIntelligence {
            official_website: "http://lsyj.ajcass.com".to_string(),
            anti_scam_note: "仅认准中国社会科学杂志社官方投审稿系统，不收版面费与审稿费。"
                .to_string(),
            word_count_preference: "18,000–25,000 字".to_string(),
            citation_style: "《历史研究》脚注体例".to_string(),
            avg_initial_review_days: Some(20),
            avg_peer_review_days: Some(55),
            page_fee_note: "无版面费，有稿酬".to_string(),
            tips: vec![JournalTip {
                author_name: "李明教授".to_string(),
                date: "2026-10-12".to_string(),
                content: "极重一手史料发掘与清晰学术史对话，初稿务必核对所有文献引文页码。"
                    .to_string(),
            }],
            ..Default::default()
        },
        "中国社会科学" => JournalLabIntelligence {
            official_website: "http://zgshkx.ajcass.com".to_string(),
            anti_scam_note: "中国社会科学杂志社统一投稿平台，无任何中介代理。".to_string(),
            word_count_preference: "20,000–28,000 字".to_string(),
            citation_style: "中国社会科学引文规范".to_string(),
            avg_initial_review_days: Some(30),
            avg_peer_review_days: Some(75),
            page_fee_note: "无版面费，稿酬优厚".to_string(),
            ..Default::default()
        },
        _ => JournalLabIntelligence::default(),
    }
}

/// 幂等初始化默认本地学者档案 + 编译期内置的校定 2025 版 678 本期刊及双语补充目录
pub fn ensure_seeded(conn: &mut Connection) -> DbResult<SeedReport> {
    let now = Utc::now().to_rfc3339();
    let rep_catalog: RawRepCatalog = serde_json::from_str(REP_2025_JSON)?;
    let supp_journals: Vec<RawSupplementJournal> = serde_json::from_str(CSSCI_SUPP_JSON)?;
    let foreign_journals: Vec<RawForeignJournal> = serde_json::from_str(FOREIGN_CORE_JSON)?;

    let tx = conn.transaction()?;

    // 1. 默认免注册单机学者档案与偏好（PLAN.md §4.3）
    tx.execute(
        "INSERT OR IGNORE INTO users (
            id, email, name, password_hash, role, is_system_admin, status,
            title, education, affiliation, research_interests, created_at, updated_at
        ) VALUES (?1, ?2, ?3, '', 'faculty', 1, 'active', ?4, ?5, ?6, ?7, ?8, ?8)",
        params![
            DEFAULT_LOCAL_USER_ID,
            "local@folio.workstation",
            "本地学者",
            "教师",
            "博士",
            "示例高校",
            "人文社会科学",
            now,
        ],
    )?;

    tx.execute(
        "INSERT OR IGNORE INTO user_preferences (user_id, theme, updated_at)
         VALUES (?1, 'light', ?2)",
        params![DEFAULT_LOCAL_USER_ID, now],
    )?;

    // 2. 校定 2025 版期刊目录元数据
    let groups_json = serde_json::to_string(&rep_catalog.groups)?;
    let categories_json = serde_json::to_string(&rep_catalog.categories)?;
    tx.execute(
        "INSERT OR IGNORE INTO journal_catalog_versions (
            id, version_code, name, effective_year, is_default, notes, groups_json, categories_json, created_at
        ) VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6, ?7, ?8)",
        params![
            DEFAULT_CATALOG_ID,
            rep_catalog.version_code,
            rep_catalog.version_name,
            rep_catalog.effective_year,
            rep_catalog.notes,
            groups_json,
            categories_json,
            now,
        ],
    )?;

    // 3. 批量幂等灌入 678 本校定 2025 期刊 + 41 本核心补充刊 + 160 本外文核心刊
    let mut rep_inserted = 0usize;
    let mut supplement_inserted = 0usize;
    let mut foreign_inserted = 0usize;

    {
        let mut stmt = tx.prepare(
            "INSERT OR IGNORE INTO journals (
                id, catalog_version_id, catalog_seq, name, name_zh, language,
                issn, e_issn, publisher, jcr_quartile, cas_partition, official_url,
                tier, discipline_group_id, discipline_group_name, category_id,
                category_name, category_short, sub_discipline, cross_categories,
                region, flags, external_indexes, cnki_url, lab_intelligence, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, ?8, ?9, ?10, ?11, ?12,
                ?13, ?14, ?15, ?16,
                ?17, ?18, ?19, ?20,
                ?21, ?22, ?23, ?24, ?25, ?26
            )",
        )?;

        for j in &rep_catalog.journals {
            let id = format!("rep2025-{}", j.catalog_seq);
            let indexes = derive_rep_external_indexes(&j.tier, &j.flags);
            let intel = starter_lab_intelligence(&j.name);
            let changed = stmt.execute(params![
                id,
                DEFAULT_CATALOG_ID,
                j.catalog_seq,
                j.name,
                "",
                "zh",
                "",
                "",
                "",
                "",
                "",
                intel.official_website,
                j.tier,
                j.discipline_group_id,
                j.discipline_group_name,
                j.category_id,
                j.category_name,
                j.category_short,
                j.sub_discipline,
                serde_json::to_string(&j.cross_categories)?,
                j.region,
                serde_json::to_string(&j.flags)?,
                serde_json::to_string(&indexes)?,
                j.cnki_url,
                serde_json::to_string(&intel)?,
                now,
            ])?;
            rep_inserted += changed;
        }

        for j in &supp_journals {
            let id = format!("core-supp-{}", j.catalog_seq);
            let changed = stmt.execute(params![
                id,
                DEFAULT_CATALOG_ID,
                j.catalog_seq,
                j.name,
                "",
                "zh",
                "",
                "",
                "",
                "",
                "",
                "",
                j.tier,
                j.discipline_group_id,
                j.discipline_group_name,
                j.category_id,
                j.category_name,
                j.category_short,
                j.sub_discipline,
                serde_json::to_string(&j.cross_categories)?,
                j.region,
                serde_json::to_string(&j.flags)?,
                serde_json::to_string(&j.external_indexes)?,
                j.cnki_url,
                "{}",
                now,
            ])?;
            supplement_inserted += changed;
        }

        for j in &foreign_journals {
            let id = format!("foreign-core-{}", j.catalog_seq);
            let intel = if !j.official_url.is_empty() {
                JournalLabIntelligence {
                    official_website: j.official_url.clone(),
                    ..Default::default()
                }
            } else {
                JournalLabIntelligence::default()
            };
            let changed = stmt.execute(params![
                id,
                DEFAULT_CATALOG_ID,
                j.catalog_seq,
                j.name,
                j.name_zh,
                j.language,
                j.issn,
                j.e_issn,
                j.publisher,
                j.jcr_quartile,
                j.cas_partition,
                j.official_url,
                j.tier,
                j.discipline_group_id,
                j.discipline_group_name,
                j.category_id,
                j.category_name,
                j.category_short,
                j.sub_discipline,
                serde_json::to_string(&j.cross_categories)?,
                j.region,
                "[]",
                serde_json::to_string(&j.external_indexes)?,
                "",
                serde_json::to_string(&intel)?,
                now,
            ])?;
            foreign_inserted += changed;
        }
    }

    tx.commit()?;

    let total_journals_in_db: usize = conn.query_row(
        "SELECT COUNT(*) FROM journals",
        [],
        |row| row.get::<_, i64>(0).map(|n| n as usize),
    )?;
    let rep_journals_in_db: usize = conn.query_row(
        "SELECT COUNT(*) FROM journals WHERE id LIKE 'rep2025-%'",
        [],
        |row| row.get::<_, i64>(0).map(|n| n as usize),
    )?;

    Ok(SeedReport {
        rep_inserted,
        supplement_inserted,
        foreign_inserted,
        total_journals_in_db,
        rep_journals_in_db,
    })
}
