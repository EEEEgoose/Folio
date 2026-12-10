use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{CoreError, CoreResult};
use crate::hlc::Hlc;

/// 共享附件最大单文件体积：25 MB（严格对应 PLAN.md §3.2）
pub const MAX_ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;

/// 纯 Rust 计算字节流 SHA-256 十六进制摘要（同时兼容 Native 与 Cloudflare Worker wasm32）
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// 校验字符串是否为合法的 64 位小写/大写 SHA-256 十六进制摘要
pub fn is_valid_sha256_hex(raw: &str) -> bool {
    let s = raw.trim();
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 生成 Cloudflare R2 课题组共享附件对象键：`groups/{group_id}/{sha256}`（PLAN.md §3.2）
pub fn r2_attachment_object_key(group_id: &str, sha256: &str) -> String {
    format!(
        "groups/{}/{}",
        group_id.trim(),
        sha256.trim().to_ascii_lowercase()
    )
}

/// 比较两条 HLC 编码字符串；优先解析为结构化 `Hlc`，回退为字典序比较
pub fn compare_hlc_strings(a: &str, b: &str) -> Ordering {
    match (a.parse::<Hlc>(), b.parse::<Hlc>()) {
        (Ok(ha), Ok(hb)) => ha.cmp(&hb),
        _ => a.cmp(b),
    }
}

/// 四级可见性与公私边界（严格对应 PLAN.md §3.2 & §3.3）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// 纯本机绝对私有：永不进入 sync_outbox，不上云
    #[default]
    Private,
    /// 受限指定协作者可见
    Restricted,
    /// 课题组全员共享（写入 Cloudflare D1）
    LabShared,
    /// 仅课题组教师/导师可见（D1 服务端对学生角色过滤）
    FacultyOnly,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Restricted => "restricted",
            Self::LabShared => "lab_shared",
            Self::FacultyOnly => "faculty_only",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Private => "仅自己私密（纯本机）",
            Self::Restricted => "指定协作者",
            Self::LabShared => "课题组共享",
            Self::FacultyOnly => "仅组内教师可见",
        }
    }

    pub fn short_badge_zh(self) -> &'static str {
        match self {
            Self::Private => "本机私密",
            Self::Restricted => "受限协作",
            Self::LabShared => "课题组共享",
            Self::FacultyOnly => "教师可见",
        }
    }

    /// 是否属于需要通过 sync_outbox 同步至 Cloudflare D1 的范围
    pub fn is_cloud_synced(self) -> bool {
        matches!(self, Self::Restricted | Self::LabShared | Self::FacultyOnly)
    }
}

impl fmt::Display for Visibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Visibility {
    type Err = CoreError;

    fn from_str(s: &str) -> CoreResult<Self> {
        match s.trim() {
            "private" => Ok(Self::Private),
            "restricted" => Ok(Self::Restricted),
            "lab_shared" => Ok(Self::LabShared),
            "faculty_only" => Ok(Self::FacultyOnly),
            other => Err(CoreError::Parse(format!("未知可见性枚举: {other}"))),
        }
    }
}

/// 课题组成员角色（决定 `faculty_only` 服务端过滤与邀请管理权限）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GroupRole {
    /// 课题组创建者 / 导师管理员
    Owner,
    /// 组内教师 / 合作导师
    #[default]
    Faculty,
    /// 硕博研究生 / 科研助理
    Student,
}

impl GroupRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Faculty => "faculty",
            Self::Student => "student",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Owner => "课题组负责人 / 导师",
            Self::Faculty => "组内教师",
            Self::Student => "硕博研究生",
        }
    }

    pub fn short_badge_zh(self) -> &'static str {
        match self {
            Self::Owner => "负责人",
            Self::Faculty => "教师",
            Self::Student => "研究生",
        }
    }

    /// 是否具备访问与写入 `faculty_only` 记录的权限
    pub fn can_access_faculty_only(self) -> bool {
        matches!(self, Self::Owner | Self::Faculty)
    }

    /// 是否具备签发课题组邀请码的权限
    pub fn can_manage_invitations(self) -> bool {
        matches!(self, Self::Owner | Self::Faculty)
    }

    /// 服务端 Pull 时的可见性下发判定：`private` 永不下发；学生角色严禁接收 `faculty_only`
    pub fn can_view_visibility(self, vis: Visibility) -> bool {
        match vis {
            Visibility::Private => false,
            Visibility::FacultyOnly => self.can_access_faculty_only(),
            Visibility::LabShared | Visibility::Restricted => true,
        }
    }

    /// 服务端 Push 时的可见性写入判定（注意：允许推送 `TombstoneRevoke` 以清理旧共享副本）
    pub fn can_push_mutation(self, vis: Visibility, op: SyncOp) -> bool {
        if op == SyncOp::TombstoneRevoke {
            return match vis {
                Visibility::FacultyOnly => self.can_access_faculty_only(),
                _ => true,
            };
        }
        self.can_view_visibility(vis)
    }
}

impl fmt::Display for GroupRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for GroupRole {
    type Err = CoreError;

    fn from_str(s: &str) -> CoreResult<Self> {
        match s.trim() {
            "owner" => Ok(Self::Owner),
            "faculty" => Ok(Self::Faculty),
            "student" => Ok(Self::Student),
            other => Err(CoreError::Parse(format!("未知课题组角色: {other}"))),
        }
    }
}

/// 离线同步队列（sync_outbox / sync_oplog）操作类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncOp {
    Upsert,
    SoftDelete,
    Restore,
    /// 共享记录改回个人私密时向云端发送撤回墓碑（PLAN.md §3.3）
    TombstoneRevoke,
}

impl SyncOp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Upsert => "upsert",
            Self::SoftDelete => "soft_delete",
            Self::Restore => "restore",
            Self::TombstoneRevoke => "tombstone_revoke",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Upsert => "新增/更新",
            Self::SoftDelete => "软删除",
            Self::Restore => "恢复",
            Self::TombstoneRevoke => "转私密撤回墓碑",
        }
    }
}

impl FromStr for SyncOp {
    type Err = CoreError;

    fn from_str(s: &str) -> CoreResult<Self> {
        match s.trim() {
            "upsert" => Ok(Self::Upsert),
            "soft_delete" => Ok(Self::SoftDelete),
            "restore" => Ok(Self::Restore),
            "tombstone_revoke" => Ok(Self::TombstoneRevoke),
            other => Err(CoreError::Parse(format!("未知同步操作类型: {other}"))),
        }
    }
}

/// 单条同步变更帧（本地 sync_outbox 与云端 Cloudflare Worker sync_oplog 同构）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncMutation {
    pub seq: i64,
    pub group_id: Option<String>,
    pub visibility: Visibility,
    pub entity_type: String,
    pub entity_id: String,
    pub op: SyncOp,
    pub payload_json: String,
    pub hlc: String,
    pub actor_id: String,
    pub created_at: String,
}

/// 根据修改前后可见性与软删除状态决定是否需要写入本地 `sync_outbox`：
/// - `private -> private`：`None`（零外发）
/// - `private -> lab_shared/faculty_only`：`Some(Upsert)`
/// - `lab_shared -> private`：`Some(TombstoneRevoke)`（通知队友端清理副本）
/// - `lab_shared -> lab_shared`：按软删除/恢复/更新输出对应操作
pub fn decide_sync_action(
    prev_visibility: Option<Visibility>,
    next_visibility: Visibility,
    was_deleted: bool,
    is_deleted: bool,
) -> Option<SyncOp> {
    let was_synced = prev_visibility.map(|v| v.is_cloud_synced()).unwrap_or(false);
    let now_synced = next_visibility.is_cloud_synced();

    match (was_synced, now_synced) {
        (false, false) => None,
        (true, false) => Some(SyncOp::TombstoneRevoke),
        (false, true) => {
            if is_deleted {
                None
            } else {
                Some(SyncOp::Upsert)
            }
        }
        (true, true) => match (was_deleted, is_deleted) {
            (false, true) => Some(SyncOp::SoftDelete),
            (true, false) => Some(SyncOp::Restore),
            _ => Some(SyncOp::Upsert),
        },
    }
}

// ============================================================================
// 课题组元数据、邀请码、共享附件与 Cloudflare Worker REST 通信协议帧
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudGroupInfo {
    pub id: String,
    pub name: String,
    pub code: String,
    pub description: String,
    pub owner_id: String,
    pub zotero_group_lib_id: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchGroup {
    pub id: String,
    pub name: String,
    pub code: String,
    pub description: String,
    pub owner_id: String,
    pub zotero_group_lib_id: String,
    pub my_role: GroupRole,
    pub member_count: usize,
    pub last_seq: i64,
    pub last_synced_at: Option<String>,
    pub worker_url: String,
    pub has_device_token: bool,
    pub auto_sync_enabled: bool,
    pub last_error: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMember {
    pub id: String,
    pub group_id: String,
    pub user_id: String,
    pub user_name: String,
    pub affiliation: String,
    pub group_role: GroupRole,
    pub status: String,
    pub color: String,
    pub joined_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupInvitation {
    pub code: String,
    pub group_id: String,
    pub target_role: GroupRole,
    pub max_uses: i32,
    pub used_count: i32,
    pub expires_at: Option<String>,
    pub created_by: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentRecord {
    pub id: String,
    pub group_id: Option<String>,
    pub visibility: Visibility,
    pub entity_type: String,
    pub entity_id: String,
    pub file_name: String,
    pub mime_type: String,
    pub file_size: i64,
    pub storage_path: String,
    pub r2_object_key: String,
    pub sha256: String,
    pub category: String,
    pub uploaded_by: String,
    pub uploaded_by_name: String,
    pub is_cached_locally: bool,
    pub created_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateGroupRequest {
    pub name: String,
    pub code: String,
    pub description: String,
    pub zotero_group_lib_id: String,
    pub owner_user_id: String,
    pub owner_name: String,
    pub owner_affiliation: String,
    pub device_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateGroupResponse {
    pub group: CloudGroupInfo,
    pub member: GroupMember,
    pub device_token: String,
    pub invitations: Vec<GroupInvitation>,
    pub latest_seq: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinGroupRequest {
    pub invite_code: String,
    pub user_id: String,
    pub user_name: String,
    pub affiliation: String,
    pub device_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinGroupResponse {
    pub group: CloudGroupInfo,
    pub member: GroupMember,
    pub device_token: String,
    pub latest_seq: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateInvitationRequest {
    pub target_role: GroupRole,
    pub max_uses: i32,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateInvitationResponse {
    pub invitation: GroupInvitation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupOverviewResponse {
    pub group: CloudGroupInfo,
    pub my_role: GroupRole,
    pub members: Vec<GroupMember>,
    pub invitations: Vec<GroupInvitation>,
    pub latest_seq: i64,
}

/// 客户端从本地 `sync_outbox` 发送至 `POST /v1/sync/push` 的单条变更帧
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboundMutation {
    pub local_seq: i64,
    pub group_id: String,
    pub visibility: Visibility,
    pub entity_type: String,
    pub entity_id: String,
    pub op: SyncOp,
    pub payload_json: String,
    pub hlc: String,
    pub actor_id: String,
    pub actor_name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPushRequest {
    pub group_id: String,
    pub mutations: Vec<OutboundMutation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPushAckItem {
    pub local_seq: i64,
    pub remote_seq: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPushResponse {
    pub group_id: String,
    pub acked: Vec<SyncPushAckItem>,
    pub latest_seq: i64,
}

/// 服务端 `GET /v1/sync/pull` 下发的增量 OpLog 条目
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteOpLogEntry {
    pub seq: i64,
    pub group_id: String,
    pub visibility: Visibility,
    pub entity_type: String,
    pub entity_id: String,
    pub op: SyncOp,
    pub payload_json: String,
    pub hlc: String,
    pub actor_id: String,
    pub actor_name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPullResponse {
    pub group_id: String,
    pub since_seq: i64,
    pub latest_seq: i64,
    pub has_more: bool,
    pub entries: Vec<RemoteOpLogEntry>,
    pub members: Vec<GroupMember>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentUploadResponse {
    pub group_id: String,
    pub sha256: String,
    pub r2_object_key: String,
    pub size_bytes: usize,
}

// ============================================================================
// 客户端顶栏同步状态指示灯模型
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SyncBadgeKind {
    /// 未绑定云协同课题组：纯本机单机模式
    #[default]
    Standalone,
    /// 已连接课题组且 outbox 清空
    Synced,
    /// 本地有待推送的共享变更帧
    Pending,
    /// 正在执行 Push/Pull 或 R2 传输
    Syncing,
    /// 断网或远端暂不可达，已积压于本地队列等待重连退避重试
    OfflineRetry,
}

impl SyncBadgeKind {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Standalone => "本机离线就绪",
            Self::Synced => "课题组已同步",
            Self::Pending => "待推送变更",
            Self::Syncing => "正在同步...",
            Self::OfflineRetry => "离线积压待重连",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SyncStatusSummary {
    pub badge: SyncBadgeKind,
    pub group_count: usize,
    pub pending_outbox_count: usize,
    pub last_synced_at: Option<String>,
    pub last_error: Option<String>,
}

// ============================================================================
// 字段级最后写入胜出（Field-level LWW + HLC + 审计留痕，PLAN.md §4.2）
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldConflictRecord {
    pub field: String,
    /// `"remote"` 表示远端较大 HLC 覆盖本地旧值；`"local"` 表示本地较大 HLC 保留本地新值
    pub winner: String,
    pub loser_value: serde_json::Value,
    pub winner_value: serde_json::Value,
    pub local_hlc: String,
    pub incoming_hlc: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LwwMergeOutcome {
    pub merged_json: serde_json::Value,
    pub merged_field_hlcs: BTreeMap<String, String>,
    pub effective_entity_hlc: String,
    pub conflicts: Vec<FieldConflictRecord>,
}

/// 状态型实体字段级 LWW 合并算法：
/// - 若多成员离线修改同一实体的**不同字段**（或本地字段未变化），两侧改动自动无损合并；
/// - 若多成员离线修改同一字段且值不同，以较大 `Hlc` 胜出，并将被覆盖的旧值记入 `conflicts` 供 `audit_logs` 留痕。
pub fn merge_entity_fields_lww(
    local_json: Option<&serde_json::Value>,
    local_field_hlcs: &BTreeMap<String, String>,
    incoming_json: &serde_json::Value,
    incoming_hlc: &str,
) -> LwwMergeOutcome {
    let Some(incoming_obj) = incoming_json.as_object() else {
        return LwwMergeOutcome {
            merged_json: incoming_json.clone(),
            merged_field_hlcs: local_field_hlcs.clone(),
            effective_entity_hlc: incoming_hlc.to_string(),
            conflicts: Vec::new(),
        };
    };

    let Some(local_obj) = local_json.and_then(|v| v.as_object()) else {
        let mut field_hlcs = BTreeMap::new();
        for key in incoming_obj.keys() {
            field_hlcs.insert(key.clone(), incoming_hlc.to_string());
        }
        return LwwMergeOutcome {
            merged_json: incoming_json.clone(),
            merged_field_hlcs: field_hlcs,
            effective_entity_hlc: incoming_hlc.to_string(),
            conflicts: Vec::new(),
        };
    };

    let mut merged = local_obj.clone();
    let mut field_hlcs = local_field_hlcs.clone();
    let mut conflicts = Vec::new();
    let mut max_hlc = incoming_hlc.to_string();

    for h in local_field_hlcs.values() {
        if compare_hlc_strings(h, &max_hlc) == Ordering::Greater {
            max_hlc = h.clone();
        }
    }

    for (field, inc_val) in incoming_obj {
        if field == "id" {
            merged.insert(field.clone(), inc_val.clone());
            field_hlcs
                .entry(field.clone())
                .or_insert_with(|| incoming_hlc.to_string());
            continue;
        }

        match merged.get(field) {
            None => {
                merged.insert(field.clone(), inc_val.clone());
                field_hlcs.insert(field.clone(), incoming_hlc.to_string());
            }
            Some(loc_val) if loc_val == inc_val => {
                let take_inc = match field_hlcs.get(field) {
                    Some(loc_h) => compare_hlc_strings(incoming_hlc, loc_h) != Ordering::Less,
                    None => true,
                };
                if take_inc {
                    field_hlcs.insert(field.clone(), incoming_hlc.to_string());
                }
            }
            Some(loc_val) => {
                let loc_hlc = field_hlcs
                    .get(field)
                    .cloned()
                    .unwrap_or_else(|| "000000000000000-0000-init".to_string());
                if compare_hlc_strings(incoming_hlc, &loc_hlc) != Ordering::Less {
                    // 远端 HLC >= 本地字段 HLC：远端胜出，若本地曾有有效 HLC 则记录覆盖审计
                    if local_field_hlcs.contains_key(field) && field != "updated_at" {
                        conflicts.push(FieldConflictRecord {
                            field: field.clone(),
                            winner: "remote".to_string(),
                            loser_value: loc_val.clone(),
                            winner_value: inc_val.clone(),
                            local_hlc: loc_hlc,
                            incoming_hlc: incoming_hlc.to_string(),
                        });
                    }
                    merged.insert(field.clone(), inc_val.clone());
                    field_hlcs.insert(field.clone(), incoming_hlc.to_string());
                } else {
                    // 本地字段 HLC 严格大于远端 HLC：保留本地新值，记录冲突留痕
                    if field != "updated_at" {
                        conflicts.push(FieldConflictRecord {
                            field: field.clone(),
                            winner: "local".to_string(),
                            loser_value: inc_val.clone(),
                            winner_value: loc_val.clone(),
                            local_hlc: loc_hlc,
                            incoming_hlc: incoming_hlc.to_string(),
                        });
                    }
                }
            }
        }
    }

    LwwMergeOutcome {
        merged_json: serde_json::Value::Object(merged),
        merged_field_hlcs: field_hlcs,
        effective_entity_hlc: max_hlc,
        conflicts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_records_never_enter_sync_outbox() {
        assert_eq!(
            decide_sync_action(None, Visibility::Private, false, false),
            None
        );
        assert_eq!(
            decide_sync_action(Some(Visibility::Private), Visibility::Private, false, true),
            None
        );
    }

    #[test]
    fn visibility_downgrade_emits_tombstone_revoke() {
        assert_eq!(
            decide_sync_action(
                Some(Visibility::LabShared),
                Visibility::Private,
                false,
                false
            ),
            Some(SyncOp::TombstoneRevoke)
        );
    }

    #[test]
    fn shared_lifecycle_emits_upsert_soft_delete_and_restore() {
        assert_eq!(
            decide_sync_action(None, Visibility::LabShared, false, false),
            Some(SyncOp::Upsert)
        );
        assert_eq!(
            decide_sync_action(
                Some(Visibility::LabShared),
                Visibility::LabShared,
                false,
                true
            ),
            Some(SyncOp::SoftDelete)
        );
        assert_eq!(
            decide_sync_action(
                Some(Visibility::LabShared),
                Visibility::LabShared,
                true,
                false
            ),
            Some(SyncOp::Restore)
        );
    }

    #[test]
    fn role_permissions_filter_faculty_only_strictly() {
        assert!(GroupRole::Owner.can_view_visibility(Visibility::FacultyOnly));
        assert!(GroupRole::Faculty.can_view_visibility(Visibility::FacultyOnly));
        assert!(!GroupRole::Student.can_view_visibility(Visibility::FacultyOnly));
        assert!(GroupRole::Student.can_view_visibility(Visibility::LabShared));
        assert!(!GroupRole::Owner.can_view_visibility(Visibility::Private));
        assert!(!GroupRole::Student.can_push_mutation(Visibility::FacultyOnly, SyncOp::Upsert));
    }

    #[test]
    fn sha256_and_r2_key_follow_spec() {
        let digest = sha256_hex(b"folio-research-attachment");
        assert!(is_valid_sha256_hex(&digest));
        let key = r2_attachment_object_key("grp-01", &digest);
        assert_eq!(key, format!("groups/grp-01/{digest}"));
    }

    #[test]
    fn field_level_lww_merges_disjoint_fields_and_audits_collisions() {
        let base_hlc = "001733800000000-0000-mentor";
        let student_hlc = "001733800005000-0000-student";
        let mentor_newer_hlc = "001733800009000-0000-mentor";

        // 导师本地已将 status 推进到 t=9000，但 current_words 仍停留在 t=0
        let local_doc = serde_json::json!({
            "id": "wrt-1",
            "title": "近代江南市镇研究",
            "status": "退修修改中",
            "current_words": 8000
        });
        let mut local_hlcs = BTreeMap::new();
        local_hlcs.insert("id".to_string(), base_hlc.to_string());
        local_hlcs.insert("title".to_string(), base_hlc.to_string());
        local_hlcs.insert("status".to_string(), mentor_newer_hlc.to_string());
        local_hlcs.insert("current_words".to_string(), base_hlc.to_string());

        // 学生离线在 t=5000 修改了 current_words=12500（比 t=0 新），同时离线把 status 设为 "初稿撰写"（比导师 t=9000 旧）
        let incoming_student = serde_json::json!({
            "id": "wrt-1",
            "title": "近代江南市镇研究",
            "status": "初稿撰写",
            "current_words": 12500
        });

        let outcome = merge_entity_fields_lww(
            Some(&local_doc),
            &local_hlcs,
            &incoming_student,
            student_hlc,
        );

        // 不同字段自动合并：学生的 current_words=12500 生效，导师更新的 status="退修修改中" 保留！
        assert_eq!(outcome.merged_json["current_words"], 12500);
        assert_eq!(outcome.merged_json["status"], "退修修改中");
        assert_eq!(outcome.conflicts.len(), 2);
        assert!(outcome
            .conflicts
            .iter()
            .any(|c| c.field == "current_words" && c.winner == "remote"));
        assert!(outcome
            .conflicts
            .iter()
            .any(|c| c.field == "status" && c.winner == "local"));
    }
}
