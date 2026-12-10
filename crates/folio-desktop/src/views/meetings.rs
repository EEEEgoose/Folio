use dioxus::prelude::*;
use folio_core::{
    meeting_type_label_zh, Meeting, MeetingActionItem, MeetingAgendaItem, NewMeetingInput,
    Visibility, MEETING_STATUSES, MEETING_TYPES,
};

use crate::state::AppStore;
use crate::views::groups::EntityAttachmentsPanel;
use crate::views::zotero::ZoteroLinksPanel;

#[component]
pub fn MeetingsView() -> Element {
    let store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let mut type_filter = use_signal(|| "all".to_string());
    let mut query = use_signal(String::new);
    let mut active_id = use_signal(|| Option::<String>::None);
    let mut show_create = use_signal(|| false);

    let all_meetings = store.db.read().borrow().list_meetings().unwrap_or_default();
    let tf = type_filter.read().clone();
    let q = query.read().trim().to_lowercase();

    let filtered: Vec<Meeting> = all_meetings
        .iter()
        .filter(|m| tf == "all" || m.meeting_type == tf)
        .filter(|m| {
            q.is_empty()
                || m.title.to_lowercase().contains(&q)
                || m.location.to_lowercase().contains(&q)
                || m.minutes.to_lowercase().contains(&q)
        })
        .cloned()
        .collect();

    let selected = active_id
        .read()
        .as_ref()
        .and_then(|id| all_meetings.iter().find(|m| &m.id == id).cloned());

    rsx! {
        div {
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "会议与组会纪要管理" }
                        span { class: "pill pill-muted", "共 {all_meetings.len()} 场" }
                    }
                    p { class: "page-subtitle",
                        "覆盖课题组例会、讲座沙龙、外部学术会议与课题论证会 · 会后行动项一键转化为双轨截止待办 · 支持挂载共享附件与 Zotero 文献"
                    }
                }
                button {
                    class: "ws-btn-primary",
                    onclick: move |_| show_create.set(true),
                    "+ 新建会议"
                }
            }

            div { class: "ws-card", style: "padding: 12px 14px; margin-bottom: 14px; display: flex; justify-content: space-between; align-items: center; gap: 10px; flex-wrap: wrap;",
                div { style: "display: flex; gap: 6px; flex-wrap: wrap;",
                    button {
                        class: if tf == "all" { "filter-chip active" } else { "filter-chip" },
                        onclick: move |_| type_filter.set("all".to_string()),
                        "全部类型"
                    }
                    for (code, label) in MEETING_TYPES {
                        {
                            let c = (*code).to_string();
                            let active = tf == c;
                            rsx! {
                                button {
                                    key: "mtf-{code}",
                                    class: if active { "filter-chip active" } else { "filter-chip" },
                                    onclick: move |_| type_filter.set(c.clone()),
                                    "{label}"
                                }
                            }
                        }
                    }
                }
                input {
                    class: "ws-input",
                    style: "width: 240px;",
                    placeholder: "检索会议名称、地点或纪要...",
                    value: "{query}",
                    oninput: move |e| query.set(e.value())
                }
            }

            if filtered.is_empty() {
                div {
                    class: "ws-card",
                    style: "padding: 36px 20px; text-align: center; color: var(--text-muted);",
                    "当前筛选下暂无会议记录，点击右上角「+ 新建会议」安排组会或学术会议。"
                }
            } else {
                div { style: "display: grid; grid-template-columns: repeat(auto-fill, minmax(340px, 1fr)); gap: 12px;",
                    for mtg in filtered {
                        {
                            let mid = mtg.id.clone();
                            let extracted_cnt = mtg.action_items.iter().filter(|a| a.extracted_todo_id.is_some()).count();
                            let mvis = mtg.visibility;
                            rsx! {
                                div {
                                    key: "mtg-{mtg.id}",
                                    class: "ws-card",
                                    style: "padding: 14px 16px; cursor: pointer;",
                                    onclick: move |_| active_id.set(Some(mid.clone())),
                                    div { style: "display: flex; justify-content: space-between; align-items: center; gap: 6px; margin-bottom: 6px;",
                                        div { style: "display: flex; gap: 6px; flex-wrap: wrap;",
                                            span { class: "pill pill-brand", "{meeting_type_label_zh(&mtg.meeting_type)}" }
                                            span { class: "pill pill-muted", "{mtg.status}" }
                                            span {
                                                class: if mvis.is_cloud_synced() { "pill pill-purple" } else { "pill pill-muted" },
                                                "{mvis.short_badge_zh()}"
                                            }
                                        }
                                        span { style: "font-family: ui-monospace, monospace; font-size: 11.5px; color: var(--text-muted);",
                                            "{mtg.start_time}"
                                        }
                                    }
                                    h3 { style: "margin: 0 0 6px 0; font-size: 15px;", "{mtg.title}" }
                                    if !mtg.location.is_empty() {
                                        div { style: "font-size: 12px; color: var(--text-secondary); margin-bottom: 6px;",
                                            "📍 {mtg.location}"
                                        }
                                    }
                                    div { style: "display: flex; gap: 10px; font-size: 11.5px; color: var(--text-muted); border-top: 1px solid var(--border-subtle); padding-top: 8px; margin-top: 8px;",
                                        span { "议题 {mtg.agenda_items.len()} 项" }
                                        span { "行动项 {mtg.action_items.len()} 项（已转待办 {extracted_cnt}）" }
                                        span { if mtg.minutes.is_empty() { "纪要待补" } else { "✓ 已有纪要" } }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if let Some(m) = selected {
                MeetingDetailDrawer {
                    meeting: m,
                    on_close: move |_| active_id.set(None),
                }
            }

            if *show_create.read() {
                MeetingFormModal {
                    existing: None,
                    on_close: move |_| show_create.set(false),
                }
            }
        }
    }
}

#[component]
fn MeetingDetailDrawer(meeting: Meeting, on_close: EventHandler<()>) -> Element {
    let mut store = use_context::<AppStore>();
    let mut show_edit = use_signal(|| false);
    let mut minutes_txt = use_signal(|| meeting.minutes.clone());
    let mut act_title = use_signal(String::new);
    let mut act_assignee = use_signal(String::new);
    let mut act_due = use_signal(String::new);
    let mut ag_title = use_signal(String::new);
    let mut ag_presenter = use_signal(String::new);

    let mid_del = meeting.id.clone();
    let mid_save = meeting.id.clone();
    let mid_ext = meeting.id.clone();
    let mvis = meeting.visibility;
    let cur_actions = meeting.action_items.clone();
    let mtg_for_ag = meeting.clone();
    let mtg_for_act = meeting.clone();

    rsx! {
        div {
            class: "drawer-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "drawer-panel",
                style: "max-width: 640px;",
                onclick: move |e| e.stop_propagation(),

                div { class: "drawer-header",
                    div {
                        div { style: "display: flex; gap: 6px; flex-wrap: wrap; margin-bottom: 6px;",
                            span { class: "pill pill-brand", "{meeting_type_label_zh(&meeting.meeting_type)}" }
                            span { class: "pill pill-muted", "{meeting.status}" }
                            span {
                                class: if mvis.is_cloud_synced() { "pill pill-purple" } else { "pill pill-muted" },
                                "{mvis.short_badge_zh()}"
                            }
                            span { class: "pill pill-internal", "{meeting.start_time}" }
                        }
                        h3 { style: "margin: 0; font-size: 16.5px;", "{meeting.title}" }
                    }
                    button { class: "icon-btn", onclick: move |_| on_close.call(()), "×" }
                }

                div { style: "padding: 10px 20px; border-bottom: 1px solid var(--border-light); background: var(--bg-subtle); display: flex; justify-content: space-between; align-items: center;",
                    span { style: "font-size: 12px; color: var(--text-secondary);",
                        if meeting.location.is_empty() { "未填地点" } else { "📍 {meeting.location}" }
                    }
                    div { style: "display: flex; gap: 6px;",
                        button {
                            class: "ws-btn-secondary",
                            style: "padding: 4px 10px; font-size: 12px;",
                            onclick: move |_| show_edit.set(true),
                            "编辑会议"
                        }
                        button {
                            class: "ws-btn-ghost",
                            style: "color: var(--danger);",
                            onclick: move |_| {
                                if store.db.read().borrow_mut().soft_delete_meeting(&mid_del).is_ok() {
                                    store.bump();
                                    store.show_toast("会议已移入回收站");
                                    store.trigger_sync_now(true);
                                    on_close.call(());
                                }
                            },
                            "删除"
                        }
                    }
                }

                div { class: "drawer-body",
                    if !meeting.notes.is_empty() {
                        div {
                            class: "ws-subtle",
                            style: "padding: 10px 12px; margin-bottom: 14px; font-size: 12.5px; white-space: pre-wrap;",
                            strong { "会前说明 / 备注：" }
                            "{meeting.notes}"
                        }
                    }

                    // 1. 汇报议程
                    div { style: "margin-bottom: 16px;",
                        div { style: "font-size: 13px; font-weight: 600; margin-bottom: 6px;",
                            "📋 会议议程 ({meeting.agenda_items.len()})"
                        }
                        div { style: "display: flex; gap: 6px; margin-bottom: 8px;",
                            input {
                                class: "ws-input",
                                style: "flex: 1;",
                                placeholder: "议题名称（如：博士论文第二章史料汇报）",
                                value: "{ag_title}",
                                oninput: move |e| ag_title.set(e.value())
                            }
                            input {
                                class: "ws-input",
                                style: "width: 110px;",
                                placeholder: "汇报人",
                                value: "{ag_presenter}",
                                oninput: move |e| ag_presenter.set(e.value())
                            }
                            button {
                                class: "ws-btn-secondary",
                                style: "padding: 4px 10px; font-size: 12px;",
                                onclick: move |_| {
                                    let t = ag_title.read().trim().to_string();
                                    if t.is_empty() {
                                        return;
                                    }
                                    let mut next = meeting_to_input(&mtg_for_ag);
                                    next.agenda_items.push(MeetingAgendaItem {
                                        id: format!("ag-{}", next.agenda_items.len() + 1),
                                        title: t,
                                        presenter_name: ag_presenter.read().trim().to_string(),
                                        ..Default::default()
                                    });
                                    if store.db.read().borrow_mut().update_meeting(&mtg_for_ag.id, &next).is_ok() {
                                        ag_title.set(String::new());
                                        ag_presenter.set(String::new());
                                        store.bump();
                                        store.trigger_sync_now(true);
                                    }
                                },
                                "+ 议题"
                            }
                        }
                        for ag in &meeting.agenda_items {
                            div {
                                key: "ag-{ag.id}",
                                class: "ws-subtle",
                                style: "padding: 7px 10px; margin-bottom: 5px; font-size: 12.5px; display: flex; justify-content: space-between;",
                                span { "• {ag.title}" }
                                if !ag.presenter_name.is_empty() {
                                    span { style: "color: var(--text-muted);", "汇报：{ag.presenter_name}" }
                                }
                            }
                        }
                    }

                    // 2. 会议纪要
                    div { style: "margin-bottom: 16px;",
                        div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 6px;",
                            span { style: "font-size: 13px; font-weight: 600;", "📝 会议纪要与讨论结论" }
                            button {
                                class: "ws-btn-primary",
                                style: "padding: 4px 11px; font-size: 12px;",
                                onclick: move |_| {
                                    let res = store.db.read().borrow_mut().save_meeting_minutes_and_actions(
                                        &mid_save,
                                        &minutes_txt.read(),
                                        &cur_actions,
                                    );
                                    match res {
                                        Ok(_) => {
                                            store.bump();
                                            store.show_toast("会议纪要已保存");
                                            store.trigger_sync_now(true);
                                        }
                                        Err(e) => store.show_toast(e.to_string()),
                                    }
                                },
                                "保存纪要"
                            }
                        }
                        textarea {
                            class: "ws-textarea",
                            style: "width: 100%;",
                            rows: "4",
                            placeholder: "记录组会讨论要点、专家修改建议与后续分工...",
                            value: "{minutes_txt}",
                            oninput: move |e| minutes_txt.set(e.value())
                        }
                    }

                    // 3. 会后行动项 + 一键转双轨待办
                    div { style: "margin-bottom: 12px;",
                        div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                            span { style: "font-size: 13px; font-weight: 600;", "✅ 会后行动项 ({meeting.action_items.len()})" }
                            if meeting.action_items.iter().any(|a| a.extracted_todo_id.is_none()) {
                                button {
                                    class: "ws-btn-primary",
                                    style: "padding: 4px 11px; font-size: 12px;",
                                    onclick: move |_| {
                                        let res = store.db.read().borrow_mut().extract_meeting_todos(&mid_ext);
                                        match res {
                                            Ok(todos) => {
                                                store.bump();
                                                store.show_toast(format!("已将 {} 条行动项一键转化为双轨待办", todos.len()));
                                                store.trigger_sync_now(true);
                                            }
                                            Err(e) => store.show_toast(e.to_string()),
                                        }
                                    },
                                    "⚡ 一键批量转为双轨待办"
                                }
                            }
                        }
                        div { style: "display: grid; grid-template-columns: 1fr 96px 128px auto; gap: 6px; margin-bottom: 8px;",
                            input {
                                class: "ws-input",
                                placeholder: "行动项任务内容...",
                                value: "{act_title}",
                                oninput: move |e| act_title.set(e.value())
                            }
                            input {
                                class: "ws-input",
                                placeholder: "责任人",
                                value: "{act_assignee}",
                                oninput: move |e| act_assignee.set(e.value())
                            }
                            input {
                                class: "ws-input",
                                placeholder: "YYYY-MM-DD",
                                value: "{act_due}",
                                oninput: move |e| act_due.set(e.value())
                            }
                            button {
                                class: "ws-btn-secondary",
                                style: "padding: 4px 10px; font-size: 12px;",
                                onclick: move |_| {
                                    let t = act_title.read().trim().to_string();
                                    if t.is_empty() {
                                        return;
                                    }
                                    let mut acts = mtg_for_act.action_items.clone();
                                    let due_s = act_due.read().trim().to_string();
                                    acts.push(MeetingActionItem {
                                        id: format!("act-{}", acts.len() + 1),
                                        title: t,
                                        assignee_id: None,
                                        assignee_name: act_assignee.read().trim().to_string(),
                                        due_date: if due_s.is_empty() { None } else { Some(due_s) },
                                        extracted_todo_id: None,
                                    });
                                    if store
                                        .db
                                        .read()
                                        .borrow_mut()
                                        .save_meeting_minutes_and_actions(&mtg_for_act.id, &minutes_txt.read(), &acts)
                                        .is_ok()
                                    {
                                        act_title.set(String::new());
                                        act_assignee.set(String::new());
                                        act_due.set(String::new());
                                        store.bump();
                                        store.trigger_sync_now(true);
                                    }
                                },
                                "+ 添加"
                            }
                        }
                        for act in &meeting.action_items {
                            div {
                                key: "mact-{act.id}",
                                class: "ws-subtle",
                                style: "padding: 7px 10px; margin-bottom: 5px; font-size: 12.5px; display: flex; justify-content: space-between; align-items: center;",
                                div {
                                    strong { "{act.title}" }
                                    if !act.assignee_name.is_empty() {
                                        span { style: "color: var(--text-muted); margin-left: 6px;", "@{act.assignee_name}" }
                                    }
                                    if let Some(d) = &act.due_date {
                                        span { style: "color: var(--brand); margin-left: 6px; font-family: ui-monospace, monospace;", "截止 {d}" }
                                    }
                                }
                                if act.extracted_todo_id.is_some() {
                                    span { class: "pill pill-success", "✓ 已入待办" }
                                } else {
                                    span { class: "pill pill-muted", "待派发" }
                                }
                            }
                        }
                    }

                    ZoteroLinksPanel {
                        entity_type: "meeting".to_string(),
                        entity_id: meeting.id.clone(),
                    }

                    EntityAttachmentsPanel {
                        entity_type: "meeting".to_string(),
                        entity_id: meeting.id.clone(),
                        visibility: mvis,
                    }
                }
            }

            if *show_edit.read() {
                MeetingFormModal {
                    existing: Some(meeting),
                    on_close: move |_| show_edit.set(false),
                }
            }
        }
    }
}

fn meeting_to_input(m: &Meeting) -> NewMeetingInput {
    NewMeetingInput {
        title: m.title.clone(),
        meeting_type: m.meeting_type.clone(),
        status: m.status.clone(),
        visibility: m.visibility,
        group_id: m.group_id.clone(),
        start_time: m.start_time.clone(),
        end_time: m.end_time.clone(),
        location: m.location.clone(),
        online_url: m.online_url.clone(),
        notes: m.notes.clone(),
        minutes: m.minutes.clone(),
        agenda_items: m.agenda_items.clone(),
        action_items: m.action_items.clone(),
        type_meta: m.type_meta.clone(),
        events: m.events.clone(),
    }
}

#[component]
fn MeetingFormModal(existing: Option<Meeting>, on_close: EventHandler<()>) -> Element {
    let mut store = use_context::<AppStore>();
    let base = existing
        .as_ref()
        .map(meeting_to_input)
        .unwrap_or_else(|| NewMeetingInput {
            start_time: format!("{}T14:30", AppStore::today_ymd()),
            ..Default::default()
        });
    let edit_id = existing.as_ref().map(|m| m.id.clone());
    let prev_vis = existing.as_ref().map(|m| m.visibility);

    let mut title = use_signal(|| base.title.clone());
    let mut mtype = use_signal(|| base.meeting_type.clone());
    let mut status = use_signal(|| base.status.clone());
    let mut start_time = use_signal(|| base.start_time.clone());
    let mut location = use_signal(|| base.location.clone());
    let mut online_url = use_signal(|| base.online_url.clone());
    let mut notes = use_signal(|| base.notes.clone());
    let mut vis_sig = use_signal(|| base.visibility);

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "modal-card",
                style: "padding: 18px 20px;",
                onclick: move |e| e.stop_propagation(),
                h3 { style: "margin: 0 0 14px 0; font-size: 16px;",
                    if edit_id.is_some() { "编辑会议" } else { "新建会议" }
                }
                div { class: "form-field",
                    label { class: "form-label", "会议标题 *" }
                    input {
                        class: "ws-input",
                        style: "width: 100%;",
                        placeholder: "如：2026秋季第12期课题组读书例会",
                        value: "{title}",
                        oninput: move |e| title.set(e.value())
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "会议类型" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{mtype}",
                            onchange: move |e| mtype.set(e.value()),
                            for (code, label) in MEETING_TYPES {
                                option { value: "{code}", "{label}" }
                            }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "会议状态" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{status}",
                            onchange: move |e| status.set(e.value()),
                            for st in MEETING_STATUSES {
                                option { value: "{st}", "{st}" }
                            }
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "开始时间 (YYYY-MM-DDTHH:MM)" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{start_time}",
                            oninput: move |e| start_time.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "线下地点" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "如：文科楼 412 研讨室",
                            value: "{location}",
                            oninput: move |e| location.set(e.value())
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "线上会议链接（选填）" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "腾讯会议 / Zoom 链接",
                            value: "{online_url}",
                            oninput: move |e| online_url.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "公私边界与课题组可见性" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{vis_sig.read().as_str()}",
                            onchange: move |e| {
                                if let Ok(v) = e.value().parse::<Visibility>() {
                                    vis_sig.set(v);
                                }
                            },
                            option { value: "private", "{Visibility::Private.label_zh()}" }
                            option { value: "lab_shared", "{Visibility::LabShared.label_zh()}" }
                            option { value: "faculty_only", "{Visibility::FacultyOnly.label_zh()}" }
                            option { value: "restricted", "{Visibility::Restricted.label_zh()}" }
                        }
                    }
                }
                div { class: "form-field",
                    label { class: "form-label", "会前备注 / 阅读材料说明" }
                    textarea {
                        class: "ws-textarea",
                        style: "width: 100%;",
                        rows: "3",
                        value: "{notes}",
                        oninput: move |e| notes.set(e.value())
                    }
                }
                div { style: "display: flex; justify-content: flex-end; gap: 8px;",
                    button { class: "ws-btn-secondary", onclick: move |_| on_close.call(()), "取消" }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| {
                            let mut input = base.clone();
                            input.title = title.read().clone();
                            input.meeting_type = mtype.read().clone();
                            input.status = status.read().clone();
                            input.start_time = start_time.read().clone();
                            input.location = location.read().clone();
                            input.online_url = online_url.read().clone();
                            input.notes = notes.read().clone();
                            let next_vis = *vis_sig.read();
                            input.visibility = next_vis;

                            let res = if let Some(id) = &edit_id {
                                store.db.read().borrow_mut().update_meeting(id, &input)
                            } else {
                                store.db.read().borrow_mut().create_meeting(&input)
                            };
                            match res {
                                Ok(_) => {
                                    store.bump();
                                    let was_shared = prev_vis.map(|v| v.is_cloud_synced()).unwrap_or(false);
                                    if was_shared || next_vis.is_cloud_synced() {
                                        store.trigger_sync_now(true);
                                    }
                                    store.show_toast("会议记录已保存");
                                    on_close.call(());
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "保存会议"
                    }
                }
            }
        }
    }
}
