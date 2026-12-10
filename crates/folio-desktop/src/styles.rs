/// Folio 桌面客户端内联主题与组件样式表（完整复刻暖纸莫兰迪浅色与深炭护眼暗色双主题）
/// 通过编译期内联注入 WebView `<head>`，零外部构建依赖、100% 离线瞬时渲染。
pub const APP_CSS: &str = r#"
:root {
  --bg-canvas: #f6f5f2;
  --bg-surface: #ffffff;
  --bg-subtle: #f8f7f4;
  --bg-hover: #f0eee8;
  --text-primary: #2b303a;
  --text-secondary: #58606e;
  --text-muted: #848c99;
  --border-light: #e8e5de;
  --border-strong: #d5d0c6;

  --brand: #9e5256;
  --brand-hover: #864347;
  --brand-soft: #faf3f3;
  --brand-border: #ead4d5;
  --cockpit-hero-bg: linear-gradient(135deg, #8b4348 0%, #683238 58%, #4d272d 100%);

  --danger: #b85d63;
  --danger-soft: #fdf4f4;
  --danger-border: #edd0d2;
  --info: #5273a1;
  --info-soft: #f2f6fb;
  --info-border: #d3e0f0;
  --success: #467d69;
  --success-soft: #f2f8f5;
  --success-border: #cce4da;
  --warning: #b07c41;
  --warning-soft: #fbf6ee;
  --warning-border: #eadbc3;
  --purple: #6d4c9c;
  --purple-soft: #f5f1fb;
  --purple-border: #dcd2ef;

  --t0-fg: #ffffff;
  --t0-bg: linear-gradient(135deg, #8e484d 0%, #ab5d62 100%);
  --t1-fg: #9c4b58;
  --t1-bg: #fcf3f4;
  --t1-border: #f0d5d9;
  --t2-fg: #3e6091;
  --t2-bg: #f2f6fb;
  --t2-border: #d5e1f0;
  --t3-fg: #397064;
  --t3-bg: #f1f8f6;
  --t3-border: #cde5df;
  --t4-fg: #525e6e;
  --t4-bg: #f4f5f7;
  --t4-border: #dce0e6;

  --heat-0: #ebe8e1;
  --heat-1: #d2e5dc;
  --heat-2: #9ec8b6;
  --heat-3: #68a48d;
  --heat-4: #3f7a65;
  --shadow-card: 0 1px 2px rgba(43, 48, 58, 0.04);
  --shadow-modal: 0 20px 45px rgba(20, 22, 28, 0.22);
}

[data-theme="dark"] {
  --bg-canvas: #14161a;
  --bg-surface: #1b1e24;
  --bg-subtle: #22262e;
  --bg-hover: #292e38;
  --text-primary: #e4e7ec;
  --text-secondary: #a2aab8;
  --text-muted: #767f8f;
  --border-light: #2c313c;
  --border-strong: #3d4452;

  --brand: #cf7d82;
  --brand-hover: #dc9297;
  --brand-soft: rgba(207, 125, 130, 0.14);
  --brand-border: rgba(207, 125, 130, 0.32);
  --cockpit-hero-bg: linear-gradient(135deg, #5d2c31 0%, #412026 58%, #2a171c 100%);

  --danger: #e08a90;
  --danger-soft: rgba(217, 130, 136, 0.15);
  --danger-border: rgba(217, 130, 136, 0.34);
  --info: #85aad9;
  --info-soft: rgba(126, 163, 212, 0.15);
  --info-border: rgba(126, 163, 212, 0.34);
  --success: #75b59e;
  --success-soft: rgba(113, 176, 153, 0.15);
  --success-border: rgba(113, 176, 153, 0.34);
  --warning: #d8a970;
  --warning-soft: rgba(212, 164, 106, 0.15);
  --warning-border: rgba(212, 164, 106, 0.34);
  --purple: #b89ee0;
  --purple-soft: rgba(164, 133, 214, 0.16);
  --purple-border: rgba(164, 133, 214, 0.34);

  --t0-fg: #fff5f5;
  --t0-bg: linear-gradient(135deg, #8b464b 0%, #ad5b61 100%);
  --t1-fg: #ebb2ba;
  --t1-bg: rgba(176, 86, 98, 0.22);
  --t1-border: rgba(217, 130, 140, 0.35);
  --t2-fg: #a6c4eb;
  --t2-bg: rgba(82, 115, 161, 0.24);
  --t2-border: rgba(126, 163, 212, 0.35);
  --t3-fg: #8fd1bf;
  --t3-bg: rgba(57, 112, 100, 0.24);
  --t3-border: rgba(113, 176, 153, 0.35);
  --t4-fg: #cbd5e1;
  --t4-bg: rgba(100, 116, 139, 0.2);
  --t4-border: rgba(148, 163, 184, 0.28);

  --heat-0: #262b34;
  --heat-1: #214037;
  --heat-2: #2b5b4c;
  --heat-3: #397c67;
  --heat-4: #52a48a;
  --shadow-card: 0 1px 3px rgba(0, 0, 0, 0.22);
  --shadow-modal: 0 24px 54px rgba(0, 0, 0, 0.58);
}

* {
  box-sizing: border-box;
}

html, body {
  margin: 0;
  padding: 0;
  height: 100%;
  font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", "Hiragino Sans GB", "Noto Sans SC", "Microsoft YaHei", sans-serif;
  background-color: var(--bg-canvas);
  color: var(--text-primary);
  font-size: 14px;
  line-height: 1.5;
  font-variant-numeric: tabular-nums;
  -webkit-font-smoothing: antialiased;
}

button, input, select, textarea {
  font-family: inherit;
}

.folio-root {
  display: flex;
  min-height: 100vh;
  background-color: var(--bg-canvas);
  color: var(--text-primary);
}

/* 左侧 WorkspaceShell 导航栏 */
.folio-sidebar {
  width: 248px;
  flex-shrink: 0;
  background-color: var(--bg-surface);
  border-right: 1px solid var(--border-light);
  display: flex;
  flex-direction: column;
  position: fixed;
  top: 0;
  bottom: 0;
  left: 0;
  z-index: 20;
}

.folio-brand-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 14px 16px;
  border-bottom: 1px solid var(--border-light);
}

.folio-brand-left {
  display: flex;
  align-items: center;
  gap: 10px;
}

.folio-brand-title-row {
  display: flex;
  align-items: center;
  gap: 6px;
}

.folio-brand-title {
  font-size: 16px;
  font-weight: 700;
  letter-spacing: -0.01em;
  color: var(--text-primary);
}

.folio-version-pill {
  font-size: 10px;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--brand-soft);
  color: var(--brand);
  border: 1px solid var(--brand-border);
}

.folio-brand-sub {
  font-size: 11px;
  color: var(--text-muted);
}

.icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 32px;
  height: 32px;
  border-radius: 8px;
  border: 1px solid var(--border-light);
  background: var(--bg-subtle);
  color: var(--text-secondary);
  cursor: pointer;
  transition: all 0.14s ease;
}
.icon-btn:hover {
  background: var(--bg-hover);
  color: var(--text-primary);
  border-color: var(--border-strong);
}

.folio-cmdk-wrap {
  padding: 12px 12px 4px 12px;
}

.folio-cmdk-trigger {
  width: 100%;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 7px 10px;
  border-radius: 8px;
  background: var(--bg-subtle);
  border: 1px solid var(--border-light);
  color: var(--text-muted);
  font-size: 12.5px;
  cursor: pointer;
  transition: all 0.14s ease;
}
.folio-cmdk-trigger:hover {
  border-color: var(--brand-border);
  color: var(--text-primary);
  background: var(--bg-hover);
}

.kbd-tag {
  font-size: 11px;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  padding: 1px 5px;
  border-radius: 5px;
  background: var(--bg-surface);
  border: 1px solid var(--border-light);
  color: var(--text-muted);
}

.folio-nav-scroll {
  flex: 1;
  overflow-y: auto;
  padding: 10px 12px 14px 12px;
}

.folio-nav-section-label {
  font-size: 11px;
  font-weight: 600;
  color: var(--text-muted);
  padding: 8px 10px 5px 10px;
  letter-spacing: 0.03em;
}

.folio-nav-btn {
  width: 100%;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 7px 10px;
  margin-bottom: 2px;
  border-radius: 8px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--text-secondary);
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
  text-align: left;
  transition: all 0.12s ease;
}
.folio-nav-btn:hover {
  background: var(--bg-hover);
  color: var(--text-primary);
}
.folio-nav-btn.active {
  background: var(--brand-soft);
  color: var(--brand);
  border-color: var(--brand-border);
  font-weight: 600;
}
.folio-nav-btn-left {
  display: flex;
  align-items: center;
  gap: 9px;
}
.nav-stage-tag {
  font-size: 10px;
  padding: 0 5px;
  border-radius: 999px;
  background: var(--bg-subtle);
  border: 1px solid var(--border-light);
  color: var(--text-muted);
}

.folio-scholar-footer {
  padding: 11px 14px;
  border-top: 1px solid var(--border-light);
  background: var(--bg-subtle);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.scholar-name-row {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  font-weight: 600;
}
.scholar-meta {
  font-size: 11px;
  color: var(--text-muted);
  margin-top: 2px;
}

/* 主内容容器 */
.folio-main {
  flex: 1;
  margin-left: 248px;
  min-width: 0;
}

.folio-container {
  max-width: 1420px;
  margin: 0 auto;
  padding: 20px 24px 40px 24px;
}

/* 通用基础卡片与表单控件 */
.ws-card {
  background-color: var(--bg-surface);
  border: 1px solid var(--border-light);
  border-radius: 12px;
  box-shadow: var(--shadow-card);
}

.ws-subtle {
  background-color: var(--bg-subtle);
  border: 1px solid var(--border-light);
  border-radius: 9px;
}

.ws-serif-num {
  font-family: Georgia, "Songti SC", "Noto Serif SC", "Times New Roman", serif;
  font-variant-numeric: lining-nums tabular-nums;
}

.ws-input, .ws-select, .ws-textarea {
  background-color: var(--bg-subtle);
  border: 1px solid var(--border-light);
  color: var(--text-primary);
  border-radius: 8px;
  padding: 7px 11px;
  font-size: 13px;
  outline: none;
  transition: border-color 0.15s ease;
}
.ws-input:focus, .ws-select:focus, .ws-textarea:focus {
  border-color: var(--brand);
  background-color: var(--bg-surface);
}

.ws-btn-primary {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  background-color: var(--brand);
  color: #ffffff;
  border: 1px solid transparent;
  border-radius: 8px;
  padding: 7px 14px;
  font-size: 13px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition: background-color 0.14s ease;
}
.ws-btn-primary:hover {
  background-color: var(--brand-hover);
}

.ws-btn-secondary {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  background-color: var(--bg-surface);
  color: var(--text-primary);
  border: 1px solid var(--border-light);
  border-radius: 8px;
  padding: 7px 13px;
  font-size: 13px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition: all 0.14s ease;
}
.ws-btn-secondary:hover {
  background-color: var(--bg-hover);
  border-color: var(--border-strong);
}

.ws-btn-ghost {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  background: transparent;
  color: var(--text-secondary);
  border: 1px solid transparent;
  border-radius: 6px;
  padding: 4px 8px;
  font-size: 12px;
  cursor: pointer;
}
.ws-btn-ghost:hover {
  background: var(--bg-hover);
  color: var(--text-primary);
}

/* 语义徽章与期刊等级色板 */
.pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11.5px;
  font-weight: 500;
  line-height: 1.4;
  white-space: nowrap;
}
.pill-brand {
  background: var(--brand-soft);
  color: var(--brand);
  border: 1px solid var(--brand-border);
}
.pill-official {
  background: var(--danger-soft);
  color: var(--danger);
  border: 1px solid var(--danger-border);
}
.pill-official-urgent {
  background: var(--danger);
  color: #ffffff;
  border: 1px solid var(--danger);
}
.pill-internal {
  background: var(--info-soft);
  color: var(--info);
  border: 1px solid var(--info-border);
}
.pill-success {
  background: var(--success-soft);
  color: var(--success);
  border: 1px solid var(--success-border);
}
.pill-warning {
  background: var(--warning-soft);
  color: var(--warning);
  border: 1px solid var(--warning-border);
}
.pill-purple {
  background: var(--purple-soft);
  color: var(--purple);
  border: 1px solid var(--purple-border);
}
.pill-muted {
  background: var(--bg-subtle);
  color: var(--text-secondary);
  border: 1px solid var(--border-light);
}

.tier-badge {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: 6px;
  font-size: 11.5px;
  font-weight: 600;
  white-space: nowrap;
}
.tier-顶尖 { background: var(--t0-bg); color: var(--t0-fg); border: 1px solid transparent; }
.tier-顶级 { background: var(--t1-bg); color: var(--t1-fg); border: 1px solid var(--t1-border); }
.tier-一级 { background: var(--t2-bg); color: var(--t2-fg); border: 1px solid var(--t2-border); }
.tier-二级 { background: var(--t3-bg); color: var(--t3-fg); border: 1px solid var(--t3-border); }
.tier-三级, .tier-核心收录 { background: var(--t4-bg); color: var(--t4-fg); border: 1px solid var(--t4-border); }

/* 页面标题行 */
.page-header {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  margin-bottom: 18px;
}
.page-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
}
.page-title {
  margin: 0;
  font-size: 21px;
  font-weight: 700;
  letter-spacing: -0.015em;
}
.page-subtitle {
  margin: 4px 0 0 0;
  font-size: 12.5px;
  color: var(--text-muted);
}

/* 今日工作台 Bento 驾驶舱 */
.wb-bento-top {
  display: grid;
  grid-template-columns: 5fr 4fr 3fr;
  gap: 14px;
  margin-bottom: 16px;
}
@media (max-width: 1120px) {
  .wb-bento-top {
    grid-template-columns: 1fr;
  }
}

.wb-hero-card {
  background: var(--cockpit-hero-bg);
  color: #fff8f8;
  border-radius: 14px;
  padding: 16px 18px;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  box-shadow: 0 6px 18px rgba(104, 50, 56, 0.18);
}
.wb-hero-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 12px;
}
.wb-hero-title {
  font-size: 13.5px;
  font-weight: 600;
  color: rgba(255, 245, 245, 0.94);
}
.wb-hero-kpis {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 10px;
  margin-bottom: 14px;
}
.wb-hero-kpi-box {
  background: rgba(255, 255, 255, 0.08);
  border: 1px solid rgba(255, 255, 255, 0.12);
  border-radius: 10px;
  padding: 8px 10px;
}
.wb-hero-kpi-num {
  font-size: 23px;
  font-weight: 700;
  line-height: 1.15;
}
.wb-hero-kpi-label {
  font-size: 11px;
  color: rgba(255, 240, 240, 0.76);
  margin-top: 2px;
}

.wb-radar-strip {
  display: grid;
  grid-template-columns: repeat(14, 1fr);
  gap: 5px;
  align-items: end;
  padding: 8px 10px;
  border-radius: 9px;
  background: rgba(0, 0, 0, 0.16);
}
.wb-radar-slot {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
}
.wb-radar-bar {
  width: 100%;
  max-width: 14px;
  border-radius: 3px;
  transition: height 0.2s ease;
}
.wb-radar-day {
  font-size: 10px;
  color: rgba(255, 240, 240, 0.72);
}

.wb-bento-card {
  padding: 15px 16px;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
}
.wb-card-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 10px;
}
.wb-card-title {
  font-size: 14px;
  font-weight: 600;
  color: var(--text-primary);
}

/* 21 天热力图 */
.wb-heatmap-grid {
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  gap: 5px;
  margin: 8px 0 10px 0;
}
.wb-heat-cell {
  height: 20px;
  border-radius: 4px;
  background: var(--heat-0);
}
.wb-heat-cell.lv-1 { background: var(--heat-1); }
.wb-heat-cell.lv-2 { background: var(--heat-2); }
.wb-heat-cell.lv-3 { background: var(--heat-3); }
.wb-heat-cell.lv-4 { background: var(--heat-4); }
.wb-heat-cell.today {
  outline: 2px solid var(--brand);
  outline-offset: 1px;
}

/* 快速捕手 */
.wb-capture-card {
  padding: 14px 16px;
  margin-bottom: 16px;
}
.wb-capture-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin-bottom: 10px;
}
.seg-tabs {
  display: inline-flex;
  padding: 3px;
  border-radius: 9px;
  background: var(--bg-subtle);
  border: 1px solid var(--border-light);
  gap: 3px;
}
.seg-tab {
  padding: 4px 11px;
  border-radius: 6px;
  border: none;
  background: transparent;
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 500;
  cursor: pointer;
}
.seg-tab.active {
  background: var(--bg-surface);
  color: var(--brand);
  font-weight: 600;
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.06);
}

.wb-capture-form {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}
.wb-capture-input {
  flex: 1;
  min-width: 260px;
}

/* 主体双栏工作区 */
.wb-columns {
  display: grid;
  grid-template-columns: 7fr 5fr;
  gap: 16px;
  align-items: start;
}
@media (max-width: 1080px) {
  .wb-columns {
    grid-template-columns: 1fr;
  }
}

.todo-focus-item {
  background: var(--brand-soft);
  border: 1px solid var(--brand-border);
  border-radius: 10px;
  padding: 11px 13px;
  margin-bottom: 8px;
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
}

.todo-item {
  border: 1px solid var(--border-light);
  border-left-width: 3px;
  border-radius: 9px;
  padding: 10px 12px;
  margin-bottom: 8px;
  background: var(--bg-surface);
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
  transition: background-color 0.12s ease;
}
.todo-item:hover {
  background: var(--bg-subtle);
}
.todo-item.track-official {
  border-left-color: var(--danger);
}
.todo-item.track-official-urgent {
  border-left-color: var(--danger);
  background: var(--danger-soft);
}
.todo-item.track-internal {
  border-left-color: var(--info);
}
.todo-item.is-done {
  opacity: 0.65;
  border-left-color: var(--border-strong);
}

.todo-check {
  width: 18px;
  height: 18px;
  margin-top: 2px;
  border-radius: 50%;
  border: 1.5px solid var(--border-strong);
  background: var(--bg-surface);
  cursor: pointer;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: #ffffff;
  font-size: 11px;
}
.todo-check.checked {
  background: var(--success);
  border-color: var(--success);
}

.todo-title {
  font-size: 13.5px;
  font-weight: 500;
  color: var(--text-primary);
}
.todo-title.done {
  text-decoration: line-through;
  color: var(--text-muted);
}

/* 期刊目录多维筛选与表格 */
.jr-filter-panel {
  padding: 14px 16px;
  margin-bottom: 14px;
  display: flex;
  flex-direction: column;
  gap: 11px;
}
.jr-filter-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px;
}
.jr-row-label {
  font-size: 12px;
  font-weight: 600;
  color: var(--text-muted);
  min-width: 74px;
}
.filter-chip {
  padding: 4px 10px;
  border-radius: 999px;
  border: 1px solid var(--border-light);
  background: var(--bg-subtle);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
  transition: all 0.12s ease;
}
.filter-chip:hover {
  background: var(--bg-hover);
  color: var(--text-primary);
}
.filter-chip.active {
  background: var(--brand);
  color: #ffffff;
  border-color: var(--brand);
}
.filter-chip.active-purple {
  background: var(--purple);
  color: #ffffff;
  border-color: var(--purple);
}

.jr-search-grid {
  display: grid;
  grid-template-columns: 5fr 3fr 3fr auto;
  gap: 8px;
}
@media (max-width: 960px) {
  .jr-search-grid {
    grid-template-columns: 1fr;
  }
}

.jr-table-card {
  overflow: hidden;
}
.jr-table-status {
  padding: 10px 16px;
  border-bottom: 1px solid var(--border-light);
  background: var(--bg-subtle);
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 12.5px;
  color: var(--text-secondary);
}
.jr-table-scroll {
  overflow-x: auto;
}
.jr-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 13px;
}
.jr-table th {
  text-align: left;
  padding: 10px 14px;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-muted);
  border-bottom: 1px solid var(--border-light);
  background: var(--bg-surface);
  white-space: nowrap;
}
.jr-table td {
  padding: 10px 14px;
  border-bottom: 1px solid var(--border-light);
  vertical-align: middle;
}
.jr-table tr:hover td {
  background: var(--bg-hover);
}

/* 弹窗与右侧滑出抽屉 */
.modal-backdrop {
  position: fixed;
  inset: 0;
  background: rgba(15, 18, 24, 0.48);
  backdrop-filter: blur(2px);
  z-index: 60;
  display: flex;
  align-items: flex-start;
  justify-content: center;
  padding: 10vh 16px 24px 16px;
}

.modal-card {
  width: 100%;
  max-width: 640px;
  background: var(--bg-surface);
  border: 1px solid var(--border-strong);
  border-radius: 14px;
  box-shadow: var(--shadow-modal);
  overflow: hidden;
}

.drawer-backdrop {
  position: fixed;
  inset: 0;
  background: rgba(15, 18, 24, 0.42);
  z-index: 55;
  display: flex;
  justify-content: flex-end;
}

.drawer-panel {
  width: 100%;
  max-width: 520px;
  height: 100%;
  background: var(--bg-surface);
  border-left: 1px solid var(--border-strong);
  box-shadow: var(--shadow-modal);
  display: flex;
  flex-direction: column;
}

.drawer-header {
  padding: 16px 20px;
  border-bottom: 1px solid var(--border-light);
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}

.drawer-body {
  flex: 1;
  overflow-y: auto;
  padding: 16px 20px;
}

.drawer-footer {
  padding: 12px 20px;
  border-top: 1px solid var(--border-light);
  background: var(--bg-subtle);
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}

.form-field {
  margin-bottom: 12px;
}
.form-label {
  display: block;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-secondary);
  margin-bottom: 4px;
}
.form-grid-2 {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}

/* Cmd+K 结果列表 */
.cmdk-input-bar {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 13px 16px;
  border-bottom: 1px solid var(--border-light);
}
.cmdk-input {
  flex: 1;
  border: none;
  background: transparent;
  color: var(--text-primary);
  font-size: 15px;
  outline: none;
}
.cmdk-body {
  max-height: 56vh;
  overflow-y: auto;
  padding: 8px 10px;
}
.cmdk-hit {
  width: 100%;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 8px 10px;
  border-radius: 8px;
  border: none;
  background: transparent;
  color: var(--text-primary);
  text-align: left;
  cursor: pointer;
}
.cmdk-hit:hover {
  background: var(--bg-hover);
}
.cmdk-footer {
  padding: 8px 16px;
  border-top: 1px solid var(--border-light);
  background: var(--bg-subtle);
  font-size: 11.5px;
  color: var(--text-muted);
  display: flex;
  justify-content: space-between;
}

.toast-banner {
  position: fixed;
  bottom: 20px;
  right: 24px;
  z-index: 80;
  background: var(--bg-surface);
  color: var(--text-primary);
  border: 1px solid var(--brand-border);
  border-left: 4px solid var(--brand);
  border-radius: 10px;
  padding: 10px 16px;
  box-shadow: var(--shadow-modal);
  font-size: 13px;
  display: flex;
  align-items: center;
  gap: 10px;
}
"#;
