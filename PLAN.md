# Folio Rust 桌面客户端 + Cloudflare 课题组协同架构方案

> **架构定位**：Local-First（本地优先）纯 Rust 跨平台桌面客户端（macOS + Windows）+ 按需接入的轻量云端课题组协同中继  
> **选定路线**：**路线 C1（`Dioxus Desktop` 纯 Rust 全栈）+ 本地 `SQLite` + `Cloudflare Worker (Rust workers-rs) + D1 + R2`**

---

## 1. 背景与技术选型决策

### 1.1 存量 Next.js 代码库规模基线

原仓库为面向 NAS / 容器部署的 Next.js 15 + Drizzle + PGlite/PostgreSQL 单体应用，总计 **约 50,300 行 TypeScript**：

| 分层目录 | 文件数 | 代码行数 | 说明 |
| :--- | ---: | ---: | :--- |
| `src/components` | 28 | 23,812 | 高密度中文表单、多维筛选表格、Bento 驾驶舱、时间轴等 React 客户端组件 |
| `src/lib/services` | 20 | 15,232 | 核心业务逻辑（含 1,964 行科研总账幂等导入引擎 `ledger-import.ts`） |
| `src/db` | 12 | 4,965 | Schema、DDL 及校定 2025 版 678 本期刊目录与演示种子 |
| `src/app/api` | 60 | 3,040 | REST API 路由 + Streamable HTTP MCP 接口 |
| `src/lib/mcp` | 2 | 1,700 | 40+ 个 MCP 工具注册与高危操作审批治理 |
| `src/lib/auth` | 3 | 976 | 会话认证、细粒度可见性与协作者权限校验 |
| `src/app/(workspace)` | 19 | 604 | Next.js App Router 服务端数据预取入口 |

### 1.2 桌面化路线对比与选型理由

| 路线 | 技术组合 | 核心优势 | 放弃 / 采纳原因 |
| :--- | :--- | :--- | :--- |
| 路线 A | Tauri v2 外壳 + 内嵌 Next.js & PGlite Sidecar | 改动最小（<2%），1~3 天出包 | 安装包仍需携带精简 Node 运行时与 PGlite WASM（~45–75MB），保留双运行时历史包袱 |
| 路线 B | Tauri v2 + Rust 重写后端 + 保留 React 前端 | 安装包 ~15MB，单文件 SQLite | 仍为 TS + Rust 双语言栈，前后端类型需跨语言维护 |
| **路线 C1（选定）** | **`Dioxus Desktop`（100% 纯 Rust）+ 本地 SQLite** | **零 Node/JS 业务代码、单文件 ~12MB 原生启动、复用 Tailwind 设计规范、系统原生 WebView 保障 Mac/Win 中文输入法（IME）与复杂表格体验** | **兼顾“100% 纯 Rust 全栈”与高密度中文人文社科信息管理界面的输入/排版成熟度** |
| 路线 C2 | `GPUI` / `iced` 纯 GPU 自绘 GUI | 脱离系统 WebView，120Hz GPU 渲染 | 重绘 13 个高密度表单模块周期过长，Windows 中文输入法候选框与复杂文本选区维护成本高 |

### 1.3 为什么 Local-First 客户端能让 Cloudflare Free 轻松承载课题组协同？

原单体直接迁往 Cloudflare Workers 会受限于 Worker 包体积上限（Free 3MB / Paid 10MB）、SSR CPU 限额及跨网络查库延迟。改为 **本地优先客户端** 后：

1. **计算与高频查询全部下沉到本机**：界面渲染、678 本期刊筛选、`Cmd+K` 全局检索、本机 Claude Code 调用的 40+ 个 MCP 工具 **100% 读写本地 SQLite（延迟 < 1ms，断网可用）**。
2. **云端退化为极轻量的增量同步中继**：Cloudflare Worker 不再运行前端框架，仅运行由 `workers-rs` 编译的几百 KB WASM 同步接口；本地数据库与云端 **Cloudflare D1** 同为 SQLite，表结构天然同构；共享 PDF/申报书附件直存 **Cloudflare R2**（10GB 内免费且零出网流量费）。

---

## 2. Cargo Workspace 目录与模块架构

`folio-rs` 独立分支顶层即为纯 Rust Cargo Workspace（与 `main` 分支的旧版 Docker/Next.js 网页版完全解耦），仅保留 `data/seeds/` 编译期期刊种子与 `data/imports/` 科研总账导入目录：

```text
.
├── Cargo.toml                  # Workspace 统一依赖与编译配置
├── PLAN.md                     # 本架构与分阶段执行方案
├── data/
│   ├── seeds/                  # 校定 2025 版 678 本期刊 + CSSCI/北大核心补充 + 外文核心种子
│   └── imports/                # 本地科研总账无损导入数据包目录（gitignored）
└── crates/
    ├── folio-core/             # 纯 Rust 领域模型、枚举、权限规则、HLC 混合逻辑时钟、Sync 协议帧
    │                           # （无 OS 绑定，同时支持编译至 Native 客户端与 wasm32 Cloudflare Worker）
    ├── folio-db/               # 本地 SQLite 引擎（rusqlite bundled 零外部系统依赖）
    │                           # + 本地离线变更队列 sync_outbox + include_str! 内置校定 678 本期刊种子
    ├── folio-sync-client/      # 客户端后台同步器（游标增量 Pull/Push、指数退避重试、R2 附件上传与本地缓存）
    ├── folio-mcp/              # 原生 Rust MCP Server（基于 rmcp：供 Claude Code / Cursor 直连本地 SQLite + 高危审批）
    ├── folio-desktop/          # Dioxus Desktop 客户端（macOS WKWebView / Windows WebView2 + Tailwind CSS + 系统托盘 + 原生通知）
    └── folio-worker/           # Cloudflare Worker 协同服务端（workers-rs -> wasm32-unknown-unknown，绑定 D1 + R2）
```

### 核心 Rust 依赖选型建议

- **GUI 与桌面集成**：`dioxus`（`desktop` feature）、`tray-icon` / `muda`（系统托盘常驻）、`notify-rust`（macOS / Windows 原生系统通知）、`directories`（跨平台标准 `AppData` 目录解析）
- **本地存储**：`rusqlite`（开启 `bundled` 与 `serde_json` 特性，将 SQLite C 源码静态编译进二进制，Windows/macOS 零外部 DLL 依赖）
- **序列化与校验**：`serde`、`serde_json`、`uuid`（v7 时间有序或 v4）、`chrono`
- **网络与同步**：客户端 `reqwest`（`rustls-tls` 纯 Rust TLS，免除 Windows OpenSSL 编译困扰）；云端 `worker`（Cloudflare 官方 `workers-rs`）
- **MCP 协议**：`rmcp`（官方 Rust Model Context Protocol SDK，支持 `stdio` 与本地 HTTP Loopback）

---

## 3. 数据公私边界与本地存储安全规范

### 3.1 本地数据落盘位置（规避网盘实时同步损坏风险）

- **严禁**将活跃状态的 SQLite 数据库（尤含 `-wal` / `-shm` 文件）直接放置在 Seafile / iCloud / OneDrive 实时同步目录中双端同时读写。
- 客户端运行态数据统一存放于操作系统标准用户数据目录：
  - **macOS**：`~/Library/Application Support/com.folio.workstation/`
  - **Windows**：`%APPDATA%\com.folio.workstation\`
- 目录内部结构：
  - `folio.db`（本地主 SQLite 数据库）
  - `attachments/`（本地私有附件 + 按需缓存的课题组 R2 共享附件）
  - `backups/`（一键导出的加密/压缩快照包 `.folio.zip`，用户可将该快照目录指向 Seafile 用于冷备）

### 3.2 纯本机私有层 vs 云端课题组协同层

| 数据分层 | 涵盖的数据表与实体（对照原 `src/db/schema`） | 同步策略 |
| :--- | :--- | :--- |
| **纯本机静态基准** | `journal_catalog_versions`、`journals` 基础字段（校定 2025 版 678 种期刊） | 通过 `include_str!("../../../data/seeds/rep-journals-2025.json")` 编译内置，首次启动幂等写入本地 SQLite，无需上云 |
| **纯本机绝对私有** | ① 所有 `visibility = "private"` 的 `ideas`、`writings`、`projects`、`research_logs`、`todos`、`meetings`、`achievements`；<br>② 个人职称/聘期考核画像 `assessment_profiles`；<br>③ 本地凭据：`zotero_configs`（Zotero API Key）、`mcp_tokens`、`mcp_pending_actions`、个人通知通道密钥（Bark/Webhook）、`user_preferences` | **永不进入 `sync_outbox`，不上云** |
| **课题组协同共享** | ① 课题组元数据：`research_groups`、`research_group_members`、`invitations`、`entity_collaborators`、共享 `tags`；<br>② 绑定了 `group_id`（或 `visibility` 为 `lab_shared` / `faculty_only`）的 `projects`、`writings`（含 `writing_submission_rounds`、`writing_book_chapters`）、`achievements`、`meetings`、`topic_notes`（想法流）、指派 `todos`、`zotero_links`；<br>③ 课题组共建选刊情报 `journals.lab_intelligence` | **写入 Cloudflare D1**（`faculty_only` 记录在 Worker 端按成员角色做服务端过滤，学生端 Pull 时不予下发） |
| **课题组共享附件** | 挂载于共享课题/稿件/组会下的 `attachments`（单文件 ≤ 25MB） | 元数据入 D1；二进制文件按 `groups/{group_id}/{sha256}` 存入 **Cloudflare R2**，队友客户端点击时按需下载并缓存至本地 |

### 3.3 可见性变更（共享改私有）的撤回机制

当用户将一条原本已同步到课题组的共享记录（`lab_shared`）改回个人私密（`private`）时：
1. 本机 SQLite 保留完整记录并更新 `visibility = 'private'`；
2. 本机 `sync_outbox` 自动生成一条 `op = 'tombstone_revoke'` 变更推送至 Cloudflare D1；
3. 课题组其他成员客户端拉取到该墓碑后，自动从各自本地 SQLite 中清理该记录副本。

---

## 4. 轻量级课题组协同同步协议（专为 Cloudflare D1 免费配额优化）

拒绝复杂的字符级实时 CRDT，采用最贴合科研管理场景、零心智负担的 **游标增量日志（Cursor-based OpLog）+ 混合逻辑时钟（HLC）**：

### 4.1 协议工作流

1. **本地事务双写**：UI 或本地 MCP 修改任意记录时，在**同一个本地 SQLite 事务**中写入业务表，并判断是否属于共享范围；若是，则同时向本地 `sync_outbox` 追加一条变更帧 `SyncMutation`。
2. **后台批量推送（Push）**：`folio-sync-client` 监听写事件或定时将 `sync_outbox` 批量 `POST /v1/sync/push` 至 Cloudflare Worker：
   - Worker 校验成员的课题组写权限后，在 D1 中更新目标实体最新快照并向 `sync_oplog (seq INTEGER PRIMARY KEY AUTOINCREMENT, group_id, visibility, entity_type, entity_id, op, payload_json, hlc, actor_id)` 插入递增序号记录；
   - 返回确认成功后，客户端删除对应的 `sync_outbox` 已发条目；断网时自动积压在本地，联网后按序重放。
3. **游标增量拉取（Pull）**：客户端记录每个课题组的 `last_seq`，在窗口激活或后台定时（如每 30~60 秒）请求 `GET /v1/sync/pull?group_id=...&since={last_seq}`：
   - 无新动态时，D1 仅执行一次主键范围空查询（消耗 ≤ 1 行读取配额，10 人课题组全天同步消耗不足 Cloudflare Free 限额的 1%）；
   - 拉取到新增变更后，在本地事务中合并落库并利用 Dioxus 响应式信号（Signal）无感刷新当前视图。

### 4.2 冲突消解规则

- **追加型实体零冲突（Append-Only）**：话题想法流（`topic_notes`）、组会行动项与发言、科研日志（`research_logs`）、投审稿轮次记录（`writing_submission_rounds`）均采用客户端生成的 UUID 主键，离线多端并发新建后合并天然零冲突。
- **状态型实体字段级最后写入胜出（Field-level LWW + 审计留痕）**：课题状态、稿件字数、待办完成态携带 HLC 时间戳比较；若多成员离线修改同一实体的不同字段则自动合并，若恰好修改同一字段则以较大 HLC 胜出，并将被覆盖的旧值写入本地/云端 `audit_logs` 供随时追溯。

### 4.3 免注册单机起步与协同接入流程

- **默认单机模式**：首次安装打开客户端自动初始化默认本地学者档案，**无需注册、无需配置任何云端地址即可离线使用全部本地功能与 MCP**。
- **按需开启课题组协同**：在「设置 → 课题组云协同」中填入自部署的 Cloudflare Worker URL，通过「创建课题组（初始化组管理员）」或「输入导师发来的邀请码加入课题组」，换取持久化 `Device Bearer Token`（存入系统钥匙串或本地配置），随即激活双向增量同步。

---

## 5. 原生 Rust MCP Server 与双平台打包分发

### 5.1 内置原生 MCP Server（`folio-mcp`）

- 提供两种零摩擦接入本机 AI 工具（Claude Code / Cursor / Zotero 助手）的方式：
  1. **桌面端运行期内嵌 HTTP Loopback**：客户端在系统托盘常驻时，自动监听 `127.0.0.1:3080/api/mcp`（兼容现有 Bearer Token 配置）；
  2. **独立 `stdio` 子命令（`folio-desktop --mcp-stdio`）**：即使未打开 GUI 窗口，Claude Code 也可直接通过 `stdio` 唤起二进制读写同一本地 `folio.db`（开启 SQLite `busy_timeout = 5000` + `WAL` 模式，确保 GUI 与 CLI 并发读写安全）。
- **高危操作审批闭环**：MCP 调用高风险写操作时写入 `mcp_pending_actions`，桌面客户端顶栏实时亮起待审批角标并弹出系统原生通知，用户在客户端一键批准后落库并自动进入 `sync_outbox` 同步给课题组。

### 5.2 macOS 与 Windows 双端打包策略

- **macOS**：直接在本机编译打包 Universal 或 Apple Silicon `.app` / `.dmg`（调用系统自带 `WKWebView`）。
- **Windows**：调用 Windows 10/11 系统自带的 Edge `WebView2`（安装包体积 ~12MB）；通过仓库内的 **GitHub Actions 工作流**（`macos-latest` + `windows-latest` 矩阵构建），每次推送版本 Tag 自动同时构建并发布 macOS `.dmg` 与 Windows `.msi` / `.exe` 安装包。

---

## 6. 四阶段执行与验证计划（Goal-Driven Plan）

### 里程碑 1：Rust 工具链就绪 + Dioxus 客户端底座 + 本地 SQLite 与期刊/待办闭环
- **交付内容**：
  - 安装 `rustup`（stable + `wasm32-unknown-unknown`）与 `dioxus-cli`；
  - 初始化 `folio-rs/` Workspace（`folio-core`、`folio-db`、`folio-desktop`）；
  - 实现 SQLite 自动建表迁移与 678 本校定期刊编译期种子幂等灌库；
  - 复刻深浅色主题壳层（`WorkspaceShell`）、`Cmd+K` 本地毫秒级全局搜索、「期刊目录」与「今日工作台（双轨截止待办 + 灵感速记）」。
- **验证标准（verify）**：
  - `cargo test --workspace` 全绿；
  - 本机启动 macOS 原生窗口，离线毫秒级筛选 678 本期刊、增删改待办与灵感并在重启客户端后持久化保留。

### 里程碑 2：核心科研四件套迁移 + 旧版总账数据无损导入
- **交付内容**：
  - 完整迁移「课题项目（含结项硬指标自动核验）」、「4 类写作稿件（期刊论文/学术专著章节/资政报告/学位论文 + 投审稿轮次 + 话题想法流）」、「成果库」与「科研总账（时间轴提醒 + 职称考核计分）」；
  - 实现兼容现有 `data/imports/*.json` 格式的 Rust 总账导入与快照备份/恢复器。
- **验证标准（verify）**：
  - 导入现有 `data/imports/` 总账 JSON 数据零丢失，项目结项达标计算与考核计分单元测试全部通过。

### 里程碑 3：Cloudflare Worker (`folio-worker`) + D1 + R2 课题组双向协同闭环
- **交付内容**：
  - 基于 `workers-rs` 实现云端课题组创建/邀请鉴权、`sync_oplog` 增量 `pull/push` 接口、`faculty_only` 角色过滤与 R2 共享附件上传下载；
  - 客户端接入 `folio-sync-client` 离线队列、顶栏同步状态指示灯与公私可见性切换撤回墓碑。
- **验证标准（verify）**：
  - 使用 `wrangler dev` 本地模拟 D1 + R2，同时启动两个独立数据目录的客户端实例（模拟导师端 + 学生端），验证共享课题/稿件/附件双向秒级同步、断网重连自动补推，且 `private` 记录零外发。

### 里程碑 4：原生 Rust MCP Server (`folio-mcp`) + 外围模块 + 双端 CI 打包流水线
- **交付内容**：
  - 基于 `rmcp` 实现 MCP Server（完整对齐核心科研工具与高危操作审批弹窗）；
  - 按需补齐「组会纪要」及已确认全部保留的三大外围模块（教学排课 / RSS 动态 / Zotero 关联）、系统托盘常驻与本地定时到期提醒调度；
  - 编写 `.github/workflows/folio-rs-release.yml` 自动产出 macOS `.dmg` 与 Windows `.msi`/`.exe`。
- **验证标准（verify）**：
  - Claude Code 通过 MCP 成功读写本地 SQLite 且变更自动同步至课题组；GitHub Actions 双平台构建与测试全部通过。

---

## 7. 启动编码前待确认清单（Checklist）

- [x] **本机环境安装**：已授权在本机安装 `rustup`（`stable` + `wasm32-unknown-unknown`）与 `dioxus-cli`（`dx`）。
- [x] **外围模块去留拍板**：除核心「今日工作台、科研总账、课题、写作、期刊、成果、组会、课题组协同、MCP」外，已确认**全部保留**：
  - [x] 教学管理（学期排课、调休课表、指导学生档案）
  - [x] RSS / Crossref 学术动态订阅轮询
  - [x] Zotero 文献集合与条目关联面板
