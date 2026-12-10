# Folio Desktop (`folio-rs`)

**Folio · 学者与课题组科研工作台（纯 Rust 本地优先桌面版）**

> 分支说明：本分支（`folio-rs`）为 **100% 纯 Rust 跨平台桌面客户端 + Cloudflare 轻量协同 + 原生 `rmcp` MCP Server 架构** 独立分支；原 Docker / Next.js 网页版完整保留在 `main` 分支，两者互不混杂。

---

## 核心技术栈与四阶段交付全景

- **桌面端 GUI（全部 13 个核心与保留外围模块已交付）**：`Dioxus 0.7 Desktop`（macOS 原生 `WKWebView` / Windows `WebView2`，深浅双主题高密度中文界面 + 系统托盘常驻 + 原生系统通知与本地到期提醒雷达）
- **本地存储引擎**：`rusqlite`（`bundled` 静态内嵌 SQLite + WAL 模式 + `busy_timeout = 5000` + `VACUUM INTO` 冷快照备份与在线恢复）
- **编译期内置目录**：高校 2025 版人文社科高水平代表作中文期刊目录（678 本，`1/23/91/161/402`）+ CSSCI/北大核心补充（41 本）+ 外文核心期刊（160 本），共 **879 本中英文期刊**零外部依赖开箱即用
- **数据安全隔离**：运行态数据库默认落盘至系统标准应用数据目录（macOS `~/Library/Application Support/com.folio.workstation/folio.db`、Windows `%APPDATA%\com.folio.workstation\folio.db`），自动检测并规避 Seafile / iCloud / OneDrive 实时同步锁冲突
- **课题组云协同**：`Cloudflare Worker (workers-rs 0.9) + D1 + R2` 游标增量 OpLog 同步中继 + HLC 字段级 LWW 合并 + `faculty_only` 服务端角色强过滤 + 共享转私密撤回墓碑（`TombstoneRevoke`）+ R2 25MB 内共享附件 SHA-256 按需缓存
- **原生本地 MCP Server（`folio-mcp`）**：基于官方 Rust SDK `rmcp 3.13` 完整对齐 **43 项**科研工具，同时支持 `folio-desktop --mcp-stdio`（零端口直连）与桌面端内嵌 `http://127.0.0.1:3080/api/mcp`（`wsk_` Bearer 令牌鉴权），内置高危写操作桌面端一键审批闭环且写入共享实体后自动增量同步至课题组
- **完整保留的三大外围模块**：
  1. **教学排课与硕博培养**：18 周单双周排课、法定节假日停课与调休补课推算、教学周大纲/反思及研究生 8 阶段培养里程碑与 `faculty_only` 导师备忘；
  2. **科研动态订阅**：学术期刊 RSS / Atom 与 Crossref ISSN 最新目录按需轮询、星标批注、组内荐读与一键转「选题灵感」；
  3. **Zotero 桌面文献库联动**：本机私密只读 API Key 自动补全题录快照（永不入 `sync_outbox`）+ `zotero://select/...` 协议一键唤起本地 Zotero 客户端（挂载于课题、写作、组会、课程与培养档案）。

完整架构与四阶段里程碑方案详见 [`PLAN.md`](./PLAN.md)。

---

## Workspace 结构

```text
.
├── .github/workflows/
│   └── folio-rs-release.yml    # macOS (.dmg) + Windows (.msi / .exe) 双平台测试与打包发布流水线
├── Cargo.toml                  # Rust Workspace 根配置（6 个子 crate）
├── PLAN.md                     # 架构设计与四阶段里程碑方案
├── crates/
│   ├── folio-core/             # 领域模型、HLC 混合逻辑时钟、公私可见性、调休推算、RSS/Crossref 解析与引文格式（兼容 wasm32）
│   ├── folio-db/               # SQLite 迁移 (v001-v004)、879 本期刊种子、全模块仓储、MCP 审批队列与增量同步引擎
│   ├── folio-sync-client/      # 游标增量 D1 OpLog Push/Pull、指数退避重试与 R2 共享附件上传/本地缓存客户端
│   ├── folio-mcp/              # 基于 rmcp 的原生本地 MCP Server（stdio + 127.0.0.1:3080/api/mcp + 43 Tools + 高危审批 + 系统通知）
│   ├── folio-desktop/          # Dioxus 0.7 桌面客户端（全部 13 个核心与外围模块 + 托盘菜单 + 跨进程 WAL 实时监听）
│   └── folio-worker/           # Cloudflare Worker (workers-rs -> wasm32) D1 + R2 协同服务端及本地同构测试中继
└── data/
    ├── seeds/                  # 编译期内置期刊目录 JSON 种子
    └── imports/                # 本地科研总账数据包导入目录（gitignored）
```

---

## 快速启动与常用命令

### 1. 启动原生桌面客户端

```bash
cargo run -p folio-desktop
```

启动时直接无损幂等导入科研总账 JSON 数据包：

```bash
cargo run -p folio-desktop -- --import-ledger data/imports/sample-ledger-import.json
```

指定独立数据目录启动双实例（模拟导师端 + 研究生端协同联调）：

```bash
cargo run -p folio-desktop -- --data-dir /tmp/folio-mentor --mcp-port 3080
cargo run -p folio-desktop -- --data-dir /tmp/folio-student --mcp-port 3081
```

### 2. 接入 Claude Code / Cursor 原生本地 MCP Server

**方式 A：零端口 `stdio` 直连（无需先打开桌面窗口）**

```json
{
  "mcpServers": {
    "folio": {
      "command": "/path/to/folio-desktop",
      "args": ["--mcp-stdio"]
    }
  }
}
```

**方式 B：连接运行中桌面客户端的内嵌 Streamable HTTP Loopback**

- 端点：`http://127.0.0.1:3080/api/mcp`
- 在客户端「个人设置与 MCP」签发 `wsk_...` 访问令牌后，携带请求头 `Authorization: Bearer wsk_...` 即可调用全部 43 项工具。

### 3. 本地模拟 Cloudflare Worker (D1 + R2) 协同服务端

```bash
cd crates/folio-worker
CI=1 npx --yes wrangler d1 execute folio-sync-d1 --local --file=./migrations/0001_cloud_sync.sql
CI=1 npx --yes wrangler dev --local --port 8787 --ip 127.0.0.1
```

### 4. 运行全量测试与静态检查

```bash
# 全量单元测试 + 里程碑 1/2/3/4 (含 MCP stdio/HTTP Loopback + 高危审批 + 云协同) 端到端测试
cargo test --workspace

# 零警告 Clippy 严格检查（全量本地 crate）
cargo clippy --workspace --all-targets -- -D warnings

# 校验 Cloudflare Worker (workers-rs) wasm32 目标零警告编译
cargo clippy -p folio-worker --target wasm32-unknown-unknown -- -D warnings
```
