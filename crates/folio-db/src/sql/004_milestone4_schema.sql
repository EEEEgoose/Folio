-- Folio Local-First SQLite Schema (v004: 里程碑 4 会议增强、教学评估节点、Zotero/MCP 审批索引与本地到期提醒去重表)

ALTER TABLE meetings ADD COLUMN timezone TEXT NOT NULL DEFAULT 'Asia/Shanghai';
ALTER TABLE meetings ADD COLUMN type_meta TEXT NOT NULL DEFAULT '{}';
ALTER TABLE meetings ADD COLUMN events_json TEXT NOT NULL DEFAULT '[]';
CREATE INDEX IF NOT EXISTS idx_meetings_start ON meetings(start_time, deleted_at);

ALTER TABLE courses ADD COLUMN assessment_method TEXT NOT NULL DEFAULT '平时 40% + 期末论文 60%';
ALTER TABLE courses ADD COLUMN assessment_nodes TEXT NOT NULL DEFAULT '[]';
CREATE INDEX IF NOT EXISTS idx_courses_semester ON courses(semester_id, deleted_at);

CREATE INDEX IF NOT EXISTS idx_zotero_links_entity ON zotero_links(entity_type, entity_id);
CREATE INDEX IF NOT EXISTS idx_mcp_pending_status ON mcp_pending_actions(status, created_at);

-- 本地定时到期系统通知每日去重记录表（纯本机状态，不上云）
CREATE TABLE IF NOT EXISTS local_reminder_dispatches (
    alert_key TEXT PRIMARY KEY,
    notified_ymd TEXT NOT NULL,
    created_at TEXT NOT NULL
);
