use std::cell::RefCell;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use folio_core::{
    parse_crossref_works_json, parse_rss_or_atom_xml, DeadlineType, GroupRole,
    HolidayAdjustmentRule, NewCourseInput, NewFeedSourceInput, NewStudentInput, NewTodoInput,
    TodoPriority, Visibility, ZoteroConfig,
};
use folio_db::FolioDb;
use folio_mcp::{dispatch_mcp_tool_call, start_http_loopback_mcp_server};
use folio_sync_client::{FolioSyncClient, SyncRetryPolicy};
use folio_worker::native_relay::LocalCloudRelayServer;
use rmcp::model::JsonObject;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use uuid::Uuid;

fn temp_dir_for(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("folio-m4-e2e-{tag}-{}", Uuid::new_v4().simple()))
}

fn find_or_build_folio_desktop_bin() -> PathBuf {
    let exe_name = if cfg!(windows) {
        "folio-desktop.exe"
    } else {
        "folio-desktop"
    };
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root");
    let candidate = workspace_root.join("target").join("debug").join(exe_name);
    if candidate.exists() {
        return candidate;
    }
    let status = std::process::Command::new("cargo")
        .args(["build", "-p", "folio-desktop"])
        .current_dir(workspace_root)
        .status()
        .expect("run cargo build -p folio-desktop");
    assert!(status.success(), "folio-desktop binary build failed");
    assert!(
        candidate.exists(),
        "folio-desktop binary missing at {}",
        candidate.display()
    );
    candidate
}

fn obj_args(val: Value) -> JsonObject {
    match val {
        Value::Object(m) => m,
        _ => JsonObject::default(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn milestone4_stdio_mcp_43_tools_and_automatic_cloud_group_sync() {
    let relay = LocalCloudRelayServer::start()
        .await
        .expect("start local cloudflare D1+R2 relay");
    let worker_url = relay.base_url();

    let mentor_dir = temp_dir_for("stdio-mentor");
    let student_dir = temp_dir_for("stdio-student");

    let (mentor_db, mentor_paths) =
        FolioDb::open_with_paths(Some(mentor_dir.clone())).expect("open mentor db");
    mentor_db
        .update_scholar_profile(
            "王教授",
            "faculty",
            "教授",
            "博士",
            "示例高校",
            "数字贸易与区域治理",
        )
        .expect("mentor profile");
    let (student_db, student_paths) =
        FolioDb::open_with_paths(Some(student_dir.clone())).expect("open student db");
    student_db
        .update_scholar_profile(
            "李博士生",
            "student",
            "博士研究生",
            "在读博士",
            "示例高校",
            "国际政治经济学",
        )
        .expect("student profile");

    let sync_client = FolioSyncClient::new(SyncRetryPolicy {
        max_attempts: 2,
        base_delay_ms: 30,
        request_timeout: Duration::from_secs(5),
    });

    let mentor_cell = RefCell::new(mentor_db);
    let student_cell = RefCell::new(student_db);

    let (grp, _) = sync_client
        .create_group_and_persist(
            &mentor_cell,
            &worker_url,
            "数字人文与社会治理课题组",
            "DG-2026",
            "MCP 自动云协同验证组",
            "",
        )
        .await
        .expect("create cloud group");
    let invite = sync_client
        .create_group_invitation(&mentor_cell, &grp.id, GroupRole::Student, 5)
        .await
        .expect("create invite");
    sync_client
        .join_group_and_persist(&student_cell, &student_paths, &worker_url, &invite.code)
        .await
        .expect("student join group");
    // 释放导师端连接句柄以便子进程 `--mcp-stdio` 独占或 WAL 并发读写
    drop(mentor_cell);
    drop(mentor_paths);

    // 启动真实子进程 `folio-desktop --mcp-stdio --data-dir <mentor_dir>`
    let bin = find_or_build_folio_desktop_bin();
    let mut child = Command::new(&bin)
        .arg("--mcp-stdio")
        .arg("--data-dir")
        .arg(&mentor_dir)
        .env("FOLIO_DISABLE_OS_NOTIFY", "1")
        .env("FOLIO_NO_TRAY", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn folio-desktop --mcp-stdio");

    let mut child_in = child.stdin.take().expect("child stdin");
    let mut child_out = BufReader::new(child.stdout.take().expect("child stdout")).lines();

    async fn send_rpc(
        stdin: &mut tokio::process::ChildStdin,
        stdout: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
        msg: Value,
    ) -> Value {
        let mut line = serde_json::to_string(&msg).unwrap();
        line.push('\n');
        stdin.write_all(line.as_bytes()).await.unwrap();
        stdin.flush().await.unwrap();
        let resp_line = tokio::time::timeout(Duration::from_secs(10), stdout.next_line())
            .await
            .expect("stdio rpc timeout")
            .expect("stdio io")
            .expect("stdio eof");
        serde_json::from_str(&resp_line).expect("stdout must contain pure JSON-RPC frame")
    }

    // 1. MCP Initialize 握手
    let init_resp = send_rpc(
        &mut child_in,
        &mut child_out,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "claude-code-e2e", "version": "1.0.0" }
            }
        }),
    )
    .await;
    assert_eq!(
        init_resp["result"]["serverInfo"]["name"].as_str(),
        Some("folio-mcp")
    );

    let mut notif = serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    }))
    .unwrap();
    notif.push('\n');
    child_in.write_all(notif.as_bytes()).await.unwrap();
    child_in.flush().await.unwrap();

    // 2. tools/list 必须完整暴露 43 项科研与治理工具
    let list_resp = send_rpc(
        &mut child_in,
        &mut child_out,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list",
            "params": {}
        }),
    )
    .await;
    let tools_arr = list_resp["result"]["tools"]
        .as_array()
        .expect("tools array");
    assert_eq!(
        tools_arr.len(),
        43,
        "Expected exact 43 MCP tools parity, got {}",
        tools_arr.len()
    );

    // 3. 调用离线校定 2025 期刊检索工具
    let j_resp = send_rpc(
        &mut child_in,
        &mut child_out,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "search_journal_directory",
                "arguments": { "index": "校定目录", "tier": "顶尖期刊" }
            }
        }),
    )
    .await;
    let j_struct = &j_resp["result"]["structuredContent"];
    assert_eq!(j_struct["count"].as_u64(), Some(1));
    assert_eq!(
        j_struct["journals"][0]["name"].as_str(),
        Some("中国社会科学")
    );

    // 4. 通过 MCP 创建课题组共享项目（验证写后自动触发 Cloudflare D1 OpLog Push！）
    let p_resp = send_rpc(
        &mut child_in,
        &mut child_out,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "create_or_update_project",
                "arguments": {
                    "shortCode": "P-MCP1",
                    "title": "国家社科重点：AI辅助地方文献整理与知识图谱",
                    "level": "国家级",
                    "visibility": "lab_shared"
                }
            }
        }),
    )
    .await;
    let created_pid = p_resp["result"]["structuredContent"]["project"]["id"]
        .as_str()
        .expect("created project id")
        .to_string();

    // 5. 通过 MCP 创建课题组例会、写入纪要行动项、一键提取双轨待办并挂载 Zotero 文献
    let m_resp = send_rpc(
        &mut child_in,
        &mut child_out,
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "create_or_update_meeting",
                "arguments": {
                    "title": "第 18 期课题组双周组会",
                    "meetingType": "lab_meeting",
                    "location": "中心校区人文楼 402",
                    "visibility": "lab_shared"
                }
            }
        }),
    )
    .await;
    let created_mid = m_resp["result"]["structuredContent"]["meeting"]["id"]
        .as_str()
        .expect("created meeting id")
        .to_string();

    let _ = send_rpc(
        &mut child_in,
        &mut child_out,
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "create_meeting_minutes",
                "arguments": {
                    "meetingId": created_mid,
                    "minutes": "确立清代江南契约文书数字化标注规范，下周五前提交首批样本。",
                    "actionItems": [
                        { "title": "提交清代契约文书 50 份标注样本", "assigneeName": "李博士生", "dueDate": "2026-12-20" },
                        { "title": "核对 Zotero 群组文献库引文元数据", "assigneeName": "王教授", "dueDate": "2026-12-22" }
                    ]
                }
            }
        }),
    )
    .await;

    let ext_resp = send_rpc(
        &mut child_in,
        &mut child_out,
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "extract_meeting_todos",
                "arguments": { "meetingId": created_mid }
            }
        }),
    )
    .await;
    assert_eq!(
        ext_resp["result"]["structuredContent"]["extractedCount"].as_u64(),
        Some(2)
    );

    let zot_resp = send_rpc(
        &mut child_in,
        &mut child_out,
        json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": {
                "name": "link_zotero_item",
                "arguments": {
                    "entityType": "meeting",
                    "entityId": created_mid,
                    "zoteroKey": "ABCD8899",
                    "title": "明清江南市镇社会经济史料汇编",
                    "authors": "樊树志",
                    "year": "2024"
                }
            }
        }),
    )
    .await;
    assert_eq!(
        zot_resp["result"]["structuredContent"]["desktopUri"].as_str(),
        Some("zotero://select/library/items/ABCD8899")
    );

    // 关闭 stdin 让 `--mcp-stdio` 优雅退出
    drop(child_in);
    let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;

    // 6. 验证学生端无需导师手动点击同步，直接 Pull 即可收到 Claude Code 通过 MCP 写入的全部共享课题、组会纪要、待办与 Zotero 文献！
    for res in sync_client
        .sync_all_connected_groups(&student_cell, &student_paths)
        .await
    {
        res.expect("student pull from cloud relay");
    }

    let stu_db = student_cell.borrow();
    let stu_projects = stu_db.list_projects().unwrap();
    assert!(
        stu_projects.iter().any(|p| p.id == created_pid),
        "Student must receive MCP-created shared project automatically"
    );
    let stu_meetings = stu_db.list_meetings().unwrap();
    let pulled_mtg = stu_meetings
        .iter()
        .find(|m| m.id == created_mid)
        .expect("Student must receive MCP-created shared meeting");
    assert!(pulled_mtg.minutes.contains("契约文书数字化"));
    assert_eq!(pulled_mtg.action_items.len(), 2);

    let stu_todos = stu_db.list_todos(true).unwrap();
    assert_eq!(
        stu_todos.len(),
        2,
        "Student must receive 2 meeting action todos"
    );

    let stu_zlinks = stu_db
        .list_zotero_links(Some("meeting"), Some(&created_mid))
        .unwrap();
    assert_eq!(stu_zlinks.len(), 1);
    assert_eq!(stu_zlinks[0].zotero_key, "ABCD8899");
    drop(stu_db);

    let _ = std::fs::remove_dir_all(&mentor_dir);
    let _ = std::fs::remove_dir_all(&student_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn milestone4_http_loopback_bearer_governance_and_high_risk_approval_closed_loop() {
    std::env::set_var("FOLIO_DISABLE_OS_NOTIFY", "1");

    let relay = LocalCloudRelayServer::start().await.expect("start relay");
    let worker_url = relay.base_url();

    let mentor_dir = temp_dir_for("http-mentor");
    let student_dir = temp_dir_for("http-student");

    let (mentor_db, mentor_paths) =
        FolioDb::open_with_paths(Some(mentor_dir.clone())).expect("mentor db");
    let (student_db, student_paths) =
        FolioDb::open_with_paths(Some(student_dir.clone())).expect("student db");

    let sync_client = FolioSyncClient::default();
    let mentor_cell = RefCell::new(mentor_db);
    let student_cell = RefCell::new(student_db);

    let (grp, _) = sync_client
        .create_group_and_persist(&mentor_cell, &worker_url, "MCP审批测试课题组", "", "", "")
        .await
        .unwrap();
    let inv = sync_client
        .create_group_invitation(&mentor_cell, &grp.id, GroupRole::Student, 5)
        .await
        .unwrap();
    sync_client
        .join_group_and_persist(&student_cell, &student_paths, &worker_url, &inv.code)
        .await
        .unwrap();

    // 启动嵌入式 HTTP Loopback MCP Server
    let handle = start_http_loopback_mcp_server(Some(mentor_dir.clone()), "127.0.0.1:0")
        .await
        .expect("start loopback mcp");
    let endpoint = handle.endpoint_url();
    let http = reqwest::Client::new();

    // 健康检查断言 43 项工具就绪
    let health: Value = http
        .get(&endpoint)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["status"].as_str(), Some("ok"));
    assert_eq!(health["toolsCount"].as_u64(), Some(43));

    // 签发 wsk_ 访问令牌后，未携带 Bearer Token 的请求必须返回 401
    let (tok_rec, raw_token) = mentor_cell
        .borrow()
        .create_mcp_token(
            "Cursor Loopback Agent",
            &["read".to_string(), "write".to_string()],
            Some(30),
        )
        .expect("mint mcp token");
    assert!(raw_token.starts_with("wsk_"));

    let unauth_resp = http
        .post(&endpoint)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth_resp.status().as_u16(), 401);

    // 携带合法 Bearer Token 创建一条个人私密课题
    let create_priv: Value = http
        .post(&endpoint)
        .bearer_auth(&raw_token)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "create_or_update_project",
                "arguments": {
                    "title": "个人高度私密国家社科申报草稿",
                    "visibility": "private"
                }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let priv_pid = create_priv["result"]["structuredContent"]["project"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // MCP 尝试将既有私密课题改为课题组共享 (private -> lab_shared)：必须被高危治理层拦截挂起！
    let risky_resp: Value = http
        .post(&endpoint)
        .bearer_auth(&raw_token)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "create_or_update_project",
                "arguments": {
                    "projectId": priv_pid,
                    "title": "个人高度私密国家社科申报草稿（拟公开）",
                    "visibility": "lab_shared"
                }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let risky_body = &risky_resp["result"]["structuredContent"];
    assert_eq!(risky_body["requiresApproval"].as_bool(), Some(true));
    let pending_id = risky_body["pendingAction"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // 审批前：本机数据库内该课题仍保持 Private，且学生端拉取不到任何泄露记录
    assert_eq!(
        mentor_cell.borrow().count_pending_mcp_actions().unwrap(),
        1
    );
    assert_eq!(
        mentor_cell
            .borrow()
            .get_project_including_deleted(&priv_pid)
            .unwrap()
            .visibility,
        Visibility::Private
    );
    for r in sync_client
        .sync_all_connected_groups(&student_cell, &student_paths)
        .await
    {
        r.unwrap();
    }
    assert!(student_cell.borrow().list_projects().unwrap().is_empty());

    // 模拟学者在桌面客户端顶栏点击「✓ 批准并执行」并触发增量同步
    let approved = mentor_cell
        .borrow_mut()
        .approve_mcp_pending_action(&pending_id)
        .expect("approve pending mcp action");
    assert_eq!(approved.status, "approved");
    assert_eq!(
        mentor_cell.borrow().count_pending_mcp_actions().unwrap(),
        0
    );

    for r in sync_client
        .sync_all_connected_groups(&mentor_cell, &mentor_paths)
        .await
    {
        r.unwrap();
    }
    for r in sync_client
        .sync_all_connected_groups(&student_cell, &student_paths)
        .await
    {
        r.unwrap();
    }

    let stu_projs = student_cell.borrow().list_projects().unwrap();
    assert_eq!(stu_projs.len(), 1);
    assert_eq!(stu_projs[0].id, priv_pid);

    // 吊销令牌后再次调用必须立即返回 401
    mentor_cell
        .borrow()
        .revoke_mcp_token(&tok_rec.id)
        .expect("revoke mcp token");
    let revoked_resp = http
        .post(&endpoint)
        .bearer_auth(&raw_token)
        .json(&json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" }))
        .send()
        .await
        .unwrap();
    assert_eq!(revoked_resp.status().as_u16(), 401);

    handle.stop();
    let _ = std::fs::remove_dir_all(&mentor_dir);
    let _ = std::fs::remove_dir_all(&student_dir);
}

#[tokio::test]
async fn milestone4_retained_peripheral_modules_and_deadline_alerts_verification() {
    std::env::set_var("FOLIO_DISABLE_OS_NOTIFY", "1");
    let dir = temp_dir_for("peripherals");
    let (mut db, _paths) = FolioDb::open_with_paths(Some(dir.clone())).expect("open db");

    // 1. 保留外围模块 1：学期排课、单双周、节假日停课与调休补课推算 + 研究生 8 阶段培养档案
    let sem = db
        .create_semester("2026-2027 第一学期", "2026-09-07", 18, true)
        .expect("create semester");
    let crs_wed = db
        .create_course(&NewCourseInput {
            semester_id: sem.id.clone(),
            name: "国际政治经济学专题".to_string(),
            course_code: "POLI501".to_string(),
            target_audience: "硕士研究生".to_string(),
            course_type: "学位核心课".to_string(),
            credits: 3.0,
            total_hours: 48,
            start_week: 1,
            end_week: 16,
            week_parity: "odd".to_string(), // 仅单周周三授课
            weekday: 3,
            time_slot: "14:00-16:35".to_string(),
            classroom: "文科楼 305".to_string(),
            instructors_text: "王教授".to_string(),
            assessment_method: "文献述评 40% + 期末研究设计 60%".to_string(),
            zotero_collection_key: String::new(),
            visibility: Visibility::Private,
        })
        .expect("create odd-week wednesday course");

    db.upsert_course_session(
        &crs_wed.id,
        1,
        "导论：开放经济政治学分析框架",
        "Lake (2009) OEP",
        "研究生课堂讨论热烈",
    )
    .expect("upsert course session");

    // 第 1 周周三 (2026-09-09) 单周应排课；第 2 周周三 (2026-09-16) 双周无课
    let wk1_wed = db.semester_schedule_for_date("2026-09-09").unwrap();
    assert_eq!(wk1_wed.week_number, Some(1));
    assert_eq!(wk1_wed.courses_today.len(), 1);
    let wk2_wed = db.semester_schedule_for_date("2026-09-16").unwrap();
    assert_eq!(wk2_wed.week_number, Some(2));
    assert!(wk2_wed.courses_today.is_empty());

    // 国庆法定节假日停课 (2026-10-07 为第 5 周周三，原本单周有课，停课后为 0 门)
    db.add_semester_adjustment(
        &sem.id,
        HolidayAdjustmentRule {
            date: "2026-10-07".to_string(),
            kind: "holiday_off".to_string(),
            label: "国庆法定假日停课".to_string(),
            makeup_weekday: None,
            makeup_week_number: None,
        },
    )
    .unwrap();
    let holiday_sched = db.semester_schedule_for_date("2026-10-07").unwrap();
    assert!(holiday_sched.is_holiday_off);
    assert!(holiday_sched.courses_today.is_empty());

    // 国庆周六调休补第 5 周周三课表 (2026-10-10 周六 -> 按第 5 周周三排课，命中单周周三课程！)
    db.add_semester_adjustment(
        &sem.id,
        HolidayAdjustmentRule {
            date: "2026-10-10".to_string(),
            kind: "makeup_class".to_string(),
            label: "国庆调休补周三课".to_string(),
            makeup_weekday: Some(3),
            makeup_week_number: Some(5),
        },
    )
    .unwrap();
    let makeup_sched = db.semester_schedule_for_date("2026-10-10").unwrap();
    assert_eq!(makeup_sched.natural_weekday, 6);
    assert_eq!(makeup_sched.effective_weekday, 3);
    assert_eq!(makeup_sched.courses_today.len(), 1);
    assert_eq!(makeup_sched.courses_today[0].id, crs_wed.id);

    // 研究生 8 阶段培养节点 + MCP 指导谈话追加
    let stu = db
        .create_student(&NewStudentInput {
            name: "赵博士".to_string(),
            student_number: "D2026008".to_string(),
            enrollment_year: 2026,
            program_type: "博士".to_string(),
            research_direction: "数字主权与跨境数据治理".to_string(),
            expected_graduation: "2030-06".to_string(),
            current_status: "在读".to_string(),
            linked_thesis_writing_id: None,
            faculty_only_memo: "数理基础扎实，需加强历史比较案例训练".to_string(),
            visibility: Visibility::Private,
        })
        .expect("create student");
    assert_eq!(stu.milestones.len(), 8);
    let stu_after = db.toggle_student_milestone(&stu.id, 0).unwrap();
    assert!(stu_after.milestones[0].done);

    // 2. 保留外围模块 2：RSS / Crossref 解析入库、批注荐读与一键转化为选题灵感
    let fsrc = db
        .create_feed_source(&NewFeedSourceInput {
            name: "International Organization".to_string(),
            source_type: "rss".to_string(),
            feed_url: "https://example.org/io/rss.xml".to_string(),
            issn: "0020-8183".to_string(),
            category: "SSCI 顶刊".to_string(),
            linked_journal_id: None,
            visibility: Visibility::Private,
        })
        .unwrap();

    let rss_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
    <rss version="2.0"><channel>
      <item>
        <guid>io-2026-001</guid>
        <title><![CDATA[AI Governance &amp; Institutional Power in Global Trade]]></title>
        <link>https://example.org/io/2026-001</link>
        <dc:creator>Sarah Brooks</dc:creator>
        <description><![CDATA[<p>Examines how digital standards reshape WTO negotiations.</p>]]></description>
      </item>
    </channel></rss>"#;
    let parsed_rss = parse_rss_or_atom_xml(rss_xml);
    assert_eq!(parsed_rss.len(), 1);
    assert_eq!(
        parsed_rss[0].title,
        "AI Governance & Institutional Power in Global Trade"
    );
    assert_eq!(
        parsed_rss[0].summary,
        "Examines how digital standards reshape WTO negotiations."
    );

    let crossref_json = r#"{
      "message": {
        "items": [{
          "DOI": "10.1017/S0003055426000011",
          "title": ["State Capacity and Historical Archives"],
          "author": [{"given": "David", "family": "Stasavage"}],
          "published": {"date-parts": [[2026, 11, 5]]}
        }]
      }
    }"#;
    let parsed_cr = parse_crossref_works_json(crossref_json);
    assert_eq!(parsed_cr.len(), 1);
    assert_eq!(parsed_cr[0].published_at.as_deref(), Some("2026-11-05"));

    let mut combined = parsed_rss;
    combined.extend(parsed_cr);
    assert_eq!(db.ingest_parsed_feed_entries(&fsrc.id, &combined).unwrap(), 2);
    // 幂等重复拉取去重断言
    assert_eq!(db.ingest_parsed_feed_entries(&fsrc.id, &combined).unwrap(), 0);

    let unread = db.list_feed_items(true, false, false).unwrap();
    assert_eq!(unread.len(), 2);
    let target_feed_id = unread[0].id.clone();

    // 3. 保留外围模块 3：Zotero 只读 API Key 绝对私密不上云断言
    let outbox_before_zcfg = db.count_sync_outbox().unwrap();
    db.save_zotero_config(&ZoteroConfig {
        user_library_id: "4910221".to_string(),
        group_library_id: "8819200".to_string(),
        group_library_name: "课题组共享文献库".to_string(),
        api_key_readonly: "SECRET_ZOTERO_API_KEY_LOCAL_ONLY".to_string(),
        default_library_type: "user".to_string(),
        updated_at: String::new(),
    })
    .unwrap();
    assert_eq!(
        db.count_sync_outbox().unwrap(),
        outbox_before_zcfg,
        "Zotero API credentials must NEVER enter sync_outbox"
    );

    // 4. 本地定时到期提醒扫描与按日幂等去重断言
    db.create_todo(&NewTodoInput {
        title: "提交国家社科年度进展报告".to_string(),
        due_date: Some("2026-12-12".to_string()),
        deadline_type: DeadlineType::Official,
        priority: TodoPriority::High,
        visibility: Visibility::Private,
        ..Default::default()
    })
    .unwrap();
    let alerts_first = db.scan_due_deadline_alerts("2026-12-10", true).unwrap();
    assert_eq!(alerts_first.len(), 1);
    assert_eq!(alerts_first[0].days_left, 2);
    let alerts_second = db.scan_due_deadline_alerts("2026-12-10", true).unwrap();
    assert!(
        alerts_second.is_empty(),
        "Dispatched deadline alerts must not spam duplicate notifications on the same day"
    );

    drop(db);

    // 通过 MCP 工具将未读动态一键晋升为选题灵感，并为博士生追加指导记录
    let sup_val = dispatch_mcp_tool_call(
        Some(dir.clone()),
        "UnitTestMCP",
        "append_supervision_note",
        obj_args(json!({
            "studentId": stu.id,
            "recordKind": "论文批改",
            "studentProgress": "完成开题文献综述初稿 1.8 万字",
            "advisorFeedback": "补充欧盟数字市场法比较章节"
        })),
    )
    .await
    .expect("append_supervision_note via mcp");
    assert_eq!(
        sup_val["supervisionRecord"]["record_kind"].as_str(),
        Some("论文批改")
    );

    let idea_val = dispatch_mcp_tool_call(
        Some(dir.clone()),
        "UnitTestMCP",
        "promote_feed_to_idea",
        obj_args(json!({ "itemId": target_feed_id })),
    )
    .await
    .expect("promote_feed_to_idea via mcp");
    assert!(idea_val["idea"]["title"]
        .as_str()
        .unwrap_or("")
        .contains("【动态启发】"));

    let _ = std::fs::remove_dir_all(&dir);
}
