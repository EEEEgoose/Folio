use std::fs;
use std::path::{Path, PathBuf};

use chrono::Local;
use dioxus::prelude::*;
use folio_core::{
    AssessmentProfile, BundleAssessmentProfile, ImportLedgerReport, LedgerEntityType, LedgerItem,
    LedgerStage, NavRoute, ScoreBucket,
};
use folio_db::FolioDb;

use crate::state::AppStore;

#[component]
pub fn LedgerView() -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();
    let today = AppStore::today_ymd();

    let mut stage_filter = use_signal(|| "all".to_string());
    let mut line_filter = use_signal(|| "all".to_string());
    let mut bucket_filter = use_signal(|| "all".to_string());
    let mut query = use_signal(String::new);

    let mut show_import_modal = use_signal(|| false);
    let mut show_snapshot_modal = use_signal(|| false);
    let mut show_profile_modal = use_signal(|| false);
    let mut show_rules_detail = use_signal(|| false);
    let mut last_import_report = use_signal(|| Option::<ImportLedgerReport>::None);

    let overview = store
        .db
        .read()
        .borrow()
        .ledger_overview(&today)
        .expect("load ledger overview");
    let ss = &overview.score_summary;

    let q_lower = query.read().trim().to_lowercase();
    let filtered_items: Vec<LedgerItem> = overview
        .items
        .iter()
        .filter(|it| {
            if *stage_filter.read() != "all" && it.stage.as_str() != *stage_filter.read() {
                return false;
            }
            if *line_filter.read() != "all" && it.research_line != *line_filter.read() {
                return false;
            }
            if *bucket_filter.read() != "all" {
                let b_str = match it.score_bucket {
                    ScoreBucket::Sure => "sure",
                    ScoreBucket::Pending => "pending",
                    ScoreBucket::Hope => "hope",
                    ScoreBucket::None => "none",
                };
                if b_str != *bucket_filter.read() {
                    return false;
                }
            }
            if !q_lower.is_empty() {
                let hit = it.title.to_lowercase().contains(&q_lower)
                    || it.short_code.to_lowercase().contains(&q_lower)
                    || it.research_line.to_lowercase().contains(&q_lower)
                    || it.venue_note.to_lowercase().contains(&q_lower)
                    || it.status.to_lowercase().contains(&q_lower);
                if !hit {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect();

    let backups_dir = store.paths.read().backups_dir.clone();

    let denom = ss
        .good_threshold
        .max(ss.pass_threshold)
        .max(ss.total_potential)
        .max(100) as f64;
    let sure_pct = ((ss.sure as f64 / denom) * 100.0).clamp(0.0, 100.0);
    let pend_pct = ((ss.pending as f64 / denom) * 100.0)
        .clamp(0.0, (100.0 - sure_pct).max(0.0));
    let hope_pct = ((ss.hope as f64 / denom) * 100.0)
        .clamp(0.0, (100.0 - sure_pct - pend_pct).max(0.0));

    rsx! {
        div {
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "科研成果总账与考核驾驶舱" }
                        span { class: "pill pill-brand", "去重总账 {overview.items.len()} 项" }
                        if ss.has_profile {
                            span {
                                class: if ss.pass_gap_confirmed == 0 && ss.hard_conditions_met_all {
                                    "pill pill-success"
                                } else if ss.pass_gap_with_pending == 0 {
                                    "pill pill-internal"
                                } else {
                                    "pill pill-warning"
                                },
                                "已认定 {ss.sure} / 含待认定 {ss.confirmed_plus_pending} / 合格线 {ss.pass_threshold} {ss.metric_unit}"
                            }
                        }
                    }
                    p { class: "page-subtitle",
                        "跨课题、论文、专著与资政成果的防重总账 · 支持存量总账 JSON 无损幂等导入与本地 SQLite 冷备快照恢复"
                    }
                }
                div { style: "display: flex; gap: 8px; flex-wrap: wrap;",
                    button {
                        class: "ws-btn-secondary",
                        onclick: move |_| show_snapshot_modal.set(true),
                        "💾 快照备份 / 恢复"
                    }
                    button {
                        class: "ws-btn-secondary",
                        onclick: move |_| {
                            let export_res = store.db.read().borrow().export_ledger_bundle_json();
                            match export_res {
                                Ok(json) => {
                                    let fname = format!(
                                        "ledger_bundle_export_{}.json",
                                        Local::now().format("%Y%m%d_%H%M%S")
                                    );
                                    let dest = backups_dir.join(fname);
                                    match fs::write(&dest, json) {
                                        Ok(_) => store.show_toast(format!("已导出总账 JSON 至 {}", dest.display())),
                                        Err(e) => store.show_toast(format!("导出失败：{e}")),
                                    }
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "📤 导出总账 JSON"
                    }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| show_import_modal.set(true),
                        "📥 导入存量总账 JSON"
                    }
                }
            }

            // 最近一次导入核验横幅
            if let Some(rep) = last_import_report.read().clone() {
                div {
                    class: "ws-card",
                    style: "padding: 12px 16px; margin-bottom: 14px; border-left: 4px solid var(--success); display: flex; justify-content: space-between; align-items: center; gap: 12px;",
                    div { style: "font-size: 12.5px;",
                        strong { style: "color: var(--success);", "✓ 已无损导入「{rep.bundle_title}」：" }
                        "课题 +{rep.counts.projects_created}/更{rep.counts.projects_updated} · "
                        "写作 +{rep.counts.writings_created}/更{rep.counts.writings_updated}（投审轮次 {rep.counts.submission_rounds_synced}） · "
                        "成果 +{rep.counts.achievements_created}/更{rep.counts.achievements_updated} · "
                        "待办 +{rep.counts.todos_created} ｜ "
                        strong { "计分核验：已认定 {rep.verification.sure} / 待认定 {rep.verification.pending} / 潜力 {rep.verification.hope}（总潜力 {rep.verification.total_potential}）" }
                    }
                    button {
                        class: "ws-btn-ghost",
                        onclick: move |_| last_import_report.set(None),
                        "×"
                    }
                }
            }

            // 第一层：聘期 / 职称 / 出站考核三段式计分与硬条件核验卡片
            div { class: "ws-card", style: "padding: 16px 18px; margin-bottom: 16px;",
                div { style: "display: flex; justify-content: space-between; align-items: flex-start; flex-wrap: wrap; gap: 10px; margin-bottom: 12px;",
                    div {
                        div { style: "display: flex; align-items: center; gap: 8px; flex-wrap: wrap;",
                            span { style: "font-size: 15px; font-weight: 700;",
                                if ss.has_profile {
                                    "🏆 {ss.profile_name}"
                                } else {
                                    "🏆 个人职称 / 聘期考核模拟（未配置方案）"
                                }
                            }
                            span { class: "pill pill-muted", "纯本机私密 · 永不上云" }
                            if !ss.deadline_date.is_empty() {
                                span { class: "pill pill-official",
                                    "{ss.deadline_label}：{ss.deadline_date}"
                                    if let Some(wks) = ss.remaining_weeks {
                                        "（约剩 {wks} 周）"
                                    }
                                }
                            }
                            span { class: "pill pill-internal",
                                "在写主攻负荷 {ss.active_effort_weeks} 周 · 总规划负荷 {ss.total_effort_weeks} 周"
                            }
                        }
                        if !ss.rule_summary.is_empty() {
                            div { style: "font-size: 12px; color: var(--text-secondary); margin-top: 4px;",
                                "{ss.rule_summary}"
                            }
                        }
                    }
                    div { style: "display: flex; gap: 6px;",
                        if overview.active_profile.is_some() {
                            button {
                                class: "ws-btn-ghost",
                                onclick: move |_| {
                                    let cur = *show_rules_detail.read();
                                    show_rules_detail.set(!cur);
                                },
                                if *show_rules_detail.read() { "收起计分细则" } else { "查看计分细则" }
                            }
                        }
                        button {
                            class: "ws-btn-secondary",
                            style: "padding: 5px 11px; font-size: 12px;",
                            onclick: move |_| show_profile_modal.set(true),
                            "配置考核标准"
                        }
                    }
                }

                // 三段式分值卡片 + 堆叠进度条
                div { style: "display: grid; grid-template-columns: repeat(4, 1fr); gap: 10px; margin-bottom: 10px;",
                    div { class: "ws-subtle", style: "padding: 10px 12px;",
                        div { style: "font-size: 11.5px; color: var(--text-muted);", "第一档 · 已正式认定 (Sure)" }
                        div { class: "ws-serif-num", style: "font-size: 22px; font-weight: 700; color: var(--success);",
                            "{ss.sure} "
                            span { style: "font-size: 12px;", "{ss.metric_unit}" }
                        }
                        div { style: "font-size: 11px; color: var(--text-muted);",
                            if ss.pass_gap_confirmed == 0 {
                                "已跨越合格线 ({ss.pass_threshold})"
                            } else {
                                "距合格线差 {ss.pass_gap_confirmed} {ss.metric_unit}"
                            }
                        }
                    }
                    div { class: "ws-subtle", style: "padding: 10px 12px;",
                        div { style: "font-size: 11.5px; color: var(--text-muted);", "第二档 · 已完成/在研待认定" }
                        div { class: "ws-serif-num", style: "font-size: 22px; font-weight: 700; color: var(--info);",
                            "+{ss.pending} "
                            span { style: "font-size: 12px;", "（累计 {ss.confirmed_plus_pending}）" }
                        }
                        div { style: "font-size: 11px; color: var(--text-muted);",
                            if ss.good_gap_with_pending == 0 && ss.good_threshold > 0 {
                                "含待认定已达优秀线 ({ss.good_threshold})"
                            } else if ss.pass_gap_with_pending == 0 && ss.pass_threshold > 0 {
                                "含待认定已达合格线 ({ss.pass_threshold})"
                            } else {
                                "距优秀线差 {ss.good_gap_with_pending} {ss.metric_unit}"
                            }
                        }
                    }
                    div { class: "ws-subtle", style: "padding: 10px 12px;",
                        div { style: "font-size: 11.5px; color: var(--text-muted);", "第三档 · 在审/在写/在申潜力" }
                        div { class: "ws-serif-num", style: "font-size: 22px; font-weight: 700; color: var(--warning);",
                            "+{ss.hope} "
                            span { style: "font-size: 12px;", "（总潜力 {ss.total_potential}）" }
                        }
                        div { style: "font-size: 11px; color: var(--text-muted);",
                            "合格阈值 {ss.pass_threshold} / 优秀阈值 {ss.good_threshold}"
                        }
                    }
                    div { class: "ws-subtle", style: "padding: 10px 12px;",
                        div { style: "font-size: 11.5px; color: var(--text-muted);", "前置硬性条件核验" }
                        div { class: "ws-serif-num", style: "font-size: 22px; font-weight: 700;",
                            "{ss.hard_conditions_met} / {ss.hard_conditions_total}"
                        }
                        div {
                            style: if ss.hard_conditions_met_all { "font-size: 11px; color: var(--success);" } else { "font-size: 11px; color: var(--danger);" },
                            if ss.hard_conditions_met_all { "✓ 硬性条件已满足" } else { "尚有前置硬条件未满足" }
                        }
                    }
                }

                // 堆叠三色进度条
                div {
                    style: "height: 10px; border-radius: 999px; background: var(--bg-subtle); border: 1px solid var(--border-light); overflow: hidden; display: flex;",
                    div { style: "height: 100%; width: {sure_pct}%; background: var(--success);", title: "已认定 {ss.sure}" }
                    div { style: "height: 100%; width: {pend_pct}%; background: var(--info);", title: "待认定 {ss.pending}" }
                    div { style: "height: 100%; width: {hope_pct}%; background: var(--warning); opacity: 0.75;", title: "预估潜力 {ss.hope}" }
                }

                if let Some(ap) = &overview.active_profile {
                    if !ap.hard_conditions.is_empty() {
                        div { style: "display: flex; flex-wrap: wrap; gap: 8px; margin-top: 10px;",
                            for hc in &ap.hard_conditions {
                                {
                                    let pid = ap.id.clone();
                                    let cid = hc.id.clone();
                                    rsx! {
                                        button {
                                            key: "{hc.id}",
                                            class: if hc.met { "pill pill-success" } else { "pill pill-official" },
                                            style: "cursor: pointer;",
                                            title: "点击切换硬条件达标状态",
                                            onclick: move |_| {
                                                if store.db.read().borrow().toggle_hard_condition(&pid, &cid).is_ok() {
                                                    store.bump();
                                                }
                                            },
                                            if hc.met { "✓ " } else { "○ " }
                                            "{hc.label}"
                                            if !hc.linked_code.is_empty() { " [{hc.linked_code}]" }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if *show_rules_detail.read() && !ap.scoring_rules.is_empty() {
                        div {
                            class: "ws-subtle",
                            style: "padding: 10px 12px; margin-top: 12px; display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: 8px;",
                            for sr in &ap.scoring_rules {
                                div { key: "{sr.id}", style: "font-size: 12px;",
                                    strong { "{sr.label}：" }
                                    span { style: "color: var(--brand); font-weight: 700;", "{sr.points} {ap.metric_unit}" }
                                    if !sr.note.is_empty() {
                                        div { style: "font-size: 11px; color: var(--text-muted);", "{sr.note}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // 第二层：在研课题时间消耗与结项进度卡片
            if !overview.project_time_cards.is_empty() {
                div { style: "display: grid; grid-template-columns: repeat(auto-fill, minmax(320px, 1fr)); gap: 12px; margin-bottom: 16px;",
                    for ptc in &overview.project_time_cards {
                        {
                            let pid_jump = ptc.id.clone();
                            rsx! {
                                div {
                                    key: "ptc-{ptc.id}",
                                    class: "ws-card",
                                    style: "padding: 12px 15px; cursor: pointer;",
                                    onclick: move |_| {
                                        store.entity_jump_id.set(Some(pid_jump.clone()));
                                        store.navigate(NavRoute::Projects);
                                    },
                                    div { style: "display: flex; justify-content: space-between; align-items: center; gap: 6px;",
                                        div { style: "display: flex; align-items: center; gap: 6px;",
                                            if !ptc.short_code.is_empty() {
                                                span { class: "folio-version-pill", "{ptc.short_code}" }
                                            }
                                            span { class: "pill pill-brand", "{ptc.level}" }
                                        }
                                        span { style: "font-size: 11.5px; color: var(--text-muted);",
                                            if let Some(wks) = ptc.remaining_weeks {
                                                if ptc.is_overdue { "已超期 {-wks} 周" } else { "剩 {wks} 周" }
                                            } else {
                                                "{ptc.status}"
                                            }
                                        }
                                    }
                                    div { style: "font-weight: 600; font-size: 13.5px; margin-top: 6px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;",
                                        "{ptc.title}"
                                    }
                                    if let Some(epct) = ptc.elapsed_pct {
                                        div { style: "height: 5px; border-radius: 999px; background: var(--bg-subtle); overflow: hidden; margin: 7px 0;",
                                            div { style: "height: 100%; width: {epct}%; background: var(--info);" }
                                        }
                                    }
                                    div { style: "display: flex; justify-content: space-between; font-size: 11.5px; color: var(--text-secondary); margin-top: 4px;",
                                        span { "{ptc.closing_progress_text}" }
                                        if let Some(ed) = &ptc.end_date {
                                            span { "期限 {ed}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // 第三层：总账多维筛选（研究主线 + 五阶段 + 计分档位）
            div { class: "ws-card jr-filter-panel",
                if !overview.research_lines.is_empty() {
                    div { class: "jr-filter-row",
                        span { class: "jr-row-label", "研究主线" }
                        button {
                            class: if *line_filter.read() == "all" { "filter-chip active" } else { "filter-chip" },
                            onclick: move |_| line_filter.set("all".to_string()),
                            "全部主线"
                        }
                        for rl in &overview.research_lines {
                            {
                                let rname = rl.name.clone();
                                let cnt = overview.items.iter().filter(|i| i.research_line == rname).count();
                                rsx! {
                                    button {
                                        key: "rl-{rl.id}",
                                        class: if *line_filter.read() == rname { "filter-chip active" } else { "filter-chip" },
                                        onclick: move |_| line_filter.set(rname.clone()),
                                        "{rl.name} ({cnt})"
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "jr-filter-row",
                    span { class: "jr-row-label", "总账阶段" }
                    button {
                        class: if *stage_filter.read() == "all" { "filter-chip active" } else { "filter-chip" },
                        onclick: move |_| stage_filter.set("all".to_string()),
                        "全部 ({overview.items.len()})"
                    }
                    for st in [
                        LedgerStage::Done,
                        LedgerStage::Wait,
                        LedgerStage::Todo,
                        LedgerStage::Plan,
                        LedgerStage::Hold,
                    ] {
                        {
                            let sv = st.as_str().to_string();
                            let cnt = overview.items.iter().filter(|i| i.stage == st).count();
                            rsx! {
                                button {
                                    key: "lst-{sv}",
                                    class: if *stage_filter.read() == sv { "filter-chip active" } else { "filter-chip" },
                                    onclick: move |_| stage_filter.set(sv.clone()),
                                    "{st.label_zh()} ({cnt})"
                                }
                            }
                        }
                    }
                }

                div { style: "display: grid; grid-template-columns: 1fr auto auto; gap: 8px;",
                    input {
                        class: "ws-input",
                        placeholder: "检索总账条目名称、短编号（J0..J4 / P1..E8 / C1..Z6）、载体或研究主线...",
                        value: "{query}",
                        oninput: move |e| query.set(e.value())
                    }
                    select {
                        class: "ws-select",
                        value: "{bucket_filter}",
                        onchange: move |e| bucket_filter.set(e.value()),
                        option { value: "all", "全部计分档位" }
                        option { value: "sure", "第一档：已认定" }
                        option { value: "pending", "第二档：待认定" }
                        option { value: "hope", "第三档：预估潜力" }
                    }
                    button {
                        class: "ws-btn-secondary",
                        onclick: move |_| {
                            stage_filter.set("all".to_string());
                            line_filter.set("all".to_string());
                            bucket_filter.set("all".to_string());
                            query.set(String::new());
                        },
                        "重置"
                    }
                }
            }

            // 第四层：统一科研总账时间轴与计分矩阵表
            div { class: "ws-card jr-table-card",
                div { class: "jr-table-status",
                    span { "当前展示 {filtered_items.len()} / {overview.items.len()} 项去重总账（已自动合并已晋升稿件与成果，杜绝重复计分）" }
                }
                div { class: "jr-table-scroll",
                    table { class: "jr-table",
                        thead {
                            tr {
                                th { "编号 / 类型" }
                                th { "条目名称 / 研究主线 / 下一步" }
                                th { "阶段 / 状态" }
                                th { "载体与时间轴轨迹" }
                                th { "考核分值" }
                            }
                        }
                        tbody {
                            if filtered_items.is_empty() {
                                tr {
                                    td {
                                        colspan: "5",
                                        style: "padding: 40px 16px; text-align: center; color: var(--text-muted);",
                                        "当前暂无科研总账数据。点击右上角「📥 导入存量总账 JSON」可一键无损导入现有总账。"
                                    }
                                }
                            } else {
                                for it in filtered_items {
                                    {
                                        let id_jump = it.id.clone();
                                        let title_jump = it.title.clone();
                                        let et = it.entity_type;
                                        let bucket_cls = match it.score_bucket {
                                            ScoreBucket::Sure => "pill pill-success",
                                            ScoreBucket::Pending => "pill pill-internal",
                                            ScoreBucket::Hope => "pill pill-warning",
                                            ScoreBucket::None => "pill pill-muted",
                                        };
                                        let stage_cls = match it.stage {
                                            LedgerStage::Done => "pill pill-success",
                                            LedgerStage::Wait => "pill pill-internal",
                                            LedgerStage::Todo => "pill pill-brand",
                                            LedgerStage::Plan => "pill pill-warning",
                                            LedgerStage::Hold => "pill pill-muted",
                                        };

                                        rsx! {
                                            tr {
                                                key: "{it.entity_type.label_zh()}-{it.id}",
                                                style: "cursor: pointer;",
                                                onclick: move |_| match et {
                                                    LedgerEntityType::Project => {
                                                        store.entity_jump_id.set(Some(id_jump.clone()));
                                                        store.navigate(NavRoute::Projects);
                                                    }
                                                    LedgerEntityType::Writing => {
                                                        store.entity_jump_id.set(Some(id_jump.clone()));
                                                        store.navigate(NavRoute::Writings);
                                                    }
                                                    LedgerEntityType::Achievement => {
                                                        store.entity_jump_id.set(Some(title_jump.clone()));
                                                        store.navigate(NavRoute::Achievements);
                                                    }
                                                },
                                                td { style: "white-space: nowrap;",
                                                    div { style: "display: flex; align-items: center; gap: 5px;",
                                                        if !it.short_code.is_empty() {
                                                            span { class: "folio-version-pill", style: "font-weight: 700;", "{it.short_code}" }
                                                        }
                                                        span { class: "pill pill-muted", "{it.entity_type.label_zh()}" }
                                                    }
                                                }
                                                td { style: "max-width: 430px;",
                                                    div { style: "font-weight: 600;", "{it.title}" }
                                                    div { style: "font-size: 11.5px; color: var(--text-muted); margin-top: 2px; display: flex; flex-wrap: wrap; gap: 6px;",
                                                        if !it.research_line.is_empty() {
                                                            span { "主线：{it.research_line}" }
                                                        }
                                                        if !it.related_codes.is_empty() {
                                                            span { "关联：{it.related_codes.join(\", \")}" }
                                                        }
                                                        if it.estimated_weeks > 0 {
                                                            span { "预计 {it.estimated_weeks} 周" }
                                                        }
                                                    }
                                                    if !it.next_action.is_empty() {
                                                        div { style: "font-size: 11.5px; color: var(--brand); margin-top: 2px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;",
                                                            "→ {it.next_action}"
                                                        }
                                                    }
                                                }
                                                td {
                                                    div { style: "display: flex; flex-direction: column; gap: 4px;",
                                                        span { class: "{stage_cls}", style: "width: fit-content;", "{it.stage.label_zh()}" }
                                                        span { style: "font-size: 11.5px; color: var(--text-secondary);", "{it.status}" }
                                                        if it.need_follow_up {
                                                            span { class: "pill pill-official", style: "width: fit-content;", "已等 {it.wait_days.unwrap_or(0)} 天·建议催询" }
                                                        } else if let Some(wd) = it.wait_days {
                                                            span { style: "font-size: 11px; color: var(--info);", "已等待 {wd} 天" }
                                                        } else if it.missing_submission_date {
                                                            span { style: "font-size: 11px; color: var(--warning);", "投出日期待补" }
                                                        }
                                                    }
                                                }
                                                td { style: "max-width: 290px;",
                                                    div { style: "font-size: 12px; font-weight: 500;",
                                                        if !it.venue_note.is_empty() { "{it.venue_note}" } else { "{it.sub_type_label}" }
                                                        if !it.tier_label.is_empty() {
                                                            " "
                                                            span { class: "pill pill-brand", "{it.tier_label}" }
                                                        }
                                                    }
                                                    if !it.events.is_empty() {
                                                        div { style: "display: flex; flex-wrap: wrap; gap: 4px; margin-top: 4px;",
                                                            for (eidx, ev) in it.events.iter().rev().take(2).enumerate() {
                                                                span {
                                                                    key: "lev-{eidx}-{ev.d}",
                                                                    class: "pill pill-muted",
                                                                    style: "font-size: 10.5px;",
                                                                    "{ev.d} {ev.k}"
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                                td { style: "white-space: nowrap;",
                                                    if it.assessment_points > 0 {
                                                        span { class: "{bucket_cls}",
                                                            "{it.score_bucket.label_zh()} {it.assessment_points}"
                                                        }
                                                    } else {
                                                        span { style: "color: var(--text-muted); font-size: 12px;", "—" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if *show_import_modal.read() {
                LedgerImportModal {
                    on_imported: move |rep| {
                        last_import_report.set(Some(rep));
                        show_import_modal.set(false);
                    },
                    on_close: move |_| show_import_modal.set(false),
                }
            }

            if *show_snapshot_modal.read() {
                SnapshotManagerModal {
                    on_close: move |_| show_snapshot_modal.set(false),
                }
            }

            if *show_profile_modal.read() {
                AssessmentProfileModal {
                    existing: overview.active_profile.clone(),
                    on_close: move |_| show_profile_modal.set(false),
                }
            }
        }
    }
}

/// 自动探查仓库 `data/imports/*.json` 存量总账文件
fn discover_workspace_import_files() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd.join("data/imports"));
        roots.push(cwd.join("../data/imports"));
    }
    let compile_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/imports");
    roots.push(compile_root);

    for dir in roots {
        if let Ok(canon) = dir.canonicalize() {
            if let Ok(entries) = fs::read_dir(&canon) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|s| s.to_str()) == Some("json")
                        && !candidates.contains(&p)
                    {
                        candidates.push(p);
                    }
                }
            }
        }
    }
    candidates
}

#[component]
fn LedgerImportModal(
    on_imported: EventHandler<ImportLedgerReport>,
    on_close: EventHandler<()>,
) -> Element {
    let mut store = use_context::<AppStore>();
    let discovered = use_hook(discover_workspace_import_files);
    let mut file_path = use_signal(|| {
        discovered
            .first()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    });
    let mut raw_json = use_signal(String::new);

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "modal-card",
                style: "padding: 18px 20px;",
                onclick: move |e| e.stop_propagation(),
                h3 { style: "margin: 0 0 6px 0; font-size: 16px;", "📥 存量科研总账 JSON 无损幂等导入" }
                p { style: "margin: 0 0 14px 0; font-size: 12px; color: var(--text-muted);",
                    "100% 兼容 workstation-ledger-bundle-v1 格式。按短编号与标题自动幂等匹配更新，重复导入零冗余、零丢失。"
                }

                if !discovered.is_empty() {
                    div { class: "ws-subtle", style: "padding: 10px 12px; margin-bottom: 12px;",
                        div { style: "font-size: 12px; font-weight: 600; margin-bottom: 6px;",
                            "检测到仓库 data/imports/ 存量总账数据包（点击一键无损导入）："
                        }
                        div { style: "display: flex; flex-direction: column; gap: 6px;",
                            for p in &discovered {
                                {
                                    let p_clone = p.clone();
                                    let fname = p
                                        .file_name()
                                        .map(|s| s.to_string_lossy().to_string())
                                        .unwrap_or_else(|| p.display().to_string());
                                    rsx! {
                                        button {
                                            key: "{fname}",
                                            class: "ws-btn-primary",
                                            style: "justify-content: space-between; width: 100%;",
                                            onclick: move |_| {
                                                let res = store.db.read().borrow_mut().import_ledger_bundle_file(&p_clone, true);
                                                match res {
                                                    Ok(rep) => {
                                                        store.bump();
                                                        store.show_toast(format!(
                                                            "已无损导入 {} 项总账条目（总潜力 {} 分）",
                                                            rep.verification.total_ledger_items,
                                                            rep.verification.total_potential
                                                        ));
                                                        on_imported.call(rep);
                                                    }
                                                    Err(e) => store.show_toast(format!("导入失败：{e}")),
                                                }
                                            },
                                            span { "⚡ 一键导入：{fname}" }
                                            span { style: "font-size: 11px; opacity: 0.85;", "幂等同步 →" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "form-field",
                    label { class: "form-label", "或指定本地 JSON 文件绝对路径" }
                    div { style: "display: flex; gap: 8px;",
                        input {
                            class: "ws-input",
                            style: "flex: 1;",
                            placeholder: "/path/to/workstation-import.json",
                            value: "{file_path}",
                            oninput: move |e| file_path.set(e.value())
                        }
                        button {
                            class: "ws-btn-secondary",
                            onclick: move |_| {
                                let p = PathBuf::from(file_path.read().trim());
                                let res = store.db.read().borrow_mut().import_ledger_bundle_file(&p, true);
                                match res {
                                    Ok(rep) => {
                                        store.bump();
                                        store.show_toast("本地 JSON 文件导入完成");
                                        on_imported.call(rep);
                                    }
                                    Err(e) => store.show_toast(format!("导入失败：{e}")),
                                }
                            },
                            "从路径导入"
                        }
                    }
                }

                div { class: "form-field",
                    label { class: "form-label", "或直接粘贴总账 Bundle JSON 文本" }
                    textarea {
                        class: "ws-textarea",
                        style: "width: 100%; font-family: ui-monospace, monospace; font-size: 12px;",
                        rows: "5",
                        placeholder: "粘贴 workstation-ledger-bundle-v1 格式 JSON 内容...",
                        value: "{raw_json}",
                        oninput: move |e| raw_json.set(e.value())
                    }
                }

                div { style: "display: flex; justify-content: flex-end; gap: 8px;",
                    button { class: "ws-btn-secondary", onclick: move |_| on_close.call(()), "关闭" }
                    if !raw_json.read().trim().is_empty() {
                        button {
                            class: "ws-btn-primary",
                            onclick: move |_| {
                                let txt = raw_json.read().clone();
                                let res = store.db.read().borrow_mut().import_ledger_bundle_json(&txt, true);
                                match res {
                                    Ok(rep) => {
                                        store.bump();
                                        store.show_toast("粘贴 JSON 导入完成");
                                        on_imported.call(rep);
                                    }
                                    Err(e) => store.show_toast(format!("JSON 解析/导入失败：{e}")),
                                }
                            },
                            "解析并导入粘贴内容"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn SnapshotManagerModal(on_close: EventHandler<()>) -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();
    let backups_dir = store.paths.read().backups_dir.clone();
    let snapshots = FolioDb::list_snapshot_backups(&backups_dir).unwrap_or_default();

    let dir_create = backups_dir.clone();
    let dir_open = backups_dir.clone();
    let dir_disp = backups_dir.display().to_string();

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "modal-card",
                style: "padding: 18px 20px;",
                onclick: move |e| e.stop_propagation(),
                div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                    h3 { style: "margin: 0; font-size: 16px;", "💾 本地 SQLite 一致性快照冷备与恢复" }
                    button {
                        class: "ws-btn-ghost",
                        onclick: move |_| {
                            let _ = open::that_detached(&dir_open);
                        },
                        "在访达打开目录 ↗"
                    }
                }
                p { style: "margin: 0 0 12px 0; font-size: 12px; color: var(--text-muted);",
                    "通过 SQLite VACUUM INTO 生成单文件一致性快照（可安全拷贝至 Seafile 冷备）；恢复时采用官方 Online Backup API 热替换。"
                }
                div { class: "ws-subtle", style: "padding: 8px 11px; font-size: 11.5px; font-family: ui-monospace, monospace; margin-bottom: 12px; word-break: break-all;",
                    "{dir_disp}"
                }
                div { style: "margin-bottom: 14px;",
                    button {
                        class: "ws-btn-primary",
                        style: "width: 100%;",
                        onclick: move |_| {
                            let res = store.db.read().borrow().create_snapshot_backup(&dir_create);
                            match res {
                                Ok(info) => {
                                    store.bump();
                                    store.show_toast(format!("已创建一致性快照：{}", info.file_name));
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "+ 立即生成当前全库一致性快照 (.db)"
                    }
                }

                if snapshots.is_empty() {
                    div { style: "padding: 18px; text-align: center; color: var(--text-muted); font-size: 12.5px;",
                        "当前尚无快照记录"
                    }
                } else {
                    div { style: "max-height: 280px; overflow-y: auto; display: flex; flex-direction: column; gap: 7px;",
                        for sn in snapshots {
                            {
                                let path_restore = sn.full_path.clone();
                                let kb = sn.size_bytes / 1024;
                                rsx! {
                                    div {
                                        key: "{sn.file_name}",
                                        class: "ws-subtle",
                                        style: "padding: 9px 12px; display: flex; justify-content: space-between; align-items: center; gap: 8px;",
                                        div {
                                            div { style: "font-weight: 600; font-size: 12.5px; font-family: ui-monospace, monospace;", "{sn.file_name}" }
                                            div { style: "font-size: 11px; color: var(--text-muted);", "{sn.modified_at} · {kb} KB" }
                                        }
                                        button {
                                            class: "ws-btn-secondary",
                                            style: "padding: 4px 10px; font-size: 12px;",
                                            onclick: move |_| {
                                                let res = store.db.read().borrow_mut().restore_snapshot_backup(Path::new(&path_restore));
                                                match res {
                                                    Ok(_) => {
                                                        store.bump();
                                                        store.show_toast("已从快照无损恢复全部本地数据");
                                                        on_close.call(());
                                                    }
                                                    Err(e) => store.show_toast(e.to_string()),
                                                }
                                            },
                                            "从此快照恢复"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                div { style: "display: flex; justify-content: flex-end; margin-top: 12px;",
                    button { class: "ws-btn-secondary", onclick: move |_| on_close.call(()), "关闭" }
                }
            }
        }
    }
}

#[component]
fn AssessmentProfileModal(
    existing: Option<AssessmentProfile>,
    on_close: EventHandler<()>,
) -> Element {
    let mut store = use_context::<AppStore>();
    let mut name = use_signal(|| {
        existing
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "聘期 / 职称科研考核方案".to_string())
    });
    let mut unit = use_signal(|| {
        existing
            .as_ref()
            .map(|p| p.metric_unit.clone())
            .unwrap_or_else(|| "分".to_string())
    });
    let mut pass_t = use_signal(|| {
        existing
            .as_ref()
            .map(|p| p.pass_threshold.to_string())
            .unwrap_or_else(|| "1500".to_string())
    });
    let mut good_t = use_signal(|| {
        existing
            .as_ref()
            .map(|p| p.good_threshold.to_string())
            .unwrap_or_else(|| "2000".to_string())
    });
    let mut due_date = use_signal(|| {
        existing
            .as_ref()
            .map(|p| p.deadline_date.clone())
            .unwrap_or_default()
    });
    let mut due_lbl = use_signal(|| {
        existing
            .as_ref()
            .map(|p| p.deadline_label.clone())
            .unwrap_or_else(|| "考核材料提交".to_string())
    });
    let mut summary = use_signal(|| {
        existing
            .as_ref()
            .map(|p| p.rule_summary.clone())
            .unwrap_or_default()
    });

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "modal-card",
                style: "padding: 18px 20px;",
                onclick: move |e| e.stop_propagation(),
                h3 { style: "margin: 0 0 14px 0; font-size: 16px;", "配置个人职称 / 聘期考核画像（纯本机私密）" }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "考核方案名称 *" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{name}",
                            oninput: move |e| name.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "计量单位" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{unit}",
                            onchange: move |e| unit.set(e.value()),
                            option { value: "分", "分" }
                            option { value: "篇", "篇" }
                            option { value: "项", "项" }
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "合格阈值" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            r#type: "number",
                            value: "{pass_t}",
                            oninput: move |e| pass_t.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "优秀阈值" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            r#type: "number",
                            value: "{good_t}",
                            oninput: move |e| good_t.set(e.value())
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "关键节点名称" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{due_lbl}",
                            oninput: move |e| due_lbl.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "考核截止日期 (YYYY-MM / YYYY-MM-DD)" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "2027-03",
                            value: "{due_date}",
                            oninput: move |e| due_date.set(e.value())
                        }
                    }
                }
                div { class: "form-field",
                    label { class: "form-label", "制度条款摘要" }
                    textarea {
                        class: "ws-textarea",
                        style: "width: 100%;",
                        rows: "3",
                        value: "{summary}",
                        oninput: move |e| summary.set(e.value())
                    }
                }
                div { style: "display: flex; justify-content: flex-end; gap: 8px;",
                    button { class: "ws-btn-secondary", onclick: move |_| on_close.call(()), "取消" }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| {
                            let input = BundleAssessmentProfile {
                                name: name.read().clone(),
                                is_active: true,
                                metric_unit: unit.read().clone(),
                                pass_threshold: pass_t.read().parse().unwrap_or(1500),
                                good_threshold: good_t.read().parse().unwrap_or(2000),
                                deadline_date: due_date.read().clone(),
                                deadline_label: due_lbl.read().clone(),
                                period_end_date: existing.as_ref().map(|p| p.period_end_date.clone()).unwrap_or_default(),
                                rule_summary: summary.read().clone(),
                                scoring_rules: existing.as_ref().map(|p| p.scoring_rules.clone()).unwrap_or_default(),
                                hard_conditions: existing.as_ref().map(|p| p.hard_conditions.clone()).unwrap_or_default(),
                            };
                            let save_res = store.db.read().borrow().upsert_assessment_profile(&input);
                            match save_res {
                                Ok(_) => {
                                    store.bump();
                                    store.show_toast("考核画像已保存");
                                    on_close.call(());
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "保存考核方案"
                    }
                }
            }
        }
    }
}
