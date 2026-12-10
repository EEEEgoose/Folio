-- Folio Cloudflare D1 Sync Relay Schema (v0001)
-- 专为 Cloudflare Free 配额优化：游标空拉取利用 (group_id, seq) 复合索引仅扫描 0~1 行

CREATE TABLE IF NOT EXISTS cloud_groups (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    code TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    owner_id TEXT NOT NULL,
    zotero_group_lib_id TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cloud_group_members (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES cloud_groups(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    user_name TEXT NOT NULL,
    affiliation TEXT NOT NULL DEFAULT '',
    group_role TEXT NOT NULL DEFAULT 'student',
    status TEXT NOT NULL DEFAULT 'active',
    color TEXT NOT NULL DEFAULT 'sage',
    joined_at TEXT NOT NULL,
    UNIQUE(group_id, user_id)
);
CREATE INDEX IF NOT EXISTS idx_cloud_members_group ON cloud_group_members(group_id, status);

CREATE TABLE IF NOT EXISTS cloud_device_tokens (
    token_hash TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES cloud_groups(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    device_name TEXT NOT NULL DEFAULT 'Folio Desktop',
    created_at TEXT NOT NULL,
    last_used_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_cloud_tokens_lookup ON cloud_device_tokens(group_id, user_id);

CREATE TABLE IF NOT EXISTS cloud_invitations (
    code TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES cloud_groups(id) ON DELETE CASCADE,
    target_role TEXT NOT NULL DEFAULT 'student',
    max_uses INTEGER NOT NULL DEFAULT 20,
    used_count INTEGER NOT NULL DEFAULT 0,
    expires_at TEXT,
    created_by TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_cloud_invitations_group ON cloud_invitations(group_id);

CREATE TABLE IF NOT EXISTS cloud_entities (
    group_id TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    visibility TEXT NOT NULL,
    op TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    hlc TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (group_id, entity_type, entity_id)
);

CREATE TABLE IF NOT EXISTS sync_oplog (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    group_id TEXT NOT NULL,
    visibility TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    op TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    hlc TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    actor_name TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_sync_oplog_group_seq ON sync_oplog(group_id, seq);

CREATE TABLE IF NOT EXISTS cloud_attachments (
    group_id TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    r2_object_key TEXT NOT NULL,
    visibility TEXT NOT NULL DEFAULT 'lab_shared',
    size_bytes INTEGER NOT NULL DEFAULT 0,
    uploaded_by TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (group_id, sha256)
);
