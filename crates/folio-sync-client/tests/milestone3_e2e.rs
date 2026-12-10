use std::cell::RefCell;
use std::fs;
use std::time::Duration;

use folio_core::{
    sha256_hex, GroupRole, NewIdeaInput, NewProjectInput, NewSubmissionRoundInput, NewTodoInput,
    NewWritingInput, SyncBadgeKind, Visibility, WritingType,
};
use folio_db::FolioDb;
use folio_sync_client::{FolioSyncClient, SyncError, SyncRetryPolicy};
use folio_worker::native_relay::LocalCloudRelayServer;
use uuid::Uuid;

fn temp_client_dir(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("folio-m3-e2e-{tag}-{}", Uuid::new_v4().simple()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn milestone3_full_group_sync_r2_rbac_offline_reconnect_and_tombstone_revoke() {
    let relay = LocalCloudRelayServer::start()
        .await
        .expect("start local D1+R2 relay");
    let worker_url = relay.base_url();

    let mentor_dir = temp_client_dir("mentor");
    let student_dir = temp_client_dir("student");
    let coadvisor_dir = temp_client_dir("coadvisor");

    let (mentor_db, mentor_paths) =
        FolioDb::open_with_paths(Some(mentor_dir.clone())).expect("open mentor db");
    mentor_db
        .update_scholar_profile(
            "王教授",
            "faculty",
            "教授",
            "历史学博士",
            "示例大学社会科学学院",
            "江南区域社会经济史",
        )
        .expect("set mentor profile");

    let (student_db, student_paths) =
        FolioDb::open_with_paths(Some(student_dir.clone())).expect("open student db");
    student_db
        .update_scholar_profile(
            "张同学",
            "student",
            "博士生",
            "在读博士",
            "示例大学社会科学学院",
            "明清市镇史",
        )
        .expect("set student profile");

    let (coadvisor_db, coadvisor_paths) =
        FolioDb::open_with_paths(Some(coadvisor_dir.clone())).expect("open coadvisor db");
    coadvisor_db
        .update_scholar_profile(
            "陈副教授",
            "faculty",
            "副教授",
            "历史学博士",
            "示例大学社会科学学院",
            "近代文献学",
        )
        .expect("set coadvisor profile");

    // 三个客户端必须拥有各自独立唯一的 cloud_actor_id
    assert_ne!(mentor_db.cloud_actor_id(), student_db.cloud_actor_id());
    assert_ne!(mentor_db.cloud_actor_id(), coadvisor_db.cloud_actor_id());

    let mentor_cell = RefCell::new(mentor_db);
    let student_cell = RefCell::new(student_db);
    let coadvisor_cell = RefCell::new(coadvisor_db);

    let client = FolioSyncClient::new(SyncRetryPolicy {
        max_attempts: 2,
        base_delay_ms: 40,
        request_timeout: Duration::from_secs(5),
    });

    // =========================================================================
    // 1. 导师端创建云端课题组，研究生与合作导师分别凭 -STU / -FAC 邀请码加入
    // =========================================================================
    let (created_grp, invitations) = client
        .create_group_and_persist(
            &mentor_cell,
            &worker_url,
            "江南区域社会史课题组",
            "JNHIST",
            "国社科重点课题组协同空间",
            "zot-grp-8899",
        )
        .await
        .expect("mentor creates group");
    assert_eq!(created_grp.my_role, GroupRole::Owner);

    let stu_invite = invitations
        .iter()
        .find(|i| i.target_role == GroupRole::Student)
        .expect("student invite code")
        .code
        .clone();
    let fac_invite = invitations
        .iter()
        .find(|i| i.target_role == GroupRole::Faculty)
        .expect("faculty invite code")
        .code
        .clone();

    let (stu_grp, _) = client
        .join_group_and_persist(&student_cell, &student_paths, &worker_url, &stu_invite)
        .await
        .expect("student joins group");
    assert_eq!(stu_grp.my_role, GroupRole::Student);
    assert_eq!(stu_grp.id, created_grp.id);

    let (fac_grp, _) = client
        .join_group_and_persist(&coadvisor_cell, &coadvisor_paths, &worker_url, &fac_invite)
        .await
        .expect("coadvisor joins group");
    assert_eq!(fac_grp.my_role, GroupRole::Faculty);

    // =========================================================================
    // 2. 纯本机绝对私密记录（private）零外发验证
    // =========================================================================
    {
        let mut mdb = mentor_cell.borrow_mut();
        mdb.create_project(&NewProjectInput {
            title: "【个人私密】国家社科重大选题未公开底稿".to_string(),
            visibility: Visibility::Private,
            ..Default::default()
        })
        .expect("create private project");
        mdb.create_writing(&NewWritingInput {
            title: "【个人私密】独立书评草稿".to_string(),
            visibility: Visibility::Private,
            ..Default::default()
        })
        .expect("create private writing");
        mdb.create_todo(&NewTodoInput {
            title: "【个人私密】体检预约".to_string(),
            visibility: Visibility::Private,
            ..Default::default()
        })
        .expect("create private todo");

        assert_eq!(
            mdb.count_sync_outbox().unwrap(),
            0,
            "private 私密记录严禁进入本地 sync_outbox"
        );
    }
    let empty_rep = client
        .sync_group_once(&mentor_cell, &mentor_paths, &created_grp.id)
        .await
        .expect("sync mentor after private edits");
    assert_eq!(empty_rep.pushed_count, 0);
    assert_eq!(relay.total_oplog_rows(), 0, "云端 D1 必须保持 0 条私密记录");

    // =========================================================================
    // 3. 共享课题 + 子任务 + 共享稿件 + 投稿轮次 + 话题流 + R2 二进制附件双向同步
    // =========================================================================
    let pdf_bytes = b"%PDF-1.7\nFolio Shared Grant Proposal Binary Payload 2026\n%%EOF".to_vec();
    let expected_pdf_sha = sha256_hex(&pdf_bytes);

    let (shared_proj_id, shared_wrt_id, shared_att_id) = {
        let mut mdb = mentor_cell.borrow_mut();
        let proj = mdb
            .create_project(&NewProjectInput {
                short_code: "J1".to_string(),
                title: "明清江南市镇赋役制度与基层治理研究".to_string(),
                category: "国家社科基金重点项目".to_string(),
                level: "国家级".to_string(),
                status: "在研".to_string(),
                visibility: Visibility::LabShared,
                ..Default::default()
            })
            .expect("create shared project");
        mdb.add_project_subtask(&proj.id, "整理松江府碑刻档案汇编", Some("2027-03-15"))
            .expect("add subtask");

        let wrt = mdb
            .create_writing(&NewWritingInput {
                short_code: "P1".to_string(),
                title: "清代江南粮长制演变考论".to_string(),
                writing_type: WritingType::JournalPaper,
                status: "初稿撰写".to_string(),
                target_words: 20000,
                current_words: 8500,
                visibility: Visibility::LabShared,
                ..Default::default()
            })
            .expect("create shared writing");
        mdb.add_submission_round(
            &wrt.id,
            &NewSubmissionRoundInput {
                journal_name: "历史研究".to_string(),
                submitted_at: Some("2026-12-01".to_string()),
                review_stage: "初审".to_string(),
                result: "审稿中".to_string(),
                ..Default::default()
            },
        )
        .expect("add submission round");
        mdb.append_topic_note(
            "writing",
            &wrt.id,
            "核心论点与学术史对话",
            "需补充乾隆朝奏折档案对江南折银比例的印证",
        )
        .expect("append mentor topic note");

        let att = mdb
            .attach_file_bytes(
                &mentor_paths,
                "project",
                &proj.id,
                "国社科重点课题申报书定稿.pdf",
                "application/pdf",
                "proposal",
                &pdf_bytes,
                None,
                None,
            )
            .expect("attach shared pdf");

        (proj.id, wrt.id, att.id)
    };

    let mentor_push_rep = client
        .sync_group_once(&mentor_cell, &mentor_paths, &created_grp.id)
        .await
        .expect("mentor pushes shared project, writing, and R2 attachment");
    assert_eq!(mentor_push_rep.r2_uploaded_count, 1);
    assert!(mentor_push_rep.pushed_count >= 5);
    assert_eq!(relay.total_r2_objects(), 1);
    assert_eq!(mentor_cell.borrow().count_sync_outbox().unwrap(), 0);

    // 学生端增量拉取：收到共享课题（含子任务）、共享稿件（含投稿轮次与话题流）、共享附件元数据（未下载前本地未缓存）
    let stu_pull_rep = client
        .sync_group_once(&student_cell, &student_paths, &stu_grp.id)
        .await
        .expect("student pulls shared data");
    assert!(stu_pull_rep.pulled_entries_count >= 5);

    {
        let sdb = student_cell.borrow();
        let stu_projects = sdb.list_projects().unwrap();
        assert_eq!(
            stu_projects.len(),
            1,
            "学生端仅应看到 1 项共享课题，绝无导师私密课题"
        );
        assert_eq!(stu_projects[0].id, shared_proj_id);
        assert_eq!(
            sdb.list_project_subtasks(&shared_proj_id).unwrap().len(),
            1
        );

        let stu_writings = sdb.list_writings().unwrap();
        assert_eq!(stu_writings.len(), 1);
        assert_eq!(stu_writings[0].current_words, 8500);
        assert_eq!(
            sdb.list_submission_rounds(&shared_wrt_id).unwrap()[0].journal_tier_snapshot,
            "顶级"
        );
        assert_eq!(
            sdb.list_topic_note_groups("writing", &shared_wrt_id)
                .unwrap()
                .len(),
            1
        );

        let stu_att = sdb.get_attachment(&student_paths, &shared_att_id).unwrap();
        assert!(!stu_att.is_cached_locally, "按需下载前不应预占学生本机空间");
        assert_eq!(stu_att.sha256, expected_pdf_sha);
    }

    // 学生端点击按需下载 R2 附件并校验 SHA-256 落盘缓存
    let cached_att = client
        .download_and_cache_attachment(&student_cell, &student_paths, &shared_att_id)
        .await
        .expect("student downloads R2 attachment");
    assert!(cached_att.is_cached_locally);
    let disk_bytes = fs::read(&cached_att.storage_path).expect("read cached R2 attachment");
    assert_eq!(disk_bytes, pdf_bytes);

    // 学生端回写：推进共享稿件字数至 14,200 字并追加学生思考笔记 -> 同步回导师端
    {
        let mut sdb = student_cell.borrow_mut();
        let existing_w = sdb.get_writing_including_deleted(&shared_wrt_id).unwrap();
        sdb.update_writing(
            &shared_wrt_id,
            &NewWritingInput {
                short_code: existing_w.short_code,
                title: existing_w.title,
                subtitle: existing_w.subtitle,
                writing_type: existing_w.writing_type,
                status: existing_w.status,
                language: existing_w.language,
                target_words: existing_w.target_words,
                current_words: 14200,
                co_authors: existing_w.co_authors,
                funding_links: existing_w.funding_links,
                abstract_draft: existing_w.abstract_draft,
                current_blocker: existing_w.current_blocker,
                next_action: "已完成第二节史料长编".to_string(),
                internal_target_date: existing_w.internal_target_date,
                official_deadline: existing_w.official_deadline,
                type_meta: existing_w.type_meta,
                research_line: existing_w.research_line,
                is_active_focus: false,
                estimated_weeks: existing_w.estimated_weeks,
                assessment_points: existing_w.assessment_points,
                points_confirmed: existing_w.points_confirmed,
                related_codes: existing_w.related_codes,
                venue_tier_note: existing_w.venue_tier_note,
                events: existing_w.events,
                visibility: existing_w.visibility,
            },
        )
        .expect("student updates writing words");
        sdb.append_topic_note(
            "writing",
            &shared_wrt_id,
            "一手史料与数据补充",
            "已核对上海图书馆藏嘉庆《松江府志》卷二十八田赋卷原文",
        )
        .expect("student appends topic note");
    }

    client
        .sync_group_once(&student_cell, &student_paths, &stu_grp.id)
        .await
        .expect("student pushes writing progress");
    client
        .sync_group_once(&mentor_cell, &mentor_paths, &created_grp.id)
        .await
        .expect("mentor pulls student progress");

    {
        let mdb = mentor_cell.borrow();
        let updated_w = mdb.get_writing_including_deleted(&shared_wrt_id).unwrap();
        assert_eq!(updated_w.current_words, 14200);
        assert_eq!(updated_w.next_action, "已完成第二节史料长编");
        let note_groups = mdb
            .list_topic_note_groups("writing", &shared_wrt_id)
            .unwrap();
        assert_eq!(note_groups.len(), 2, "导师与学生的两条不同话题想法流无冲突合并");
    }

    // =========================================================================
    // 4. `faculty_only` 服务端角色强过滤验证（合作教师可见，研究生端完全隔离）
    // =========================================================================
    let fac_only_proj_id = {
        let mut mdb = mentor_cell.borrow_mut();
        let fp = mdb
            .create_project(&NewProjectInput {
                short_code: "JF1".to_string(),
                title: "【仅教师可见】课题组劳务费绩效分配与年度评优方案".to_string(),
                visibility: Visibility::FacultyOnly,
                ..Default::default()
            })
            .expect("create faculty_only project");
        fp.id
    };

    client
        .sync_group_once(&mentor_cell, &mentor_paths, &created_grp.id)
        .await
        .expect("mentor pushes faculty_only project");

    // 合作教师端拉取：应当收到共享课题 + faculty_only 课题（共 2 项）
    client
        .sync_group_once(&coadvisor_cell, &coadvisor_paths, &fac_grp.id)
        .await
        .expect("coadvisor pulls");
    assert!(coadvisor_cell
        .borrow()
        .list_projects()
        .unwrap()
        .iter()
        .any(|p| p.id == fac_only_proj_id));

    // 学生端拉取：服务端必须过滤掉 faculty_only，学生端绝不能出现该记录！
    client
        .sync_group_once(&student_cell, &student_paths, &stu_grp.id)
        .await
        .expect("student pulls after faculty_only");
    assert!(
        !student_cell
            .borrow()
            .list_projects()
            .unwrap()
            .iter()
            .any(|p| p.id == fac_only_proj_id),
        "学生端严禁收到 faculty_only 记录"
    );

    // 学生若尝试越权推送 faculty_only 记录，服务端必须以 403 拒绝
    {
        student_cell
            .borrow_mut()
            .create_idea(&NewIdeaInput {
                title: "学生越权尝试写入教师专属记录".to_string(),
                visibility: Visibility::FacultyOnly,
                ..Default::default()
            })
            .expect("create local idea");
    }
    let forbidden = client
        .sync_group_once(&student_cell, &student_paths, &stu_grp.id)
        .await;
    match forbidden {
        Err(SyncError::RemoteHttp { status: 403, .. }) => {}
        other => panic!("期望服务端返回 403 Forbidden，实际: {other:?}"),
    }
    // 清理学生端越权测试残留的 outbox 帧以便后续测试
    let bad_seqs: Vec<folio_core::SyncPushAckItem> = student_cell
        .borrow()
        .list_sync_outbox()
        .unwrap()
        .into_iter()
        .map(|m| folio_core::SyncPushAckItem {
            local_seq: m.seq,
            remote_seq: 0,
        })
        .collect();
    student_cell
        .borrow()
        .ack_pushed_outbox(&stu_grp.id, &bad_seqs)
        .unwrap();

    // =========================================================================
    // 5. 断网离线积压 -> 状态指示灯切换 -> 网络恢复后自动顺序重放补推
    // =========================================================================
    relay.set_offline(true);

    let offline_idea_id = {
        let mut mdb = mentor_cell.borrow_mut();
        let idea = mdb
            .create_idea(&NewIdeaInput {
                title: "断网高铁途中记录的课题组共享新选题".to_string(),
                visibility: Visibility::LabShared,
                ..Default::default()
            })
            .expect("create idea while offline");
        idea.id
    };

    let offline_attempt = client
        .sync_group_once(&mentor_cell, &mentor_paths, &created_grp.id)
        .await;
    assert!(offline_attempt.is_err(), "断网期间同步应报错并保留本地队列");
    {
        let mdb = mentor_cell.borrow();
        assert_eq!(mdb.count_sync_outbox().unwrap(), 1);
        let status = mdb.sync_status_summary(false).unwrap();
        assert_eq!(status.badge, SyncBadgeKind::OfflineRetry);
    }

    // 恢复网络连通，再次触发同步自动清空积压队列并同步至学生端
    relay.set_offline(false);
    let flush_rep = client
        .sync_group_once(&mentor_cell, &mentor_paths, &created_grp.id)
        .await
        .expect("reconnect auto-flush succeeds");
    assert_eq!(flush_rep.pushed_count, 1);
    assert_eq!(
        mentor_cell
            .borrow()
            .sync_status_summary(false)
            .unwrap()
            .badge,
        SyncBadgeKind::Synced
    );

    client
        .sync_group_once(&student_cell, &student_paths, &stu_grp.id)
        .await
        .expect("student pulls flushed offline idea");
    assert!(student_cell
        .borrow()
        .list_ideas()
        .unwrap()
        .iter()
        .any(|i| i.id == offline_idea_id));

    // =========================================================================
    // 6. 可见性降级（共享改私密 `LabShared -> Private`）撤回墓碑 (`TombstoneRevoke`) 验证
    // =========================================================================
    {
        let mut mdb = mentor_cell.borrow_mut();
        let p = mdb.get_project_including_deleted(&shared_proj_id).unwrap();
        mdb.update_project(
            &shared_proj_id,
            &NewProjectInput {
                short_code: p.short_code,
                title: p.title,
                approval_number: p.approval_number,
                category: p.category,
                level: p.level,
                discipline: p.discipline,
                status: p.status,
                proposal_year: p.proposal_year,
                start_date: p.start_date,
                official_end_date: p.official_end_date,
                core_question: p.core_question,
                framework_summary: p.framework_summary,
                expected_output_form: p.expected_output_form,
                exemption_rule_note: p.exemption_rule_note,
                closing_requirements: p.closing_requirements,
                funding_overview: p.funding_overview,
                members: p.members,
                research_line: p.research_line,
                assessment_points: p.assessment_points,
                points_confirmed: p.points_confirmed,
                related_codes: p.related_codes,
                events: p.events,
                visibility: Visibility::Private,
            },
        )
        .expect("downgrade shared project to private");
    }

    client
        .sync_group_once(&mentor_cell, &mentor_paths, &created_grp.id)
        .await
        .expect("mentor pushes tombstone_revoke");

    // 导师本机仍完整保留该私密课题
    assert_eq!(
        mentor_cell
            .borrow()
            .get_project_including_deleted(&shared_proj_id)
            .unwrap()
            .visibility,
        Visibility::Private
    );

    // 学生端拉取到 TombstoneRevoke 后，本地 SQLite 自动清理该课题副本并记录审计日志
    let revoke_rep = client
        .sync_group_once(&student_cell, &student_paths, &stu_grp.id)
        .await
        .expect("student pulls tombstone_revoke");
    assert_eq!(revoke_rep.revoked_count, 1);
    assert!(
        student_cell.borrow().list_projects().unwrap().is_empty(),
        "队友端拉取到撤回墓碑后必须自动清理本地副本"
    );
    assert!(student_cell
        .borrow()
        .list_audit_logs(10)
        .unwrap()
        .iter()
        .any(|a| a.action == "tombstone_revoke" && a.entity_id == shared_proj_id));

    let _ = fs::remove_dir_all(mentor_dir);
    let _ = fs::remove_dir_all(student_dir);
    let _ = fs::remove_dir_all(coadvisor_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn milestone3_live_wrangler_workerd_d1_and_r2_verification() {
    let Ok(worker_url) = std::env::var("FOLIO_LIVE_WORKER_URL") else {
        // 未指定外部 wrangler dev 实例时跳过（常态 CI 由上方内置同构中继覆盖）
        return;
    };

    let mentor_dir = std::path::PathBuf::from("/tmp/folio-live-mentor");
    let student_dir = std::path::PathBuf::from("/tmp/folio-live-student");
    let _ = fs::remove_dir_all(&mentor_dir);
    let _ = fs::remove_dir_all(&student_dir);

    let (mentor_db, mentor_paths) =
        FolioDb::open_with_paths(Some(mentor_dir)).expect("open live mentor db");
    mentor_db
        .update_scholar_profile(
            "王教授",
            "faculty",
            "教授 / 博导",
            "历史学博士",
            "示例大学社会科学学院",
            "江南区域社会经济史",
        )
        .unwrap();

    let (student_db, student_paths) =
        FolioDb::open_with_paths(Some(student_dir)).expect("open live student db");
    student_db
        .update_scholar_profile(
            "张同学",
            "student",
            "2025级博士生",
            "在读博士",
            "示例大学社会科学学院",
            "明清市镇赋役史",
        )
        .unwrap();

    let mentor_cell = RefCell::new(mentor_db);
    let student_cell = RefCell::new(student_db);
    let client = FolioSyncClient::default();

    // 1. 校验真实 Cloudflare Workers-rs WASM 运行时健康检查
    let health = client.check_health(&worker_url).await.expect("wrangler health");
    assert_eq!(health["runtime"], "cloudflare-workers-rs");

    // 2. 导师端在真实 D1 中创建课题组，学生端凭邀请码加入
    let (grp, invs) = client
        .create_group_and_persist(
            &mentor_cell,
            &worker_url,
            "江南区域社会史课题组",
            "JNHIST",
            "Cloudflare Worker (workers-rs) + D1 + R2 实测课题组",
            "zot-lab-2026",
        )
        .await
        .expect("wrangler create group");

    let stu_code = invs
        .iter()
        .find(|i| i.target_role == GroupRole::Student)
        .unwrap()
        .code
        .clone();

    let (stu_grp, _) = client
        .join_group_and_persist(&student_cell, &student_paths, &worker_url, &stu_code)
        .await
        .expect("wrangler student join");
    assert_eq!(stu_grp.id, grp.id);

    // 3. 导师端创建私密课题（零外发）、faculty_only 课题（学生过滤）、lab_shared 课题+稿件+R2 PDF 附件
    let pdf_payload =
        b"%PDF-1.7\nCloudflare R2 Live Binary Proposal Attachment Verified\n%%EOF".to_vec();
    let (shared_proj_id, shared_wrt_id, shared_att_id) = {
        let mut mdb = mentor_cell.borrow_mut();
        mdb.create_project(&NewProjectInput {
            short_code: "JP0".to_string(),
            title: "【导师本机私密】未公开重大课题构想".to_string(),
            visibility: Visibility::Private,
            ..Default::default()
        })
        .unwrap();

        mdb.create_project(&NewProjectInput {
            short_code: "JF1".to_string(),
            title: "【仅教师可见】助研津贴核发明细".to_string(),
            visibility: Visibility::FacultyOnly,
            ..Default::default()
        })
        .unwrap();

        let sp = mdb
            .create_project(&NewProjectInput {
                short_code: "J1".to_string(),
                title: "明清江南市镇赋役制度与基层治理研究".to_string(),
                approval_number: "26AZS018".to_string(),
                category: "国家社科基金重点项目".to_string(),
                level: "国家级".to_string(),
                status: "在研".to_string(),
                visibility: Visibility::LabShared,
                ..Default::default()
            })
            .unwrap();

        let sw = mdb
            .create_writing(&NewWritingInput {
                short_code: "P1".to_string(),
                title: "清代江南粮长制演变与基层赋役共同体考论".to_string(),
                writing_type: WritingType::JournalPaper,
                status: "初稿撰写".to_string(),
                target_words: 22000,
                current_words: 11500,
                visibility: Visibility::LabShared,
                ..Default::default()
            })
            .unwrap();

        let att = mdb
            .attach_file_bytes(
                &mentor_paths,
                "project",
                &sp.id,
                "26AZS018_国社科重点申报书定稿.pdf",
                "application/pdf",
                "proposal",
                &pdf_payload,
                None,
                None,
            )
            .unwrap();

        (sp.id, sw.id, att.id)
    };

    let push_rep = client
        .sync_group_once(&mentor_cell, &mentor_paths, &grp.id)
        .await
        .expect("wrangler mentor push + R2 put");
    assert_eq!(push_rep.r2_uploaded_count, 1);
    assert_eq!(push_rep.pushed_count, 4); // JF1 + J1 + P1 + attachment (JP0 private 零外发!)

    // 4. 学生端从真实 D1 拉取（自动过滤掉 JF1 faculty_only），并从真实 R2 下载 PDF 附件校验 SHA-256
    let pull_rep = client
        .sync_group_once(&student_cell, &student_paths, &stu_grp.id)
        .await
        .expect("wrangler student pull");
    assert_eq!(pull_rep.pulled_entries_count, 3); // J1 + P1 + attachment (无 JF1!)

    {
        let sdb = student_cell.borrow();
        let projs = sdb.list_projects().unwrap();
        assert_eq!(projs.len(), 1);
        assert_eq!(projs[0].id, shared_proj_id);
        let att_before = sdb.get_attachment(&student_paths, &shared_att_id).unwrap();
        assert!(!att_before.is_cached_locally);
    }

    let cached = client
        .download_and_cache_attachment(&student_cell, &student_paths, &shared_att_id)
        .await
        .expect("wrangler R2 download");
    assert!(cached.is_cached_locally);
    assert_eq!(fs::read(&cached.storage_path).unwrap(), pdf_payload);

    // 5. 学生端反向推送稿件字数进度（16,800 字）-> 导师端秒级拉取一致
    {
        let mut sdb = student_cell.borrow_mut();
        let w = sdb.get_writing_including_deleted(&shared_wrt_id).unwrap();
        sdb.update_writing(
            &shared_wrt_id,
            &NewWritingInput {
                short_code: w.short_code,
                title: w.title,
                subtitle: w.subtitle,
                writing_type: w.writing_type,
                status: "初稿完成待审阅".to_string(),
                language: w.language,
                target_words: w.target_words,
                current_words: 16800,
                co_authors: w.co_authors,
                funding_links: w.funding_links,
                abstract_draft: w.abstract_draft,
                current_blocker: w.current_blocker,
                next_action: "请王老师审阅第三节结论".to_string(),
                internal_target_date: w.internal_target_date,
                official_deadline: w.official_deadline,
                type_meta: w.type_meta,
                research_line: w.research_line,
                is_active_focus: false,
                estimated_weeks: w.estimated_weeks,
                assessment_points: w.assessment_points,
                points_confirmed: w.points_confirmed,
                related_codes: w.related_codes,
                venue_tier_note: w.venue_tier_note,
                events: w.events,
                visibility: w.visibility,
            },
        )
        .unwrap();
    }

    client
        .sync_group_once(&student_cell, &student_paths, &stu_grp.id)
        .await
        .expect("wrangler student push back");
    client
        .sync_group_once(&mentor_cell, &mentor_paths, &grp.id)
        .await
        .expect("wrangler mentor pull student edit");

    // 刷新两边成员名册快照以便桌面 GUI 直接展示双成员
    let _ = client.refresh_group_overview(&mentor_cell, &grp.id).await;
    let _ = client.refresh_group_overview(&student_cell, &stu_grp.id).await;

    let mentor_w = mentor_cell
        .borrow()
        .get_writing_including_deleted(&shared_wrt_id)
        .unwrap();
    assert_eq!(mentor_w.current_words, 16800);
    assert_eq!(mentor_w.status, "初稿完成待审阅");
}
