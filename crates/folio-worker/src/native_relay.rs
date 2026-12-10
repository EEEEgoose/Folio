use std::cmp::Ordering;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use folio_core::{
    compare_hlc_strings, is_valid_sha256_hex, r2_attachment_object_key, sha256_hex,
    AttachmentUploadResponse, CloudGroupInfo, CreateGroupRequest, CreateGroupResponse,
    CreateInvitationRequest, CreateInvitationResponse, GroupInvitation, GroupMember,
    GroupOverviewResponse, GroupRole, JoinGroupRequest, JoinGroupResponse, RemoteOpLogEntry,
    SyncOp, SyncPullResponse, SyncPushAckItem, SyncPushRequest, SyncPushResponse, Visibility,
    MAX_ATTACHMENT_BYTES,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use uuid::Uuid;

use crate::{extract_bearer_token, mint_device_token, mint_invite_code, CLOUD_SYNC_SCHEMA_SQL};

/// 本地嵌入式 D1 + R2 同构 HTTP 协同中继（使用与 `folio-worker` 完全一致的 `0001_cloud_sync.sql` 与路由协议，
/// 支持一键模拟断网故障与恢复，供本地双实例联调与 `cargo test` 确定性 E2E 验证）。
pub struct LocalCloudRelayServer {
    addr: SocketAddr,
    offline: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    state: Arc<Mutex<RelayStore>>,
}

struct RelayStore {
    d1: Connection,
    r2_objects: HashMap<String, Vec<u8>>,
}

impl LocalCloudRelayServer {
    pub async fn start() -> std::io::Result<Self> {
        let d1 = Connection::open_in_memory().expect("open in-memory D1 sqlite");
        d1.execute_batch("PRAGMA foreign_keys = ON;")
            .expect("enable fk");
        d1.execute_batch(CLOUD_SYNC_SCHEMA_SQL)
            .expect("init cloud sync schema");

        let state = Arc::new(Mutex::new(RelayStore {
            d1,
            r2_objects: HashMap::new(),
        }));
        let offline = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(AtomicBool::new(false));

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let st_clone = Arc::clone(&state);
        let off_clone = Arc::clone(&offline);
        let shut_clone = Arc::clone(&shutdown);

        tokio::spawn(async move {
            loop {
                if shut_clone.load(AtomicOrdering::SeqCst) {
                    break;
                }
                if let Ok((stream, _)) = listener.accept().await {
                    let st = Arc::clone(&st_clone);
                    let off = Arc::clone(&off_clone);
                    tokio::spawn(async move {
                        let _ = handle_http_connection(stream, st, off).await;
                    });
                }
            }
        });

        Ok(Self {
            addr,
            offline,
            shutdown,
            state,
        })
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// 模拟网络中断或云端不可达（返回 503，用于测试客户端断网离线积压与重连自动补推）
    pub fn set_offline(&self, is_offline: bool) {
        self.offline.store(is_offline, AtomicOrdering::SeqCst);
    }

    /// 直接检查云端 D1 `sync_oplog` 总条数（供白盒断言验证 `private` 记录零外发）
    pub fn total_oplog_rows(&self) -> usize {
        let guard = self.state.lock().expect("lock relay");
        let n: i64 = guard
            .d1
            .query_row("SELECT COUNT(*) FROM sync_oplog", [], |r| r.get(0))
            .unwrap_or(0);
        n.max(0) as usize
    }

    /// 检查云端 R2 桶内已存储的对象数量
    pub fn total_r2_objects(&self) -> usize {
        self.state.lock().expect("lock relay").r2_objects.len()
    }
}

impl Drop for LocalCloudRelayServer {
    fn drop(&mut self) {
        self.shutdown.store(true, AtomicOrdering::SeqCst);
    }
}

struct ParsedHttpReq {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

struct RawHttpResp {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
}

impl RawHttpResp {
    fn json<T: Serialize>(status: u16, val: &T) -> Self {
        Self {
            status,
            content_type: "application/json; charset=utf-8",
            body: serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec()),
        }
    }

    fn err(status: u16, msg: &str) -> Self {
        Self::json(
            status,
            &serde_json::json!({
                "error": msg,
                "status": status,
            }),
        )
    }

    fn bytes(status: u16, bytes: Vec<u8>) -> Self {
        Self {
            status,
            content_type: "application/octet-stream",
            body: bytes,
        }
    }
}

async fn handle_http_connection(
    mut stream: TcpStream,
    state: Arc<Mutex<RelayStore>>,
    offline: Arc<AtomicBool>,
) -> std::io::Result<()> {
    let Some(req) = read_http_request(&mut stream).await? else {
        return Ok(());
    };

    let resp = if offline.load(AtomicOrdering::SeqCst) {
        RawHttpResp::err(503, "Simulated network outage / Worker unreachable")
    } else if req.method == "OPTIONS" {
        RawHttpResp {
            status: 204,
            content_type: "text/plain",
            body: Vec::new(),
        }
    } else {
        let mut guard = state.lock().expect("lock relay state");
        dispatch_request(&mut guard, req)
    };

    let reason = match resp.status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        410 => "Gone",
        413 => "Payload Too Large",
        503 => "Service Unavailable",
        _ => "Error",
    };

    let header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        resp.status,
        reason,
        resp.content_type,
        resp.body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    if !resp.body.is_empty() {
        stream.write_all(&resp.body).await?;
    }
    stream.flush().await?;
    Ok(())
}

async fn read_http_request(stream: &mut TcpStream) -> std::io::Result<Option<ParsedHttpReq>> {
    let mut buf = Vec::with_capacity(8192);
    let mut tmp = [0u8; 8192];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Ok(None);
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_header_end(&buf) {
            header_end = pos;
            break;
        }
        if buf.len() > 64 * 1024 {
            return Ok(None);
        }
    }

    let header_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = header_str.split("\r\n");
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_uppercase();
    let raw_target = parts.next().unwrap_or("/");

    let (path, query) = match raw_target.split_once('?') {
        Some((p, q)) => (p.to_string(), parse_query(q)),
        None => (raw_target.to_string(), HashMap::new()),
    };

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);

    let body_start = header_end + 4;
    while buf.len() < body_start + content_len {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }

    let available = buf.len().saturating_sub(body_start);
    let take = content_len.min(available);
    let body = buf[body_start..body_start + take].to_vec();

    Ok(Some(ParsedHttpReq {
        method,
        path,
        query,
        headers,
        body,
    }))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_query(q: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        match pair.split_once('=') {
            Some((k, v)) => {
                map.insert(percent_decode(k), percent_decode(v));
            }
            None => {
                map.insert(percent_decode(pair), String::new());
            }
        }
    }
    map
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn auth_member_d1(
    d1: &Connection,
    headers: &HashMap<String, String>,
    expected_group_id: &str,
) -> Result<(String, String, String, GroupRole), RawHttpResp> {
    let auth = headers.get("authorization").map(|s| s.as_str());
    let Some(plain_tok) = extract_bearer_token(auth) else {
        return Err(RawHttpResp::err(401, "缺少有效的 Bearer 设备访问令牌"));
    };
    let tok_hash = sha256_hex(plain_tok.as_bytes());
    let row: Option<(String, String, String, String)> = d1
        .query_row(
            "SELECT t.group_id, t.user_id, m.user_name, m.group_role
             FROM cloud_device_tokens t
             JOIN cloud_group_members m
               ON m.group_id = t.group_id AND m.user_id = t.user_id
             WHERE t.token_hash = ?1 AND m.status = 'active'",
            params![tok_hash],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| RawHttpResp::err(500, &e.to_string()))?;

    let Some((gid, uid, uname, role_str)) = row else {
        return Err(RawHttpResp::err(401, "设备访问令牌无效或成员权限已被撤销"));
    };
    if !expected_group_id.is_empty() && gid != expected_group_id {
        return Err(RawHttpResp::err(403, "当前令牌无权访问目标课题组"));
    }
    let role = role_str.parse().unwrap_or(GroupRole::Student);
    Ok((gid, uid, uname, role))
}

fn latest_seq_d1(d1: &Connection, group_id: &str) -> i64 {
    d1.query_row(
        "SELECT COALESCE(MAX(seq), 0) FROM sync_oplog WHERE group_id = ?1",
        params![group_id],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

fn list_members_d1(d1: &Connection, group_id: &str) -> Vec<GroupMember> {
    let Ok(mut stmt) = d1.prepare(
        "SELECT id, group_id, user_id, user_name, affiliation, group_role, status, color, joined_at
         FROM cloud_group_members
         WHERE group_id = ?1 AND status = 'active'
         ORDER BY joined_at ASC",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map(params![group_id], |r| {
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
    }) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

fn dispatch_request(store: &mut RelayStore, req: ParsedHttpReq) -> RawHttpResp {
    let now = Utc::now().to_rfc3339();

    if req.method == "GET" && req.path == "/v1/health" {
        return RawHttpResp::json(
            200,
            &serde_json::json!({
                "status": "ok",
                "service": "folio-worker",
                "runtime": "native-d1-r2-relay",
            }),
        );
    }

    if req.method == "POST" && req.path == "/v1/groups" {
        let body: CreateGroupRequest = match serde_json::from_slice(&req.body) {
            Ok(b) => b,
            Err(e) => return RawHttpResp::err(400, &format!("无效请求 JSON: {e}")),
        };
        if body.name.trim().is_empty() || body.owner_user_id.trim().is_empty() {
            return RawHttpResp::err(400, "课题组名称与负责人 ID 不能为空");
        }
        let seed = Uuid::new_v4().simple().to_string();
        let group_id = format!("grp-{}", &seed[..12]);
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
            id: format!("mbr-{}", &seed[12..24]),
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
        let (plain_token, tok_hash) = mint_device_token(&Uuid::new_v4().to_string());
        let stu_inv = GroupInvitation {
            code: mint_invite_code(&Uuid::new_v4().to_string(), GroupRole::Student),
            group_id: group_id.clone(),
            target_role: GroupRole::Student,
            max_uses: 50,
            used_count: 0,
            expires_at: None,
            created_by: group.owner_id.clone(),
            created_at: now.clone(),
        };
        let fac_inv = GroupInvitation {
            code: mint_invite_code(&Uuid::new_v4().to_string(), GroupRole::Faculty),
            group_id: group_id.clone(),
            target_role: GroupRole::Faculty,
            max_uses: 10,
            used_count: 0,
            expires_at: None,
            created_by: group.owner_id.clone(),
            created_at: now.clone(),
        };

        let _ = store.d1.execute(
            "INSERT INTO cloud_groups (id, name, code, description, owner_id, zotero_group_lib_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                group.id,
                group.name,
                group.code,
                group.description,
                group.owner_id,
                group.zotero_group_lib_id,
                group.created_at,
                group.updated_at
            ],
        );
        let _ = store.d1.execute(
            "INSERT INTO cloud_group_members (id, group_id, user_id, user_name, affiliation, group_role, status, color, joined_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                member.id,
                member.group_id,
                member.user_id,
                member.user_name,
                member.affiliation,
                member.group_role.as_str(),
                member.status,
                member.color,
                member.joined_at
            ],
        );
        let _ = store.d1.execute(
            "INSERT INTO cloud_device_tokens (token_hash, group_id, user_id, device_name, created_at, last_used_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            params![tok_hash, group.id, member.user_id, body.device_name.trim(), now],
        );
        for inv in [&stu_inv, &fac_inv] {
            let _ = store.d1.execute(
                "INSERT INTO cloud_invitations (code, group_id, target_role, max_uses, used_count, expires_at, created_by, created_at)
                 VALUES (?1, ?2, ?3, ?4, 0, NULL, ?5, ?6)",
                params![
                    inv.code,
                    inv.group_id,
                    inv.target_role.as_str(),
                    inv.max_uses,
                    inv.created_by,
                    inv.created_at
                ],
            );
        }

        return RawHttpResp::json(
            200,
            &CreateGroupResponse {
                group,
                member,
                device_token: plain_token,
                invitations: vec![stu_inv, fac_inv],
                latest_seq: 0,
            },
        );
    }

    if req.method == "POST" && req.path == "/v1/groups/join" {
        let body: JoinGroupRequest = match serde_json::from_slice(&req.body) {
            Ok(b) => b,
            Err(e) => return RawHttpResp::err(400, &format!("无效请求 JSON: {e}")),
        };
        let code = body.invite_code.trim().to_uppercase();
        let inv_row: Option<(String, String, i32, i32, Option<String>)> = store
            .d1
            .query_row(
                "SELECT group_id, target_role, max_uses, used_count, expires_at
                 FROM cloud_invitations WHERE code = ?1",
                params![code],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .unwrap_or(None);

        let Some((group_id, role_str, max_uses, used_count, exp_opt)) = inv_row else {
            return RawHttpResp::err(404, "邀请码不存在或已失效");
        };
        if used_count >= max_uses {
            return RawHttpResp::err(410, "该邀请码已达可用次数上限");
        }
        if let Some(exp) = exp_opt {
            if !exp.is_empty() && exp.as_str() < now.as_str() {
                return RawHttpResp::err(410, "该邀请码已过期");
            }
        }

        let grp_opt: Option<CloudGroupInfo> = store
            .d1
            .query_row(
                "SELECT id, name, code, description, owner_id, zotero_group_lib_id, created_at, updated_at
                 FROM cloud_groups WHERE id = ?1",
                params![group_id],
                |r| {
                    Ok(CloudGroupInfo {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        code: r.get(2)?,
                        description: r.get(3)?,
                        owner_id: r.get(4)?,
                        zotero_group_lib_id: r.get(5)?,
                        created_at: r.get(6)?,
                        updated_at: r.get(7)?,
                    })
                },
            )
            .optional()
            .unwrap_or(None);
        let Some(group) = grp_opt else {
            return RawHttpResp::err(404, "关联课题组不存在");
        };

        let role: GroupRole = role_str.parse().unwrap_or(GroupRole::Student);
        let member = GroupMember {
            id: format!("mbr-{}", &Uuid::new_v4().simple().to_string()[..12]),
            group_id: group.id.clone(),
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

        let _ = store.d1.execute(
            "INSERT INTO cloud_group_members (id, group_id, user_id, user_name, affiliation, group_role, status, color, joined_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(group_id, user_id) DO UPDATE SET
                user_name = excluded.user_name,
                affiliation = excluded.affiliation,
                status = 'active'",
            params![
                member.id,
                member.group_id,
                member.user_id,
                member.user_name,
                member.affiliation,
                member.group_role.as_str(),
                member.status,
                member.color,
                member.joined_at
            ],
        );
        let _ = store.d1.execute(
            "UPDATE cloud_invitations SET used_count = used_count + 1 WHERE code = ?1",
            params![code],
        );

        let (plain_token, tok_hash) = mint_device_token(&Uuid::new_v4().to_string());
        let _ = store.d1.execute(
            "INSERT INTO cloud_device_tokens (token_hash, group_id, user_id, device_name, created_at, last_used_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            params![tok_hash, group.id, member.user_id, body.device_name.trim(), now],
        );

        return RawHttpResp::json(
            200,
            &JoinGroupResponse {
                group,
                member,
                device_token: plain_token,
                latest_seq: 0,
            },
        );
    }

    if let Some(rest) = req.path.strip_prefix("/v1/groups/") {
        if let Some(group_id) = rest.strip_suffix("/invitations") {
            if req.method == "POST" {
                let (_, uid, _, role) = match auth_member_d1(&store.d1, &req.headers, group_id) {
                    Ok(v) => v,
                    Err(e) => return e,
                };
                if !role.can_manage_invitations() {
                    return RawHttpResp::err(403, "仅课题组负责人或教师可签发邀请码");
                }
                let body: CreateInvitationRequest = match serde_json::from_slice(&req.body) {
                    Ok(b) => b,
                    Err(e) => return RawHttpResp::err(400, &e.to_string()),
                };
                let inv = GroupInvitation {
                    code: mint_invite_code(&Uuid::new_v4().to_string(), body.target_role),
                    group_id: group_id.to_string(),
                    target_role: body.target_role,
                    max_uses: body.max_uses.max(1),
                    used_count: 0,
                    expires_at: body.expires_at,
                    created_by: uid,
                    created_at: now,
                };
                let _ = store.d1.execute(
                    "INSERT INTO cloud_invitations (code, group_id, target_role, max_uses, used_count, expires_at, created_by, created_at)
                     VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7)",
                    params![
                        inv.code,
                        inv.group_id,
                        inv.target_role.as_str(),
                        inv.max_uses,
                        inv.expires_at,
                        inv.created_by,
                        inv.created_at
                    ],
                );
                return RawHttpResp::json(200, &CreateInvitationResponse { invitation: inv });
            }
        } else if req.method == "GET" && !rest.contains('/') {
            let group_id = rest;
            let (_, _, _, role) = match auth_member_d1(&store.d1, &req.headers, group_id) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let grp_opt: Option<CloudGroupInfo> = store
                .d1
                .query_row(
                    "SELECT id, name, code, description, owner_id, zotero_group_lib_id, created_at, updated_at
                     FROM cloud_groups WHERE id = ?1",
                    params![group_id],
                    |r| {
                        Ok(CloudGroupInfo {
                            id: r.get(0)?,
                            name: r.get(1)?,
                            code: r.get(2)?,
                            description: r.get(3)?,
                            owner_id: r.get(4)?,
                            zotero_group_lib_id: r.get(5)?,
                            created_at: r.get(6)?,
                            updated_at: r.get(7)?,
                        })
                    },
                )
                .optional()
                .unwrap_or(None);
            let Some(group) = grp_opt else {
                return RawHttpResp::err(404, "课题组不存在");
            };
            let members = list_members_d1(&store.d1, group_id);
            let invitations = if role.can_manage_invitations() {
                let mut invs = Vec::new();
                if let Ok(mut stmt) = store.d1.prepare(
                    "SELECT code, group_id, target_role, max_uses, used_count, expires_at, created_by, created_at
                     FROM cloud_invitations WHERE group_id = ?1 ORDER BY created_at DESC",
                ) {
                    if let Ok(rows) = stmt.query_map(params![group_id], |r| {
                        let rs: String = r.get(2)?;
                        Ok(GroupInvitation {
                            code: r.get(0)?,
                            group_id: r.get(1)?,
                            target_role: rs.parse().unwrap_or(GroupRole::Student),
                            max_uses: r.get(3)?,
                            used_count: r.get(4)?,
                            expires_at: r.get(5)?,
                            created_by: r.get(6)?,
                            created_at: r.get(7)?,
                        })
                    }) {
                        invs = rows.flatten().collect();
                    }
                }
                invs
            } else {
                Vec::new()
            };
            let latest_seq = latest_seq_d1(&store.d1, group_id);
            return RawHttpResp::json(
                200,
                &GroupOverviewResponse {
                    group,
                    my_role: role,
                    members,
                    invitations,
                    latest_seq,
                },
            );
        }
    }

    if req.method == "POST" && req.path == "/v1/sync/push" {
        let body: SyncPushRequest = match serde_json::from_slice(&req.body) {
            Ok(b) => b,
            Err(e) => return RawHttpResp::err(400, &format!("无效 Push JSON: {e}")),
        };
        let (_, uid, uname, role) = match auth_member_d1(&store.d1, &req.headers, &body.group_id) {
            Ok(v) => v,
            Err(e) => return e,
        };

        for m in &body.mutations {
            if m.op != SyncOp::TombstoneRevoke && m.visibility == Visibility::Private {
                return RawHttpResp::err(400, "协议违规：private 私密记录严禁上传至云端");
            }
            if !role.can_push_mutation(m.visibility, m.op) {
                return RawHttpResp::err(403, "权限不足：学生角色无权写入 faculty_only 记录");
            }
        }

        let mut acked = Vec::with_capacity(body.mutations.len());
        for m in &body.mutations {
            let existing_hlc: Option<String> = store
                .d1
                .query_row(
                    "SELECT hlc FROM cloud_entities WHERE group_id = ?1 AND entity_type = ?2 AND entity_id = ?3",
                    params![body.group_id, m.entity_type, m.entity_id],
                    |r| r.get(0),
                )
                .optional()
                .unwrap_or(None);

            let should_update = match existing_hlc {
                Some(ex) => {
                    m.op == SyncOp::TombstoneRevoke
                        || compare_hlc_strings(&m.hlc, &ex) != Ordering::Less
                }
                None => true,
            };

            if should_update {
                if m.op == SyncOp::TombstoneRevoke {
                    let _ = store.d1.execute(
                        "DELETE FROM cloud_entities WHERE group_id = ?1 AND entity_type = ?2 AND entity_id = ?3",
                        params![body.group_id, m.entity_type, m.entity_id],
                    );
                } else {
                    let _ = store.d1.execute(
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
                        params![
                            body.group_id,
                            m.entity_type,
                            m.entity_id,
                            m.visibility.as_str(),
                            m.op.as_str(),
                            m.payload_json,
                            m.hlc,
                            uid,
                            now
                        ],
                    );
                }
            }

            let effective_vis = if m.op == SyncOp::TombstoneRevoke {
                Visibility::LabShared
            } else {
                m.visibility
            };
            let actor_name = if m.actor_name.trim().is_empty() {
                &uname
            } else {
                m.actor_name.trim()
            };

            let _ = store.d1.execute(
                "INSERT INTO sync_oplog (
                    group_id, visibility, entity_type, entity_id, op, payload_json, hlc, actor_id, actor_name, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    body.group_id,
                    effective_vis.as_str(),
                    m.entity_type,
                    m.entity_id,
                    m.op.as_str(),
                    m.payload_json,
                    m.hlc,
                    uid,
                    actor_name,
                    m.created_at
                ],
            );
            let remote_seq = store.d1.last_insert_rowid();
            acked.push(SyncPushAckItem {
                local_seq: m.local_seq,
                remote_seq,
            });
        }

        let latest_seq = latest_seq_d1(&store.d1, &body.group_id);
        return RawHttpResp::json(
            200,
            &SyncPushResponse {
                group_id: body.group_id,
                acked,
                latest_seq,
            },
        );
    }

    if req.method == "GET" && req.path == "/v1/sync/pull" {
        let group_id = req.query.get("group_id").cloned().unwrap_or_default();
        if group_id.is_empty() {
            return RawHttpResp::err(400, "缺少 group_id 查询参数");
        }
        let since_seq = req
            .query
            .get("since")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        let limit = req
            .query
            .get("limit")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(200)
            .clamp(1, 500);

        let (_, _, _, role) = match auth_member_d1(&store.d1, &req.headers, &group_id) {
            Ok(v) => v,
            Err(e) => return e,
        };

        let sql = if role.can_access_faculty_only() {
            "SELECT seq, group_id, visibility, entity_type, entity_id, op, payload_json, hlc, actor_id, actor_name, created_at
             FROM sync_oplog WHERE group_id = ?1 AND seq > ?2 ORDER BY seq ASC LIMIT ?3"
        } else {
            "SELECT seq, group_id, visibility, entity_type, entity_id, op, payload_json, hlc, actor_id, actor_name, created_at
             FROM sync_oplog WHERE group_id = ?1 AND seq > ?2 AND visibility != 'faculty_only' ORDER BY seq ASC LIMIT ?3"
        };

        let mut entries = Vec::new();
        if let Ok(mut stmt) = store.d1.prepare(sql) {
            if let Ok(rows) =
                stmt.query_map(params![group_id, since_seq, (limit + 1) as i64], |r| {
                    let vs: String = r.get(2)?;
                    let os: String = r.get(5)?;
                    Ok(RemoteOpLogEntry {
                        seq: r.get(0)?,
                        group_id: r.get(1)?,
                        visibility: vs.parse().unwrap_or(Visibility::LabShared),
                        entity_type: r.get(3)?,
                        entity_id: r.get(4)?,
                        op: os.parse().unwrap_or(SyncOp::Upsert),
                        payload_json: r.get(6)?,
                        hlc: r.get(7)?,
                        actor_id: r.get(8)?,
                        actor_name: r.get(9)?,
                        created_at: r.get(10)?,
                    })
                })
            {
                entries = rows.flatten().collect();
            }
        }
        let has_more = entries.len() > limit;
        if has_more {
            entries.truncate(limit);
        }
        let latest_seq = if has_more {
            entries.last().map(|e| e.seq).unwrap_or(since_seq)
        } else {
            latest_seq_d1(&store.d1, &group_id).max(since_seq)
        };
        let members = list_members_d1(&store.d1, &group_id);

        return RawHttpResp::json(
            200,
            &SyncPullResponse {
                group_id,
                since_seq,
                latest_seq,
                has_more,
                entries,
                members,
            },
        );
    }

    if let Some(rest) = req.path.strip_prefix("/v1/r2/") {
        if let Some((group_id, sha_raw)) = rest.split_once('/') {
            let sha = sha_raw.to_ascii_lowercase();
            if !is_valid_sha256_hex(&sha) {
                return RawHttpResp::err(400, "无效的 SHA-256 摘要");
            }
            let (_, uid, _, role) = match auth_member_d1(&store.d1, &req.headers, group_id) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let r2_key = r2_attachment_object_key(group_id, &sha);

            if req.method == "PUT" {
                let vis_hdr = req
                    .headers
                    .get("x-folio-visibility")
                    .and_then(|s| s.parse::<Visibility>().ok())
                    .unwrap_or(Visibility::LabShared);
                if !role.can_view_visibility(vis_hdr) {
                    return RawHttpResp::err(403, "权限不足：无权上传该可见性附件");
                }
                if req.body.is_empty() {
                    return RawHttpResp::err(400, "上传附件为空");
                }
                if req.body.len() > MAX_ATTACHMENT_BYTES {
                    return RawHttpResp::err(413, "单文件体积超过 25MB 限制");
                }
                let actual_sha = sha256_hex(&req.body);
                if actual_sha != sha {
                    return RawHttpResp::err(400, "附件 SHA-256 校验不一致");
                }
                let size_bytes = req.body.len();
                store.r2_objects.insert(r2_key.clone(), req.body);
                let _ = store.d1.execute(
                    "INSERT INTO cloud_attachments (group_id, sha256, r2_object_key, visibility, size_bytes, uploaded_by, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(group_id, sha256) DO UPDATE SET
                        visibility = excluded.visibility,
                        size_bytes = excluded.size_bytes",
                    params![group_id, actual_sha, r2_key, vis_hdr.as_str(), size_bytes as i64, uid, now],
                );
                return RawHttpResp::json(
                    200,
                    &AttachmentUploadResponse {
                        group_id: group_id.to_string(),
                        sha256: actual_sha,
                        r2_object_key: r2_key,
                        size_bytes,
                    },
                );
            } else if req.method == "GET" {
                if let Ok(Some(vis_str)) = store
                    .d1
                    .query_row(
                        "SELECT visibility FROM cloud_attachments WHERE group_id = ?1 AND sha256 = ?2",
                        params![group_id, sha],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()
                {
                    let vis = vis_str.parse().unwrap_or(Visibility::LabShared);
                    if !role.can_view_visibility(vis) {
                        return RawHttpResp::err(403, "权限不足：学生无权下载 faculty_only 附件");
                    }
                }
                let Some(bytes) = store.r2_objects.get(&r2_key) else {
                    return RawHttpResp::err(404, "R2 共享附件不存在");
                };
                return RawHttpResp::bytes(200, bytes.clone());
            }
        }
    }

    RawHttpResp::err(404, "Route not found")
}
