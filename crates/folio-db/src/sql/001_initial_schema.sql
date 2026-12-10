-- Folio Local-First SQLite Schema (v001)
-- 同构兼容 Cloudflare D1，包含里程碑 1 全量业务表 + 里程碑 2~4 与三大外围模块前向兼容表

CREATE TABLE IF NOT EXISTS users (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    password_hash TEXT NOT NULL DEFAULT '',
    role TEXT NOT NULL DEFAULT 'faculty',
    is_system_admin INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL DEFAULT 'active',
    title TEXT NOT NULL DEFAULT '',
    education TEXT NOT NULL DEFAULT '',
    affiliation TEXT NOT NULL DEFAULT '',
    research_interests TEXT NOT NULL DEFAULT '',
    failed_login_count INTEGER NOT NULL DEFAULT 0,
    locked_until TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS user_preferences (
    user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    theme TEXT NOT NULL DEFAULT 'light',
    sync_worker_url TEXT NOT NULL DEFAULT '',
    dashboard_layout TEXT NOT NULL DEFAULT '[]',
    research_lines TEXT NOT NULL DEFAULT '[]',
    custom_project_categories TEXT NOT NULL DEFAULT '[]',
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS research_groups (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    code TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    owner_id TEXT NOT NULL REFERENCES users(id),
    zotero_group_lib_id TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS research_group_members (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES research_groups(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    group_role TEXT NOT NULL DEFAULT 'faculty',
    status TEXT NOT NULL DEFAULT 'active',
    color TEXT NOT NULL DEFAULT 'sage',
    joined_at TEXT NOT NULL,
    UNIQUE(group_id, user_id)
);

CREATE TABLE IF NOT EXISTS user_entity_states (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    is_pinned INTEGER NOT NULL DEFAULT 0,
    pinned_at TEXT,
    is_archived INTEGER NOT NULL DEFAULT 0,
    archived_at TEXT,
    updated_at TEXT NOT NULL,
    UNIQUE(user_id, entity_type, entity_id)
);

CREATE TABLE IF NOT EXISTS tags (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    scope TEXT NOT NULL DEFAULT 'personal',
    group_id TEXT REFERENCES research_groups(id) ON DELETE CASCADE,
    color TEXT NOT NULL DEFAULT '#9e5256',
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_tags_name_scope ON tags(name, scope);

CREATE TABLE IF NOT EXISTS entity_tags (
    id TEXT PRIMARY KEY,
    tag_id TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE(tag_id, entity_type, entity_id)
);
CREATE INDEX IF NOT EXISTS idx_entity_tags_lookup ON entity_tags(entity_type, entity_id);

-- ============================================================================
-- 本地离线同步队列与游标（PLAN.md §3.2 ~ §4.1）
-- ============================================================================

CREATE TABLE IF NOT EXISTS sync_outbox (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    group_id TEXT,
    visibility TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    op TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    hlc TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_sync_outbox_entity ON sync_outbox(entity_type, entity_id);

CREATE TABLE IF NOT EXISTS sync_cursors (
    group_id TEXT PRIMARY KEY,
    last_seq INTEGER NOT NULL DEFAULT 0,
    last_synced_at TEXT
);

CREATE TABLE IF NOT EXISTS audit_logs (
    id TEXT PRIMARY KEY,
    actor_id TEXT NOT NULL,
    actor_name TEXT NOT NULL,
    channel TEXT NOT NULL DEFAULT 'desktop',
    mcp_token_name TEXT,
    group_id TEXT,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    action TEXT NOT NULL,
    summary TEXT NOT NULL,
    diff_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS attachments (
    id TEXT PRIMARY KEY,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    file_name TEXT NOT NULL,
    mime_type TEXT NOT NULL DEFAULT 'application/octet-stream',
    file_size INTEGER NOT NULL DEFAULT 0,
    storage_path TEXT NOT NULL,
    sha256 TEXT NOT NULL DEFAULT '',
    category TEXT NOT NULL DEFAULT 'general',
    uploaded_by TEXT NOT NULL,
    created_at TEXT NOT NULL,
    deleted_at TEXT
);

-- ============================================================================
-- 期刊目录与校定 2025 版种子库
-- ============================================================================

CREATE TABLE IF NOT EXISTS journal_catalog_versions (
    id TEXT PRIMARY KEY,
    version_code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    effective_year INTEGER NOT NULL,
    is_default INTEGER NOT NULL DEFAULT 0,
    notes TEXT NOT NULL DEFAULT '',
    groups_json TEXT NOT NULL DEFAULT '[]',
    categories_json TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS journals (
    id TEXT PRIMARY KEY,
    catalog_version_id TEXT NOT NULL REFERENCES journal_catalog_versions(id) ON DELETE CASCADE,
    catalog_seq INTEGER NOT NULL,
    name TEXT NOT NULL,
    name_zh TEXT NOT NULL DEFAULT '',
    language TEXT NOT NULL DEFAULT 'zh',
    issn TEXT NOT NULL DEFAULT '',
    e_issn TEXT NOT NULL DEFAULT '',
    publisher TEXT NOT NULL DEFAULT '',
    jcr_quartile TEXT NOT NULL DEFAULT '',
    cas_partition TEXT NOT NULL DEFAULT '',
    official_url TEXT NOT NULL DEFAULT '',
    tier TEXT NOT NULL,
    discipline_group_id TEXT NOT NULL,
    discipline_group_name TEXT NOT NULL,
    category_id TEXT NOT NULL,
    category_name TEXT NOT NULL,
    category_short TEXT NOT NULL,
    sub_discipline TEXT NOT NULL DEFAULT '',
    cross_categories TEXT NOT NULL DEFAULT '[]',
    region TEXT NOT NULL DEFAULT '中国大陆',
    flags TEXT NOT NULL DEFAULT '[]',
    external_indexes TEXT NOT NULL DEFAULT '[]',
    cnki_url TEXT NOT NULL DEFAULT '',
    lab_intelligence TEXT NOT NULL DEFAULT '{}',
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_journals_catalog_seq ON journals(catalog_version_id, catalog_seq);
CREATE INDEX IF NOT EXISTS idx_journals_tier ON journals(tier);
CREATE INDEX IF NOT EXISTS idx_journals_category ON journals(category_id);
CREATE INDEX IF NOT EXISTS idx_journals_language ON journals(language);
CREATE INDEX IF NOT EXISTS idx_journals_name ON journals(name);
CREATE INDEX IF NOT EXISTS idx_journals_issn ON journals(issn);

-- ============================================================================
-- 双轨截止待办、灵感速记与科研日志（里程碑 1 核心闭环）
-- ============================================================================

CREATE TABLE IF NOT EXISTS todos (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    module TEXT NOT NULL DEFAULT 'general',
    linked_entity_type TEXT,
    linked_entity_id TEXT,
    linked_entity_title TEXT,
    assignee_id TEXT NOT NULL REFERENCES users(id),
    priority TEXT NOT NULL DEFAULT 'medium',
    is_today_focus INTEGER NOT NULL DEFAULT 0,
    planned_date TEXT,
    due_date TEXT,
    deadline_type TEXT NOT NULL DEFAULT 'internal',
    status TEXT NOT NULL DEFAULT 'open',
    completed_at TEXT,
    visibility TEXT NOT NULL DEFAULT 'private',
    group_id TEXT REFERENCES research_groups(id) ON DELETE SET NULL,
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_todos_status_due ON todos(status, due_date, deleted_at);
CREATE INDEX IF NOT EXISTS idx_todos_assignee ON todos(assignee_id, deleted_at);

CREATE TABLE IF NOT EXISTS ideas (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    problem_statement TEXT NOT NULL DEFAULT '',
    feasibility_note TEXT NOT NULL DEFAULT '',
    intended_output TEXT NOT NULL DEFAULT '期刊论文',
    source_note TEXT NOT NULL DEFAULT '',
    maturity_stage TEXT NOT NULL DEFAULT '灵光一现',
    visibility TEXT NOT NULL DEFAULT 'private',
    group_id TEXT REFERENCES research_groups(id) ON DELETE SET NULL,
    converted_project_id TEXT,
    converted_writing_id TEXT,
    claimed_by_user_id TEXT REFERENCES users(id),
    comments_json TEXT NOT NULL DEFAULT '[]',
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_ideas_stage ON ideas(maturity_stage, deleted_at);

CREATE TABLE IF NOT EXISTS research_logs (
    id TEXT PRIMARY KEY,
    log_date TEXT NOT NULL,
    content TEXT NOT NULL,
    word_count_delta INTEGER NOT NULL DEFAULT 0,
    linked_entity_type TEXT,
    linked_entity_id TEXT,
    linked_entity_title TEXT,
    visibility TEXT NOT NULL DEFAULT 'private',
    group_id TEXT REFERENCES research_groups(id) ON DELETE SET NULL,
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_research_logs_date ON research_logs(log_date, deleted_at);

CREATE TABLE IF NOT EXISTS entity_topic_notes (
    id TEXT PRIMARY KEY,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    topic TEXT NOT NULL DEFAULT '通用延伸思考',
    content TEXT NOT NULL,
    is_adopted INTEGER NOT NULL DEFAULT 0,
    promoted_idea_id TEXT,
    author_id TEXT NOT NULL,
    author_name TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

-- ============================================================================
-- 里程碑 2 ~ 4 核心科研四件套与三大外围模块前向兼容表
-- ============================================================================

CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    approval_number TEXT NOT NULL DEFAULT '',
    category TEXT NOT NULL DEFAULT '',
    level TEXT NOT NULL DEFAULT '省部级',
    discipline TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT '选题储备',
    visibility TEXT NOT NULL DEFAULT 'private',
    group_id TEXT REFERENCES research_groups(id) ON DELETE SET NULL,
    pi_user_id TEXT,
    pi_name TEXT NOT NULL DEFAULT '',
    members_json TEXT NOT NULL DEFAULT '[]',
    proposal_year INTEGER,
    start_date TEXT,
    official_end_date TEXT,
    is_extended INTEGER NOT NULL DEFAULT 0,
    extended_end_date TEXT,
    core_question TEXT NOT NULL DEFAULT '',
    framework_summary TEXT NOT NULL DEFAULT '',
    expected_output_form TEXT NOT NULL DEFAULT '',
    closing_requirements TEXT NOT NULL DEFAULT '{}',
    funding_overview TEXT NOT NULL DEFAULT '{}',
    source_idea_id TEXT,
    zotero_collection_key TEXT NOT NULL DEFAULT '',
    short_code TEXT NOT NULL DEFAULT '',
    research_line TEXT NOT NULL DEFAULT '',
    assessment_points REAL NOT NULL DEFAULT 0,
    points_confirmed INTEGER NOT NULL DEFAULT 0,
    events_json TEXT NOT NULL DEFAULT '[]',
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);

CREATE TABLE IF NOT EXISTS project_subtasks (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    assignee_id TEXT,
    assignee_name TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT '待启动',
    due_date TEXT,
    notes TEXT NOT NULL DEFAULT '',
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS writings (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    subtitle TEXT NOT NULL DEFAULT '',
    writing_type TEXT NOT NULL DEFAULT 'journal_paper',
    status TEXT NOT NULL DEFAULT '构思/提纲',
    visibility TEXT NOT NULL DEFAULT 'private',
    group_id TEXT REFERENCES research_groups(id) ON DELETE SET NULL,
    language TEXT NOT NULL DEFAULT 'zh',
    target_words INTEGER NOT NULL DEFAULT 15000,
    current_words INTEGER NOT NULL DEFAULT 0,
    lead_author_id TEXT,
    lead_author_name TEXT NOT NULL DEFAULT '',
    co_authors TEXT NOT NULL DEFAULT '[]',
    funding_links TEXT NOT NULL DEFAULT '[]',
    source_idea_id TEXT,
    zotero_collection_key TEXT NOT NULL DEFAULT '',
    abstract_draft TEXT NOT NULL DEFAULT '',
    outline_items TEXT NOT NULL DEFAULT '[]',
    current_blocker TEXT NOT NULL DEFAULT '',
    next_action TEXT NOT NULL DEFAULT '',
    internal_target_date TEXT,
    official_deadline TEXT,
    type_meta TEXT NOT NULL DEFAULT '{}',
    promoted_achievement_id TEXT,
    short_code TEXT NOT NULL DEFAULT '',
    research_line TEXT NOT NULL DEFAULT '',
    is_active_focus INTEGER NOT NULL DEFAULT 0,
    assessment_points REAL NOT NULL DEFAULT 0,
    points_confirmed INTEGER NOT NULL DEFAULT 0,
    events_json TEXT NOT NULL DEFAULT '[]',
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);

CREATE TABLE IF NOT EXISTS writing_submission_rounds (
    id TEXT PRIMARY KEY,
    writing_id TEXT NOT NULL REFERENCES writings(id) ON DELETE CASCADE,
    round_number INTEGER NOT NULL DEFAULT 1,
    journal_id TEXT REFERENCES journals(id) ON DELETE SET NULL,
    journal_name TEXT NOT NULL,
    journal_tier_snapshot TEXT NOT NULL DEFAULT '',
    target_column TEXT NOT NULL DEFAULT '',
    submitted_at TEXT,
    review_stage TEXT NOT NULL DEFAULT '收稿确认',
    result TEXT NOT NULL DEFAULT '审稿中',
    revision_deadline TEXT,
    decision_date TEXT,
    reviewer_comments TEXT NOT NULL DEFAULT '',
    response_letter TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS writing_book_chapters (
    id TEXT PRIMARY KEY,
    writing_id TEXT NOT NULL REFERENCES writings(id) ON DELETE CASCADE,
    chapter_number INTEGER NOT NULL,
    title TEXT NOT NULL,
    author_name TEXT NOT NULL DEFAULT '',
    planned_words INTEGER NOT NULL DEFAULT 0,
    actual_words INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT '未开始',
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS achievements (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    achievement_type TEXT NOT NULL DEFAULT '学术论文',
    visibility TEXT NOT NULL DEFAULT 'private',
    group_id TEXT REFERENCES research_groups(id) ON DELETE SET NULL,
    authors_text TEXT NOT NULL DEFAULT '',
    first_affiliation TEXT NOT NULL DEFAULT '示例高校',
    journal_id TEXT REFERENCES journals(id) ON DELETE SET NULL,
    venue_name TEXT NOT NULL DEFAULT '',
    journal_tier_snapshot TEXT NOT NULL DEFAULT '',
    published_date TEXT,
    published_year INTEGER,
    volume_issue_pages TEXT NOT NULL DEFAULT '',
    doi TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    source_writing_id TEXT,
    short_code TEXT NOT NULL DEFAULT '',
    research_line TEXT NOT NULL DEFAULT '',
    assessment_points REAL NOT NULL DEFAULT 0,
    points_confirmed INTEGER NOT NULL DEFAULT 0,
    events_json TEXT NOT NULL DEFAULT '[]',
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);

CREATE TABLE IF NOT EXISTS project_achievements (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    achievement_id TEXT NOT NULL REFERENCES achievements(id) ON DELETE CASCADE,
    funding_rank INTEGER NOT NULL DEFAULT 1,
    note TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    UNIQUE(project_id, achievement_id)
);

CREATE TABLE IF NOT EXISTS assessment_profiles (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    is_active INTEGER NOT NULL DEFAULT 1,
    metric_unit TEXT NOT NULL DEFAULT '分',
    pass_threshold REAL NOT NULL DEFAULT 100,
    good_threshold REAL NOT NULL DEFAULT 150,
    deadline_date TEXT,
    deadline_label TEXT NOT NULL DEFAULT '',
    period_end_date TEXT,
    rule_summary TEXT NOT NULL DEFAULT '',
    scoring_rules_json TEXT NOT NULL DEFAULT '[]',
    hard_conditions_json TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS meetings (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    meeting_type TEXT NOT NULL DEFAULT 'lab_meeting',
    status TEXT NOT NULL DEFAULT '已安排',
    visibility TEXT NOT NULL DEFAULT 'private',
    group_id TEXT REFERENCES research_groups(id) ON DELETE SET NULL,
    start_time TEXT NOT NULL,
    end_time TEXT,
    location TEXT NOT NULL DEFAULT '',
    online_url TEXT NOT NULL DEFAULT '',
    agenda_items TEXT NOT NULL DEFAULT '[]',
    notes TEXT NOT NULL DEFAULT '',
    minutes TEXT NOT NULL DEFAULT '',
    action_items TEXT NOT NULL DEFAULT '[]',
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);

-- 外围模块 1：教学与培养（全部保留）
CREATE TABLE IF NOT EXISTS semesters (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    first_monday_date TEXT NOT NULL,
    total_weeks INTEGER NOT NULL DEFAULT 18,
    is_current INTEGER NOT NULL DEFAULT 0,
    adjustments_json TEXT NOT NULL DEFAULT '[]',
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS courses (
    id TEXT PRIMARY KEY,
    semester_id TEXT NOT NULL REFERENCES semesters(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    course_code TEXT NOT NULL DEFAULT '',
    target_audience TEXT NOT NULL DEFAULT '',
    course_type TEXT NOT NULL DEFAULT '',
    credits REAL NOT NULL DEFAULT 2.0,
    total_hours INTEGER NOT NULL DEFAULT 32,
    start_week INTEGER NOT NULL DEFAULT 1,
    end_week INTEGER NOT NULL DEFAULT 16,
    week_parity TEXT NOT NULL DEFAULT 'all',
    weekday INTEGER NOT NULL DEFAULT 1,
    time_slot TEXT NOT NULL DEFAULT '',
    classroom TEXT NOT NULL DEFAULT '',
    instructors_text TEXT NOT NULL DEFAULT '',
    zotero_collection_key TEXT NOT NULL DEFAULT '',
    visibility TEXT NOT NULL DEFAULT 'private',
    group_id TEXT REFERENCES research_groups(id) ON DELETE SET NULL,
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);

CREATE TABLE IF NOT EXISTS course_sessions (
    id TEXT PRIMARY KEY,
    course_id TEXT NOT NULL REFERENCES courses(id) ON DELETE CASCADE,
    week_number INTEGER NOT NULL,
    topic TEXT NOT NULL DEFAULT '',
    objectives TEXT NOT NULL DEFAULT '',
    readings_note TEXT NOT NULL DEFAULT '',
    reflection_log TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS students (
    id TEXT PRIMARY KEY,
    user_id TEXT,
    name TEXT NOT NULL,
    student_number TEXT NOT NULL DEFAULT '',
    enrollment_year INTEGER NOT NULL,
    program_type TEXT NOT NULL DEFAULT '学硕',
    advisor_id TEXT,
    advisor_name TEXT NOT NULL DEFAULT '',
    research_direction TEXT NOT NULL DEFAULT '',
    expected_graduation TEXT NOT NULL DEFAULT '',
    current_status TEXT NOT NULL DEFAULT '在读',
    linked_thesis_writing_id TEXT,
    milestones_json TEXT NOT NULL DEFAULT '[]',
    faculty_only_memo TEXT NOT NULL DEFAULT '',
    visibility TEXT NOT NULL DEFAULT 'private',
    group_id TEXT REFERENCES research_groups(id) ON DELETE SET NULL,
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);

CREATE TABLE IF NOT EXISTS supervision_records (
    id TEXT PRIMARY KEY,
    student_id TEXT NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    record_date TEXT NOT NULL,
    record_kind TEXT NOT NULL DEFAULT '日常指导',
    student_progress TEXT NOT NULL DEFAULT '',
    advisor_feedback TEXT NOT NULL DEFAULT '',
    next_submission_date TEXT,
    created_by TEXT NOT NULL,
    created_by_name TEXT NOT NULL,
    created_at TEXT NOT NULL
);

-- 外围模块 2：RSS / Crossref 学术动态（全部保留）
CREATE TABLE IF NOT EXISTS feed_sources (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    source_type TEXT NOT NULL DEFAULT 'rss',
    feed_url TEXT NOT NULL DEFAULT '',
    issn TEXT NOT NULL DEFAULT '',
    category TEXT NOT NULL DEFAULT '期刊目录',
    linked_journal_id TEXT REFERENCES journals(id) ON DELETE SET NULL,
    visibility TEXT NOT NULL DEFAULT 'private',
    group_id TEXT REFERENCES research_groups(id) ON DELETE SET NULL,
    is_active INTEGER NOT NULL DEFAULT 1,
    poll_interval_hours INTEGER NOT NULL DEFAULT 12,
    last_fetched_at TEXT,
    last_error TEXT NOT NULL DEFAULT '',
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS feed_items (
    id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL REFERENCES feed_sources(id) ON DELETE CASCADE,
    external_guid TEXT NOT NULL,
    title TEXT NOT NULL,
    url TEXT NOT NULL DEFAULT '',
    authors TEXT NOT NULL DEFAULT '',
    summary TEXT NOT NULL DEFAULT '',
    published_at TEXT,
    doi TEXT NOT NULL DEFAULT '',
    is_recommended INTEGER NOT NULL DEFAULT 0,
    recommended_by_name TEXT NOT NULL DEFAULT '',
    recommend_note TEXT NOT NULL DEFAULT '',
    promoted_idea_id TEXT,
    created_at TEXT NOT NULL,
    UNIQUE(source_id, external_guid)
);

CREATE TABLE IF NOT EXISTS feed_user_states (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    item_id TEXT NOT NULL REFERENCES feed_items(id) ON DELETE CASCADE,
    is_read INTEGER NOT NULL DEFAULT 0,
    is_starred INTEGER NOT NULL DEFAULT 0,
    annotation TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL,
    UNIQUE(user_id, item_id)
);

-- 外围模块 3：Zotero 文献集合与条目关联面板（全部保留，纯本机凭据不上云）
CREATE TABLE IF NOT EXISTS zotero_configs (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE,
    user_library_id TEXT NOT NULL DEFAULT '',
    group_library_id TEXT NOT NULL DEFAULT '',
    group_library_name TEXT NOT NULL DEFAULT '',
    api_key_readonly TEXT NOT NULL DEFAULT '',
    default_library_type TEXT NOT NULL DEFAULT 'user',
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS zotero_links (
    id TEXT PRIMARY KEY,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    link_kind TEXT NOT NULL DEFAULT 'item',
    library_type TEXT NOT NULL DEFAULT 'user',
    library_id TEXT NOT NULL DEFAULT '',
    zotero_key TEXT NOT NULL,
    title TEXT NOT NULL,
    authors TEXT NOT NULL DEFAULT '',
    year TEXT NOT NULL DEFAULT '',
    publication_title TEXT NOT NULL DEFAULT '',
    doi TEXT NOT NULL DEFAULT '',
    note TEXT NOT NULL DEFAULT '',
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL
);

-- 原生 MCP Server 治理与高危操作待审批表
CREATE TABLE IF NOT EXISTS mcp_tokens (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    token_prefix TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    scopes TEXT NOT NULL DEFAULT '[]',
    expires_at TEXT,
    last_used_at TEXT,
    revoked_at TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS mcp_pending_actions (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_id TEXT,
    token_name TEXT NOT NULL DEFAULT '',
    tool_name TEXT NOT NULL,
    risk_reason TEXT NOT NULL,
    preview_summary TEXT NOT NULL,
    payload_json TEXT NOT NULL DEFAULT '{}',
    confirmation_code TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'pending',
    execution_result TEXT NOT NULL DEFAULT '',
    resolved_by TEXT,
    resolved_at TEXT,
    expires_at TEXT NOT NULL,
    created_at TEXT NOT NULL
);
