use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use folio_core::{
    is_valid_sha256_hex, merge_entity_fields_lww, r2_attachment_object_key, sha256_hex,
    AttachmentRecord, CloudGroupInfo, GroupInvitation, GroupMember, GroupOverviewResponse,
    GroupRole, Hlc, OutboundMutation, RemoteOpLogEntry, ResearchGroup, SyncBadgeKind, SyncOp,
    SyncPullResponse, SyncPushAckItem, SyncStatusSummary, Visibility, MAX_ATTACHMENT_BYTES,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::error::{DbError, DbResult};
use crate::paths::FolioPaths;
use crate::{normalize_opt_str, FolioDb};

/// 审计日志条目（记录 HLC 字段级 LWW 冲突消解与共享转私密撤回墓碑轨迹）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLogEntry {
    pub id: String,
    pub actor_id: String,
    pub actor_name: String,
    pub channel: String,
    pub group_id: Option<String>,
    pub entity_type: String,
    pub entity_id: String,
    pub action: String,
    pub summary: String,
    pub diff_json: String,
    pub created_at: String,
}

/// 单次 Pull 增量合并统计报告
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyPullReport {
    pub group_id: String,
    pub previous_seq: i64,
    pub latest_seq: i64,
    pub upserted_count: usize,
    pub soft_deleted_count: usize,
    pub restored_count: usize,
    pub revoked_count: usize,
    pub conflict_audit_count: usize,
}

/// 初始化或读取本机唯一云端协同身份（`cloud_actor_id` 与 `hlc_node_id`）
pub(crate) fn ensure_device_sync_identity(
    conn: &Connection,
    local_user_id: &str,
) -> DbResult<(String, String)> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT cloud_actor_id, hlc_node_id FROM user_preferences WHERE user_id = ?1",
            params![local_user_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    let raw_uuid = Uuid::new_v4().simple().to_string();
    let (mut actor_id, mut node_id) = row.unwrap_or_default();
    let mut changed = false;

    if actor_id.trim().is_empty() {
        actor_id = format!("scholar-{}", &raw_uuid[..12]);
        changed = true;
    }
    if node_id.trim().is_empty() {
        node_id = format!("n{}", &raw_uuid[12..20]);
        changed = true;
    }

    if changed {
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO user_preferences (user_id, cloud_actor_id, hlc_node_id, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(user_id) DO UPDATE SET
                cloud_actor_id = excluded.cloud_actor_id,
                hlc_node_id = excluded.hlc_node_id,
                updated_at = excluded.updated_at",
            params![local_user_id, actor_id, node_id, now],
        )?;
    }

    Ok((actor_id, node_id))
}

impl FolioDb {
    pub fn cloud_actor_id(&self) -> &str {
        &self.cloud_actor_id
    }

    // ========================================================================
    // 课题组（Research Groups）、成员名册、邀请码与本地协同凭据
    // ========================================================================

    /// 获取当前首选激活课题组 ID（若尚未加入任何课题组则返回 `None`）
    pub fn active_group_id(&self) -> DbResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT g.id
                 FROM research_groups g
                 LEFT JOIN sync_credentials c ON c.group_id = g.id
                 ORDER BY CASE WHEN c.device_token IS NOT NULL THEN 0 ELSE 1 END,
                          g.updated_at DESC
                 LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(DbError::from)
    }

    pub fn list_research_groups(&self) -> DbResult<Vec<ResearchGroup>> {
        let default_url = self.sync_worker_url().unwrap_or_default();
        let mut stmt = self.conn.prepare(
            "SELECT
                g.id, g.name, g.code, g.description, g.owner_id, g.zotero_group_lib_id,
                COALESCE(c.my_role, 'faculty'),
                (SELECT COUNT(*) FROM research_group_members m WHERE m.group_id = g.id AND m.status = 'active'),
                COALESCE(cur.last_seq, 0),
                cur.last_synced_at,
                COALESCE(c.worker_url, ''),
                CASE WHEN COALESCE(c.device_token, '') != '' THEN 1 ELSE 0 END,
                COALESCE(c.auto_sync_enabled, 1),
                COALESCE(c.last_error, ''),
                g.created_at, g.updated_at
             FROM research_groups g
             LEFT JOIN sync_credentials c ON c.group_id = g.id
             LEFT JOIN sync_cursors cur ON cur.group_id = g.id
             ORDER BY g.updated_at DESC",
        )?;

        let rows = stmt.query_map([], |r| {
            let role_str: String = r.get(6)?;
            let worker_url_raw: String = r.get(10)?;
            Ok(ResearchGroup {
                id: r.get(0)?,
                name: r.get(1)?,
                code: r.get(2)?,
                description: r.get(3)?,
                owner_id: r.get(4)?,
                zotero_group_lib_id: r.get(5)?,
                my_role: role_str.parse().unwrap_or(GroupRole::Faculty),
                member_count: r.get::<_, i64>(7)?.max(0) as usize,
                last_seq: r.get(8)?,
                last_synced_at: normalize_opt_str(r.get(9)?),
                worker_url: if worker_url_raw.trim().is_empty() {
                    default_url.clone()
                } else {
                    worker_url_raw
                },
                has_device_token: r.get::<_, i64>(11)? != 0,
                auto_sync_enabled: r.get::<_, i64>(12)? != 0,
                last_error: r.get(13)?,
                created_at: r.get(14)?,
                updated_at: r.get(15)?,
            })
        })?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_research_group(&self, group_id: &str) -> DbResult<ResearchGroup> {
        self.list_research_groups()?
            .into_iter()
            .find(|g| g.id == group_id)
            .ok_or_else(|| DbError::NotFound(format!("课题组不存在: {group_id}")))
    }

    pub fn list_group_members(&self, group_id: &str) -> DbResult<Vec<GroupMember>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                m.id, m.group_id, m.user_id,
                CASE WHEN m.user_name != '' THEN m.user_name ELSE COALESCE(u.name, m.user_id) END,
                CASE WHEN m.affiliation != '' THEN m.affiliation ELSE COALESCE(u.affiliation, '') END,
                m.group_role, m.status, m.color, m.joined_at
             FROM research_group_members m
             LEFT JOIN users u ON u.id = m.user_id
             WHERE m.group_id = ?1
             ORDER BY CASE m.group_role WHEN 'owner' THEN 0 WHEN 'faculty' THEN 1 ELSE 2 END,
                      m.joined_at ASC",
        )?;
        let rows = stmt.query_map(params![group_id], |r| {
            let role_str: String = r.get(5)?;
            Ok(GroupMember {
                id: r.get(0)?,
                group_id: r.get(1)?,
                user_id: r.get(2)?,
                user_name: r.get(3)?,
                affiliation: r.get(4)?,
                group_role: role_str.parse().unwrap_or(GroupRole::Student),
                status: r.get(6)?,
                color: r.get(7)?,
                joined_at: r.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_group_invitations(&self, group_id: &str) -> DbResult<Vec<GroupInvitation>> {
        let mut stmt = self.conn.prepare(
            "SELECT code, group_id, target_role, max_uses, used_count, expires_at, created_by, created_at
             FROM group_invitations
             WHERE group_id = ?1
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![group_id], |r| {
            let role_str: String = r.get(2)?;
            Ok(GroupInvitation {
                code: r.get(0)?,
                group_id: r.get(1)?,
                target_role: role_str.parse().unwrap_or(GroupRole::Student),
                max_uses: r.get(3)?,
                used_count: r.get(4)?,
                expires_at: normalize_opt_str(r.get(5)?),
                created_by: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// 读取指定课题组的 `(worker_url, device_token, my_role)` 协同凭据
    pub fn group_sync_credential(
        &self,
        group_id: &str,
    ) -> DbResult<Option<(String, String, GroupRole)>> {
        self.conn
            .query_row(
                "SELECT worker_url, device_token, my_role
                 FROM sync_credentials WHERE group_id = ?1",
                params![group_id],
                |r| {
                    let url: String = r.get(0)?;
                    let tok: String = r.get(1)?;
                    let role_str: String = r.get(2)?;
                    Ok((
                        url,
                        tok,
                        role_str.parse().unwrap_or(GroupRole::Student),
                    ))
                },
            )
            .optional()
            .map_err(DbError::from)
    }

    /// 持久化保存新建或通过邀请码加入的云端课题组、Device Bearer Token 与初始游标，
    /// 并将此前单机状态下已标为共享（`group_id IS NULL`）的记录与待推队列自动归属到该课题组。
    pub fn save_joined_or_created_group(
        &mut self,
        worker_url: &str,
        group: &CloudGroupInfo,
        my_member: &GroupMember,
        device_token: &str,
        invitations: &[GroupInvitation],
        initial_seq: i64,
    ) -> DbResult<ResearchGroup> {
        let clean_url = worker_url.trim().trim_end_matches('/').to_string();
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;

        Self::ensure_stub_user_conn(
            &tx,
            &group.owner_id,
            if group.owner_id == my_member.user_id {
                &my_member.user_name
            } else {
                "课题组负责人"
            },
            &my_member.affiliation,
            "faculty",
            &now,
        )?;
        Self::ensure_stub_user_conn(
            &tx,
            &my_member.user_id,
            &my_member.user_name,
            &my_member.affiliation,
            if my_member.group_role == GroupRole::Student {
                "student"
            } else {
                "faculty"
            },
            &now,
        )?;

        tx.execute(
            "INSERT INTO research_groups (
                id, name, code, description, owner_id, zotero_group_lib_id, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                code = excluded.code,
                description = excluded.description,
                owner_id = excluded.owner_id,
                zotero_group_lib_id = excluded.zotero_group_lib_id,
                updated_at = excluded.updated_at",
            params![
                group.id,
                group.name,
                group.code,
                group.description,
                group.owner_id,
                group.zotero_group_lib_id,
                group.created_at,
                group.updated_at,
            ],
        )?;

        tx.execute(
            "INSERT INTO research_group_members (
                id, group_id, user_id, user_name, affiliation, group_role, status, color, joined_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(group_id, user_id) DO UPDATE SET
                user_name = excluded.user_name,
                affiliation = excluded.affiliation,
                group_role = excluded.group_role,
                status = excluded.status",
            params![
                my_member.id,
                group.id,
                my_member.user_id,
                my_member.user_name,
                my_member.affiliation,
                my_member.group_role.as_str(),
                my_member.status,
                my_member.color,
                my_member.joined_at,
            ],
        )?;

        tx.execute(
            "INSERT INTO sync_credentials (
                group_id, worker_url, device_token, remote_user_id, my_role, auto_sync_enabled, last_error, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, 1, '', ?6)
             ON CONFLICT(group_id) DO UPDATE SET
                worker_url = excluded.worker_url,
                device_token = excluded.device_token,
                remote_user_id = excluded.remote_user_id,
                my_role = excluded.my_role,
                last_error = '',
                updated_at = excluded.updated_at",
            params![
                group.id,
                clean_url,
                device_token.trim(),
                my_member.user_id,
                my_member.group_role.as_str(),
                now,
            ],
        )?;

        tx.execute(
            "INSERT OR IGNORE INTO sync_cursors (group_id, last_seq, last_synced_at)
             VALUES (?1, ?2, ?3)",
            params![group.id, initial_seq.max(0), now],
        )?;

        for inv in invitations {
            tx.execute(
                "INSERT INTO group_invitations (
                    code, group_id, target_role, max_uses, used_count, expires_at, created_by, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(code) DO UPDATE SET
                    max_uses = excluded.max_uses,
                    used_count = excluded.used_count,
                    expires_at = excluded.expires_at",
                params![
                    inv.code,
                    inv.group_id,
                    inv.target_role.as_str(),
                    inv.max_uses,
                    inv.used_count,
                    inv.expires_at,
                    inv.created_by,
                    inv.created_at,
                ],
            )?;
        }

        tx.execute(
            "UPDATE user_preferences SET sync_worker_url = ?1, updated_at = ?2 WHERE user_id = ?3",
            params![clean_url, now, self.user_id],
        )?;

        // 自动认领单机阶段已标记为共享但尚未绑定 group_id 的本地实体与 sync_outbox 帧
        for table in [
            "projects",
            "writings",
            "achievements",
            "meetings",
            "courses",
            "students",
            "todos",
            "ideas",
            "research_logs",
            "attachments",
        ] {
            let sql = format!(
                "UPDATE {table} SET group_id = ?1
                 WHERE (group_id IS NULL OR group_id = '')
                   AND visibility IN ('lab_shared', 'faculty_only', 'restricted')"
            );
            tx.execute(&sql, params![group.id])?;
        }
        tx.execute(
            "UPDATE sync_outbox SET group_id = ?1 WHERE group_id IS NULL OR group_id = ''",
            params![group.id],
        )?;

        tx.commit()?;
        self.get_research_group(&group.id)
    }

    pub fn save_group_overview_snapshot(&self, overview: &GroupOverviewResponse) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        Self::ensure_stub_user_conn(
            &self.conn,
            &overview.group.owner_id,
            "课题组负责人",
            "",
            "faculty",
            &now,
        )?;
        self.conn.execute(
            "UPDATE research_groups
             SET name = ?1, code = ?2, description = ?3, zotero_group_lib_id = ?4, updated_at = ?5
             WHERE id = ?6",
            params![
                overview.group.name,
                overview.group.code,
                overview.group.description,
                overview.group.zotero_group_lib_id,
                overview.group.updated_at,
                overview.group.id,
            ],
        )?;
        for m in &overview.members {
            Self::upsert_group_member_conn(&self.conn, m, &now)?;
        }
        for inv in &overview.invitations {
            self.save_group_invitation(inv)?;
        }
        Ok(())
    }

    pub fn save_group_invitation(&self, inv: &GroupInvitation) -> DbResult<()> {
        self.conn.execute(
            "INSERT INTO group_invitations (
                code, group_id, target_role, max_uses, used_count, expires_at, created_by, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(code) DO UPDATE SET
                max_uses = excluded.max_uses,
                used_count = excluded.used_count,
                expires_at = excluded.expires_at",
            params![
                inv.code,
                inv.group_id,
                inv.target_role.as_str(),
                inv.max_uses,
                inv.used_count,
                inv.expires_at,
                inv.created_by,
                inv.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn set_group_sync_error(&self, group_id: &str, err_msg: &str) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE sync_credentials SET last_error = ?1, updated_at = ?2 WHERE group_id = ?3",
            params![err_msg.trim(), now, group_id],
        )?;
        Ok(())
    }

    pub fn set_group_auto_sync(&self, group_id: &str, enabled: bool) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE sync_credentials SET auto_sync_enabled = ?1, updated_at = ?2 WHERE group_id = ?3",
            params![if enabled { 1 } else { 0 }, now, group_id],
        )?;
        Ok(())
    }

    /// 断开本地课题组连接（保留本地已有数据，移除本地同步凭据）
    pub fn disconnect_group_sync(&self, group_id: &str) -> DbResult<()> {
        self.conn.execute(
            "DELETE FROM sync_credentials WHERE group_id = ?1",
            params![group_id],
        )?;
        Ok(())
    }

    /// 聚合顶栏/底栏同步状态指示灯数据
    pub fn sync_status_summary(&self, is_syncing: bool) -> DbResult<SyncStatusSummary> {
        let groups = self.list_research_groups()?;
        let connected: Vec<&ResearchGroup> =
            groups.iter().filter(|g| g.has_device_token).collect();
        let pending_outbox_count = self.count_sync_outbox()?;

        let last_synced_at = connected
            .iter()
            .filter_map(|g| g.last_synced_at.clone())
            .max();
        let last_error = connected
            .iter()
            .find(|g| !g.last_error.trim().is_empty())
            .map(|g| g.last_error.clone());

        let badge = if is_syncing {
            SyncBadgeKind::Syncing
        } else if connected.is_empty() {
            if pending_outbox_count > 0 {
                SyncBadgeKind::Pending
            } else {
                SyncBadgeKind::Standalone
            }
        } else if last_error.is_some() {
            SyncBadgeKind::OfflineRetry
        } else if pending_outbox_count > 0 {
            SyncBadgeKind::Pending
        } else {
            SyncBadgeKind::Synced
        };

        Ok(SyncStatusSummary {
            badge,
            group_count: connected.len(),
            pending_outbox_count,
            last_synced_at,
            last_error,
        })
    }

    // ========================================================================
    // 本地离线队列（sync_outbox）规范化组装、Push 确认与游标查询
    // ========================================================================

    pub fn group_last_seq(&self, group_id: &str) -> DbResult<i64> {
        let seq: Option<i64> = self
            .conn
            .query_row(
                "SELECT last_seq FROM sync_cursors WHERE group_id = ?1",
                params![group_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(seq.unwrap_or(0))
    }

    /// 读取指定课题组待推送至 `POST /v1/sync/push` 的批量变更帧
    pub fn prepare_outbox_for_group(
        &self,
        group_id: &str,
        limit: usize,
    ) -> DbResult<Vec<OutboundMutation>> {
        let scholar = self.scholar_profile()?;
        let actor_id = self.cloud_actor_id.clone();
        let mut stmt = self.conn.prepare(
            "SELECT seq, COALESCE(group_id, ?1), visibility, entity_type, entity_id, op, payload_json, hlc, created_at
             FROM sync_outbox
             WHERE group_id = ?1 OR group_id IS NULL OR group_id = ''
             ORDER BY seq ASC
             LIMIT ?2",
        )?;

        let rows = stmt.query_map(params![group_id, limit.max(1) as i64], |r| {
            let vis_str: String = r.get(2)?;
            let op_str: String = r.get(5)?;
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                vis_str.parse::<Visibility>().unwrap_or(Visibility::LabShared),
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                op_str.parse::<SyncOp>().unwrap_or(SyncOp::Upsert),
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
            ))
        })?;

        let mut out = Vec::new();
        for row in rows {
            let (local_seq, gid, mut vis, entity_type, entity_id, op, raw_payload, hlc, created_at) =
                row?;
            // 防御性底线：绝不允许任何 `private` 有效载荷出境
            if op != SyncOp::TombstoneRevoke && vis == Visibility::Private {
                continue;
            }
            if op == SyncOp::TombstoneRevoke && vis == Visibility::Private {
                vis = Visibility::LabShared;
            }
            let payload_json = match op {
                SyncOp::TombstoneRevoke | SyncOp::SoftDelete => "{}".to_string(),
                SyncOp::Upsert | SyncOp::Restore => Self::canonical_entity_snapshot_conn(
                    &self.conn,
                    &entity_type,
                    &entity_id,
                    &raw_payload,
                )
                .unwrap_or(raw_payload),
            };

            out.push(OutboundMutation {
                local_seq,
                group_id: if gid.trim().is_empty() {
                    group_id.to_string()
                } else {
                    gid
                },
                visibility: vis,
                entity_type,
                entity_id,
                op,
                payload_json,
                hlc,
                actor_id: actor_id.clone(),
                actor_name: scholar.name.clone(),
                created_at,
            });
        }
        Ok(out)
    }

    /// 服务端确认接收后清理对应的本地 `sync_outbox` 条目（不跳跃 `last_seq`，统一由紧随其后的 `Pull` 安全推进游标）
    pub fn ack_pushed_outbox(
        &self,
        group_id: &str,
        acked: &[SyncPushAckItem],
    ) -> DbResult<usize> {
        if acked.is_empty() {
            return Ok(0);
        }
        let now = Utc::now().to_rfc3339();
        let mut removed = 0usize;
        for item in acked {
            removed += self.conn.execute(
                "DELETE FROM sync_outbox WHERE seq = ?1",
                params![item.local_seq],
            )?;
        }
        self.conn.execute(
            "UPDATE sync_credentials SET last_error = '', updated_at = ?1 WHERE group_id = ?2",
            params![now, group_id],
        )?;
        Ok(removed)
    }

    // ========================================================================
    // 课题组共享附件（R2 内容寻址 + 本地 AppData/attachments 按需缓存）
    // ========================================================================

    #[allow(clippy::too_many_arguments)]
    pub fn attach_file_bytes(
        &self,
        paths: &FolioPaths,
        entity_type: &str,
        entity_id: &str,
        file_name: &str,
        mime_type: &str,
        category: &str,
        bytes: &[u8],
        visibility_override: Option<Visibility>,
        group_id_override: Option<&str>,
    ) -> DbResult<AttachmentRecord> {
        let clean_name = sanitize_attachment_filename(file_name);
        if clean_name.is_empty() {
            return Err(DbError::Validation("附件文件名不能为空".to_string()));
        }
        if bytes.is_empty() {
            return Err(DbError::Validation("附件内容不能为空（0 字节）".to_string()));
        }
        if bytes.len() > MAX_ATTACHMENT_BYTES {
            return Err(DbError::Validation(format!(
                "单附件体积不能超过 25MB（当前 {:.2} MB）",
                bytes.len() as f64 / (1024.0 * 1024.0)
            )));
        }

        let (parent_vis, parent_group_id) =
            Self::lookup_entity_visibility_and_group_conn(&self.conn, entity_type, entity_id)?;
        let vis = visibility_override.unwrap_or(parent_vis);
        let resolved_group_id = group_id_override
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or(parent_group_id)
            .or_else(|| {
                if vis.is_cloud_synced() {
                    self.active_group_id().ok().flatten()
                } else {
                    None
                }
            });

        let sha256 = sha256_hex(bytes);
        fs::create_dir_all(&paths.attachments_dir)?;
        let local_file_path = paths
            .attachments_dir
            .join(format!("{}_{}", &sha256[..16], clean_name));
        fs::write(&local_file_path, bytes)?;

        let r2_key = if vis.is_cloud_synced() {
            resolved_group_id
                .as_deref()
                .map(|gid| r2_attachment_object_key(gid, &sha256))
                .unwrap_or_default()
        } else {
            String::new()
        };

        let scholar = self.scholar_profile()?;
        let id = format!("att-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let clean_mime = if mime_type.trim().is_empty() {
            guess_mime_from_filename(&clean_name)
        } else {
            mime_type.trim()
        };
        let clean_cat = if category.trim().is_empty() {
            "general"
        } else {
            category.trim()
        };

        self.conn.execute(
            "INSERT INTO attachments (
                id, group_id, visibility, entity_type, entity_id, file_name, mime_type,
                file_size, storage_path, r2_object_key, sha256, category,
                uploaded_by, uploaded_by_name, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                id,
                resolved_group_id,
                vis.as_str(),
                entity_type,
                entity_id,
                clean_name,
                clean_mime,
                bytes.len() as i64,
                local_file_path.display().to_string(),
                r2_key,
                sha256,
                clean_cat,
                self.cloud_actor_id,
                scholar.name,
                now,
            ],
        )?;

        if vis.is_cloud_synced() {
            Self::append_outbox_conn(
                &self.conn,
                resolved_group_id.as_deref(),
                vis,
                "attachment",
                &id,
                SyncOp::Upsert,
                "{}",
                &hlc,
                &self.cloud_actor_id,
                &now,
            )?;
        }

        self.get_attachment(paths, &id)
    }

    pub fn attach_local_file_path(
        &self,
        paths: &FolioPaths,
        entity_type: &str,
        entity_id: &str,
        source_path: &Path,
        category: &str,
    ) -> DbResult<AttachmentRecord> {
        if !source_path.exists() {
            return Err(DbError::NotFound(format!(
                "待添加的本地文件不存在: {}",
                source_path.display()
            )));
        }
        let meta = fs::metadata(source_path)?;
        if meta.len() as usize > MAX_ATTACHMENT_BYTES {
            return Err(DbError::Validation("单附件体积不能超过 25MB".to_string()));
        }
        let file_name = source_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("attachment.bin");
        let bytes = fs::read(source_path)?;
        self.attach_file_bytes(
            paths,
            entity_type,
            entity_id,
            file_name,
            guess_mime_from_filename(file_name),
            category,
            &bytes,
            None,
            None,
        )
    }

    pub fn get_attachment(&self, paths: &FolioPaths, attachment_id: &str) -> DbResult<AttachmentRecord> {
        self.conn
            .query_row(
                "SELECT
                    id, group_id, visibility, entity_type, entity_id, file_name, mime_type,
                    file_size, storage_path, r2_object_key, sha256, category,
                    uploaded_by, uploaded_by_name, created_at, deleted_at
                 FROM attachments WHERE id = ?1",
                params![attachment_id],
                |r| Self::map_attachment_row(r, Some(paths)),
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("附件不存在: {attachment_id}")))
    }

    pub fn list_entity_attachments(
        &self,
        paths: &FolioPaths,
        entity_type: &str,
        entity_id: &str,
    ) -> DbResult<Vec<AttachmentRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                id, group_id, visibility, entity_type, entity_id, file_name, mime_type,
                file_size, storage_path, r2_object_key, sha256, category,
                uploaded_by, uploaded_by_name, created_at, deleted_at
             FROM attachments
             WHERE entity_type = ?1 AND entity_id = ?2 AND deleted_at IS NULL
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![entity_type, entity_id], |r| {
            Self::map_attachment_row(r, Some(paths))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_group_attachments(
        &self,
        paths: &FolioPaths,
        group_id: &str,
    ) -> DbResult<Vec<AttachmentRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                id, group_id, visibility, entity_type, entity_id, file_name, mime_type,
                file_size, storage_path, r2_object_key, sha256, category,
                uploaded_by, uploaded_by_name, created_at, deleted_at
             FROM attachments
             WHERE group_id = ?1 AND deleted_at IS NULL
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![group_id], |r| {
            Self::map_attachment_row(r, Some(paths))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// 查找当前课题组在 `sync_outbox` 中待上传至 Cloudflare R2 的本地附件二进制路径
    pub fn pending_r2_uploads_for_group(
        &self,
        paths: &FolioPaths,
        group_id: &str,
    ) -> DbResult<Vec<(AttachmentRecord, PathBuf)>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT a.id, a.group_id, a.visibility, a.entity_type, a.entity_id,
                    a.file_name, a.mime_type, a.file_size, a.storage_path, a.r2_object_key,
                    a.sha256, a.category, a.uploaded_by, a.uploaded_by_name, a.created_at, a.deleted_at
             FROM sync_outbox o
             JOIN attachments a ON a.id = o.entity_id
             WHERE o.entity_type = 'attachment'
               AND o.op = 'upsert'
               AND (o.group_id = ?1 OR o.group_id IS NULL OR o.group_id = '')
               AND a.deleted_at IS NULL",
        )?;
        let rows = stmt.query_map(params![group_id], |r| {
            Self::map_attachment_row(r, Some(paths))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let rec = r?;
            let path = resolve_cached_attachment_path(paths, &rec);
            if path.exists() && is_valid_sha256_hex(&rec.sha256) {
                out.push((rec, path));
            }
        }
        Ok(out)
    }

    /// 队友按需从 Cloudflare R2 下载附件后校验 SHA-256 并写入本地 `attachments/` 缓存目录
    pub fn store_downloaded_r2_attachment(
        &self,
        paths: &FolioPaths,
        attachment_id: &str,
        bytes: &[u8],
    ) -> DbResult<AttachmentRecord> {
        let rec = self.get_attachment(paths, attachment_id)?;
        let actual_sha = sha256_hex(bytes);
        if !rec.sha256.is_empty() && !actual_sha.eq_ignore_ascii_case(&rec.sha256) {
            return Err(DbError::Validation(format!(
                "R2 附件 SHA-256 完整性校验失败：期望 {}，实际 {}",
                rec.sha256, actual_sha
            )));
        }
        fs::create_dir_all(&paths.attachments_dir)?;
        let clean_name = sanitize_attachment_filename(&rec.file_name);
        let cache_path = paths
            .attachments_dir
            .join(format!("{}_{}", &actual_sha[..16], clean_name));
        fs::write(&cache_path, bytes)?;

        self.conn.execute(
            "UPDATE attachments SET storage_path = ?1, file_size = ?2 WHERE id = ?3",
            params![cache_path.display().to_string(), bytes.len() as i64, attachment_id],
        )?;
        self.get_attachment(paths, attachment_id)
    }

    pub fn soft_delete_attachment(&self, paths: &FolioPaths, attachment_id: &str) -> DbResult<()> {
        let prev = self.get_attachment(paths, attachment_id)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        self.conn.execute(
            "UPDATE attachments SET deleted_at = ?1 WHERE id = ?2",
            params![now, attachment_id],
        )?;
        if prev.visibility.is_cloud_synced() {
            Self::append_outbox_conn(
                &self.conn,
                prev.group_id.as_deref(),
                prev.visibility,
                "attachment",
                attachment_id,
                SyncOp::SoftDelete,
                "{}",
                &hlc,
                &self.cloud_actor_id,
                &now,
            )?;
        }
        Ok(())
    }

    fn map_attachment_row(
        row: &rusqlite::Row<'_>,
        paths: Option<&FolioPaths>,
    ) -> rusqlite::Result<AttachmentRecord> {
        let vis_str: String = row.get(2)?;
        let storage_path: String = row.get(8)?;
        let sha256: String = row.get(10)?;
        let file_name: String = row.get(5)?;
        let mut rec = AttachmentRecord {
            id: row.get(0)?,
            group_id: normalize_opt_str(row.get(1)?),
            visibility: vis_str.parse().unwrap_or(Visibility::Private),
            entity_type: row.get(3)?,
            entity_id: row.get(4)?,
            file_name,
            mime_type: row.get(6)?,
            file_size: row.get(7)?,
            storage_path,
            r2_object_key: row.get(9)?,
            sha256,
            category: row.get(11)?,
            uploaded_by: row.get(12)?,
            uploaded_by_name: row.get(13)?,
            is_cached_locally: false,
            created_at: row.get(14)?,
            deleted_at: normalize_opt_str(row.get(15)?),
        };
        if let Some(p) = paths {
            let resolved = resolve_cached_attachment_path(p, &rec);
            if resolved.exists() {
                rec.storage_path = resolved.display().to_string();
                rec.is_cached_locally = true;
            }
        } else if !rec.storage_path.is_empty() && Path::new(&rec.storage_path).exists() {
            rec.is_cached_locally = true;
        }
        Ok(rec)
    }

    // ========================================================================
    // 远端 Cloudflare D1 增量 OpLog 拉取合并引擎（HLC LWW + TombstoneRevoke + 审计留痕）
    // ========================================================================

    pub fn apply_remote_oplog_batch(
        &mut self,
        paths: Option<&FolioPaths>,
        pull: &SyncPullResponse,
    ) -> DbResult<ApplyPullReport> {
        let prev_seq = self.group_last_seq(&pull.group_id)?;
        let now = Utc::now().to_rfc3339();
        let now_ms = Utc::now().timestamp_millis().max(0) as u64;
        let my_actor_id = self.cloud_actor_id.clone();

        let mut report = ApplyPullReport {
            group_id: pull.group_id.clone(),
            previous_seq: prev_seq,
            latest_seq: pull.latest_seq.max(prev_seq),
            ..Default::default()
        };

        let tx = self.conn.transaction()?;

        // 1. 同步最新成员名册与外键占位用户
        for m in &pull.members {
            Self::upsert_group_member_conn(&tx, m, &now)?;
        }

        // 2. 按递增 seq 顺序回放增量日志
        let mut max_applied_seq = prev_seq;
        for entry in &pull.entries {
            if entry.seq > max_applied_seq {
                max_applied_seq = entry.seq;
            }

            // 推进本地混合逻辑时钟 HLC
            if let Ok(remote_hlc) = entry.hlc.parse::<Hlc>() {
                let next = self.hlc.borrow().receive(now_ms, &remote_hlc);
                *self.hlc.borrow_mut() = next;
            }

            Self::ensure_stub_user_conn(
                &tx,
                &entry.actor_id,
                if entry.actor_name.trim().is_empty() {
                    &entry.actor_id
                } else {
                    &entry.actor_name
                },
                "",
                "faculty",
                &now,
            )?;

            match entry.op {
                SyncOp::TombstoneRevoke => {
                    // 若是本人发起的「共享改私密」，本机保留私密记录；队友端彻底清理本地副本（PLAN.md §3.3）
                    if entry.actor_id != my_actor_id {
                        let purged = Self::purge_revoked_replica_conn(
                            &tx,
                            paths,
                            &entry.entity_type,
                            &entry.entity_id,
                        )?;
                        if purged {
                            report.revoked_count += 1;
                            Self::insert_audit_log_conn(
                                &tx,
                                &entry.actor_id,
                                &entry.actor_name,
                                Some(&entry.group_id),
                                &entry.entity_type,
                                &entry.entity_id,
                                "tombstone_revoke",
                                &format!(
                                    "成员 {} 将 {} ({}) 切换为个人私密，本机共享副本已按协议自动撤回清理",
                                    entry.actor_name, entry.entity_type, entry.entity_id
                                ),
                                "{}",
                                &now,
                            )?;
                        }
                    }
                }
                SyncOp::SoftDelete => {
                    if entry.actor_id != my_actor_id {
                        Self::apply_remote_soft_delete_conn(
                            &tx,
                            &entry.entity_type,
                            &entry.entity_id,
                            &entry.created_at,
                        )?;
                        report.soft_deleted_count += 1;
                    }
                }
                SyncOp::Restore => {
                    if entry.actor_id != my_actor_id {
                        Self::apply_remote_restore_conn(
                            &tx,
                            &entry.entity_type,
                            &entry.entity_id,
                            &entry.created_at,
                        )?;
                        if !entry.payload_json.trim().is_empty() && entry.payload_json.trim() != "{}"
                        {
                            let conflicts =
                                Self::apply_remote_upsert_conn(&tx, entry, &my_actor_id, &now)?;
                            report.conflict_audit_count += conflicts;
                        }
                        report.restored_count += 1;
                    }
                }
                SyncOp::Upsert => {
                    if entry.actor_id == my_actor_id {
                        continue;
                    }
                    let conflicts =
                        Self::apply_remote_upsert_conn(&tx, entry, &my_actor_id, &now)?;
                    report.conflict_audit_count += conflicts;
                    report.upserted_count += 1;
                }
            }
        }

        let target_cursor = if pull.entries.is_empty() {
            pull.latest_seq.max(prev_seq)
        } else {
            max_applied_seq.max(pull.latest_seq)
        };
        report.latest_seq = target_cursor;

        tx.execute(
            "INSERT INTO sync_cursors (group_id, last_seq, last_synced_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(group_id) DO UPDATE SET
                last_seq = excluded.last_seq,
                last_synced_at = excluded.last_synced_at",
            params![pull.group_id, target_cursor, now],
        )?;
        tx.execute(
            "UPDATE sync_credentials SET last_error = '', updated_at = ?1 WHERE group_id = ?2",
            params![now, pull.group_id],
        )?;

        tx.commit()?;
        Ok(report)
    }

    pub fn list_audit_logs(&self, limit: usize) -> DbResult<Vec<AuditLogEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, actor_id, actor_name, channel, group_id, entity_type, entity_id,
                    action, summary, diff_json, created_at
             FROM audit_logs
             ORDER BY created_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.max(1) as i64], |r| {
            Ok(AuditLogEntry {
                id: r.get(0)?,
                actor_id: r.get(1)?,
                actor_name: r.get(2)?,
                channel: r.get(3)?,
                group_id: normalize_opt_str(r.get(4)?),
                entity_type: r.get(5)?,
                entity_id: r.get(6)?,
                action: r.get(7)?,
                summary: r.get(8)?,
                diff_json: r.get(9)?,
                created_at: r.get(10)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    // ========================================================================
    // 子表/附加操作共享刷新钩子与底层连接级实现
    // ========================================================================

    /// 当共享课题/稿件下的子任务、投审稿轮次、专著章节、时间轴事件或回收站恢复发生变更时，自动追加同步帧
    pub(crate) fn refresh_shared_parent_outbox(
        &self,
        entity_type: &str,
        entity_id: &str,
        op: SyncOp,
    ) -> DbResult<()> {
        let (vis, group_id) =
            Self::lookup_entity_visibility_and_group_conn(&self.conn, entity_type, entity_id)?;
        if !vis.is_cloud_synced() {
            return Ok(());
        }
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        Self::append_outbox_conn(
            &self.conn,
            group_id.as_deref(),
            vis,
            entity_type,
            entity_id,
            op,
            "{}",
            &hlc,
            &self.cloud_actor_id,
            &now,
        )
    }

    /// 当共享课题/稿件下的话题想法流（`entity_topic_notes`）新增、采纳或删除时，按 Append-Only 独立实体入队
    pub(crate) fn enqueue_topic_note_sync(
        &self,
        parent_entity_type: &str,
        parent_entity_id: &str,
        note_id: &str,
        op: SyncOp,
    ) -> DbResult<()> {
        let (vis, group_id) = Self::lookup_entity_visibility_and_group_conn(
            &self.conn,
            parent_entity_type,
            parent_entity_id,
        )?;
        if !vis.is_cloud_synced() {
            return Ok(());
        }
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        Self::append_outbox_conn(
            &self.conn,
            group_id.as_deref(),
            vis,
            "topic_note",
            note_id,
            op,
            "{}",
            &hlc,
            &self.cloud_actor_id,
            &now,
        )
    }

    pub(crate) fn lookup_entity_visibility_and_group_conn(
        conn: &Connection,
        entity_type: &str,
        entity_id: &str,
    ) -> DbResult<(Visibility, Option<String>)> {
        let table = match entity_type {
            "project" => "projects",
            "writing" => "writings",
            "achievement" => "achievements",
            "meeting" => "meetings",
            "course" => "courses",
            "student" => "students",
            "todo" => "todos",
            "idea" => "ideas",
            "research_log" => "research_logs",
            "attachment" => "attachments",
            _ => return Ok((Visibility::Private, None)),
        };
        let sql = format!("SELECT visibility, group_id FROM {table} WHERE id = ?1");
        let row: Option<(String, Option<String>)> = conn
            .query_row(&sql, params![entity_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        match row {
            Some((v, g)) => Ok((
                v.parse().unwrap_or(Visibility::Private),
                normalize_opt_str(g),
            )),
            None => Ok((Visibility::Private, None)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn append_outbox_conn(
        conn: &Connection,
        group_id: Option<&str>,
        visibility: Visibility,
        entity_type: &str,
        entity_id: &str,
        op: SyncOp,
        fallback_payload_json: &str,
        hlc: &str,
        actor_id: &str,
        created_at: &str,
    ) -> DbResult<()> {
        // 解析真实云端 actor_id（若传入的是本地 user-local-01 则映射至本机唯一 cloud_actor_id）
        let effective_actor = if actor_id == "user-local-01" {
            conn.query_row(
                "SELECT cloud_actor_id FROM user_preferences WHERE user_id = ?1",
                params![actor_id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| actor_id.to_string())
        } else {
            actor_id.to_string()
        };

        // 自动解析有效 group_id（传入值 -> 实体当前列 -> 本机首选课题组）
        let (_, entity_gid) =
            Self::lookup_entity_visibility_and_group_conn(conn, entity_type, entity_id)?;
        let active_gid: Option<String> = conn
            .query_row(
                "SELECT g.id FROM research_groups g
                 LEFT JOIN sync_credentials c ON c.group_id = g.id
                 ORDER BY CASE WHEN c.device_token IS NOT NULL THEN 0 ELSE 1 END, g.updated_at DESC
                 LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;

        let resolved_gid = group_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or(entity_gid)
            .or(active_gid);

        if matches!(op, SyncOp::Upsert | SyncOp::Restore) {
            if let Some(gid) = &resolved_gid {
                if let Some(table) = entity_table_with_group_id(entity_type) {
                    let sql = format!(
                        "UPDATE {table} SET group_id = ?1 WHERE id = ?2 AND (group_id IS NULL OR group_id = '')"
                    );
                    let _ = conn.execute(&sql, params![gid, entity_id]);
                }
            }
        }

        let effective_vis = if op == SyncOp::TombstoneRevoke && visibility == Visibility::Private {
            Visibility::LabShared
        } else {
            visibility
        };

        let payload_json = match op {
            SyncOp::TombstoneRevoke | SyncOp::SoftDelete => "{}".to_string(),
            SyncOp::Upsert | SyncOp::Restore => Self::canonical_entity_snapshot_conn(
                conn,
                entity_type,
                entity_id,
                fallback_payload_json,
            )?,
        };

        if matches!(op, SyncOp::Upsert | SyncOp::Restore) {
            if let Ok(snap_val) = serde_json::from_str::<Value>(&payload_json) {
                Self::record_local_field_hlcs_conn(conn, entity_type, entity_id, &snap_val, hlc, created_at)?;
            }
        }

        conn.execute(
            "INSERT INTO sync_outbox (
                group_id, visibility, entity_type, entity_id, op, payload_json, hlc, actor_id, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                resolved_gid,
                effective_vis.as_str(),
                entity_type,
                entity_id,
                op.as_str(),
                payload_json,
                hlc,
                effective_actor,
                created_at,
            ],
        )?;
        Ok(())
    }

    /// 记录本地实体每次变更时的字段级 HLC 向量（仅被修改的字段更新为最新 HLC，未改动字段保留原 HLC）
    fn record_local_field_hlcs_conn(
        conn: &Connection,
        entity_type: &str,
        entity_id: &str,
        new_snapshot: &Value,
        hlc: &str,
        now: &str,
    ) -> DbResult<()> {
        let Some(new_obj) = new_snapshot.as_object() else {
            return Ok(());
        };

        let existing: Option<(String, String)> = conn
            .query_row(
                "SELECT field_hlcs_json, snapshot_json FROM entity_hlc_state
                 WHERE entity_type = ?1 AND entity_id = ?2",
                params![entity_type, entity_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let (mut field_hlcs, prev_val): (BTreeMap<String, String>, Option<Value>) = match existing {
            Some((fh_str, snap_str)) => (
                serde_json::from_str(&fh_str).unwrap_or_default(),
                serde_json::from_str(&snap_str).ok(),
            ),
            None => (BTreeMap::new(), None),
        };
        let prev_obj = prev_val.as_ref().and_then(|v| v.as_object());

        for (k, v) in new_obj {
            let changed = match prev_obj.and_then(|o| o.get(k)) {
                Some(old_v) => old_v != v,
                None => true,
            };
            if changed || !field_hlcs.contains_key(k) {
                field_hlcs.insert(k.clone(), hlc.to_string());
            }
        }

        conn.execute(
            "INSERT INTO entity_hlc_state (entity_type, entity_id, entity_hlc, field_hlcs_json, snapshot_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(entity_type, entity_id) DO UPDATE SET
                entity_hlc = excluded.entity_hlc,
                field_hlcs_json = excluded.field_hlcs_json,
                snapshot_json = excluded.snapshot_json,
                updated_at = excluded.updated_at",
            params![
                entity_type,
                entity_id,
                hlc,
                serde_json::to_string(&field_hlcs)?,
                serde_json::to_string(new_snapshot)?,
                now,
            ],
        )?;
        Ok(())
    }

    /// 构造任意共享实体的完整无损 JSON 快照（供 `sync_outbox` 推送与远端同构回放）
    pub(crate) fn canonical_entity_snapshot_conn(
        conn: &Connection,
        entity_type: &str,
        entity_id: &str,
        fallback_json: &str,
    ) -> DbResult<String> {
        let val: Option<Value> = match entity_type {
            "project" => conn
                .query_row(
                    "SELECT id, title, approval_number, category, level, discipline, status,
                            visibility, group_id, pi_user_id, pi_name, members_json, proposal_year,
                            start_date, official_end_date, is_extended, extended_end_date,
                            core_question, framework_summary, expected_output_form, exemption_rule_note,
                            closing_requirements, proposal_history, funding_overview, source_idea_id,
                            zotero_collection_key, evaluation_grade, short_code, research_line,
                            assessment_points, points_confirmed, related_codes, events_json,
                            created_by, created_at, updated_at, deleted_at
                     FROM projects WHERE id = ?1",
                    params![entity_id],
                    |r| {
                        Ok(serde_json::json!({
                            "id": r.get::<_, String>(0)?,
                            "title": r.get::<_, String>(1)?,
                            "approval_number": r.get::<_, String>(2)?,
                            "category": r.get::<_, String>(3)?,
                            "level": r.get::<_, String>(4)?,
                            "discipline": r.get::<_, String>(5)?,
                            "status": r.get::<_, String>(6)?,
                            "visibility": r.get::<_, String>(7)?,
                            "group_id": r.get::<_, Option<String>>(8)?,
                            "pi_user_id": r.get::<_, Option<String>>(9)?,
                            "pi_name": r.get::<_, String>(10)?,
                            "members_json": r.get::<_, String>(11)?,
                            "proposal_year": r.get::<_, Option<i32>>(12)?,
                            "start_date": r.get::<_, Option<String>>(13)?,
                            "official_end_date": r.get::<_, Option<String>>(14)?,
                            "is_extended": r.get::<_, i64>(15)?,
                            "extended_end_date": r.get::<_, Option<String>>(16)?,
                            "core_question": r.get::<_, String>(17)?,
                            "framework_summary": r.get::<_, String>(18)?,
                            "expected_output_form": r.get::<_, String>(19)?,
                            "exemption_rule_note": r.get::<_, String>(20)?,
                            "closing_requirements": r.get::<_, String>(21)?,
                            "proposal_history": r.get::<_, String>(22)?,
                            "funding_overview": r.get::<_, String>(23)?,
                            "source_idea_id": r.get::<_, Option<String>>(24)?,
                            "zotero_collection_key": r.get::<_, String>(25)?,
                            "evaluation_grade": r.get::<_, String>(26)?,
                            "short_code": r.get::<_, String>(27)?,
                            "research_line": r.get::<_, String>(28)?,
                            "assessment_points": r.get::<_, f64>(29)?,
                            "points_confirmed": r.get::<_, i64>(30)?,
                            "related_codes": r.get::<_, String>(31)?,
                            "events_json": r.get::<_, String>(32)?,
                            "created_by": r.get::<_, String>(33)?,
                            "created_at": r.get::<_, String>(34)?,
                            "updated_at": r.get::<_, String>(35)?,
                            "deleted_at": r.get::<_, Option<String>>(36)?,
                        }))
                    },
                )
                .optional()?
                .map(|mut obj| {
                    let subtasks = load_subtasks_json_conn(conn, entity_id).unwrap_or_default();
                    if let Some(m) = obj.as_object_mut() {
                        m.insert("subtasks".to_string(), Value::Array(subtasks));
                    }
                    obj
                }),

            "writing" => conn
                .query_row(
                    "SELECT id, title, subtitle, writing_type, status, visibility, group_id,
                            language, target_words, current_words, lead_author_id, lead_author_name,
                            co_authors, funding_links, source_idea_id, zotero_collection_key,
                            abstract_draft, outline_items, current_blocker, next_action,
                            internal_target_date, official_deadline, type_meta, promoted_achievement_id,
                            short_code, research_line, is_active_focus, external_doc_url,
                            estimated_weeks, assessment_points, points_confirmed, related_codes,
                            venue_tier_note, events_json, created_by, created_at, updated_at, deleted_at
                     FROM writings WHERE id = ?1",
                    params![entity_id],
                    |r| {
                        Ok(serde_json::json!({
                            "id": r.get::<_, String>(0)?,
                            "title": r.get::<_, String>(1)?,
                            "subtitle": r.get::<_, String>(2)?,
                            "writing_type": r.get::<_, String>(3)?,
                            "status": r.get::<_, String>(4)?,
                            "visibility": r.get::<_, String>(5)?,
                            "group_id": r.get::<_, Option<String>>(6)?,
                            "language": r.get::<_, String>(7)?,
                            "target_words": r.get::<_, i32>(8)?,
                            "current_words": r.get::<_, i32>(9)?,
                            "lead_author_id": r.get::<_, Option<String>>(10)?,
                            "lead_author_name": r.get::<_, String>(11)?,
                            "co_authors": r.get::<_, String>(12)?,
                            "funding_links": r.get::<_, String>(13)?,
                            "source_idea_id": r.get::<_, Option<String>>(14)?,
                            "zotero_collection_key": r.get::<_, String>(15)?,
                            "abstract_draft": r.get::<_, String>(16)?,
                            "outline_items": r.get::<_, String>(17)?,
                            "current_blocker": r.get::<_, String>(18)?,
                            "next_action": r.get::<_, String>(19)?,
                            "internal_target_date": r.get::<_, Option<String>>(20)?,
                            "official_deadline": r.get::<_, Option<String>>(21)?,
                            "type_meta": r.get::<_, String>(22)?,
                            "promoted_achievement_id": r.get::<_, Option<String>>(23)?,
                            "short_code": r.get::<_, String>(24)?,
                            "research_line": r.get::<_, String>(25)?,
                            "is_active_focus": r.get::<_, i64>(26)?,
                            "external_doc_url": r.get::<_, String>(27)?,
                            "estimated_weeks": r.get::<_, i32>(28)?,
                            "assessment_points": r.get::<_, f64>(29)?,
                            "points_confirmed": r.get::<_, i64>(30)?,
                            "related_codes": r.get::<_, String>(31)?,
                            "venue_tier_note": r.get::<_, String>(32)?,
                            "events_json": r.get::<_, String>(33)?,
                            "created_by": r.get::<_, String>(34)?,
                            "created_at": r.get::<_, String>(35)?,
                            "updated_at": r.get::<_, String>(36)?,
                            "deleted_at": r.get::<_, Option<String>>(37)?,
                        }))
                    },
                )
                .optional()?
                .map(|mut obj| {
                    let rounds = load_rounds_json_conn(conn, entity_id).unwrap_or_default();
                    let chapters = load_chapters_json_conn(conn, entity_id).unwrap_or_default();
                    if let Some(m) = obj.as_object_mut() {
                        m.insert("submission_rounds".to_string(), Value::Array(rounds));
                        m.insert("book_chapters".to_string(), Value::Array(chapters));
                    }
                    obj
                }),

            "achievement" => conn
                .query_row(
                    "SELECT id, title, achievement_type, visibility, group_id, authors_text,
                            first_affiliation, journal_id, venue_name, journal_tier_snapshot,
                            published_date, published_year, volume_issue_pages, doi, notes,
                            source_writing_id, short_code, research_line, assessment_points,
                            points_confirmed, related_codes, events_json, created_by, created_at,
                            updated_at, deleted_at
                     FROM achievements WHERE id = ?1",
                    params![entity_id],
                    |r| {
                        Ok(serde_json::json!({
                            "id": r.get::<_, String>(0)?,
                            "title": r.get::<_, String>(1)?,
                            "achievement_type": r.get::<_, String>(2)?,
                            "visibility": r.get::<_, String>(3)?,
                            "group_id": r.get::<_, Option<String>>(4)?,
                            "authors_text": r.get::<_, String>(5)?,
                            "first_affiliation": r.get::<_, String>(6)?,
                            "journal_id": r.get::<_, Option<String>>(7)?,
                            "venue_name": r.get::<_, String>(8)?,
                            "journal_tier_snapshot": r.get::<_, String>(9)?,
                            "published_date": r.get::<_, Option<String>>(10)?,
                            "published_year": r.get::<_, Option<i32>>(11)?,
                            "volume_issue_pages": r.get::<_, String>(12)?,
                            "doi": r.get::<_, String>(13)?,
                            "notes": r.get::<_, String>(14)?,
                            "source_writing_id": r.get::<_, Option<String>>(15)?,
                            "short_code": r.get::<_, String>(16)?,
                            "research_line": r.get::<_, String>(17)?,
                            "assessment_points": r.get::<_, f64>(18)?,
                            "points_confirmed": r.get::<_, i64>(19)?,
                            "related_codes": r.get::<_, String>(20)?,
                            "events_json": r.get::<_, String>(21)?,
                            "created_by": r.get::<_, String>(22)?,
                            "created_at": r.get::<_, String>(23)?,
                            "updated_at": r.get::<_, String>(24)?,
                            "deleted_at": r.get::<_, Option<String>>(25)?,
                        }))
                    },
                )
                .optional()?
                .map(|mut obj| {
                    let links = load_project_ach_links_conn(conn, entity_id).unwrap_or_default();
                    if let Some(m) = obj.as_object_mut() {
                        m.insert("project_links".to_string(), Value::Array(links));
                    }
                    obj
                }),

            "todo" => conn
                .query_row(
                    "SELECT id, title, description, module, linked_entity_type, linked_entity_id,
                            linked_entity_title, assignee_id, priority, is_today_focus,
                            planned_date, due_date, deadline_type, status, completed_at,
                            visibility, group_id, created_by, created_at, updated_at, deleted_at
                     FROM todos WHERE id = ?1",
                    params![entity_id],
                    |r| {
                        Ok(serde_json::json!({
                            "id": r.get::<_, String>(0)?,
                            "title": r.get::<_, String>(1)?,
                            "description": r.get::<_, String>(2)?,
                            "module": r.get::<_, String>(3)?,
                            "linked_entity_type": r.get::<_, Option<String>>(4)?,
                            "linked_entity_id": r.get::<_, Option<String>>(5)?,
                            "linked_entity_title": r.get::<_, Option<String>>(6)?,
                            "assignee_id": r.get::<_, String>(7)?,
                            "priority": r.get::<_, String>(8)?,
                            "is_today_focus": r.get::<_, i64>(9)?,
                            "planned_date": r.get::<_, Option<String>>(10)?,
                            "due_date": r.get::<_, Option<String>>(11)?,
                            "deadline_type": r.get::<_, String>(12)?,
                            "status": r.get::<_, String>(13)?,
                            "completed_at": r.get::<_, Option<String>>(14)?,
                            "visibility": r.get::<_, String>(15)?,
                            "group_id": r.get::<_, Option<String>>(16)?,
                            "created_by": r.get::<_, String>(17)?,
                            "created_at": r.get::<_, String>(18)?,
                            "updated_at": r.get::<_, String>(19)?,
                            "deleted_at": r.get::<_, Option<String>>(20)?,
                        }))
                    },
                )
                .optional()?,

            "idea" => conn
                .query_row(
                    "SELECT id, title, problem_statement, feasibility_note, intended_output,
                            source_note, maturity_stage, visibility, group_id,
                            converted_project_id, converted_writing_id, comments_json,
                            created_by, created_at, updated_at, deleted_at
                     FROM ideas WHERE id = ?1",
                    params![entity_id],
                    |r| {
                        Ok(serde_json::json!({
                            "id": r.get::<_, String>(0)?,
                            "title": r.get::<_, String>(1)?,
                            "problem_statement": r.get::<_, String>(2)?,
                            "feasibility_note": r.get::<_, String>(3)?,
                            "intended_output": r.get::<_, String>(4)?,
                            "source_note": r.get::<_, String>(5)?,
                            "maturity_stage": r.get::<_, String>(6)?,
                            "visibility": r.get::<_, String>(7)?,
                            "group_id": r.get::<_, Option<String>>(8)?,
                            "converted_project_id": r.get::<_, Option<String>>(9)?,
                            "converted_writing_id": r.get::<_, Option<String>>(10)?,
                            "comments_json": r.get::<_, String>(11)?,
                            "created_by": r.get::<_, String>(12)?,
                            "created_at": r.get::<_, String>(13)?,
                            "updated_at": r.get::<_, String>(14)?,
                            "deleted_at": r.get::<_, Option<String>>(15)?,
                        }))
                    },
                )
                .optional()?,

            "research_log" => conn
                .query_row(
                    "SELECT id, log_date, content, word_count_delta, linked_entity_type,
                            linked_entity_id, linked_entity_title, visibility, group_id,
                            created_by, created_at, updated_at, deleted_at
                     FROM research_logs WHERE id = ?1",
                    params![entity_id],
                    |r| {
                        Ok(serde_json::json!({
                            "id": r.get::<_, String>(0)?,
                            "log_date": r.get::<_, String>(1)?,
                            "content": r.get::<_, String>(2)?,
                            "word_count_delta": r.get::<_, i32>(3)?,
                            "linked_entity_type": r.get::<_, Option<String>>(4)?,
                            "linked_entity_id": r.get::<_, Option<String>>(5)?,
                            "linked_entity_title": r.get::<_, Option<String>>(6)?,
                            "visibility": r.get::<_, String>(7)?,
                            "group_id": r.get::<_, Option<String>>(8)?,
                            "created_by": r.get::<_, String>(9)?,
                            "created_at": r.get::<_, String>(10)?,
                            "updated_at": r.get::<_, String>(11)?,
                            "deleted_at": r.get::<_, Option<String>>(12)?,
                        }))
                    },
                )
                .optional()?,

            "topic_note" => conn
                .query_row(
                    "SELECT id, entity_type, entity_id, topic, content, is_adopted,
                            promoted_idea_id, author_id, author_name, created_at, updated_at
                     FROM entity_topic_notes WHERE id = ?1",
                    params![entity_id],
                    |r| {
                        Ok(serde_json::json!({
                            "id": r.get::<_, String>(0)?,
                            "entity_type": r.get::<_, String>(1)?,
                            "entity_id": r.get::<_, String>(2)?,
                            "topic": r.get::<_, String>(3)?,
                            "content": r.get::<_, String>(4)?,
                            "is_adopted": r.get::<_, i64>(5)?,
                            "promoted_idea_id": r.get::<_, Option<String>>(6)?,
                            "author_id": r.get::<_, String>(7)?,
                            "author_name": r.get::<_, String>(8)?,
                            "created_at": r.get::<_, String>(9)?,
                            "updated_at": r.get::<_, String>(10)?,
                        }))
                    },
                )
                .optional()?,

            "attachment" => conn
                .query_row(
                    "SELECT id, group_id, visibility, entity_type, entity_id, file_name,
                            mime_type, file_size, r2_object_key, sha256, category,
                            uploaded_by, uploaded_by_name, created_at, deleted_at
                     FROM attachments WHERE id = ?1",
                    params![entity_id],
                    |r| {
                        Ok(serde_json::json!({
                            "id": r.get::<_, String>(0)?,
                            "group_id": r.get::<_, Option<String>>(1)?,
                            "visibility": r.get::<_, String>(2)?,
                            "entity_type": r.get::<_, String>(3)?,
                            "entity_id": r.get::<_, String>(4)?,
                            "file_name": r.get::<_, String>(5)?,
                            "mime_type": r.get::<_, String>(6)?,
                            "file_size": r.get::<_, i64>(7)?,
                            "r2_object_key": r.get::<_, String>(8)?,
                            "sha256": r.get::<_, String>(9)?,
                            "category": r.get::<_, String>(10)?,
                            "uploaded_by": r.get::<_, String>(11)?,
                            "uploaded_by_name": r.get::<_, String>(12)?,
                            "created_at": r.get::<_, String>(13)?,
                            "deleted_at": r.get::<_, Option<String>>(14)?,
                        }))
                    },
                )
                .optional()?,

            "meeting" => conn
                .query_row(
                    "SELECT id, title, meeting_type, status, visibility, group_id, start_time,
                            end_time, timezone, location, online_url, agenda_items, notes,
                            minutes, action_items, type_meta, events_json, created_by,
                            created_at, updated_at, deleted_at
                     FROM meetings WHERE id = ?1",
                    params![entity_id],
                    |r| {
                        Ok(serde_json::json!({
                            "id": r.get::<_, String>(0)?,
                            "title": r.get::<_, String>(1)?,
                            "meeting_type": r.get::<_, String>(2)?,
                            "status": r.get::<_, String>(3)?,
                            "visibility": r.get::<_, String>(4)?,
                            "group_id": r.get::<_, Option<String>>(5)?,
                            "start_time": r.get::<_, String>(6)?,
                            "end_time": r.get::<_, Option<String>>(7)?,
                            "timezone": r.get::<_, String>(8)?,
                            "location": r.get::<_, String>(9)?,
                            "online_url": r.get::<_, String>(10)?,
                            "agenda_items": r.get::<_, String>(11)?,
                            "notes": r.get::<_, String>(12)?,
                            "minutes": r.get::<_, String>(13)?,
                            "action_items": r.get::<_, String>(14)?,
                            "type_meta": r.get::<_, String>(15)?,
                            "events_json": r.get::<_, String>(16)?,
                            "created_by": r.get::<_, String>(17)?,
                            "created_at": r.get::<_, String>(18)?,
                            "updated_at": r.get::<_, String>(19)?,
                            "deleted_at": r.get::<_, Option<String>>(20)?,
                        }))
                    },
                )
                .optional()?,

            "zotero_link" => conn
                .query_row(
                    "SELECT id, entity_type, entity_id, link_kind, library_type, library_id,
                            zotero_key, title, authors, year, publication_title, doi, note,
                            created_by, created_at
                     FROM zotero_links WHERE id = ?1",
                    params![entity_id],
                    |r| {
                        Ok(serde_json::json!({
                            "id": r.get::<_, String>(0)?,
                            "entity_type": r.get::<_, String>(1)?,
                            "entity_id": r.get::<_, String>(2)?,
                            "link_kind": r.get::<_, String>(3)?,
                            "library_type": r.get::<_, String>(4)?,
                            "library_id": r.get::<_, String>(5)?,
                            "zotero_key": r.get::<_, String>(6)?,
                            "title": r.get::<_, String>(7)?,
                            "authors": r.get::<_, String>(8)?,
                            "year": r.get::<_, String>(9)?,
                            "publication_title": r.get::<_, String>(10)?,
                            "doi": r.get::<_, String>(11)?,
                            "note": r.get::<_, String>(12)?,
                            "created_by": r.get::<_, String>(13)?,
                            "created_at": r.get::<_, String>(14)?,
                        }))
                    },
                )
                .optional()?,

            _ => None,
        };

        match val {
            Some(v) => serde_json::to_string(&v).map_err(DbError::from),
            None => Ok(fallback_json.to_string()),
        }
    }

    fn ensure_stub_user_conn(
        conn: &Connection,
        user_id: &str,
        name: &str,
        affiliation: &str,
        role: &str,
        now: &str,
    ) -> DbResult<()> {
        let uid = user_id.trim();
        if uid.is_empty() {
            return Ok(());
        }
        let email = format!("{uid}@folio.sync.local");
        conn.execute(
            "INSERT OR IGNORE INTO users (
                id, email, name, password_hash, role, is_system_admin, status,
                affiliation, created_at, updated_at
             ) VALUES (?1, ?2, ?3, '', ?4, 0, 'active', ?5, ?6, ?6)",
            params![
                uid,
                email,
                if name.trim().is_empty() { uid } else { name.trim() },
                role,
                affiliation.trim(),
                now
            ],
        )?;
        Ok(())
    }

    fn upsert_group_member_conn(
        conn: &Connection,
        m: &GroupMember,
        now: &str,
    ) -> DbResult<()> {
        Self::ensure_stub_user_conn(
            conn,
            &m.user_id,
            &m.user_name,
            &m.affiliation,
            if m.group_role == GroupRole::Student {
                "student"
            } else {
                "faculty"
            },
            now,
        )?;
        conn.execute(
            "INSERT INTO research_group_members (
                id, group_id, user_id, user_name, affiliation, group_role, status, color, joined_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(group_id, user_id) DO UPDATE SET
                user_name = excluded.user_name,
                affiliation = excluded.affiliation,
                group_role = excluded.group_role,
                status = excluded.status",
            params![
                m.id,
                m.group_id,
                m.user_id,
                m.user_name,
                m.affiliation,
                m.group_role.as_str(),
                m.status,
                m.color,
                m.joined_at,
            ],
        )?;
        Ok(())
    }

    fn purge_revoked_replica_conn(
        conn: &Connection,
        paths: Option<&FolioPaths>,
        entity_type: &str,
        entity_id: &str,
    ) -> DbResult<bool> {
        if entity_type == "attachment" {
            if let Some(p) = paths {
                if let Ok(Some(rec)) = conn
                    .query_row(
                        "SELECT id, group_id, visibility, entity_type, entity_id, file_name, mime_type,
                                file_size, storage_path, r2_object_key, sha256, category,
                                uploaded_by, uploaded_by_name, created_at, deleted_at
                         FROM attachments WHERE id = ?1",
                        params![entity_id],
                        |r| Self::map_attachment_row(r, Some(p)),
                    )
                    .optional()
                {
                    let cached = resolve_cached_attachment_path(p, &rec);
                    if cached.exists() {
                        let _ = fs::remove_file(cached);
                    }
                }
            }
        }

        let table = match entity_type {
            "project" => "projects",
            "writing" => "writings",
            "achievement" => "achievements",
            "meeting" => "meetings",
            "todo" => "todos",
            "idea" => "ideas",
            "research_log" => "research_logs",
            "topic_note" => "entity_topic_notes",
            "zotero_link" => "zotero_links",
            "attachment" => "attachments",
            _ => return Ok(false),
        };
        let sql = format!("DELETE FROM {table} WHERE id = ?1");
        let n = conn.execute(&sql, params![entity_id])?;
        conn.execute(
            "DELETE FROM entity_hlc_state WHERE entity_type = ?1 AND entity_id = ?2",
            params![entity_type, entity_id],
        )?;
        Ok(n > 0)
    }

    fn apply_remote_soft_delete_conn(
        conn: &Connection,
        entity_type: &str,
        entity_id: &str,
        deleted_at: &str,
    ) -> DbResult<()> {
        if entity_type == "topic_note" {
            conn.execute(
                "DELETE FROM entity_topic_notes WHERE id = ?1",
                params![entity_id],
            )?;
            return Ok(());
        }
        if entity_type == "zotero_link" {
            conn.execute(
                "DELETE FROM zotero_links WHERE id = ?1",
                params![entity_id],
            )?;
            return Ok(());
        }
        if entity_type == "attachment" {
            conn.execute(
                "UPDATE attachments SET deleted_at = ?1 WHERE id = ?2",
                params![deleted_at, entity_id],
            )?;
            return Ok(());
        }
        if let Some(table) = entity_table_with_group_id(entity_type) {
            let sql = format!("UPDATE {table} SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2");
            conn.execute(&sql, params![deleted_at, entity_id])?;
        }
        Ok(())
    }

    fn apply_remote_restore_conn(
        conn: &Connection,
        entity_type: &str,
        entity_id: &str,
        restored_at: &str,
    ) -> DbResult<()> {
        if let Some(table) = entity_table_with_group_id(entity_type) {
            let sql =
                format!("UPDATE {table} SET deleted_at = NULL, updated_at = ?1 WHERE id = ?2");
            conn.execute(&sql, params![restored_at, entity_id])?;
        }
        Ok(())
    }

    /// 将远端 `Upsert` 帧经过 HLC 字段级 LWW 合并后写入本地 SQLite，返回触发冲突审计的字段数
    fn apply_remote_upsert_conn(
        conn: &Connection,
        entry: &RemoteOpLogEntry,
        _my_actor_id: &str,
        now: &str,
    ) -> DbResult<usize> {
        let incoming_val: Value = serde_json::from_str(&entry.payload_json)?;

        let existing_state: Option<(String, String)> = conn
            .query_row(
                "SELECT field_hlcs_json, snapshot_json FROM entity_hlc_state
                 WHERE entity_type = ?1 AND entity_id = ?2",
                params![entry.entity_type, entry.entity_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let (local_field_hlcs, local_snap): (BTreeMap<String, String>, Option<Value>) =
            match existing_state {
                Some((fh, sn)) => (
                    serde_json::from_str(&fh).unwrap_or_default(),
                    serde_json::from_str(&sn).ok(),
                ),
                None => (BTreeMap::new(), None),
            };

        let outcome = merge_entity_fields_lww(
            local_snap.as_ref(),
            &local_field_hlcs,
            &incoming_val,
            &entry.hlc,
        );

        let conflict_count = outcome.conflicts.len();
        if conflict_count > 0 {
            let diff_json = serde_json::to_string(&outcome.conflicts)?;
            Self::insert_audit_log_conn(
                conn,
                &entry.actor_id,
                &entry.actor_name,
                Some(&entry.group_id),
                &entry.entity_type,
                &entry.entity_id,
                "lww_conflict_resolved",
                &format!(
                    "HLC 字段级 LWW 自动消解 {} ({}) 的 {} 处并发字段变更",
                    entry.entity_type, entry.entity_id, conflict_count
                ),
                &diff_json,
                now,
            )?;
        }

        Self::materialize_merged_entity_conn(
            conn,
            &entry.entity_type,
            &entry.entity_id,
            &entry.group_id,
            entry.visibility,
            &entry.actor_id,
            &outcome.merged_json,
            now,
        )?;

        conn.execute(
            "INSERT INTO entity_hlc_state (entity_type, entity_id, entity_hlc, field_hlcs_json, snapshot_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(entity_type, entity_id) DO UPDATE SET
                entity_hlc = excluded.entity_hlc,
                field_hlcs_json = excluded.field_hlcs_json,
                snapshot_json = excluded.snapshot_json,
                updated_at = excluded.updated_at",
            params![
                entry.entity_type,
                entry.entity_id,
                outcome.effective_entity_hlc,
                serde_json::to_string(&outcome.merged_field_hlcs)?,
                serde_json::to_string(&outcome.merged_json)?,
                now,
            ],
        )?;

        Ok(conflict_count)
    }

    #[allow(clippy::too_many_arguments)]
    fn materialize_merged_entity_conn(
        conn: &Connection,
        entity_type: &str,
        entity_id: &str,
        group_id: &str,
        vis: Visibility,
        actor_id: &str,
        doc: &Value,
        now: &str,
    ) -> DbResult<()> {
        match entity_type {
            "project" => {
                let created_by = str_or(doc, "created_by", actor_id);
                Self::ensure_stub_user_conn(conn, &created_by, &created_by, "", "faculty", now)?;
                conn.execute(
                    "INSERT INTO projects (
                        id, title, approval_number, category, level, discipline, status,
                        visibility, group_id, pi_user_id, pi_name, members_json, proposal_year,
                        start_date, official_end_date, is_extended, extended_end_date,
                        core_question, framework_summary, expected_output_form, exemption_rule_note,
                        closing_requirements, proposal_history, funding_overview, source_idea_id,
                        zotero_collection_key, evaluation_grade, short_code, research_line,
                        assessment_points, points_confirmed, related_codes, events_json,
                        created_by, created_at, updated_at, deleted_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                        ?8, ?9, ?10, ?11, ?12, ?13,
                        ?14, ?15, ?16, ?17,
                        ?18, ?19, ?20, ?21,
                        ?22, ?23, ?24, ?25,
                        ?26, ?27, ?28, ?29,
                        ?30, ?31, ?32, ?33,
                        ?34, ?35, ?36, ?37
                     )
                     ON CONFLICT(id) DO UPDATE SET
                        title = excluded.title,
                        approval_number = excluded.approval_number,
                        category = excluded.category,
                        level = excluded.level,
                        discipline = excluded.discipline,
                        status = excluded.status,
                        visibility = excluded.visibility,
                        group_id = excluded.group_id,
                        pi_user_id = excluded.pi_user_id,
                        pi_name = excluded.pi_name,
                        members_json = excluded.members_json,
                        proposal_year = excluded.proposal_year,
                        start_date = excluded.start_date,
                        official_end_date = excluded.official_end_date,
                        is_extended = excluded.is_extended,
                        extended_end_date = excluded.extended_end_date,
                        core_question = excluded.core_question,
                        framework_summary = excluded.framework_summary,
                        expected_output_form = excluded.expected_output_form,
                        exemption_rule_note = excluded.exemption_rule_note,
                        closing_requirements = excluded.closing_requirements,
                        proposal_history = excluded.proposal_history,
                        funding_overview = excluded.funding_overview,
                        zotero_collection_key = excluded.zotero_collection_key,
                        evaluation_grade = excluded.evaluation_grade,
                        short_code = excluded.short_code,
                        research_line = excluded.research_line,
                        assessment_points = excluded.assessment_points,
                        points_confirmed = excluded.points_confirmed,
                        related_codes = excluded.related_codes,
                        events_json = excluded.events_json,
                        updated_at = excluded.updated_at,
                        deleted_at = excluded.deleted_at",
                    params![
                        entity_id,
                        str_or(doc, "title", "未命名共享课题"),
                        str_or(doc, "approval_number", ""),
                        str_or(doc, "category", ""),
                        str_or(doc, "level", "省部级"),
                        str_or(doc, "discipline", ""),
                        str_or(doc, "status", "在研"),
                        vis.as_str(),
                        group_id,
                        opt_str(doc, "pi_user_id"),
                        str_or(doc, "pi_name", ""),
                        str_or(doc, "members_json", "[]"),
                        opt_i64(doc, "proposal_year").map(|v| v as i32),
                        opt_str(doc, "start_date"),
                        opt_str(doc, "official_end_date"),
                        i64_or(doc, "is_extended", 0),
                        opt_str(doc, "extended_end_date"),
                        str_or(doc, "core_question", ""),
                        str_or(doc, "framework_summary", ""),
                        str_or(doc, "expected_output_form", ""),
                        str_or(doc, "exemption_rule_note", ""),
                        str_or(doc, "closing_requirements", "{}"),
                        str_or(doc, "proposal_history", "[]"),
                        str_or(doc, "funding_overview", "{}"),
                        opt_str(doc, "source_idea_id"),
                        str_or(doc, "zotero_collection_key", ""),
                        str_or(doc, "evaluation_grade", ""),
                        str_or(doc, "short_code", ""),
                        str_or(doc, "research_line", ""),
                        f64_or(doc, "assessment_points", 0.0),
                        i64_or(doc, "points_confirmed", 0),
                        str_or(doc, "related_codes", ""),
                        str_or(doc, "events_json", "[]"),
                        created_by,
                        str_or(doc, "created_at", now),
                        str_or(doc, "updated_at", now),
                        opt_str(doc, "deleted_at"),
                    ],
                )?;

                if let Some(subtasks) = doc.get("subtasks").and_then(|v| v.as_array()) {
                    conn.execute(
                        "DELETE FROM project_subtasks WHERE project_id = ?1",
                        params![entity_id],
                    )?;
                    for st in subtasks {
                        if let Some(sid) = opt_str(st, "id") {
                            conn.execute(
                                "INSERT INTO project_subtasks (
                                    id, project_id, title, assignee_id, assignee_name, status,
                                    due_date, notes, sort_order, created_at
                                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                                params![
                                    sid,
                                    entity_id,
                                    str_or(st, "title", ""),
                                    opt_str(st, "assignee_id"),
                                    str_or(st, "assignee_name", ""),
                                    str_or(st, "status", "待启动"),
                                    opt_str(st, "due_date"),
                                    str_or(st, "notes", ""),
                                    i64_or(st, "sort_order", 0) as i32,
                                    str_or(st, "created_at", now),
                                ],
                            )?;
                        }
                    }
                }
            }

            "writing" => {
                let created_by = str_or(doc, "created_by", actor_id);
                Self::ensure_stub_user_conn(conn, &created_by, &created_by, "", "faculty", now)?;
                conn.execute(
                    "INSERT INTO writings (
                        id, title, subtitle, writing_type, status, visibility, group_id,
                        language, target_words, current_words, lead_author_id, lead_author_name,
                        co_authors, funding_links, source_idea_id, zotero_collection_key,
                        abstract_draft, outline_items, current_blocker, next_action,
                        internal_target_date, official_deadline, type_meta, promoted_achievement_id,
                        short_code, research_line, is_active_focus, external_doc_url,
                        estimated_weeks, assessment_points, points_confirmed, related_codes,
                        venue_tier_note, events_json, created_by, created_at, updated_at, deleted_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                        ?8, ?9, ?10, ?11, ?12,
                        ?13, ?14, ?15, ?16,
                        ?17, ?18, ?19, ?20,
                        ?21, ?22, ?23, ?24,
                        ?25, ?26, 0, ?27,
                        ?28, ?29, ?30, ?31,
                        ?32, ?33, ?34, ?35, ?36, ?37
                     )
                     ON CONFLICT(id) DO UPDATE SET
                        title = excluded.title,
                        subtitle = excluded.subtitle,
                        writing_type = excluded.writing_type,
                        status = excluded.status,
                        visibility = excluded.visibility,
                        group_id = excluded.group_id,
                        language = excluded.language,
                        target_words = excluded.target_words,
                        current_words = excluded.current_words,
                        lead_author_id = excluded.lead_author_id,
                        lead_author_name = excluded.lead_author_name,
                        co_authors = excluded.co_authors,
                        funding_links = excluded.funding_links,
                        zotero_collection_key = excluded.zotero_collection_key,
                        abstract_draft = excluded.abstract_draft,
                        outline_items = excluded.outline_items,
                        current_blocker = excluded.current_blocker,
                        next_action = excluded.next_action,
                        internal_target_date = excluded.internal_target_date,
                        official_deadline = excluded.official_deadline,
                        type_meta = excluded.type_meta,
                        promoted_achievement_id = excluded.promoted_achievement_id,
                        short_code = excluded.short_code,
                        research_line = excluded.research_line,
                        external_doc_url = excluded.external_doc_url,
                        estimated_weeks = excluded.estimated_weeks,
                        assessment_points = excluded.assessment_points,
                        points_confirmed = excluded.points_confirmed,
                        related_codes = excluded.related_codes,
                        venue_tier_note = excluded.venue_tier_note,
                        events_json = excluded.events_json,
                        updated_at = excluded.updated_at,
                        deleted_at = excluded.deleted_at",
                    params![
                        entity_id,
                        str_or(doc, "title", "未命名共享稿件"),
                        str_or(doc, "subtitle", ""),
                        str_or(doc, "writing_type", "journal_paper"),
                        str_or(doc, "status", "构思/提纲"),
                        vis.as_str(),
                        group_id,
                        str_or(doc, "language", "中文"),
                        i64_or(doc, "target_words", 15000) as i32,
                        i64_or(doc, "current_words", 0) as i32,
                        opt_str(doc, "lead_author_id"),
                        str_or(doc, "lead_author_name", ""),
                        str_or(doc, "co_authors", "[]"),
                        str_or(doc, "funding_links", "[]"),
                        opt_str(doc, "source_idea_id"),
                        str_or(doc, "zotero_collection_key", ""),
                        str_or(doc, "abstract_draft", ""),
                        str_or(doc, "outline_items", "[]"),
                        str_or(doc, "current_blocker", ""),
                        str_or(doc, "next_action", ""),
                        opt_str(doc, "internal_target_date"),
                        opt_str(doc, "official_deadline"),
                        str_or(doc, "type_meta", "{}"),
                        opt_str(doc, "promoted_achievement_id"),
                        str_or(doc, "short_code", ""),
                        str_or(doc, "research_line", ""),
                        str_or(doc, "external_doc_url", ""),
                        i64_or(doc, "estimated_weeks", 0) as i32,
                        f64_or(doc, "assessment_points", 0.0),
                        i64_or(doc, "points_confirmed", 0),
                        str_or(doc, "related_codes", ""),
                        str_or(doc, "venue_tier_note", ""),
                        str_or(doc, "events_json", "[]"),
                        created_by,
                        str_or(doc, "created_at", now),
                        str_or(doc, "updated_at", now),
                        opt_str(doc, "deleted_at"),
                    ],
                )?;

                if let Some(rounds) = doc.get("submission_rounds").and_then(|v| v.as_array()) {
                    for rd in rounds {
                        if let Some(rid) = opt_str(rd, "id") {
                            conn.execute(
                                "INSERT INTO writing_submission_rounds (
                                    id, writing_id, round_number, journal_id, journal_name,
                                    journal_tier_snapshot, target_column, submitted_at,
                                    submission_channel, manuscript_code, review_stage, result,
                                    revision_deadline, decision_date, reviewer_comments,
                                    response_letter, created_at, updated_at
                                 ) VALUES (
                                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                                    ?13, ?14, ?15, ?16, ?17, ?18
                                 )
                                 ON CONFLICT(id) DO UPDATE SET
                                    round_number = excluded.round_number,
                                    journal_name = excluded.journal_name,
                                    journal_tier_snapshot = excluded.journal_tier_snapshot,
                                    review_stage = excluded.review_stage,
                                    result = excluded.result,
                                    revision_deadline = excluded.revision_deadline,
                                    decision_date = excluded.decision_date,
                                    reviewer_comments = excluded.reviewer_comments,
                                    response_letter = excluded.response_letter,
                                    updated_at = excluded.updated_at",
                                params![
                                    rid,
                                    entity_id,
                                    i64_or(rd, "round_number", 1) as i32,
                                    opt_str(rd, "journal_id"),
                                    str_or(rd, "journal_name", ""),
                                    str_or(rd, "journal_tier_snapshot", ""),
                                    str_or(rd, "target_column", ""),
                                    opt_str(rd, "submitted_at"),
                                    str_or(rd, "submission_channel", ""),
                                    str_or(rd, "manuscript_code", ""),
                                    str_or(rd, "review_stage", "收稿确认"),
                                    str_or(rd, "result", "审稿中"),
                                    opt_str(rd, "revision_deadline"),
                                    opt_str(rd, "decision_date"),
                                    str_or(rd, "reviewer_comments", ""),
                                    str_or(rd, "response_letter", ""),
                                    str_or(rd, "created_at", now),
                                    str_or(rd, "updated_at", now),
                                ],
                            )?;
                        }
                    }
                }

                if let Some(chapters) = doc.get("book_chapters").and_then(|v| v.as_array()) {
                    for ch in chapters {
                        if let Some(cid) = opt_str(ch, "id") {
                            conn.execute(
                                "INSERT INTO writing_book_chapters (
                                    id, writing_id, chapter_number, title, author_name,
                                    planned_words, actual_words, status, updated_at
                                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                                 ON CONFLICT(id) DO UPDATE SET
                                    chapter_number = excluded.chapter_number,
                                    title = excluded.title,
                                    author_name = excluded.author_name,
                                    planned_words = excluded.planned_words,
                                    actual_words = excluded.actual_words,
                                    status = excluded.status,
                                    updated_at = excluded.updated_at",
                                params![
                                    cid,
                                    entity_id,
                                    i64_or(ch, "chapter_number", 1) as i32,
                                    str_or(ch, "title", ""),
                                    str_or(ch, "author_name", ""),
                                    i64_or(ch, "planned_words", 0) as i32,
                                    i64_or(ch, "actual_words", 0) as i32,
                                    str_or(ch, "status", "未开始"),
                                    str_or(ch, "updated_at", now),
                                ],
                            )?;
                        }
                    }
                }
            }

            "achievement" => {
                let created_by = str_or(doc, "created_by", actor_id);
                Self::ensure_stub_user_conn(conn, &created_by, &created_by, "", "faculty", now)?;
                conn.execute(
                    "INSERT INTO achievements (
                        id, title, achievement_type, visibility, group_id, authors_text,
                        first_affiliation, journal_id, venue_name, journal_tier_snapshot,
                        published_date, published_year, volume_issue_pages, doi, notes,
                        source_writing_id, short_code, research_line, assessment_points,
                        points_confirmed, related_codes, events_json, created_by, created_at,
                        updated_at, deleted_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6,
                        ?7, ?8, ?9, ?10,
                        ?11, ?12, ?13, ?14, ?15,
                        ?16, ?17, ?18, ?19,
                        ?20, ?21, ?22, ?23, ?24,
                        ?25, ?26
                     )
                     ON CONFLICT(id) DO UPDATE SET
                        title = excluded.title,
                        achievement_type = excluded.achievement_type,
                        visibility = excluded.visibility,
                        group_id = excluded.group_id,
                        authors_text = excluded.authors_text,
                        first_affiliation = excluded.first_affiliation,
                        journal_id = excluded.journal_id,
                        venue_name = excluded.venue_name,
                        journal_tier_snapshot = excluded.journal_tier_snapshot,
                        published_date = excluded.published_date,
                        published_year = excluded.published_year,
                        volume_issue_pages = excluded.volume_issue_pages,
                        doi = excluded.doi,
                        notes = excluded.notes,
                        short_code = excluded.short_code,
                        research_line = excluded.research_line,
                        assessment_points = excluded.assessment_points,
                        points_confirmed = excluded.points_confirmed,
                        related_codes = excluded.related_codes,
                        events_json = excluded.events_json,
                        updated_at = excluded.updated_at,
                        deleted_at = excluded.deleted_at",
                    params![
                        entity_id,
                        str_or(doc, "title", "未命名共享成果"),
                        str_or(doc, "achievement_type", "期刊论文"),
                        vis.as_str(),
                        group_id,
                        str_or(doc, "authors_text", ""),
                        str_or(doc, "first_affiliation", "示例高校"),
                        opt_str(doc, "journal_id"),
                        str_or(doc, "venue_name", ""),
                        str_or(doc, "journal_tier_snapshot", ""),
                        opt_str(doc, "published_date"),
                        opt_i64(doc, "published_year").map(|v| v as i32),
                        str_or(doc, "volume_issue_pages", ""),
                        str_or(doc, "doi", ""),
                        str_or(doc, "notes", ""),
                        opt_str(doc, "source_writing_id"),
                        str_or(doc, "short_code", ""),
                        str_or(doc, "research_line", ""),
                        f64_or(doc, "assessment_points", 0.0),
                        i64_or(doc, "points_confirmed", 0),
                        str_or(doc, "related_codes", ""),
                        str_or(doc, "events_json", "[]"),
                        created_by,
                        str_or(doc, "created_at", now),
                        str_or(doc, "updated_at", now),
                        opt_str(doc, "deleted_at"),
                    ],
                )?;

                if let Some(links) = doc.get("project_links").and_then(|v| v.as_array()) {
                    for lk in links {
                        if let Some(pid) = opt_str(lk, "project_id") {
                            let exists: bool = conn.query_row(
                                "SELECT EXISTS(SELECT 1 FROM projects WHERE id = ?1)",
                                params![pid],
                                |r| r.get(0),
                            )?;
                            if exists {
                                let pa_id =
                                    format!("pa-{}", &Uuid::new_v4().simple().to_string()[..12]);
                                conn.execute(
                                    "INSERT INTO project_achievements (id, project_id, achievement_id, funding_rank, note, created_at)
                                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                                     ON CONFLICT(project_id, achievement_id) DO UPDATE SET
                                        funding_rank = excluded.funding_rank",
                                    params![
                                        pa_id,
                                        pid,
                                        entity_id,
                                        i64_or(lk, "funding_rank", 1) as i32,
                                        str_or(lk, "note", ""),
                                        now
                                    ],
                                )?;
                            }
                        }
                    }
                }
            }

            "todo" => {
                let created_by = str_or(doc, "created_by", actor_id);
                let assignee_id = str_or(doc, "assignee_id", &created_by);
                Self::ensure_stub_user_conn(conn, &created_by, &created_by, "", "faculty", now)?;
                Self::ensure_stub_user_conn(conn, &assignee_id, &assignee_id, "", "faculty", now)?;
                conn.execute(
                    "INSERT INTO todos (
                        id, title, description, module, linked_entity_type, linked_entity_id,
                        linked_entity_title, assignee_id, priority, is_today_focus,
                        planned_date, due_date, deadline_type, status, completed_at,
                        visibility, group_id, created_by, created_at, updated_at, deleted_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6,
                        ?7, ?8, ?9, 0,
                        ?10, ?11, ?12, ?13, ?14,
                        ?15, ?16, ?17, ?18, ?19, ?20
                     )
                     ON CONFLICT(id) DO UPDATE SET
                        title = excluded.title,
                        description = excluded.description,
                        module = excluded.module,
                        linked_entity_type = excluded.linked_entity_type,
                        linked_entity_id = excluded.linked_entity_id,
                        linked_entity_title = excluded.linked_entity_title,
                        assignee_id = excluded.assignee_id,
                        priority = excluded.priority,
                        planned_date = excluded.planned_date,
                        due_date = excluded.due_date,
                        deadline_type = excluded.deadline_type,
                        status = excluded.status,
                        completed_at = excluded.completed_at,
                        visibility = excluded.visibility,
                        group_id = excluded.group_id,
                        updated_at = excluded.updated_at,
                        deleted_at = excluded.deleted_at",
                    params![
                        entity_id,
                        str_or(doc, "title", "共享待办"),
                        str_or(doc, "description", ""),
                        str_or(doc, "module", "general"),
                        opt_str(doc, "linked_entity_type"),
                        opt_str(doc, "linked_entity_id"),
                        opt_str(doc, "linked_entity_title"),
                        assignee_id,
                        str_or(doc, "priority", "medium"),
                        opt_str(doc, "planned_date"),
                        opt_str(doc, "due_date"),
                        str_or(doc, "deadline_type", "internal"),
                        str_or(doc, "status", "open"),
                        opt_str(doc, "completed_at"),
                        vis.as_str(),
                        group_id,
                        created_by,
                        str_or(doc, "created_at", now),
                        str_or(doc, "updated_at", now),
                        opt_str(doc, "deleted_at"),
                    ],
                )?;
            }

            "idea" => {
                let created_by = str_or(doc, "created_by", actor_id);
                Self::ensure_stub_user_conn(conn, &created_by, &created_by, "", "faculty", now)?;
                conn.execute(
                    "INSERT INTO ideas (
                        id, title, problem_statement, feasibility_note, intended_output,
                        source_note, maturity_stage, visibility, group_id,
                        converted_project_id, converted_writing_id, comments_json,
                        created_by, created_at, updated_at, deleted_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5,
                        ?6, ?7, ?8, ?9,
                        ?10, ?11, ?12,
                        ?13, ?14, ?15, ?16
                     )
                     ON CONFLICT(id) DO UPDATE SET
                        title = excluded.title,
                        problem_statement = excluded.problem_statement,
                        feasibility_note = excluded.feasibility_note,
                        intended_output = excluded.intended_output,
                        source_note = excluded.source_note,
                        maturity_stage = excluded.maturity_stage,
                        visibility = excluded.visibility,
                        group_id = excluded.group_id,
                        comments_json = excluded.comments_json,
                        updated_at = excluded.updated_at,
                        deleted_at = excluded.deleted_at",
                    params![
                        entity_id,
                        str_or(doc, "title", "共享灵感"),
                        str_or(doc, "problem_statement", ""),
                        str_or(doc, "feasibility_note", ""),
                        str_or(doc, "intended_output", "期刊论文"),
                        str_or(doc, "source_note", ""),
                        str_or(doc, "maturity_stage", "灵光一现"),
                        vis.as_str(),
                        group_id,
                        opt_str(doc, "converted_project_id"),
                        opt_str(doc, "converted_writing_id"),
                        str_or(doc, "comments_json", "[]"),
                        created_by,
                        str_or(doc, "created_at", now),
                        str_or(doc, "updated_at", now),
                        opt_str(doc, "deleted_at"),
                    ],
                )?;
            }

            "research_log" => {
                let created_by = str_or(doc, "created_by", actor_id);
                Self::ensure_stub_user_conn(conn, &created_by, &created_by, "", "faculty", now)?;
                conn.execute(
                    "INSERT INTO research_logs (
                        id, log_date, content, word_count_delta, linked_entity_type,
                        linked_entity_id, linked_entity_title, visibility, group_id,
                        created_by, created_at, updated_at, deleted_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                     ON CONFLICT(id) DO UPDATE SET
                        log_date = excluded.log_date,
                        content = excluded.content,
                        word_count_delta = excluded.word_count_delta,
                        visibility = excluded.visibility,
                        group_id = excluded.group_id,
                        updated_at = excluded.updated_at,
                        deleted_at = excluded.deleted_at",
                    params![
                        entity_id,
                        str_or(doc, "log_date", &now[..10]),
                        str_or(doc, "content", ""),
                        i64_or(doc, "word_count_delta", 0) as i32,
                        opt_str(doc, "linked_entity_type"),
                        opt_str(doc, "linked_entity_id"),
                        opt_str(doc, "linked_entity_title"),
                        vis.as_str(),
                        group_id,
                        created_by,
                        str_or(doc, "created_at", now),
                        str_or(doc, "updated_at", now),
                        opt_str(doc, "deleted_at"),
                    ],
                )?;
            }

            "topic_note" => {
                conn.execute(
                    "INSERT INTO entity_topic_notes (
                        id, entity_type, entity_id, topic, content, is_adopted,
                        promoted_idea_id, author_id, author_name, created_at, updated_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     ON CONFLICT(id) DO UPDATE SET
                        topic = excluded.topic,
                        content = excluded.content,
                        is_adopted = excluded.is_adopted,
                        updated_at = excluded.updated_at",
                    params![
                        entity_id,
                        str_or(doc, "entity_type", "writing"),
                        str_or(doc, "entity_id", ""),
                        str_or(doc, "topic", "通用延伸思考"),
                        str_or(doc, "content", ""),
                        i64_or(doc, "is_adopted", 0),
                        opt_str(doc, "promoted_idea_id"),
                        str_or(doc, "author_id", actor_id),
                        str_or(doc, "author_name", ""),
                        str_or(doc, "created_at", now),
                        str_or(doc, "updated_at", now),
                    ],
                )?;
            }

            "journal" => {
                if let Some(intel) = doc.get("lab_intelligence") {
                    let intel_str = if let Some(s) = intel.as_str() {
                        s.to_string()
                    } else {
                        serde_json::to_string(intel)?
                    };
                    conn.execute(
                        "UPDATE journals SET lab_intelligence = ?1, updated_at = ?2 WHERE id = ?3",
                        params![intel_str, now, entity_id],
                    )?;
                }
            }

            "attachment" => {
                conn.execute(
                    "INSERT INTO attachments (
                        id, group_id, visibility, entity_type, entity_id, file_name,
                        mime_type, file_size, storage_path, r2_object_key, sha256,
                        category, uploaded_by, uploaded_by_name, created_at, deleted_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '', ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                     ON CONFLICT(id) DO UPDATE SET
                        group_id = excluded.group_id,
                        visibility = excluded.visibility,
                        file_name = excluded.file_name,
                        mime_type = excluded.mime_type,
                        file_size = excluded.file_size,
                        r2_object_key = excluded.r2_object_key,
                        sha256 = excluded.sha256,
                        category = excluded.category,
                        deleted_at = excluded.deleted_at",
                    params![
                        entity_id,
                        group_id,
                        vis.as_str(),
                        str_or(doc, "entity_type", "project"),
                        str_or(doc, "entity_id", ""),
                        str_or(doc, "file_name", "attachment.bin"),
                        str_or(doc, "mime_type", "application/octet-stream"),
                        i64_or(doc, "file_size", 0),
                        str_or(doc, "r2_object_key", ""),
                        str_or(doc, "sha256", ""),
                        str_or(doc, "category", "general"),
                        str_or(doc, "uploaded_by", actor_id),
                        str_or(doc, "uploaded_by_name", ""),
                        str_or(doc, "created_at", now),
                        opt_str(doc, "deleted_at"),
                    ],
                )?;
            }

            "meeting" => {
                let created_by = str_or(doc, "created_by", actor_id);
                Self::ensure_stub_user_conn(conn, &created_by, &created_by, "", "faculty", now)?;
                conn.execute(
                    "INSERT INTO meetings (
                        id, title, meeting_type, status, visibility, group_id, start_time,
                        end_time, timezone, location, online_url, agenda_items, notes,
                        minutes, action_items, type_meta, events_json, created_by,
                        created_at, updated_at, deleted_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                        ?8, ?9, ?10, ?11, ?12, ?13,
                        ?14, ?15, ?16, ?17, ?18,
                        ?19, ?20, ?21
                     )
                     ON CONFLICT(id) DO UPDATE SET
                        title = excluded.title,
                        meeting_type = excluded.meeting_type,
                        status = excluded.status,
                        visibility = excluded.visibility,
                        group_id = excluded.group_id,
                        start_time = excluded.start_time,
                        end_time = excluded.end_time,
                        location = excluded.location,
                        online_url = excluded.online_url,
                        agenda_items = excluded.agenda_items,
                        notes = excluded.notes,
                        minutes = excluded.minutes,
                        action_items = excluded.action_items,
                        type_meta = excluded.type_meta,
                        events_json = excluded.events_json,
                        updated_at = excluded.updated_at,
                        deleted_at = excluded.deleted_at",
                    params![
                        entity_id,
                        str_or(doc, "title", "共享会议"),
                        str_or(doc, "meeting_type", "lab_meeting"),
                        str_or(doc, "status", "已安排"),
                        vis.as_str(),
                        group_id,
                        str_or(doc, "start_time", &now[..16]),
                        opt_str(doc, "end_time"),
                        str_or(doc, "timezone", "Asia/Shanghai"),
                        str_or(doc, "location", ""),
                        str_or(doc, "online_url", ""),
                        str_or(doc, "agenda_items", "[]"),
                        str_or(doc, "notes", ""),
                        str_or(doc, "minutes", ""),
                        str_or(doc, "action_items", "[]"),
                        str_or(doc, "type_meta", "{}"),
                        str_or(doc, "events_json", "[]"),
                        created_by,
                        str_or(doc, "created_at", now),
                        str_or(doc, "updated_at", now),
                        opt_str(doc, "deleted_at"),
                    ],
                )?;
            }

            "zotero_link" => {
                let created_by = str_or(doc, "created_by", actor_id);
                Self::ensure_stub_user_conn(conn, &created_by, &created_by, "", "faculty", now)?;
                conn.execute(
                    "INSERT INTO zotero_links (
                        id, entity_type, entity_id, link_kind, library_type, library_id,
                        zotero_key, title, authors, year, publication_title, doi, note,
                        created_by, created_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                     ON CONFLICT(id) DO UPDATE SET
                        title = excluded.title,
                        authors = excluded.authors,
                        year = excluded.year,
                        publication_title = excluded.publication_title,
                        doi = excluded.doi,
                        note = excluded.note",
                    params![
                        entity_id,
                        str_or(doc, "entity_type", "project"),
                        str_or(doc, "entity_id", ""),
                        str_or(doc, "link_kind", "item"),
                        str_or(doc, "library_type", "group"),
                        str_or(doc, "library_id", ""),
                        str_or(doc, "zotero_key", ""),
                        str_or(doc, "title", ""),
                        str_or(doc, "authors", ""),
                        str_or(doc, "year", ""),
                        str_or(doc, "publication_title", ""),
                        str_or(doc, "doi", ""),
                        str_or(doc, "note", ""),
                        created_by,
                        str_or(doc, "created_at", now),
                    ],
                )?;
            }

            _ => {}
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_audit_log_conn(
        conn: &Connection,
        actor_id: &str,
        actor_name: &str,
        group_id: Option<&str>,
        entity_type: &str,
        entity_id: &str,
        action: &str,
        summary: &str,
        diff_json: &str,
        now: &str,
    ) -> DbResult<()> {
        let id = format!("aud-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        conn.execute(
            "INSERT INTO audit_logs (
                id, actor_id, actor_name, channel, group_id, entity_type, entity_id,
                action, summary, diff_json, created_at
             ) VALUES (?1, ?2, ?3, 'cloud_sync', ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                id,
                actor_id,
                if actor_name.trim().is_empty() {
                    actor_id
                } else {
                    actor_name
                },
                group_id,
                entity_type,
                entity_id,
                action,
                summary,
                diff_json,
                now
            ],
        )?;
        Ok(())
    }
}

fn entity_table_with_group_id(entity_type: &str) -> Option<&'static str> {
    match entity_type {
        "project" => Some("projects"),
        "writing" => Some("writings"),
        "achievement" => Some("achievements"),
        "meeting" => Some("meetings"),
        "course" => Some("courses"),
        "student" => Some("students"),
        "todo" => Some("todos"),
        "idea" => Some("ideas"),
        "research_log" => Some("research_logs"),
        "attachment" => Some("attachments"),
        _ => None,
    }
}

fn load_subtasks_json_conn(conn: &Connection, project_id: &str) -> DbResult<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, assignee_id, assignee_name, status, due_date, notes, sort_order, created_at
         FROM project_subtasks WHERE project_id = ?1 ORDER BY sort_order ASC",
    )?;
    let rows = stmt.query_map(params![project_id], |r| {
        Ok(serde_json::json!({
            "id": r.get::<_, String>(0)?,
            "title": r.get::<_, String>(1)?,
            "assignee_id": r.get::<_, Option<String>>(2)?,
            "assignee_name": r.get::<_, String>(3)?,
            "status": r.get::<_, String>(4)?,
            "due_date": r.get::<_, Option<String>>(5)?,
            "notes": r.get::<_, String>(6)?,
            "sort_order": r.get::<_, i32>(7)?,
            "created_at": r.get::<_, String>(8)?,
        }))
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn load_rounds_json_conn(conn: &Connection, writing_id: &str) -> DbResult<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT id, round_number, journal_id, journal_name, journal_tier_snapshot, target_column,
                submitted_at, submission_channel, manuscript_code, review_stage, result,
                revision_deadline, decision_date, reviewer_comments, response_letter, created_at, updated_at
         FROM writing_submission_rounds WHERE writing_id = ?1 ORDER BY round_number ASC",
    )?;
    let rows = stmt.query_map(params![writing_id], |r| {
        Ok(serde_json::json!({
            "id": r.get::<_, String>(0)?,
            "round_number": r.get::<_, i32>(1)?,
            "journal_id": r.get::<_, Option<String>>(2)?,
            "journal_name": r.get::<_, String>(3)?,
            "journal_tier_snapshot": r.get::<_, String>(4)?,
            "target_column": r.get::<_, String>(5)?,
            "submitted_at": r.get::<_, Option<String>>(6)?,
            "submission_channel": r.get::<_, String>(7)?,
            "manuscript_code": r.get::<_, String>(8)?,
            "review_stage": r.get::<_, String>(9)?,
            "result": r.get::<_, String>(10)?,
            "revision_deadline": r.get::<_, Option<String>>(11)?,
            "decision_date": r.get::<_, Option<String>>(12)?,
            "reviewer_comments": r.get::<_, String>(13)?,
            "response_letter": r.get::<_, String>(14)?,
            "created_at": r.get::<_, String>(15)?,
            "updated_at": r.get::<_, String>(16)?,
        }))
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn load_chapters_json_conn(conn: &Connection, writing_id: &str) -> DbResult<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT id, chapter_number, title, author_name, planned_words, actual_words, status, updated_at
         FROM writing_book_chapters WHERE writing_id = ?1 ORDER BY chapter_number ASC",
    )?;
    let rows = stmt.query_map(params![writing_id], |r| {
        Ok(serde_json::json!({
            "id": r.get::<_, String>(0)?,
            "chapter_number": r.get::<_, i32>(1)?,
            "title": r.get::<_, String>(2)?,
            "author_name": r.get::<_, String>(3)?,
            "planned_words": r.get::<_, i32>(4)?,
            "actual_words": r.get::<_, i32>(5)?,
            "status": r.get::<_, String>(6)?,
            "updated_at": r.get::<_, String>(7)?,
        }))
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn load_project_ach_links_conn(conn: &Connection, achievement_id: &str) -> DbResult<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT project_id, funding_rank, note FROM project_achievements WHERE achievement_id = ?1",
    )?;
    let rows = stmt.query_map(params![achievement_id], |r| {
        Ok(serde_json::json!({
            "project_id": r.get::<_, String>(0)?,
            "funding_rank": r.get::<_, i32>(1)?,
            "note": r.get::<_, String>(2)?,
        }))
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn sanitize_attachment_filename(raw: &str) -> String {
    raw.trim()
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect::<String>()
}

fn guess_mime_from_filename(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".pdf") {
        "application/pdf"
    } else if lower.ends_with(".docx") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    } else if lower.ends_with(".doc") {
        "application/msword"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".md") || lower.ends_with(".txt") {
        "text/plain; charset=utf-8"
    } else if lower.ends_with(".json") {
        "application/json"
    } else {
        "application/octet-stream"
    }
}

fn resolve_cached_attachment_path(paths: &FolioPaths, rec: &AttachmentRecord) -> PathBuf {
    if !rec.storage_path.trim().is_empty() {
        let p = PathBuf::from(&rec.storage_path);
        if p.exists() {
            return p;
        }
    }
    if rec.sha256.len() >= 16 {
        let clean_name = sanitize_attachment_filename(&rec.file_name);
        return paths
            .attachments_dir
            .join(format!("{}_{}", &rec.sha256[..16], clean_name));
    }
    paths.attachments_dir.join(sanitize_attachment_filename(&rec.file_name))
}

fn str_or(doc: &Value, key: &str, default: &str) -> String {
    doc.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or(default)
        .to_string()
}

fn opt_str(doc: &Value, key: &str) -> Option<String> {
    doc.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn i64_or(doc: &Value, key: &str, default: i64) -> i64 {
    doc.get(key)
        .and_then(|v| v.as_i64().or_else(|| v.as_bool().map(|b| if b { 1 } else { 0 })))
        .unwrap_or(default)
}

fn opt_i64(doc: &Value, key: &str) -> Option<i64> {
    doc.get(key).and_then(|v| v.as_i64())
}

fn f64_or(doc: &Value, key: &str, default: f64) -> f64 {
    doc.get(key).and_then(|v| v.as_f64()).unwrap_or(default)
}
