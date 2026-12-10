use dioxus::prelude::*;
use folio_core::{
    weekday_label_zh, Course, HolidayAdjustmentRule, NewCourseInput, NewStudentInput, Student,
    Visibility,
};

use crate::state::AppStore;
use crate::views::zotero::ZoteroLinksPanel;

#[component]
pub fn TeachingView() -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let mut tab = use_signal(|| "schedule".to_string());
    let mut lookup_date = use_signal(AppStore::today_ymd);
    let mut show_sem_cfg = use_signal(|| false);
    let mut show_new_course = use_signal(|| false);
    let mut show_new_student = use_signal(|| false);
    let mut active_course_id = use_signal(|| Option::<String>::None);
    let mut active_student_id = use_signal(|| Option::<String>::None);

    // 新增学期表单
    let mut sem_name = use_signal(String::new);
    let mut sem_monday = use_signal(|| "2026-09-07".to_string());
    let mut sem_weeks = use_signal(|| "18".to_string());

    // 新增节假日停课/调休补课规则表单
    let mut adj_date = use_signal(AppStore::today_ymd);
    let mut adj_kind = use_signal(|| "holiday_off".to_string());
    let mut adj_label = use_signal(String::new);
    let mut adj_weekday = use_signal(|| "1".to_string());
    let mut adj_week_no = use_signal(String::new);

    let target_ymd = lookup_date.read().clone();
    let (cur_sem, semesters, courses, day_sched, students) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        let cur = db.ensure_default_semester().ok();
        let sems = db.list_semesters().unwrap_or_default();
        let crs = db
            .list_courses(cur.as_ref().map(|s| s.id.as_str()))
            .unwrap_or_default();
        let sched = db.semester_schedule_for_date(&target_ymd).ok();
        let stus = db.list_students().unwrap_or_default();
        (cur, sems, crs, sched, stus)
    };

    let selected_course = active_course_id
        .read()
        .as_ref()
        .and_then(|cid| courses.iter().find(|c| &c.id == cid).cloned());
    let selected_student = active_student_id
        .read()
        .as_ref()
        .and_then(|sid| students.iter().find(|s| &s.id == sid).cloned());

    let cur_tab = tab.read().clone();
    let cur_sem_id_for_adj = cur_sem.as_ref().map(|s| s.id.clone()).unwrap_or_default();

    rsx! {
        div {
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "教学排课与硕博研究生培养" }
                        if let Some(sem) = &cur_sem {
                            span { class: "pill pill-brand", "{sem.name}" }
                        }
                        span { class: "pill pill-muted", "在授课程 {courses.len()} 门 · 在读学生 {students.len()} 人" }
                    }
                    p { class: "page-subtitle",
                        "18 周单双周排课与法定节假日调休补课推算 · 课程教学周大纲/反思与 Zotero 书单 · 硕博研究生 8 阶段培养节点与仅导师可见备忘"
                    }
                }
                div { style: "display: flex; gap: 8px; align-items: center;",
                    div { class: "seg-tabs",
                        button {
                            class: if cur_tab == "schedule" { "seg-tab active" } else { "seg-tab" },
                            onclick: move |_| tab.set("schedule".to_string()),
                            "📅 学期课表与调休排课"
                        }
                        button {
                            class: if cur_tab == "students" { "seg-tab active" } else { "seg-tab" },
                            onclick: move |_| tab.set("students".to_string()),
                            "🎓 研究生培养档案 ({students.len()})"
                        }
                    }
                    if cur_tab == "schedule" {
                        button {
                            class: "ws-btn-primary",
                            onclick: move |_| show_new_course.set(true),
                            "+ 新建课程"
                        }
                    } else {
                        button {
                            class: "ws-btn-primary",
                            onclick: move |_| show_new_student.set(true),
                            "+ 新建学生档案"
                        }
                    }
                }
            }

            if cur_tab == "schedule" {
                // 1. 任意日期教学周次与节假日调休课表即时推算横幅
                div { class: "ws-card", style: "padding: 14px 16px; margin-bottom: 14px;",
                    div { style: "display: flex; justify-content: space-between; align-items: center; gap: 10px; flex-wrap: wrap;",
                        div { style: "display: flex; align-items: center; gap: 8px; flex-wrap: wrap;",
                            strong { style: "font-size: 13.5px;", "🗓️ 日期排课与调休推算：" }
                            input {
                                class: "ws-input",
                                style: "width: 150px;",
                                r#type: "date",
                                value: "{lookup_date}",
                                oninput: move |e| lookup_date.set(e.value())
                            }
                            button {
                                class: "ws-btn-ghost",
                                style: "font-size: 12px;",
                                onclick: move |_| lookup_date.set(AppStore::today_ymd()),
                                "回到今日"
                            }
                            if let Some(sc) = &day_sched {
                                if let Some(wk) = sc.week_number {
                                    span { class: "pill pill-brand", "第 {wk} 教学周" }
                                } else {
                                    span { class: "pill pill-muted", "假期 / 非教学周" }
                                }
                                span { class: "pill pill-internal",
                                    "自然日：{weekday_label_zh(sc.natural_weekday)}"
                                }
                                if sc.is_holiday_off {
                                    span { class: "pill pill-official",
                                        "🏖️ 停课放假：{sc.adjustment_label.clone().unwrap_or_default()}"
                                    }
                                } else if sc.effective_weekday != sc.natural_weekday {
                                    span { class: "pill pill-warning",
                                        "🔄 调休补课（按{weekday_label_zh(sc.effective_weekday)}课表 · {sc.adjustment_label.clone().unwrap_or_default()}）"
                                    }
                                } else if let Some(lbl) = &sc.adjustment_label {
                                    span { class: "pill pill-purple", "{lbl}" }
                                }
                            }
                        }
                        button {
                            class: "ws-btn-secondary",
                            style: "font-size: 12px;",
                            onclick: move |_| {
                                let cur = *show_sem_cfg.read();
                                show_sem_cfg.set(!cur);
                            },
                            if *show_sem_cfg.read() {
                                "收起学期与调休配置"
                            } else {
                                "⚙️ 学期基准日与节假日调休配置"
                            }
                        }
                    }

                    if let Some(sc) = &day_sched {
                        div { style: "margin-top: 10px; padding-top: 10px; border-top: 1px solid var(--border-subtle); font-size: 12.5px;",
                            if sc.is_holiday_off {
                                span { style: "color: var(--text-secondary);",
                                    "当日处于法定节假日停课期间，无排课任务。"
                                }
                            } else if sc.courses_today.is_empty() {
                                span { style: "color: var(--text-muted);",
                                    "当日（按{weekday_label_zh(sc.effective_weekday)}课表核对单双周后）无应授课程。"
                                }
                            } else {
                                div { style: "display: flex; flex-wrap: wrap; gap: 8px; align-items: center;",
                                    span { style: "font-weight: 600; color: var(--brand);",
                                        "当日应授课程 ({sc.courses_today.len()} 门)："
                                    }
                                    for tc in &sc.courses_today {
                                        {
                                            let cid_jump = tc.id.clone();
                                            rsx! {
                                                button {
                                                    key: "today-crs-{tc.id}",
                                                    class: "ws-btn-secondary",
                                                    style: "padding: 4px 10px; font-size: 12px;",
                                                    onclick: move |_| active_course_id.set(Some(cid_jump.clone())),
                                                    "⏰ {tc.time_slot} · 《{tc.name}》"
                                                    if !tc.classroom.is_empty() { " @{tc.classroom}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 2. 学期基准日与节假日调休规则配置抽屉面板
                if *show_sem_cfg.read() {
                    div { class: "wb-columns", style: "margin-bottom: 14px;",
                        div { class: "ws-card", style: "padding: 14px 16px;",
                            h3 { style: "margin: 0 0 10px 0; font-size: 14.5px;", "📆 学期首周一基准管理" }
                            if let Some(sem) = &cur_sem {
                                div { class: "ws-subtle", style: "padding: 9px 11px; margin-bottom: 10px; font-size: 12px;",
                                    "当前激活学期："
                                    strong { "{sem.name}" }
                                    " · 首周一 {sem.first_monday_date} · 共 {sem.total_weeks} 教学周（已登记 {sem.adjustments.len()} 条调休规则）"
                                }
                            }
                            if semesters.len() > 1 {
                                div { style: "display: flex; gap: 6px; flex-wrap: wrap; margin-bottom: 10px;",
                                    for s in &semesters {
                                        span {
                                            key: "sem-chip-{s.id}",
                                            class: if s.is_current { "pill pill-brand" } else { "pill pill-muted" },
                                            "{s.name} ({s.first_monday_date})"
                                        }
                                    }
                                }
                            }
                            div { style: "display: grid; grid-template-columns: 1.4fr 136px 76px auto; gap: 6px;",
                                input {
                                    class: "ws-input",
                                    placeholder: "新学期名称（如 2026-2027 第二学期）",
                                    value: "{sem_name}",
                                    oninput: move |e| sem_name.set(e.value())
                                }
                                input {
                                    class: "ws-input",
                                    r#type: "date",
                                    title: "第 1 教学周周一日期",
                                    value: "{sem_monday}",
                                    oninput: move |e| sem_monday.set(e.value())
                                }
                                input {
                                    class: "ws-input",
                                    r#type: "number",
                                    placeholder: "周数",
                                    value: "{sem_weeks}",
                                    oninput: move |e| sem_weeks.set(e.value())
                                }
                                button {
                                    class: "ws-btn-primary",
                                    style: "padding: 5px 11px; font-size: 12px;",
                                    onclick: move |_| {
                                        let wks = sem_weeks.read().parse::<i32>().unwrap_or(18);
                                        let res = store.db.read().borrow().create_semester(
                                            &sem_name.read(),
                                            &sem_monday.read(),
                                            wks,
                                            true,
                                        );
                                        match res {
                                            Ok(s) => {
                                                sem_name.set(String::new());
                                                store.bump();
                                                store.show_toast(format!("已切换至新学期：{}", s.name));
                                            }
                                            Err(e) => store.show_toast(e.to_string()),
                                        }
                                    },
                                    "设为当前学期"
                                }
                            }
                        }

                        div { class: "ws-card", style: "padding: 14px 16px;",
                            h3 { style: "margin: 0 0 10px 0; font-size: 14.5px;", "🏖️ 法定节假日停课与调休补课规则" }
                            div { style: "display: grid; grid-template-columns: 132px 116px 1fr; gap: 6px; margin-bottom: 6px;",
                                input {
                                    class: "ws-input",
                                    r#type: "date",
                                    value: "{adj_date}",
                                    oninput: move |e| adj_date.set(e.value())
                                }
                                select {
                                    class: "ws-select",
                                    value: "{adj_kind}",
                                    onchange: move |e| adj_kind.set(e.value()),
                                    option { value: "holiday_off", "停课放假" }
                                    option { value: "makeup_class", "调休补课" }
                                }
                                input {
                                    class: "ws-input",
                                    placeholder: "说明（如：国庆放假 / 国庆调休补周五课）",
                                    value: "{adj_label}",
                                    oninput: move |e| adj_label.set(e.value())
                                }
                            }
                            div { style: "display: flex; gap: 6px; align-items: center; margin-bottom: 8px;",
                                if *adj_kind.read() == "makeup_class" {
                                    select {
                                        class: "ws-select",
                                        style: "width: 140px;",
                                        value: "{adj_weekday}",
                                        onchange: move |e| adj_weekday.set(e.value()),
                                        option { value: "1", "补周一课表" }
                                        option { value: "2", "补周二课表" }
                                        option { value: "3", "补周三课表" }
                                        option { value: "4", "补周四课表" }
                                        option { value: "5", "补周五课表" }
                                    }
                                    input {
                                        class: "ws-input",
                                        style: "width: 140px;",
                                        r#type: "number",
                                        placeholder: "指定教学周(选填)",
                                        value: "{adj_week_no}",
                                        oninput: move |e| adj_week_no.set(e.value())
                                    }
                                }
                                button {
                                    class: "ws-btn-secondary",
                                    style: "padding: 5px 12px; font-size: 12px; margin-left: auto;",
                                    onclick: move |_| {
                                        if cur_sem_id_for_adj.is_empty() {
                                            return;
                                        }
                                        let kind = adj_kind.read().clone();
                                        let lbl = {
                                            let raw = adj_label.read().trim().to_string();
                                            if raw.is_empty() {
                                                if kind == "holiday_off" { "节假日停课".to_string() } else { "调休补课".to_string() }
                                            } else {
                                                raw
                                            }
                                        };
                                        let rule = HolidayAdjustmentRule {
                                            date: adj_date.read().trim().to_string(),
                                            kind: kind.clone(),
                                            label: lbl,
                                            makeup_weekday: if kind == "makeup_class" {
                                                adj_weekday.read().parse::<i32>().ok()
                                            } else {
                                                None
                                            },
                                            makeup_week_number: if kind == "makeup_class" {
                                                adj_week_no.read().trim().parse::<i32>().ok()
                                            } else {
                                                None
                                            },
                                        };
                                        if store.db.read().borrow().add_semester_adjustment(&cur_sem_id_for_adj, rule).is_ok() {
                                            adj_label.set(String::new());
                                            store.bump();
                                            store.show_toast("已保存节假日/调休排课规则");
                                        }
                                    },
                                    "+ 保存调休规则"
                                }
                            }
                            if let Some(sem) = &cur_sem {
                                for r in &sem.adjustments {
                                    {
                                        let sid_del = sem.id.clone();
                                        let dt_del = r.date.clone();
                                        rsx! {
                                            div {
                                                key: "adj-{r.date}",
                                                class: "ws-subtle",
                                                style: "padding: 6px 10px; margin-bottom: 5px; font-size: 12px; display: flex; justify-content: space-between; align-items: center;",
                                                span {
                                                    strong { "{r.date} " }
                                                    if r.kind == "holiday_off" {
                                                        span { class: "pill pill-official", "停课" }
                                                    } else {
                                                        span { class: "pill pill-warning",
                                                            "补{weekday_label_zh(r.makeup_weekday.unwrap_or(1))}"
                                                        }
                                                    }
                                                    " {r.label}"
                                                }
                                                button {
                                                    class: "ws-btn-ghost",
                                                    style: "color: var(--danger); padding: 2px 6px;",
                                                    onclick: move |_| {
                                                        if store.db.read().borrow().delete_semester_adjustment(&sid_del, &dt_del).is_ok() {
                                                            store.bump();
                                                        }
                                                    },
                                                    "×"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 3. 学期课程卡片矩阵
                if courses.is_empty() {
                    div {
                        class: "ws-card",
                        style: "padding: 36px 20px; text-align: center; color: var(--text-muted);",
                        "当前学期尚未录入讲授课程，点击右上角「+ 新建课程」添加本科或研究生课程。"
                    }
                } else {
                    div { style: "display: grid; grid-template-columns: repeat(auto-fill, minmax(330px, 1fr)); gap: 12px;",
                        for crs in courses.clone() {
                            {
                                let cid = crs.id.clone();
                                let parity_zh = match crs.week_parity.as_str() {
                                    "odd" => "单周",
                                    "even" => "双周",
                                    _ => "每周",
                                };
                                rsx! {
                                    div {
                                        key: "crs-{crs.id}",
                                        class: "ws-card",
                                        style: "padding: 15px 16px; cursor: pointer;",
                                        onclick: move |_| active_course_id.set(Some(cid.clone())),
                                        div { style: "display: flex; justify-content: space-between; align-items: center; gap: 6px; margin-bottom: 8px;",
                                            div { style: "display: flex; gap: 6px; flex-wrap: wrap;",
                                                span { class: "pill pill-brand", "{weekday_label_zh(crs.weekday)} {crs.time_slot}" }
                                                span { class: "pill pill-internal", "{crs.target_audience}" }
                                                span { class: "pill pill-muted", "第{crs.start_week}-{crs.end_week}周 ({parity_zh})" }
                                            }
                                            if !crs.course_code.is_empty() {
                                                span { class: "folio-version-pill", "{crs.course_code}" }
                                            }
                                        }
                                        h3 { style: "margin: 0 0 6px 0; font-size: 15.5px;", "{crs.name}" }
                                        div { style: "font-size: 12px; color: var(--text-secondary); margin-bottom: 8px;",
                                            "{crs.course_type} · {crs.credits} 学分 / {crs.total_hours} 学时"
                                            if !crs.classroom.is_empty() { " · 📍 {crs.classroom}" }
                                        }
                                        div { style: "display: flex; justify-content: space-between; align-items: center; font-size: 11.5px; color: var(--text-muted); border-top: 1px solid var(--border-subtle); padding-top: 8px;",
                                            span { "考核：{crs.assessment_method}" }
                                            span { class: "pill pill-success", "已备课/反思 {crs.session_count} 周 →" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                // Tab 2：硕博研究生培养指导档案
                if students.is_empty() {
                    div {
                        class: "ws-card",
                        style: "padding: 36px 20px; text-align: center; color: var(--text-muted);",
                        "尚未建立硕博研究生或本科毕设指导档案，点击右上角「+ 新建学生档案」开启全流程培养追踪。"
                    }
                } else {
                    div { style: "display: grid; grid-template-columns: repeat(auto-fill, minmax(340px, 1fr)); gap: 12px;",
                        for stu in students.clone() {
                            {
                                let sid = stu.id.clone();
                                let done_steps = stu.milestones.iter().filter(|m| m.done).count();
                                let total_steps = stu.milestones.len().max(1);
                                let pct = (done_steps * 100) / total_steps;
                                let next_step = stu
                                    .milestones
                                    .iter()
                                    .find(|m| !m.done)
                                    .map(|m| m.step.as_str())
                                    .unwrap_or("全部培养节点已完成");
                                rsx! {
                                    div {
                                        key: "stu-{stu.id}",
                                        class: "ws-card",
                                        style: "padding: 15px 16px; cursor: pointer;",
                                        onclick: move |_| active_student_id.set(Some(sid.clone())),
                                        div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                                            div { style: "display: flex; align-items: center; gap: 6px;",
                                                strong { style: "font-size: 15.5px;", "{stu.name}" }
                                                span { class: "pill pill-brand", "{stu.enrollment_year}级 {stu.program_type}" }
                                                span { class: "pill pill-muted", "{stu.current_status}" }
                                            }
                                            span { style: "font-size: 11.5px; color: var(--text-muted);",
                                                "预计毕业 {stu.expected_graduation}"
                                            }
                                        }
                                        if !stu.research_direction.is_empty() {
                                            div { style: "font-size: 12.5px; color: var(--text-secondary); margin-bottom: 8px;",
                                                "研究方向：{stu.research_direction}"
                                            }
                                        }
                                        div { style: "font-size: 12px; display: flex; justify-content: space-between; margin-bottom: 5px;",
                                            span { style: "color: var(--text-secondary);", "当前阶段：{next_step}" }
                                            span { style: "font-weight: 600; color: var(--brand);", "{done_steps} / {total_steps} ({pct}%)" }
                                        }
                                        div { style: "height: 6px; border-radius: 999px; background: var(--bg-subtle); overflow: hidden; margin-bottom: 9px;",
                                            div {
                                                style: format!(
                                                    "height: 100%; width: {}%; background: var(--brand);",
                                                    pct.clamp(5, 100)
                                                )
                                            }
                                        }
                                        div { style: "display: flex; justify-content: space-between; align-items: center; font-size: 11.5px; color: var(--text-muted);",
                                            span { "指导谈话记录 {stu.supervision_count} 次" }
                                            if !stu.faculty_only_memo.is_empty() {
                                                span { class: "pill pill-warning", "🔒 含导师私密备忘" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if *show_new_course.read() {
                CourseFormModal {
                    semester_id: cur_sem.as_ref().map(|s| s.id.clone()).unwrap_or_default(),
                    on_close: move |_| show_new_course.set(false),
                }
            }

            if let Some(crs) = selected_course {
                CourseDetailDrawer {
                    key: "{crs.id}",
                    course: crs,
                    on_close: move |_| active_course_id.set(None),
                }
            }

            if *show_new_student.read() {
                StudentFormModal {
                    on_close: move |_| show_new_student.set(false),
                }
            }

            if let Some(stu) = selected_student {
                StudentDetailDrawer {
                    key: "{stu.id}",
                    student: stu,
                    on_close: move |_| active_student_id.set(None),
                }
            }
        }
    }
}

#[component]
fn CourseFormModal(semester_id: String, on_close: EventHandler<()>) -> Element {
    let mut store = use_context::<AppStore>();
    let mut name = use_signal(String::new);
    let mut code = use_signal(String::new);
    let mut audience = use_signal(|| "本科生".to_string());
    let mut ctype = use_signal(|| "专业核心课".to_string());
    let mut credits = use_signal(|| "2.0".to_string());
    let mut hours = use_signal(|| "32".to_string());
    let mut start_wk = use_signal(|| "1".to_string());
    let mut end_wk = use_signal(|| "16".to_string());
    let mut parity = use_signal(|| "all".to_string());
    let mut weekday = use_signal(|| "1".to_string());
    let mut slot = use_signal(|| "08:30-10:05".to_string());
    let mut room = use_signal(String::new);
    let mut method = use_signal(|| "平时成绩 40% + 期末课程论文 60%".to_string());

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "modal-card",
                style: "padding: 18px 20px; max-width: 540px;",
                onclick: move |e| e.stop_propagation(),
                h3 { style: "margin: 0 0 14px 0; font-size: 16px;", "新建学期讲授课程" }

                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "课程名称 *" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "如：国际政治经济学导论",
                            value: "{name}",
                            oninput: move |e| name.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "课程代码" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "如：POLI3012",
                            value: "{code}",
                            oninput: move |e| code.set(e.value())
                        }
                    }
                }

                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "授课对象" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{audience}",
                            onchange: move |e| audience.set(e.value()),
                            option { value: "本科生", "本科生" }
                            option { value: "硕士研究生", "硕士研究生" }
                            option { value: "博士研究生", "博士研究生" }
                            option { value: "本硕贯通", "本硕贯通" }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "课程性质" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{ctype}",
                            oninput: move |e| ctype.set(e.value())
                        }
                    }
                }

                div { style: "display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 10px;",
                    div { class: "form-field",
                        label { class: "form-label", "星期" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{weekday}",
                            onchange: move |e| weekday.set(e.value()),
                            option { value: "1", "周一" }
                            option { value: "2", "周二" }
                            option { value: "3", "周三" }
                            option { value: "4", "周四" }
                            option { value: "5", "周五" }
                            option { value: "6", "周六" }
                            option { value: "7", "周日" }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "节次时间" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{slot}",
                            oninput: move |e| slot.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "单双周" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{parity}",
                            onchange: move |e| parity.set(e.value()),
                            option { value: "all", "每周授课" }
                            option { value: "odd", "仅单周" }
                            option { value: "even", "仅双周" }
                        }
                    }
                }

                div { style: "display: grid; grid-template-columns: 1fr 1fr 1fr 1fr; gap: 8px;",
                    div { class: "form-field",
                        label { class: "form-label", "起始周" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            r#type: "number",
                            value: "{start_wk}",
                            oninput: move |e| start_wk.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "结束周" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            r#type: "number",
                            value: "{end_wk}",
                            oninput: move |e| end_wk.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "学分" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{credits}",
                            oninput: move |e| credits.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "总学时" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            r#type: "number",
                            value: "{hours}",
                            oninput: move |e| hours.set(e.value())
                        }
                    }
                }

                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "教室 / 地点" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "如：中心校区教学主楼 304",
                            value: "{room}",
                            oninput: move |e| room.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "考核方式" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{method}",
                            oninput: move |e| method.set(e.value())
                        }
                    }
                }

                div { style: "display: flex; justify-content: flex-end; gap: 8px; margin-top: 14px;",
                    button { class: "ws-btn-secondary", onclick: move |_| on_close.call(()), "取消" }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| {
                            let res = store.db.read().borrow().create_course(&NewCourseInput {
                                semester_id: semester_id.clone(),
                                name: name.read().clone(),
                                course_code: code.read().clone(),
                                target_audience: audience.read().clone(),
                                course_type: ctype.read().clone(),
                                credits: credits.read().parse().unwrap_or(2.0),
                                total_hours: hours.read().parse().unwrap_or(32),
                                start_week: start_wk.read().parse().unwrap_or(1),
                                end_week: end_wk.read().parse().unwrap_or(16),
                                week_parity: parity.read().clone(),
                                weekday: weekday.read().parse().unwrap_or(1),
                                time_slot: slot.read().clone(),
                                classroom: room.read().clone(),
                                instructors_text: String::new(),
                                assessment_method: method.read().clone(),
                                zotero_collection_key: String::new(),
                                visibility: Visibility::Private,
                            });
                            match res {
                                Ok(_) => {
                                    store.bump();
                                    store.show_toast("已创建新课程");
                                    on_close.call(());
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "创建课程"
                    }
                }
            }
        }
    }
}

#[component]
fn CourseDetailDrawer(course: Course, on_close: EventHandler<()>) -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let sessions = store
        .db
        .read()
        .borrow()
        .list_course_sessions(&course.id)
        .unwrap_or_default();

    let mut wk_num = use_signal(|| ((sessions.len() as i32) + 1).to_string());
    let mut topic = use_signal(String::new);
    let mut readings = use_signal(String::new);
    let mut reflection = use_signal(String::new);

    let cid_del = course.id.clone();
    let cid_ses = course.id.clone();

    rsx! {
        div {
            class: "drawer-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "drawer-panel",
                style: "max-width: 620px;",
                onclick: move |e| e.stop_propagation(),

                div { class: "drawer-header",
                    div {
                        div { style: "display: flex; gap: 6px; flex-wrap: wrap; margin-bottom: 6px;",
                            span { class: "pill pill-brand", "{weekday_label_zh(course.weekday)} {course.time_slot}" }
                            span { class: "pill pill-internal", "{course.target_audience}" }
                            span { class: "pill pill-muted", "第{course.start_week}-{course.end_week}周" }
                        }
                        h3 { style: "margin: 0; font-size: 16.5px;", "{course.name}" }
                    }
                    button { class: "icon-btn", onclick: move |_| on_close.call(()), "×" }
                }

                div { style: "padding: 9px 20px; border-bottom: 1px solid var(--border-light); background: var(--bg-subtle); display: flex; justify-content: space-between; align-items: center;",
                    span { style: "font-size: 12px; color: var(--text-secondary);",
                        "{course.credits} 学分 · {course.total_hours} 学时"
                        if !course.classroom.is_empty() { " · 📍 {course.classroom}" }
                    }
                    button {
                        class: "ws-btn-ghost",
                        style: "color: var(--danger); font-size: 12px;",
                        onclick: move |_| {
                            if store.db.read().borrow().soft_delete_course(&cid_del).is_ok() {
                                store.bump();
                                store.show_toast("课程已移入回收站");
                                on_close.call(());
                            }
                        },
                        "删除课程"
                    }
                }

                div { class: "drawer-body",
                    div { class: "ws-card", style: "padding: 12px 14px; margin-bottom: 14px;",
                        div { style: "font-size: 13px; font-weight: 600; margin-bottom: 8px;",
                            "📖 录入/更新教学周大纲与课后教学反思"
                        }
                        div { style: "display: grid; grid-template-columns: 90px 1fr; gap: 8px; margin-bottom: 7px;",
                            input {
                                class: "ws-input",
                                r#type: "number",
                                placeholder: "教学周",
                                value: "{wk_num}",
                                oninput: move |e| wk_num.set(e.value())
                            }
                            input {
                                class: "ws-input",
                                placeholder: "本周讲授专题名称 *",
                                value: "{topic}",
                                oninput: move |e| topic.set(e.value())
                            }
                        }
                        input {
                            class: "ws-input",
                            style: "width: 100%; margin-bottom: 7px;",
                            placeholder: "必读文献 / 史料选读安排（选填）",
                            value: "{readings}",
                            oninput: move |e| readings.set(e.value())
                        }
                        div { style: "display: flex; gap: 8px;",
                            input {
                                class: "ws-input",
                                style: "flex: 1;",
                                placeholder: "课后教学反思、课堂互动效果与明年改进点（选填）",
                                value: "{reflection}",
                                oninput: move |e| reflection.set(e.value())
                            }
                            button {
                                class: "ws-btn-primary",
                                style: "padding: 5px 12px; font-size: 12px;",
                                onclick: move |_| {
                                    let w = wk_num.read().parse::<i32>().unwrap_or(1);
                                    let res = store.db.read().borrow().upsert_course_session(
                                        &cid_ses,
                                        w,
                                        &topic.read(),
                                        &readings.read(),
                                        &reflection.read(),
                                    );
                                    match res {
                                        Ok(_) => {
                                            wk_num.set((w + 1).to_string());
                                            topic.set(String::new());
                                            readings.set(String::new());
                                            reflection.set(String::new());
                                            store.bump();
                                            store.show_toast("已保存教学周大纲与反思");
                                        }
                                        Err(e) => store.show_toast(e.to_string()),
                                    }
                                },
                                "保存周次"
                            }
                        }
                    }

                    if sessions.is_empty() {
                        div {
                            class: "ws-subtle",
                            style: "padding: 18px; text-align: center; color: var(--text-muted); font-size: 12.5px;",
                            "暂未录入教学周大纲记录"
                        }
                    } else {
                        for ses in sessions {
                            div {
                                key: "cses-{ses.id}",
                                class: "ws-subtle",
                                style: "padding: 10px 12px; margin-bottom: 8px; font-size: 12.5px;",
                                div { style: "display: flex; align-items: center; gap: 8px; margin-bottom: 4px;",
                                    span { class: "pill pill-brand", "第 {ses.week_number} 周" }
                                    strong { "{ses.topic}" }
                                }
                                if !ses.readings_note.is_empty() {
                                    div { style: "color: var(--text-secondary); margin-top: 3px;",
                                        "📚 阅读书目：{ses.readings_note}"
                                    }
                                }
                                if !ses.reflection_log.is_empty() {
                                    div { style: "color: var(--text-muted); margin-top: 3px;",
                                        "💡 课后反思：{ses.reflection_log}"
                                    }
                                }
                            }
                        }
                    }

                    ZoteroLinksPanel {
                        entity_type: "course".to_string(),
                        entity_id: course.id.clone(),
                    }
                }
            }
        }
    }
}

#[component]
fn StudentFormModal(on_close: EventHandler<()>) -> Element {
    let mut store = use_context::<AppStore>();
    let mut name = use_signal(String::new);
    let mut number = use_signal(String::new);
    let mut year = use_signal(|| "2026".to_string());
    let mut ptype = use_signal(|| "学硕".to_string());
    let mut direction = use_signal(String::new);
    let mut grad = use_signal(|| "2029-06".to_string());
    let mut memo = use_signal(String::new);

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "modal-card",
                style: "padding: 18px 20px; max-width: 500px;",
                onclick: move |e| e.stop_propagation(),
                h3 { style: "margin: 0 0 14px 0; font-size: 16px;", "新建硕博研究生 / 毕设学生培养档案" }

                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "学生姓名 *" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{name}",
                            oninput: move |e| name.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "学号（选填）" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{number}",
                            oninput: move |e| number.set(e.value())
                        }
                    }
                }

                div { style: "display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 8px;",
                    div { class: "form-field",
                        label { class: "form-label", "培养层次" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{ptype}",
                            onchange: move |e| ptype.set(e.value()),
                            option { value: "博士", "博士研究生" }
                            option { value: "学硕", "学术型硕士" }
                            option { value: "专硕", "专业型硕士" }
                            option { value: "本科毕设", "本科毕业论文" }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "入学年份" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            r#type: "number",
                            value: "{year}",
                            oninput: move |e| year.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "预计毕业年月" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "2029-06",
                            value: "{grad}",
                            oninput: move |e| grad.set(e.value())
                        }
                    }
                }

                div { class: "form-field",
                    label { class: "form-label", "学位论文选题 / 研究方向" }
                    input {
                        class: "ws-input",
                        style: "width: 100%;",
                        placeholder: "如：数字贸易治理与长三角制度型开放",
                        value: "{direction}",
                        oninput: move |e| direction.set(e.value())
                    }
                }

                div { class: "form-field",
                    label { class: "form-label", "🔒 仅导师可见培养备忘（faculty_only，学生端绝不可见）" }
                    textarea {
                        class: "ws-textarea",
                        style: "width: 100%;",
                        rows: "2",
                        placeholder: "学术潜力、写作短板、奖助建议或就业意向等私密评估...",
                        value: "{memo}",
                        oninput: move |e| memo.set(e.value())
                    }
                }

                div { style: "display: flex; justify-content: flex-end; gap: 8px; margin-top: 14px;",
                    button { class: "ws-btn-secondary", onclick: move |_| on_close.call(()), "取消" }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| {
                            let res = store.db.read().borrow().create_student(&NewStudentInput {
                                name: name.read().clone(),
                                student_number: number.read().clone(),
                                enrollment_year: year.read().parse().unwrap_or(2026),
                                program_type: ptype.read().clone(),
                                research_direction: direction.read().clone(),
                                expected_graduation: grad.read().clone(),
                                current_status: "在读".to_string(),
                                linked_thesis_writing_id: None,
                                faculty_only_memo: memo.read().clone(),
                                visibility: Visibility::Private,
                            });
                            match res {
                                Ok(_) => {
                                    store.bump();
                                    store.show_toast("已建立学生培养档案（自动初始化 8 阶段培养里程碑）");
                                    on_close.call(());
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "保存档案"
                    }
                }
            }
        }
    }
}

#[component]
fn StudentDetailDrawer(student: Student, on_close: EventHandler<()>) -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let records = store
        .db
        .read()
        .borrow()
        .list_supervision_records(&student.id)
        .unwrap_or_default();

    let mut memo_txt = use_signal(|| student.faculty_only_memo.clone());
    let mut rec_date = use_signal(AppStore::today_ymd);
    let mut rec_kind = use_signal(|| "日常指导".to_string());
    let mut rec_prog = use_signal(String::new);
    let mut rec_fb = use_signal(String::new);
    let mut rec_next = use_signal(String::new);

    let sid_del = student.id.clone();
    let sid_memo = student.id.clone();
    let sid_rec = student.id.clone();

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
                            span { class: "pill pill-brand", "{student.enrollment_year}级 {student.program_type}" }
                            span { class: "pill pill-muted", "{student.current_status}" }
                            span { class: "pill pill-internal", "预计毕业 {student.expected_graduation}" }
                        }
                        h3 { style: "margin: 0; font-size: 16.5px;", "{student.name} · 培养与学位论文指导档案" }
                    }
                    button { class: "icon-btn", onclick: move |_| on_close.call(()), "×" }
                }

                div { style: "padding: 9px 20px; border-bottom: 1px solid var(--border-light); background: var(--bg-subtle); display: flex; justify-content: space-between; align-items: center;",
                    span { style: "font-size: 12px; color: var(--text-secondary);",
                        if student.research_direction.is_empty() {
                            "选题方向待定"
                        } else {
                            "研究方向：{student.research_direction}"
                        }
                    }
                    button {
                        class: "ws-btn-ghost",
                        style: "color: var(--danger); font-size: 12px;",
                        onclick: move |_| {
                            if store.db.read().borrow().soft_delete_student(&sid_del).is_ok() {
                                store.bump();
                                store.show_toast("学生培养档案已移入回收站");
                                on_close.call(());
                            }
                        },
                        "移入回收站"
                    }
                }

                div { class: "drawer-body",
                    // 1. 8 阶段培养里程碑勾选矩阵
                    div { style: "margin-bottom: 16px;",
                        div { style: "font-size: 13px; font-weight: 600; margin-bottom: 8px;",
                            "🎯 硕博培养 8 阶段里程碑（点击即可切换完成状态）"
                        }
                        div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 7px;",
                            for (idx, ms) in student.milestones.iter().enumerate() {
                                {
                                    let sid_ms = student.id.clone();
                                    let done = ms.done;
                                    rsx! {
                                        button {
                                            key: "ms-{idx}",
                                            class: "ws-subtle",
                                            style: if done {
                                                "padding: 8px 10px; text-align: left; cursor: pointer; border: 1px solid var(--success); background: var(--bg-surface); font-size: 12px;"
                                            } else {
                                                "padding: 8px 10px; text-align: left; cursor: pointer; border: 1px solid var(--border-subtle); font-size: 12px;"
                                            },
                                            onclick: move |_| {
                                                if store.db.read().borrow().toggle_student_milestone(&sid_ms, idx).is_ok() {
                                                    store.bump();
                                                }
                                            },
                                            div { style: "display: flex; justify-content: space-between; align-items: center;",
                                                span { style: if done { "font-weight: 600; color: var(--success);" } else { "font-weight: 500;" },
                                                    if done { "✓ " } else { "○ " }
                                                    "{idx + 1}. {ms.step}"
                                                }
                                                if let Some(cd) = &ms.completed_date {
                                                    span { style: "font-size: 10.5px; color: var(--text-muted);", "{cd}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // 2. 仅导师可见私密备忘 (faculty_only_memo)
                    div { class: "ws-card", style: "padding: 12px 14px; margin-bottom: 16px;",
                        div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 6px;",
                            div { style: "display: flex; align-items: center; gap: 6px;",
                                span { style: "font-size: 13px; font-weight: 600;", "🔒 导师私密评估备忘" }
                                span { class: "pill pill-warning", "faculty_only 权限保护" }
                            }
                            button {
                                class: "ws-btn-secondary",
                                style: "padding: 3px 10px; font-size: 12px;",
                                onclick: move |_| {
                                    if store.db.read().borrow().update_student_faculty_memo(&sid_memo, &memo_txt.read()).is_ok() {
                                        store.bump();
                                        store.show_toast("导师私密备忘已保存");
                                    }
                                },
                                "保存备忘"
                            }
                        }
                        textarea {
                            class: "ws-textarea",
                            style: "width: 100%;",
                            rows: "2",
                            placeholder: "记录不对学生公开的培养评估、盲审风险提示或推荐信要点...",
                            value: "{memo_txt}",
                            oninput: move |e| memo_txt.set(e.value())
                        }
                    }

                    // 3. 指导谈话与论文批改记录流
                    div { style: "margin-bottom: 14px;",
                        div { style: "font-size: 13px; font-weight: 600; margin-bottom: 8px;",
                            "📝 新增指导谈话 / 论文批阅记录（共 {records.len()} 条）"
                        }
                        div { class: "ws-subtle", style: "padding: 11px; margin-bottom: 10px;",
                            div { style: "display: grid; grid-template-columns: 140px 140px 1fr; gap: 6px; margin-bottom: 7px;",
                                input {
                                    class: "ws-input",
                                    r#type: "date",
                                    value: "{rec_date}",
                                    oninput: move |e| rec_date.set(e.value())
                                }
                                select {
                                    class: "ws-select",
                                    value: "{rec_kind}",
                                    onchange: move |e| rec_kind.set(e.value()),
                                    option { value: "日常指导", "日常指导面谈" }
                                    option { value: "论文批改", "章节初稿批改" }
                                    option { value: "开题/中期把关", "开题/中期把关" }
                                    option { value: "预答辩/盲审修改", "预答辩/盲审修改" }
                                }
                                input {
                                    class: "ws-input",
                                    placeholder: "下次交稿约定日期 YYYY-MM-DD（选填）",
                                    value: "{rec_next}",
                                    oninput: move |e| rec_next.set(e.value())
                                }
                            }
                            input {
                                class: "ws-input",
                                style: "width: 100%; margin-bottom: 6px;",
                                placeholder: "学生阶段进展汇报摘要...",
                                value: "{rec_prog}",
                                oninput: move |e| rec_prog.set(e.value())
                            }
                            div { style: "display: flex; gap: 6px;",
                                input {
                                    class: "ws-input",
                                    style: "flex: 1;",
                                    placeholder: "导师修改意见与文献增补建议 *",
                                    value: "{rec_fb}",
                                    oninput: move |e| rec_fb.set(e.value())
                                }
                                button {
                                    class: "ws-btn-primary",
                                    style: "padding: 5px 12px; font-size: 12px;",
                                    onclick: move |_| {
                                        let nxt = rec_next.read().trim().to_string();
                                        let res = store.db.read().borrow().append_supervision_record(
                                            &sid_rec,
                                            &rec_date.read(),
                                            &rec_kind.read(),
                                            &rec_prog.read(),
                                            &rec_fb.read(),
                                            if nxt.is_empty() { None } else { Some(nxt.as_str()) },
                                        );
                                        match res {
                                            Ok(_) => {
                                                rec_prog.set(String::new());
                                                rec_fb.set(String::new());
                                                rec_next.set(String::new());
                                                store.bump();
                                                store.show_toast("已登记指导谈话记录");
                                            }
                                            Err(e) => store.show_toast(e.to_string()),
                                        }
                                    },
                                    "登记记录"
                                }
                            }
                        }

                        for sr in records {
                            div {
                                key: "sup-{sr.id}",
                                class: "ws-subtle",
                                style: "padding: 10px 12px; margin-bottom: 7px; font-size: 12.5px;",
                                div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 4px;",
                                    div { style: "display: flex; gap: 6px; align-items: center;",
                                        span { class: "pill pill-internal", "{sr.record_kind}" }
                                        strong { "{sr.record_date}" }
                                    }
                                    if let Some(nd) = &sr.next_submission_date {
                                        span { class: "pill pill-official", "下次交稿 {nd}" }
                                    }
                                }
                                if !sr.student_progress.is_empty() {
                                    div { style: "color: var(--text-secondary); margin-bottom: 3px;",
                                        "汇报进展：{sr.student_progress}"
                                    }
                                }
                                if !sr.advisor_feedback.is_empty() {
                                    div { style: "color: var(--text-primary);",
                                        "导师意见：{sr.advisor_feedback}"
                                    }
                                }
                            }
                        }
                    }

                    ZoteroLinksPanel {
                        entity_type: "student".to_string(),
                        entity_id: student.id.clone(),
                    }
                }
            }
        }
    }
}
