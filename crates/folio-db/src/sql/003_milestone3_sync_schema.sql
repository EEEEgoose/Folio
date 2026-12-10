-- Folio Local-First SQLite Schema (v003: 里程碑 3 Cloudflare Worker D1 + R2 课题组双向协同与字段级 HLC 状态表)

ALTER TABLE user_preferences ADD COLUMN cloud_actor_id TEXT NOT NULL DEFAULT '';
ALTER TABLE user_preferences ADD COLUMN hlc_node_id TEXT NOT NULL DEFAULT '';

ALTER TABLE research_group_members ADD COLUMN user_name TEXT NOT NULL DEFAULT '';
ALTER TABLE research_group_members ADD COLUMN affiliation TEXT NOT NULL DEFAULT '';

ALTER TABLE attachments ADD COLUMN group_id TEXT;
ALTER TABLE attachments ADD COLUMN visibility TEXT NOT NULL DEFAULT 'private';
ALTER TABLE attachments ADD COLUMN r2_object_key TEXT NOT NULL DEFAULT '';
ALTER TABLE attachments ADD COLUMN uploaded_by_name TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS idx_attachments_entity ON attachments(entity_type, entity_id, deleted_at);
CREATE INDEX IF NOT EXISTS idx_attachments_group_sha ON attachments(group_id, sha256);

-- 纯本机协同网关鉴权凭据表（Device Bearer Token，永不进入 sync_outbox）
CREATE TABLE IF NOT EXISTS sync_credentials (
    group_id TEXT PRIMARY KEY REFERENCES research_groups(id) ON DELETE CASCADE,
    worker_url TEXT NOT NULL,
    device_token TEXT NOT NULL,
    remote_user_id TEXT NOT NULL,
    my_role TEXT NOT NULL DEFAULT 'faculty',
    device_name TEXT NOT NULL DEFAULT 'Folio Desktop',
    auto_sync_enabled INTEGER NOT NULL DEFAULT 1,
    last_error TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL
);

-- 课题组邀请码本地缓存表（供导师/管理员在桌面端随时查看与复制分发）
CREATE TABLE IF NOT EXISTS group_invitations (
    code TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES research_groups(id) ON DELETE CASCADE,
    target_role TEXT NOT NULL DEFAULT 'student',
    max_uses INTEGER NOT NULL DEFAULT 20,
    used_count INTEGER NOT NULL DEFAULT 0,
    expires_at TEXT,
    created_by TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_group_invitations_group ON group_invitations(group_id);

-- 状态型实体字段级 HLC 向量与最新快照（支撑 PLAN.md §4.2 字段级 LWW 自动合并与冲突审计）
CREATE TABLE IF NOT EXISTS entity_hlc_state (
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    entity_hlc TEXT NOT NULL,
    field_hlcs_json TEXT NOT NULL DEFAULT '{}',
    snapshot_json TEXT NOT NULL DEFAULT '{}',
    updated_at TEXT NOT NULL,
    PRIMARY KEY (entity_type, entity_id)
);
