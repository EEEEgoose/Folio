use folio_core::{
    compare_hlc_strings, is_valid_sha256_hex, r2_attachment_object_key, sha256_hex,
    AttachmentUploadResponse, CloudGroupInfo, CreateGroupRequest, CreateGroupResponse,
    CreateInvitationRequest, CreateInvitationResponse, GroupInvitation, GroupMember,
    GroupOverviewResponse, GroupRole, JoinGroupRequest, JoinGroupResponse, RemoteOpLogEntry,
    SyncOp, SyncPullResponse, SyncPushAckItem, SyncPushRequest, SyncPushResponse, Visibility,
    MAX_ATTACHMENT_BYTES,
};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use worker::wasm_bindgen::JsValue;
use worker::*;

use crate::{extract_bearer_token, mint_device_token, mint_invite_code, CLOUD_SYNC_SCHEMA_SQL};

#[derive(Debug, Deserialize)]
struct AuthMemberRow {
    group_id: String,
    user_id: String,
    user_name: String,
    group_role: String,
}

#[derive(Debug, Deserialize)]
struct D1GroupRow {
    id: String,
    name: String,
    code: String,
    description: String,
    owner_id: String,
    zotero_group_lib_id: String,
    created_at: String,
    updated_at: String,
}

impl From<D1GroupRow> for CloudGroupInfo {
    fn from(r: D1GroupRow) -> Self {
        Self {
            id: r.id,
            name: r.name,
            code: r.code,
            description: r.description,
            owner_id: r.owner_id,
            zotero_group_lib_id: r.zotero_group_lib_id,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

#[derive(Debug, Deserialize)]
struct D1MemberRow {
    id: String,
    group_id: String,
    user_id: String,
    user_name: String,
    affiliation: String,
    group_role: String,
    status: String,
    color: String,
    joined_at: String,
}

impl From<D1MemberRow> for GroupMember {
    fn from(r: D1MemberRow) -> Self {
        Self {
            id: r.id,
            group_id: r.group_id,
            user_id: r.user_id,
            user_name: r.user_name,
            affiliation: r.affiliation,
            group_role: r.group_role.parse().unwrap_or(GroupRole::Student),
            status: r.status,
            color: r.color,
            joined_at: r.joined_at,
        }
    }
}

#[derive(Debug, Deserialize)]
struct D1InvitationRow {
    code: String,
    group_id: String,
    target_role: String,
    max_uses: i32,
    used_count: i32,
    expires_at: Option<String>,
    created_by: String,
    created_at: String,
}

impl From<D1InvitationRow> for GroupInvitation {
    fn from(r: D1InvitationRow) -> Self {
        Self {
            code: r.code,
            group_id: r.group_id,
            target_role: r.target_role.parse().unwrap_or(GroupRole::Student),
            max_uses: r.max_uses,
            used_count: r.used_count,
            expires_at: r.expires_at,
            created_by: r.created_by,
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, Deserialize)]
struct D1OpLogRow {
    seq: i64,
    group_id: String,
    visibility: String,
    entity_type: String,
    entity_id: String,
    op: String,
    payload_json: String,
    hlc: String,
    actor_id: String,
    actor_name: String,
    created_at: String,
}

impl From<D1OpLogRow> for RemoteOpLogEntry {
    fn from(r: D1OpLogRow) -> Self {
        Self {
            seq: r.seq,
            group_id: r.group_id,
            visibility: r.visibility.parse().unwrap_or(Visibility::LabShared),
            entity_type: r.entity_type,
            entity_id: r.entity_id,
            op: r.op.parse().unwrap_or(SyncOp::Upsert),
            payload_json: r.payload_json,
            hlc: r.hlc,
            actor_id: r.actor_id,
            actor_name: r.actor_name,
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, Deserialize)]
struct MaxSeqRow {
    max_seq: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct ExistingHlcRow {
    hlc: String,
}

#[derive(Debug, Deserialize)]
struct CloudAttachmentVisRow {
    visibility: String,
}

fn now_iso() -> String {
    js_sys::Date::new_0()
        .to_iso_string()
        .as_string()
        .unwrap_or_else(|| "2026-12-10T00:00:00.000Z".to_string())
}

fn random_entropy(tag: &str) -> String {
    let t = Date::now().as_millis();
    let r1 = js_sys::Math::random().to_bits();
    let r2 = js_sys::Math::random().to_bits();
    format!("{tag}-{t}-{r1:016x}-{r2:016x}")
}

fn with_cors(mut resp: Response) -> Result<Response> {
    let headers = resp.headers_mut();
    headers.set("Access-Control-Allow-Origin", "*")?;
    headers.set(
        "Access-Control-Allow-Methods",
        "GET, POST, PUT, DELETE, OPTIONS",
    )?;
    headers.set(
        "Access-Control-Allow-Headers",
        "Authorization, Content-Type",
    )?;
    Ok(resp)
}

fn json_ok<T: Serialize>(body: &T) -> Result<Response> {
    with_cors(Response::from_json(body)?)
}

fn json_err(message: &str, status: u16) -> Result<Response> {
    let payload = serde_json::json!({
        "error": message,
        "status": status,
    });
    with_cors(Response::from_json(&payload)?.with_status(status))
}

async fn ensure_d1_schema(d1: &D1Database) -> Result<()> {
    for raw_stmt in CLOUD_SYNC_SCHEMA_SQL.split(';') {
        let trimmed = raw_stmt
            .lines()
            .filter(|l| !l.trim_start().starts_with("--"))
            .collect::<Vec<_>>()
            .join("\n");
        let clean = trimmed.trim();
        if !clean.is_empty() {
            d1.prepare(clean).run().await?;
        }
    }
    Ok(())
}

async fn authenticate_member(
    req: &Request,
    d1: &D1Database,
    expected_group_id: &str,
) -> std::result::Result<(AuthMemberRow, GroupRole), (String, u16)> {
    let auth_hdr = req.headers().get("Authorization").ok().flatten();
    let Some(plain_tok) = extract_bearer_token(auth_hdr.as_deref()) else {
        return Err(("缺少有效的 Bearer 设备访问令牌".to_string(), 401));
    };
    let tok_hash = sha256_hex(plain_tok.as_bytes());
    let stmt = d1
        .prepare(
            "SELECT t.group_id, t.user_id, m.user_name, m.group_role
             FROM cloud_device_tokens t
             JOIN cloud_group_members m
               ON m.group_id = t.group_id AND m.user_id = t.user_id
             WHERE t.token_hash = ?1 AND m.status = 'active'",
        )
        .bind(&[JsValue::from_str(&tok_hash)])
        .map_err(|e| (e.to_string(), 500))?;

    let row = stmt
        .first::<AuthMemberRow>(None)
        .await
        .map_err(|e| (e.to_string(), 500))?;

    let Some(member) = row else {
        return Err(("设备访问令牌无效或成员权限已被撤销".to_string(), 401));
    };
    if !expected_group_id.is_empty() && member.group_id != expected_group_id {
        return Err(("当前令牌无权访问目标课题组".to_string(), 403));
    }
    let role = member.group_role.parse().unwrap_or(GroupRole::Student);
    Ok((member, role))
}

async fn query_latest_seq(d1: &D1Database, group_id: &str) -> Result<i64> {
    let row = d1
        .prepare("SELECT MAX(seq) AS max_seq FROM sync_oplog WHERE group_id = ?1")
        .bind(&[JsValue::from_str(group_id)])?
        .first::<MaxSeqRow>(None)
        .await?;
    Ok(row.and_then(|r| r.max_seq).unwrap_or(0))
}

async fn query_group_members(d1: &D1Database, group_id: &str) -> Result<Vec<GroupMember>> {
    let res = d1
        .prepare(
            "SELECT id, group_id, user_id, user_name, affiliation, group_role, status, color, joined_at
             FROM cloud_group_members
             WHERE group_id = ?1 AND status = 'active'
             ORDER BY joined_at ASC",
        )
        .bind(&[JsValue::from_str(group_id)])?
        .all()
        .await?;
    let rows = res.results::<D1MemberRow>()?;
    Ok(rows.into_iter().map(GroupMember::from).collect())
}

#[event(fetch)]
pub async fn main(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    if req.method() == Method::Options {
        return with_cors(Response::empty()?.with_status(204));
    }

    Router::new()
        .get_async("/v1/health", |_, ctx| async move {
            let d1 = ctx.env.d1("DB")?;
            ensure_d1_schema(&d1).await?;
            json_ok(&serde_json::json!({
                "status": "ok",
                "service": "folio-worker",
                "runtime": "cloudflare-workers-rs",
                "version": env!("CARGO_PKG_VERSION"),
            }))
        })
        // 1. 创建云端课题组（初始化负责人 + 签发 Device Bearer Token + 教师/学生双邀请码）
        .post_async("/v1/groups", |mut req, ctx| async move {
            let d1 = ctx.env.d1("DB")?;
            ensure_d1_schema(&d1).await?;

            let body: CreateGroupRequest = match req.json().await {
                Ok(b) => b,
                Err(e) => return json_err(&format!("无效的请求 JSON: {e}"), 400),
            };
            if body.name.trim().is_empty() {
                return json_err("课题组名称不能为空", 400);
            }
            if body.owner_user_id.trim().is_empty() {
                return json_err("owner_user_id 不能为空", 400);
            }

            let now = now_iso();
            let group_hash = sha256_hex(random_entropy("grp").as_bytes());
            let group_id = format!("grp-{}", &group_hash[..12]);
            let member_id = format!("mbr-{}", &group_hash[12..24]);

            let group = CloudGroupInfo {
                id: group_id.clone(),
                name: body.name.trim().to_string(),
                code: body.code.trim().to_string(),
                description: body.description.trim().to_string(),
                owner_id: body.owner_user_id.trim().to_string(),
                zotero_group_lib_id: body.zotero_group_lib_id.trim().to_string(),
                created_at: now.clone(),
                updated_at: now.clone(),
            };

            let member = GroupMember {
                id: member_id,
                group_id: group_id.clone(),
                user_id: group.owner_id.clone(),
                user_name: if body.owner_name.trim().is_empty() {
                    "课题组负责人".to_string()
                } else {
                    body.owner_name.trim().to_string()
                },
                affiliation: body.owner_affiliation.trim().to_string(),
                group_role: GroupRole::Owner,
                status: "active".to_string(),
                color: "burgundy".to_string(),
                joined_at: now.clone(),
            };

            let (plain_token, token_hash) = mint_device_token(&random_entropy("tok-owner"));
            let stu_inv = GroupInvitation {
                code: mint_invite_code(&random_entropy("inv-stu"), GroupRole::Student),
                group_id: group_id.clone(),
                target_role: GroupRole::Student,
                max_uses: 50,
                used_count: 0,
                expires_at: None,
                created_by: group.owner_id.clone(),
                created_at: now.clone(),
            };
            let fac_inv = GroupInvitation {
                code: mint_invite_code(&random_entropy("inv-fac"), GroupRole::Faculty),
                group_id: group_id.clone(),
                target_role: GroupRole::Faculty,
                max_uses: 10,
                used_count: 0,
                expires_at: None,
                created_by: group.owner_id.clone(),
                created_at: now.clone(),
            };

            d1.prepare(
                "INSERT INTO cloud_groups (id, name, code, description, owner_id, zotero_group_lib_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .bind(&[
                JsValue::from_str(&group.id),
                JsValue::from_str(&group.name),
                JsValue::from_str(&group.code),
                JsValue::from_str(&group.description),
                JsValue::from_str(&group.owner_id),
                JsValue::from_str(&group.zotero_group_lib_id),
                JsValue::from_str(&group.created_at),
                JsValue::from_str(&group.updated_at),
            ])?
            .run()
            .await?;

            d1.prepare(
                "INSERT INTO cloud_group_members (id, group_id, user_id, user_name, affiliation, group_role, status, color, joined_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )
            .bind(&[
                JsValue::from_str(&member.id),
                JsValue::from_str(&member.group_id),
                JsValue::from_str(&member.user_id),
                JsValue::from_str(&member.user_name),
                JsValue::from_str(&member.affiliation),
                JsValue::from_str(member.group_role.as_str()),
                JsValue::from_str(&member.status),
                JsValue::from_str(&member.color),
                JsValue::from_str(&member.joined_at),
            ])?
            .run()
            .await?;

            d1.prepare(
                "INSERT INTO cloud_device_tokens (token_hash, group_id, user_id, device_name, created_at, last_used_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            )
            .bind(&[
                JsValue::from_str(&token_hash),
                JsValue::from_str(&group.id),
                JsValue::from_str(&member.user_id),
                JsValue::from_str(body.device_name.trim()),
                JsValue::from_str(&now),
            ])?
            .run()
            .await?;

            for inv in [&stu_inv, &fac_inv] {
                d1.prepare(
                    "INSERT INTO cloud_invitations (code, group_id, target_role, max_uses, used_count, expires_at, created_by, created_at)
                     VALUES (?1, ?2, ?3, ?4, 0, NULL, ?5, ?6)",
                )
                .bind(&[
                    JsValue::from_str(&inv.code),
                    JsValue::from_str(&inv.group_id),
                    JsValue::from_str(inv.target_role.as_str()),
                    JsValue::from_f64(inv.max_uses as f64),
                    JsValue::from_str(&inv.created_by),
                    JsValue::from_str(&inv.created_at),
                ])?
                .run()
                .await?;
            }

            json_ok(&CreateGroupResponse {
                group,
                member,
                device_token: plain_token,
                invitations: vec![stu_inv, fac_inv],
                latest_seq: 0,
            })
        })
        // 2. 输入邀请码加入课题组
        .post_async("/v1/groups/join", |mut req, ctx| async move {
            let d1 = ctx.env.d1("DB")?;
            ensure_d1_schema(&d1).await?;

            let body: JoinGroupRequest = match req.json().await {
                Ok(b) => b,
                Err(e) => return json_err(&format!("无效的请求 JSON: {e}"), 400),
            };
            let code = body.invite_code.trim().to_uppercase();
            if code.is_empty() {
                return json_err("邀请码不能为空", 400);
            }
            if body.user_id.trim().is_empty() {
                return json_err("user_id 不能为空", 400);
            }

            let inv_opt = d1
                .prepare("SELECT * FROM cloud_invitations WHERE code = ?1")
                .bind(&[JsValue::from_str(&code)])?
                .first::<D1InvitationRow>(None)
                .await?;

            let Some(inv_row) = inv_opt else {
                return json_err("邀请码不存在或已失效", 404);
            };
            if inv_row.used_count >= inv_row.max_uses {
                return json_err("该邀请码已达最大可用次数上限", 410);
            }
            let now = now_iso();
            if let Some(exp) = &inv_row.expires_at {
                if !exp.is_empty() && exp.as_str() < now.as_str() {
                    return json_err("该邀请码已过期", 410);
                }
            }

            let grp_opt = d1
                .prepare("SELECT * FROM cloud_groups WHERE id = ?1")
                .bind(&[JsValue::from_str(&inv_row.group_id)])?
                .first::<D1GroupRow>(None)
                .await?;
            let Some(grp_row) = grp_opt else {
                return json_err("关联课题组不存在", 404);
            };

            let role: GroupRole = inv_row.target_role.parse().unwrap_or(GroupRole::Student);
            let mbr_seed = sha256_hex(random_entropy("mbr-join").as_bytes());
            let member = GroupMember {
                id: format!("mbr-{}", &mbr_seed[..12]),
                group_id: grp_row.id.clone(),
                user_id: body.user_id.trim().to_string(),
                user_name: if body.user_name.trim().is_empty() {
                    "课题组成员".to_string()
                } else {
                    body.user_name.trim().to_string()
                },
                affiliation: body.affiliation.trim().to_string(),
                group_role: role,
                status: "active".to_string(),
                color: if role == GroupRole::Student {
                    "sage".to_string()
                } else {
                    "slate".to_string()
                },
                joined_at: now.clone(),
            };

            d1.prepare(
                "INSERT INTO cloud_group_members (id, group_id, user_id, user_name, affiliation, group_role, status, color, joined_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(group_id, user_id) DO UPDATE SET
                    user_name = excluded.user_name,
                    affiliation = excluded.affiliation,
                    status = 'active'",
            )
            .bind(&[
                JsValue::from_str(&member.id),
                JsValue::from_str(&member.group_id),
                JsValue::from_str(&member.user_id),
                JsValue::from_str(&member.user_name),
                JsValue::from_str(&member.affiliation),
                JsValue::from_str(member.group_role.as_str()),
                JsValue::from_str(&member.status),
                JsValue::from_str(&member.color),
                JsValue::from_str(&member.joined_at),
            ])?
            .run()
            .await?;

            d1.prepare("UPDATE cloud_invitations SET used_count = used_count + 1 WHERE code = ?1")
                .bind(&[JsValue::from_str(&code)])?
                .run()
                .await?;

            let (plain_token, token_hash) = mint_device_token(&random_entropy("tok-join"));
            d1.prepare(
                "INSERT INTO cloud_device_tokens (token_hash, group_id, user_id, device_name, created_at, last_used_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            )
            .bind(&[
                JsValue::from_str(&token_hash),
                JsValue::from_str(&grp_row.id),
                JsValue::from_str(&member.user_id),
                JsValue::from_str(body.device_name.trim()),
                JsValue::from_str(&now),
            ])?
            .run()
            .await?;

            // 新成员加入时从 0 开始完整拉取现有共享基准
            json_ok(&JoinGroupResponse {
                group: CloudGroupInfo::from(grp_row),
                member,
                device_token: plain_token,
                latest_seq: 0,
            })
        })
        // 3. 查询课题组详情、成员名册与邀请码
        .get_async("/v1/groups/:group_id", |req, ctx| async move {
            let group_id = ctx.param("group_id").map(|s| s.as_str()).unwrap_or("");
            let d1 = ctx.env.d1("DB")?;
            let (_, role) = match authenticate_member(&req, &d1, group_id).await {
                Ok(v) => v,
                Err((msg, code)) => return json_err(&msg, code),
            };

            let grp_opt = d1
                .prepare("SELECT * FROM cloud_groups WHERE id = ?1")
                .bind(&[JsValue::from_str(group_id)])?
                .first::<D1GroupRow>(None)
                .await?;
            let Some(grp_row) = grp_opt else {
                return json_err("课题组不存在", 404);
            };

            let members = query_group_members(&d1, group_id).await?;
            let invitations = if role.can_manage_invitations() {
                let res = d1
                    .prepare("SELECT * FROM cloud_invitations WHERE group_id = ?1 ORDER BY created_at DESC")
                    .bind(&[JsValue::from_str(group_id)])?
                    .all()
                    .await?;
                res.results::<D1InvitationRow>()?
                    .into_iter()
                    .map(GroupInvitation::from)
                    .collect()
            } else {
                Vec::new()
            };
            let latest_seq = query_latest_seq(&d1, group_id).await?;

            json_ok(&GroupOverviewResponse {
                group: CloudGroupInfo::from(grp_row),
                my_role: role,
                members,
                invitations,
                latest_seq,
            })
        })
        // 4. 导师/教师签发新邀请码
        .post_async("/v1/groups/:group_id/invitations", |mut req, ctx| async move {
            let group_id = ctx.param("group_id").map(|s| s.as_str()).unwrap_or("").to_string();
            let d1 = ctx.env.d1("DB")?;
            let (auth_mbr, role) = match authenticate_member(&req, &d1, &group_id).await {
                Ok(v) => v,
                Err((msg, code)) => return json_err(&msg, code),
            };
            if !role.can_manage_invitations() {
                return json_err("仅课题组负责人或教师可签发邀请码", 403);
            }

            let body: CreateInvitationRequest = match req.json().await {
                Ok(b) => b,
                Err(e) => return json_err(&format!("无效的请求 JSON: {e}"), 400),
            };
            let now = now_iso();
            let inv = GroupInvitation {
                code: mint_invite_code(&random_entropy("inv-new"), body.target_role),
                group_id: group_id.clone(),
                target_role: body.target_role,
                max_uses: body.max_uses.max(1),
                used_count: 0,
                expires_at: body.expires_at.clone(),
                created_by: auth_mbr.user_id,
                created_at: now,
            };

            let exp_js = match &inv.expires_at {
                Some(s) if !s.is_empty() => JsValue::from_str(s),
                _ => JsValue::NULL,
            };
            d1.prepare(
                "INSERT INTO cloud_invitations (code, group_id, target_role, max_uses, used_count, expires_at, created_by, created_at)
                 VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7)",
            )
            .bind(&[
                JsValue::from_str(&inv.code),
                JsValue::from_str(&inv.group_id),
                JsValue::from_str(inv.target_role.as_str()),
                JsValue::from_f64(inv.max_uses as f64),
                exp_js,
                JsValue::from_str(&inv.created_by),
                JsValue::from_str(&inv.created_at),
            ])?
            .run()
            .await?;

            json_ok(&CreateInvitationResponse { invitation: inv })
        })
        // 5. 批量增量推送 (POST /v1/sync/push)
        .post_async("/v1/sync/push", |mut req, ctx| async move {
            let d1 = ctx.env.d1("DB")?;
            let body: SyncPushRequest = match req.json().await {
                Ok(b) => b,
                Err(e) => return json_err(&format!("无效的 Push JSON: {e}"), 400),
            };
            let (auth_mbr, role) = match authenticate_member(&req, &d1, &body.group_id).await {
                Ok(v) => v,
                Err((msg, code)) => return json_err(&msg, code),
            };

            // 预校验：严禁 private 数据上云；严禁学生推送 faculty_only 记录
            for m in &body.mutations {
                if m.op != SyncOp::TombstoneRevoke && m.visibility == Visibility::Private {
                    return json_err("协议违规：private 私密记录严禁上传至云端", 400);
                }
                if !role.can_push_mutation(m.visibility, m.op) {
                    return json_err("权限不足：学生角色无权写入 faculty_only 记录", 403);
                }
            }

            let now = now_iso();
            let mut acked = Vec::with_capacity(body.mutations.len());

            for m in &body.mutations {
                // 更新云端实体最新快照（仅当新 HLC >= 既有 HLC 或执行 TombstoneRevoke 时覆盖）
                let existing = d1
                    .prepare(
                        "SELECT hlc FROM cloud_entities
                         WHERE group_id = ?1 AND entity_type = ?2 AND entity_id = ?3",
                    )
                    .bind(&[
                        JsValue::from_str(&body.group_id),
                        JsValue::from_str(&m.entity_type),
                        JsValue::from_str(&m.entity_id),
                    ])?
                    .first::<ExistingHlcRow>(None)
                    .await?;

                let should_update_snapshot = match existing {
                    Some(ex) => {
                        m.op == SyncOp::TombstoneRevoke
                            || compare_hlc_strings(&m.hlc, &ex.hlc) != Ordering::Less
                    }
                    None => true,
                };

                if should_update_snapshot {
                    if m.op == SyncOp::TombstoneRevoke {
                        d1.prepare(
                            "DELETE FROM cloud_entities
                             WHERE group_id = ?1 AND entity_type = ?2 AND entity_id = ?3",
                        )
                        .bind(&[
                            JsValue::from_str(&body.group_id),
                            JsValue::from_str(&m.entity_type),
                            JsValue::from_str(&m.entity_id),
                        ])?
                        .run()
                        .await?;
                    } else {
                        d1.prepare(
                            "INSERT INTO cloud_entities (
                                group_id, entity_type, entity_id, visibility, op, payload_json, hlc, actor_id, updated_at
                             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                             ON CONFLICT(group_id, entity_type, entity_id) DO UPDATE SET
                                visibility = excluded.visibility,
                                op = excluded.op,
                                payload_json = excluded.payload_json,
                                hlc = excluded.hlc,
                                actor_id = excluded.actor_id,
                                updated_at = excluded.updated_at",
                        )
                        .bind(&[
                            JsValue::from_str(&body.group_id),
                            JsValue::from_str(&m.entity_type),
                            JsValue::from_str(&m.entity_id),
                            JsValue::from_str(m.visibility.as_str()),
                            JsValue::from_str(m.op.as_str()),
                            JsValue::from_str(&m.payload_json),
                            JsValue::from_str(&m.hlc),
                            JsValue::from_str(&auth_mbr.user_id),
                            JsValue::from_str(&now),
                        ])?
                        .run()
                        .await?;
                    }
                }

                let effective_vis = if m.op == SyncOp::TombstoneRevoke {
                    Visibility::LabShared
                } else {
                    m.visibility
                };
                let actor_name = if m.actor_name.trim().is_empty() {
                    &auth_mbr.user_name
                } else {
                    m.actor_name.trim()
                };

                d1.prepare(
                    "INSERT INTO sync_oplog (
                        group_id, visibility, entity_type, entity_id, op, payload_json,
                        hlc, actor_id, actor_name, created_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )
                .bind(&[
                    JsValue::from_str(&body.group_id),
                    JsValue::from_str(effective_vis.as_str()),
                    JsValue::from_str(&m.entity_type),
                    JsValue::from_str(&m.entity_id),
                    JsValue::from_str(m.op.as_str()),
                    JsValue::from_str(&m.payload_json),
                    JsValue::from_str(&m.hlc),
                    JsValue::from_str(&auth_mbr.user_id),
                    JsValue::from_str(actor_name),
                    JsValue::from_str(&m.created_at),
                ])?
                .run()
                .await?;

                let assigned_seq = query_latest_seq(&d1, &body.group_id).await?;
                acked.push(SyncPushAckItem {
                    local_seq: m.local_seq,
                    remote_seq: assigned_seq,
                });
            }

            let latest_seq = query_latest_seq(&d1, &body.group_id).await?;
            json_ok(&SyncPushResponse {
                group_id: body.group_id,
                acked,
                latest_seq,
            })
        })
        // 6. 游标增量拉取 (GET /v1/sync/pull?group_id=...&since=...&limit=...)
        .get_async("/v1/sync/pull", |req, ctx| async move {
            let url = req.url()?;
            let mut group_id = String::new();
            let mut since_seq = 0i64;
            let mut limit = 200usize;
            for (k, v) in url.query_pairs() {
                match k.as_ref() {
                    "group_id" => group_id = v.to_string(),
                    "since" => since_seq = v.parse().unwrap_or(0),
                    "limit" => limit = v.parse::<usize>().unwrap_or(200).clamp(1, 500),
                    _ => {}
                }
            }
            if group_id.is_empty() {
                return json_err("缺少 group_id 查询参数", 400);
            }

            let d1 = ctx.env.d1("DB")?;
            let (_, role) = match authenticate_member(&req, &d1, &group_id).await {
                Ok(v) => v,
                Err((msg, code)) => return json_err(&msg, code),
            };

            // 服务端角色强过滤：学生端绝对不返回 `faculty_only` 记录（PLAN.md §3.2）
            let sql = if role.can_access_faculty_only() {
                "SELECT seq, group_id, visibility, entity_type, entity_id, op, payload_json,
                        hlc, actor_id, actor_name, created_at
                 FROM sync_oplog
                 WHERE group_id = ?1 AND seq > ?2
                 ORDER BY seq ASC
                 LIMIT ?3"
            } else {
                "SELECT seq, group_id, visibility, entity_type, entity_id, op, payload_json,
                        hlc, actor_id, actor_name, created_at
                 FROM sync_oplog
                 WHERE group_id = ?1 AND seq > ?2 AND visibility != 'faculty_only'
                 ORDER BY seq ASC
                 LIMIT ?3"
            };

            let fetch_limit = (limit + 1) as f64;
            let res = d1
                .prepare(sql)
                .bind(&[
                    JsValue::from_str(&group_id),
                    JsValue::from_f64(since_seq as f64),
                    JsValue::from_f64(fetch_limit),
                ])?
                .all()
                .await?;

            let mut rows = res.results::<D1OpLogRow>()?;
            let has_more = rows.len() > limit;
            if has_more {
                rows.truncate(limit);
            }
            let entries: Vec<RemoteOpLogEntry> =
                rows.into_iter().map(RemoteOpLogEntry::from).collect();
            let latest_seq = if has_more {
                entries.last().map(|e| e.seq).unwrap_or(since_seq)
            } else {
                query_latest_seq(&d1, &group_id).await?.max(since_seq)
            };
            let members = query_group_members(&d1, &group_id).await?;

            json_ok(&SyncPullResponse {
                group_id,
                since_seq,
                latest_seq,
                has_more,
                entries,
                members,
            })
        })
        // 7. 上传课题组共享附件至 Cloudflare R2 (PUT /v1/r2/:group_id/:sha256)
        .put_async("/v1/r2/:group_id/:sha256", |mut req, ctx| async move {
            let group_id = ctx.param("group_id").map(|s| s.as_str()).unwrap_or("").to_string();
            let sha_param = ctx
                .param("sha256")
                .map(|s| s.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !is_valid_sha256_hex(&sha_param) {
                return json_err("无效的 SHA-256 摘要路径参数", 400);
            }

            let d1 = ctx.env.d1("DB")?;
            let (auth_mbr, role) = match authenticate_member(&req, &d1, &group_id).await {
                Ok(v) => v,
                Err((msg, code)) => return json_err(&msg, code),
            };

            let vis_hdr = req
                .headers()
                .get("X-Folio-Visibility")
                .ok()
                .flatten()
                .and_then(|s| s.parse::<Visibility>().ok())
                .unwrap_or(Visibility::LabShared);
            if !role.can_view_visibility(vis_hdr) {
                return json_err("权限不足：无权上传该可见性级别的共享附件", 403);
            }

            let bytes = req.bytes().await?;
            if bytes.is_empty() {
                return json_err("上传的附件内容为空", 400);
            }
            if bytes.len() > MAX_ATTACHMENT_BYTES {
                return json_err("单文件体积超过 25MB 限制", 413);
            }
            let actual_sha = sha256_hex(&bytes);
            if actual_sha != sha_param {
                return json_err(
                    &format!("附件 SHA-256 摘要不匹配：期望 {sha_param}，实际 {actual_sha}"),
                    400,
                );
            }

            let r2_key = r2_attachment_object_key(&group_id, &actual_sha);
            let bucket = ctx.env.bucket("ATTACHMENTS_BUCKET")?;
            let size_bytes = bytes.len();
            bucket.put(&r2_key, bytes).execute().await?;

            let now = now_iso();
            d1.prepare(
                "INSERT INTO cloud_attachments (group_id, sha256, r2_object_key, visibility, size_bytes, uploaded_by, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(group_id, sha256) DO UPDATE SET
                    visibility = excluded.visibility,
                    size_bytes = excluded.size_bytes",
            )
            .bind(&[
                JsValue::from_str(&group_id),
                JsValue::from_str(&actual_sha),
                JsValue::from_str(&r2_key),
                JsValue::from_str(vis_hdr.as_str()),
                JsValue::from_f64(size_bytes as f64),
                JsValue::from_str(&auth_mbr.user_id),
                JsValue::from_str(&now),
            ])?
            .run()
            .await?;

            json_ok(&AttachmentUploadResponse {
                group_id,
                sha256: actual_sha,
                r2_object_key: r2_key,
                size_bytes,
            })
        })
        // 8. 按需从 Cloudflare R2 下载课题组共享附件 (GET /v1/r2/:group_id/:sha256)
        .get_async("/v1/r2/:group_id/:sha256", |req, ctx| async move {
            let group_id = ctx.param("group_id").map(|s| s.as_str()).unwrap_or("").to_string();
            let sha_param = ctx
                .param("sha256")
                .map(|s| s.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !is_valid_sha256_hex(&sha_param) {
                return json_err("无效的 SHA-256 摘要路径参数", 400);
            }

            let d1 = ctx.env.d1("DB")?;
            let (_, role) = match authenticate_member(&req, &d1, &group_id).await {
                Ok(v) => v,
                Err((msg, code)) => return json_err(&msg, code),
            };

            if let Some(meta) = d1
                .prepare("SELECT visibility FROM cloud_attachments WHERE group_id = ?1 AND sha256 = ?2")
                .bind(&[
                    JsValue::from_str(&group_id),
                    JsValue::from_str(&sha_param),
                ])?
                .first::<CloudAttachmentVisRow>(None)
                .await?
            {
                let vis = meta.visibility.parse().unwrap_or(Visibility::LabShared);
                if !role.can_view_visibility(vis) {
                    return json_err("权限不足：学生角色无权下载 faculty_only 附件", 403);
                }
            }

            let r2_key = r2_attachment_object_key(&group_id, &sha_param);
            let bucket = ctx.env.bucket("ATTACHMENTS_BUCKET")?;
            let Some(obj) = bucket.get(&r2_key).execute().await? else {
                return json_err("R2 共享附件不存在", 404);
            };
            let bytes = match obj.body() {
                Some(body) => body.bytes().await?,
                None => Vec::new(),
            };
            let mut resp = Response::from_bytes(bytes)?;
            resp.headers_mut()
                .set("Content-Type", "application/octet-stream")?;
            with_cors(resp)
        })
        .run(req, env)
        .await
}
