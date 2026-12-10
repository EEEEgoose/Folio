use std::cell::RefCell;
use std::time::Duration;

use folio_core::{
    sha256_hex, AttachmentRecord, AttachmentUploadResponse, CreateGroupRequest,
    CreateGroupResponse, CreateInvitationRequest, CreateInvitationResponse, GroupInvitation,
    GroupOverviewResponse, GroupRole, JoinGroupRequest, JoinGroupResponse, OutboundMutation,
    ResearchGroup, SyncPullResponse, SyncPushRequest, SyncPushResponse, Visibility,
    MAX_ATTACHMENT_BYTES,
};
use folio_db::{ApplyPullReport, DbError, FolioDb, FolioPaths};
use reqwest::{Client, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("本地数据库错误: {0}")]
    Db(#[from] DbError),

    #[error("文件读写错误: {0}")]
    Io(#[from] std::io::Error),

    #[error("协同网关网络不可达: {0}")]
    Network(String),

    #[error("协同网关返回错误 (HTTP {status}): {message}")]
    RemoteHttp { status: u16, message: String },

    #[error("同步配置错误: {0}")]
    Validation(String),
}

pub type SyncResult<T> = Result<T, SyncError>;

#[derive(Debug, Clone)]
pub struct SyncRetryPolicy {
    pub max_attempts: usize,
    pub base_delay_ms: u64,
    pub request_timeout: Duration,
}

impl Default for SyncRetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            base_delay_ms: 150,
            request_timeout: Duration::from_secs(15),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupSyncCycleReport {
    pub group_id: String,
    pub r2_uploaded_count: usize,
    pub pushed_count: usize,
    pub pulled_entries_count: usize,
    pub revoked_count: usize,
    pub conflict_audit_count: usize,
    pub latest_seq: i64,
}

#[derive(Debug, Deserialize)]
struct RemoteErrorEnvelope {
    error: Option<String>,
}

#[derive(Clone)]
pub struct FolioSyncClient {
    http: Client,
    policy: SyncRetryPolicy,
}

impl Default for FolioSyncClient {
    fn default() -> Self {
        Self::new(SyncRetryPolicy::default())
    }
}

impl FolioSyncClient {
    pub fn new(policy: SyncRetryPolicy) -> Self {
        let http = Client::builder()
            .timeout(policy.request_timeout)
            .user_agent(concat!("folio-desktop-rs/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("build rustls reqwest client");
        Self { http, policy }
    }

    pub fn normalize_worker_url(raw: &str) -> SyncResult<String> {
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return Err(SyncError::Validation(
                "请先填写 Cloudflare Worker 协同网关地址（如 http://127.0.0.1:8787 或 https://xxx.workers.dev）"
                    .to_string(),
            ));
        }
        if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
            return Err(SyncError::Validation(
                "协同网关 URL 须以 http:// 或 https:// 开头".to_string(),
            ));
        }
        Ok(trimmed.to_string())
    }

    pub async fn check_health(&self, worker_url: &str) -> SyncResult<serde_json::Value> {
        let base = Self::normalize_worker_url(worker_url)?;
        let url = format!("{base}/v1/health");
        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| SyncError::Network(e.to_string()))?;
        Self::decode_json_response(resp).await
    }

    // ========================================================================
    // 课题组创建、邀请码加入与邀请签发（自动持久化至本地 SQLite）
    // ========================================================================

    pub async fn create_group_and_persist(
        &self,
        db_cell: &RefCell<FolioDb>,
        worker_url: &str,
        name: &str,
        code: &str,
        description: &str,
        zotero_group_lib_id: &str,
    ) -> SyncResult<(ResearchGroup, Vec<GroupInvitation>)> {
        let base = Self::normalize_worker_url(worker_url)?;
        if name.trim().is_empty() {
            return Err(SyncError::Validation("课题组名称不能为空".to_string()));
        }

        let (scholar, actor_id) = {
            let db = db_cell.borrow();
            (db.scholar_profile()?, db.cloud_actor_id().to_string())
        };

        let req_body = CreateGroupRequest {
            name: name.trim().to_string(),
            code: code.trim().to_string(),
            description: description.trim().to_string(),
            zotero_group_lib_id: zotero_group_lib_id.trim().to_string(),
            owner_user_id: actor_id,
            owner_name: scholar.name,
            owner_affiliation: scholar.affiliation,
            device_name: format!("Folio Desktop ({})", std::env::consts::OS),
        };

        let resp = self
            .http
            .post(format!("{base}/v1/groups"))
            .json(&req_body)
            .send()
            .await
            .map_err(|e| SyncError::Network(e.to_string()))?;

        let created: CreateGroupResponse = Self::decode_json_response(resp).await?;

        let saved_group = db_cell.borrow_mut().save_joined_or_created_group(
            &base,
            &created.group,
            &created.member,
            &created.device_token,
            &created.invitations,
            created.latest_seq,
        )?;

        Ok((saved_group, created.invitations))
    }

    pub async fn join_group_and_persist(
        &self,
        db_cell: &RefCell<FolioDb>,
        paths: &FolioPaths,
        worker_url: &str,
        invite_code: &str,
    ) -> SyncResult<(ResearchGroup, GroupSyncCycleReport)> {
        let base = Self::normalize_worker_url(worker_url)?;
        let clean_code = invite_code.trim().to_uppercase();
        if clean_code.is_empty() {
            return Err(SyncError::Validation("请输入有效的课题组邀请码".to_string()));
        }

        let (scholar, actor_id) = {
            let db = db_cell.borrow();
            (db.scholar_profile()?, db.cloud_actor_id().to_string())
        };

        let req_body = JoinGroupRequest {
            invite_code: clean_code,
            user_id: actor_id,
            user_name: scholar.name,
            affiliation: scholar.affiliation,
            device_name: format!("Folio Desktop ({})", std::env::consts::OS),
        };

        let resp = self
            .http
            .post(format!("{base}/v1/groups/join"))
            .json(&req_body)
            .send()
            .await
            .map_err(|e| SyncError::Network(e.to_string()))?;

        let joined: JoinGroupResponse = Self::decode_json_response(resp).await?;
        let group_id = joined.group.id.clone();

        let saved_group = db_cell.borrow_mut().save_joined_or_created_group(
            &base,
            &joined.group,
            &joined.member,
            &joined.device_token,
            &[],
            0,
        )?;

        // 加入成功后立即执行首次全量增量同步（拉取课题组存量共享数据与成员名册）
        let cycle = self.sync_group_once(db_cell, paths, &group_id).await?;
        let refreshed_group = db_cell.borrow().get_research_group(&saved_group.id)?;
        Ok((refreshed_group, cycle))
    }

    pub async fn refresh_group_overview(
        &self,
        db_cell: &RefCell<FolioDb>,
        group_id: &str,
    ) -> SyncResult<GroupOverviewResponse> {
        let (base, token) = Self::read_group_auth(db_cell, group_id)?;
        let resp = self
            .http
            .get(format!("{base}/v1/groups/{group_id}"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| SyncError::Network(e.to_string()))?;

        let overview: GroupOverviewResponse = Self::decode_json_response(resp).await?;
        db_cell.borrow().save_group_overview_snapshot(&overview)?;
        Ok(overview)
    }

    pub async fn create_group_invitation(
        &self,
        db_cell: &RefCell<FolioDb>,
        group_id: &str,
        target_role: GroupRole,
        max_uses: i32,
    ) -> SyncResult<GroupInvitation> {
        let (base, token) = Self::read_group_auth(db_cell, group_id)?;
        let req_body = CreateInvitationRequest {
            target_role,
            max_uses: max_uses.max(1),
            expires_at: None,
        };
        let resp = self
            .http
            .post(format!("{base}/v1/groups/{group_id}/invitations"))
            .bearer_auth(token)
            .json(&req_body)
            .send()
            .await
            .map_err(|e| SyncError::Network(e.to_string()))?;

        let out: CreateInvitationResponse = Self::decode_json_response(resp).await?;
        db_cell.borrow().save_group_invitation(&out.invitation)?;
        Ok(out.invitation)
    }

    // ========================================================================
    // 单课题组完整双向增量同步周期：R2 附件上传 -> Push Outbox -> 游标分页 Pull OpLog
    // ========================================================================

    pub async fn sync_group_once(
        &self,
        db_cell: &RefCell<FolioDb>,
        paths: &FolioPaths,
        group_id: &str,
    ) -> SyncResult<GroupSyncCycleReport> {
        let res = self.sync_group_inner(db_cell, paths, group_id).await;
        if let Err(ref err) = res {
            let _ = db_cell
                .borrow()
                .set_group_sync_error(group_id, &err.to_string());
        }
        res
    }

    pub async fn sync_all_connected_groups(
        &self,
        db_cell: &RefCell<FolioDb>,
        paths: &FolioPaths,
    ) -> Vec<SyncResult<GroupSyncCycleReport>> {
        let group_ids: Vec<String> = {
            let db = db_cell.borrow();
            db.list_research_groups()
                .unwrap_or_default()
                .into_iter()
                .filter(|g| g.has_device_token && g.auto_sync_enabled)
                .map(|g| g.id)
                .collect()
        };

        let mut results = Vec::with_capacity(group_ids.len());
        for gid in group_ids {
            results.push(self.sync_group_once(db_cell, paths, &gid).await);
        }
        results
    }

    async fn sync_group_inner(
        &self,
        db_cell: &RefCell<FolioDb>,
        paths: &FolioPaths,
        group_id: &str,
    ) -> SyncResult<GroupSyncCycleReport> {
        let (base, token) = Self::read_group_auth(db_cell, group_id)?;
        let mut report = GroupSyncCycleReport {
            group_id: group_id.to_string(),
            ..Default::default()
        };

        // 1. 先上传 outbox 中关联的本地共享附件二进制至 Cloudflare R2（确保元数据落地前二进制已在 R2 可读）
        let pending_r2 = db_cell
            .borrow()
            .pending_r2_uploads_for_group(paths, group_id)?;
        for (att, local_path) in pending_r2 {
            let bytes = tokio::fs::read(&local_path).await?;
            if bytes.len() > MAX_ATTACHMENT_BYTES {
                return Err(SyncError::Validation(format!(
                    "附件 {} 超过 25MB 上限",
                    att.file_name
                )));
            }
            self.upload_r2_bytes_with_retry(&base, &token, group_id, &att.sha256, att.visibility, bytes)
                .await?;
            report.r2_uploaded_count += 1;
        }

        // 2. 分批推送本地 sync_outbox 变更帧至 POST /v1/sync/push
        loop {
            let batch: Vec<OutboundMutation> =
                db_cell.borrow().prepare_outbox_for_group(group_id, 100)?;
            if batch.is_empty() {
                break;
            }
            let push_resp = self
                .push_batch_with_retry(&base, &token, group_id, batch)
                .await?;
            let removed = db_cell
                .borrow()
                .ack_pushed_outbox(group_id, &push_resp.acked)?;
            report.pushed_count += removed;
            if removed == 0 {
                break;
            }
        }

        // 3. 按游标增量分页拉取 GET /v1/sync/pull?group_id=...&since=...
        loop {
            let since_seq = db_cell.borrow().group_last_seq(group_id)?;
            let pull_resp = self
                .pull_oplog_with_retry(&base, &token, group_id, since_seq, 200)
                .await?;
            let has_more = pull_resp.has_more;
            let pulled_len = pull_resp.entries.len();

            let apply_rep: ApplyPullReport = db_cell
                .borrow_mut()
                .apply_remote_oplog_batch(Some(paths), &pull_resp)?;

            report.pulled_entries_count += pulled_len;
            report.revoked_count += apply_rep.revoked_count;
            report.conflict_audit_count += apply_rep.conflict_audit_count;
            report.latest_seq = apply_rep.latest_seq;

            if !has_more || pulled_len == 0 {
                break;
            }
        }

        Ok(report)
    }

    // ========================================================================
    // 按需从 Cloudflare R2 下载共享附件并缓存至本地 AppData/attachments/
    // ========================================================================

    pub async fn download_and_cache_attachment(
        &self,
        db_cell: &RefCell<FolioDb>,
        paths: &FolioPaths,
        attachment_id: &str,
    ) -> SyncResult<AttachmentRecord> {
        let existing = db_cell.borrow().get_attachment(paths, attachment_id)?;
        if existing.is_cached_locally {
            return Ok(existing);
        }
        let Some(group_id) = existing.group_id.clone() else {
            return Err(SyncError::Validation(
                "该附件未绑定云端课题组，无法从 R2 拉取".to_string(),
            ));
        };
        let (base, token) = Self::read_group_auth(db_cell, &group_id)?;
        let bytes = self
            .download_r2_bytes_with_retry(&base, &token, &group_id, &existing.sha256)
            .await?;

        let cached = db_cell
            .borrow()
            .store_downloaded_r2_attachment(paths, attachment_id, &bytes)?;
        Ok(cached)
    }

    // ========================================================================
    // 指数退避重试网络传输层
    // ========================================================================

    async fn push_batch_with_retry(
        &self,
        base: &str,
        token: &str,
        group_id: &str,
        mutations: Vec<OutboundMutation>,
    ) -> SyncResult<SyncPushResponse> {
        let url = format!("{base}/v1/sync/push");
        let payload = SyncPushRequest {
            group_id: group_id.to_string(),
            mutations,
        };
        let mut last_err = None;
        for attempt in 0..self.policy.max_attempts.max(1) {
            if attempt > 0 {
                let backoff = self.policy.base_delay_ms * (1u64 << (attempt - 1).min(5));
                tokio::time::sleep(Duration::from_millis(backoff)).await;
            }
            match self
                .http
                .post(&url)
                .bearer_auth(token)
                .json(&payload)
                .send()
                .await
            {
                Ok(resp) => {
                    if resp.status().is_server_error() {
                        let status = resp.status().as_u16();
                        let msg = resp.text().await.unwrap_or_default();
                        last_err = Some(SyncError::RemoteHttp {
                            status,
                            message: msg,
                        });
                        continue;
                    }
                    return Self::decode_json_response(resp).await;
                }
                Err(e) => {
                    last_err = Some(SyncError::Network(e.to_string()));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| SyncError::Network("Push 重试耗尽".to_string())))
    }

    async fn pull_oplog_with_retry(
        &self,
        base: &str,
        token: &str,
        group_id: &str,
        since_seq: i64,
        limit: usize,
    ) -> SyncResult<SyncPullResponse> {
        let url = format!("{base}/v1/sync/pull");
        let mut last_err = None;
        for attempt in 0..self.policy.max_attempts.max(1) {
            if attempt > 0 {
                let backoff = self.policy.base_delay_ms * (1u64 << (attempt - 1).min(5));
                tokio::time::sleep(Duration::from_millis(backoff)).await;
            }
            match self
                .http
                .get(&url)
                .bearer_auth(token)
                .query(&[
                    ("group_id", group_id.to_string()),
                    ("since", since_seq.to_string()),
                    ("limit", limit.to_string()),
                ])
                .send()
                .await
            {
                Ok(resp) => {
                    if resp.status().is_server_error() {
                        let status = resp.status().as_u16();
                        let msg = resp.text().await.unwrap_or_default();
                        last_err = Some(SyncError::RemoteHttp {
                            status,
                            message: msg,
                        });
                        continue;
                    }
                    return Self::decode_json_response(resp).await;
                }
                Err(e) => {
                    last_err = Some(SyncError::Network(e.to_string()));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| SyncError::Network("Pull 重试耗尽".to_string())))
    }

    async fn upload_r2_bytes_with_retry(
        &self,
        base: &str,
        token: &str,
        group_id: &str,
        sha256: &str,
        vis: Visibility,
        bytes: Vec<u8>,
    ) -> SyncResult<AttachmentUploadResponse> {
        let actual_sha = sha256_hex(&bytes);
        if !actual_sha.eq_ignore_ascii_case(sha256) {
            return Err(SyncError::Validation("本地附件摘要与元数据不一致".to_string()));
        }
        let url = format!("{base}/v1/r2/{group_id}/{}", actual_sha);
        let mut last_err = None;
        for attempt in 0..self.policy.max_attempts.max(1) {
            if attempt > 0 {
                let backoff = self.policy.base_delay_ms * (1u64 << (attempt - 1).min(5));
                tokio::time::sleep(Duration::from_millis(backoff)).await;
            }
            match self
                .http
                .put(&url)
                .bearer_auth(token)
                .header("Content-Type", "application/octet-stream")
                .header("X-Folio-Visibility", vis.as_str())
                .body(bytes.clone())
                .send()
                .await
            {
                Ok(resp) => {
                    if resp.status().is_server_error() {
                        let status = resp.status().as_u16();
                        let msg = resp.text().await.unwrap_or_default();
                        last_err = Some(SyncError::RemoteHttp {
                            status,
                            message: msg,
                        });
                        continue;
                    }
                    return Self::decode_json_response(resp).await;
                }
                Err(e) => {
                    last_err = Some(SyncError::Network(e.to_string()));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| SyncError::Network("R2 上传重试耗尽".to_string())))
    }

    async fn download_r2_bytes_with_retry(
        &self,
        base: &str,
        token: &str,
        group_id: &str,
        sha256: &str,
    ) -> SyncResult<Vec<u8>> {
        let url = format!("{base}/v1/r2/{group_id}/{}", sha256.to_ascii_lowercase());
        let mut last_err = None;
        for attempt in 0..self.policy.max_attempts.max(1) {
            if attempt > 0 {
                let backoff = self.policy.base_delay_ms * (1u64 << (attempt - 1).min(5));
                tokio::time::sleep(Duration::from_millis(backoff)).await;
            }
            match self.http.get(&url).bearer_auth(token).send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_server_error() {
                        let msg = resp.text().await.unwrap_or_default();
                        last_err = Some(SyncError::RemoteHttp {
                            status: status.as_u16(),
                            message: msg,
                        });
                        continue;
                    }
                    if !status.is_success() {
                        return Err(Self::extract_remote_error(status, resp).await);
                    }
                    let bytes = resp
                        .bytes()
                        .await
                        .map_err(|e| SyncError::Network(e.to_string()))?;
                    return Ok(bytes.to_vec());
                }
                Err(e) => {
                    last_err = Some(SyncError::Network(e.to_string()));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| SyncError::Network("R2 下载重试耗尽".to_string())))
    }

    fn read_group_auth(db_cell: &RefCell<FolioDb>, group_id: &str) -> SyncResult<(String, String)> {
        let cred = db_cell.borrow().group_sync_credential(group_id)?;
        let Some((url, token, _)) = cred else {
            return Err(SyncError::Validation(format!(
                "课题组 {group_id} 尚未配置云端 Device Bearer Token"
            )));
        };
        let base = Self::normalize_worker_url(&url)?;
        if token.trim().is_empty() {
            return Err(SyncError::Validation("本地设备令牌为空".to_string()));
        }
        Ok((base, token))
    }

    async fn decode_json_response<T: DeserializeOwned>(resp: reqwest::Response) -> SyncResult<T> {
        let status = resp.status();
        if !status.is_success() {
            return Err(Self::extract_remote_error(status, resp).await);
        }
        resp.json::<T>()
            .await
            .map_err(|e| SyncError::Network(format!("解析网关响应 JSON 失败: {e}")))
    }

    async fn extract_remote_error(status: StatusCode, resp: reqwest::Response) -> SyncError {
        let text = resp.text().await.unwrap_or_default();
        let message = serde_json::from_str::<RemoteErrorEnvelope>(&text)
            .ok()
            .and_then(|e| e.error)
            .unwrap_or_else(|| {
                if text.trim().is_empty() {
                    status.canonical_reason().unwrap_or("请求失败").to_string()
                } else {
                    text
                }
            });
        SyncError::RemoteHttp {
            status: status.as_u16(),
            message,
        }
    }
}
