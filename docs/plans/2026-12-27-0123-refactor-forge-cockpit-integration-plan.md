---
title: "Pilot 1 - Forge and Cockpit Integration - Plan"
type: refactor
date: 2026-12-27
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Pilot 1 - Forge and Cockpit Integration - Plan

[2026-12-27 联合复核与未验收项](../reports/2026-12-27-pilot-integration.md)

## Goal Capsule

- **Objective** 开发者从同一版 Pilot 创建插件、运行测试和启用热重载，修改模板或 Lua 时无需重编 Rust。
- **Means** 保留 Python Forge，用 Pilot 路由命令，按需加载 Cockpit（KTD1–KTD4）。
- **Authority** 以本计划的 R 编号约束产品行为，KTD 编号约束实现。沿用 `AGENTS.md` 和 `docs/release.md` 的兼容及发布规则。
- **Execution profile** 本计划按一个 PR 组织，开发者交付实现与验证记录，维护者决定合并和发布。
- **Stop** 无法追溯源文件、可能覆盖本地改动或安装包缺少运行资产时，停止切换，保留旧入口。

[1 · 工程整合](2026-12-27-0123-refactor-forge-cockpit-integration-plan.md) · [2 · Agent 开发流程](2026-12-27-0123-feat-agent-plugin-development-plan.md) · [3 · 联调与验收](2026-12-27-0123-test-cockpit-integration-reliability-plan.md)

---

## Product Contract

### Summary

Pilot 统一交付 CLI、Python 工程工具和 Lua 运行时。先保存三个仓库的行为基线，再接入安装、升级和独立开发流程。

### Problem Frame

Forge 生成工程时已调用 Pilot 安装 Skills，Cockpit 联调还要手工拼接依赖和启动脚本。三个仓库的安装路径和版本要求不同，单纯移动源码不能保证用户安装后可用。

### Requirements

**工程与分发**

- R1. Pilot 成为唯一开发主仓，保留来源历史、版权、第三方声明与可回退的安装版本。
- R2. Forge 保留 Python 3.12+、uv、五种模板和原生测试入口，Lua 与 Python 的独立验证均无需 Cargo 构建。
- R3. 所有 Pilot 安装方式要求 Lux，Lua 5.1 配置锁定 RxLua 0.0.3，mini.nvim 仅用于测试。

**兼容与隔离**

- R4. Pilot 基础能力继续支持 Neovim 0.11.3，Cockpit 在 0.13+ 显式启用，默认无监听器、无计时器、无 Rx 加载。
- R5. 保留现有 Pilot 命令、Forge 结果语义及既有项目文件保护，生成插件的最终用户无需安装 Pilot 或 Python。
- R6. 单一 Pilot 版本标识配套资产，升级失败可恢复上一套完整版本。

### Scope Boundaries

不重写 Forge，不引入 Python 常驻服务。单次工程操作已有进程级结果，只有基准证明启动成本显著时再评估常驻。源仓归档、删库、发布都需另行决定。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **Python 负责工程操作**（R2）。保留 `forge/` 的独立包和锁文件，开发模式直接读取可信源码目录。(session-settled: user-directed — chosen over Rust rewrite: 避免文件与模板迭代等待 Rust 编译)
- KTD2. **共享 Lux 安装前提**（R3）。根清单控制 Pilot 自身依赖，生成工程使用自己的锁文件。安装或显式修复时同步，启动时只读探测。(session-settled: user-directed — chosen over optional Lux: 统一管理 Lua 依赖并保留 RxLua)
- KTD3. **内置 Lua 模块**（R1、R4）。采用 `nvim-pilot.cockpit` 命名空间，核心可在无 MCP 时使用。(session-settled: user-approved — chosen over independent distribution: 单一安装入口减少跨仓版本协调)
- KTD4. **进程边界**。Rust 按参数数组调 Python，沿用 `nvim-forge/v1` 的 schema_version、status、message、data、diagnostics，退出码单独保留。机器模式每次只收一个有界 JSON 文档，日志走 stderr。超时回收进程树，写结果不明时先核对落盘状态。
- KTD5. **分发边界**。发布同版本资源包，含 Forge 源码、模板、uv 锁、Lua 树、Lux 清单和许可。CLI 显式安装到版本目录，校验清单后原子切换。Cargo 单独安装二进制时给出配套资源安装指引。Nix 引用相同内容，依赖缓存放可写用户目录。

### High-Level Technical Design

| 入口 | 执行者 | 缺失或冲突处理 |
|---|---|---|
| 核心 MCP、实例命令 | Pilot Rust | 保留既有诊断与发现 |
| 工程命令 | Rust → 受控 Python 环境 → Forge | 缺 uv 或版本不匹配时给出修复方法 |
| Lua 插件 | Neovim → Pilot | 缺 Lux 时安装验收失败，保留诊断入口 |
| 受管开发 | Lua → Cockpit → Rx | 版本不足或依赖缺失时拒绝启用 |
| 发布升级 | 资源暂存 → 验证 → 切换 | 失败保留旧版本指针 |

### Sources and Risks

起始参考为 Pilot `56f042f`、Forge `20aade7`、Cockpit `a95bbba`。后者工作区另有未提交修改，不能用 HEAD 代替完整工作区。Pilot 的 `Cargo.toml` 使用打包白名单，`forge/pyproject.toml` 迁入后还需处理原 wheel 的 Skills 路径。

---

## Implementation Units

### U1. Preserve sources

- **Goal** 为迁移留下可还原的源版本。
- **Requirements** R1、R2
- **Dependencies** 无
- **Files** `docs/migration.md`、`NOTICE`、`forge/LICENSE`、`lua/nvim-pilot/cockpit/LICENSE`、`tests/install_migration.sh`
- **Approach** 分别记录提交、脏差异及未跟踪文件清单。经核对后按前缀保留历史导入，记录原路径到新路径映射。保留 MIT 和原第三方说明，根目录沿用 Apache-2.0。
- **Test scenarios**
  - 脏工作树出现未归属文件时阻止切换，不删除来源。
  - 从清单还原两个组件，与迁移前文件摘要逐项对照。
- **Verification** 迁移检查覆盖来源完整性，功能等价由 U2、U3 证明。

### U2. Import Forge

- **Goal** 让工程命令在子目录中独立工作。
- **Requirements** R2、R5、KTD1
- **Dependencies** U1
- **Files** `forge/pyproject.toml`、`forge/uv.lock`、`forge/src/nvim_forge/scaffolding/mcp.py`、`forge/src/nvim_forge/workflows/`、`forge/tests/integration/test_pilot_layout.py`
- **Approach** 保留原 Python 包名与命令。先冻结原五模板的目录、语义和退出码，再修正模板、规则与 Skills 的定位。
- **Test scenarios**
  - basic、library、tui、agent、rpc 分别生成，标准化临时路径后与源基线一致。
  - 已有项目两次 init，用户文件不变，dry-run 零写入。
  - 禁用 MCP 时跳过 Skills 安装，原生项目测试仍能运行。
- **Verification** 独立 pytest 覆盖模板契约，安装后的 CLI 由 U4 验证。

### U3. Embed Cockpit

- **Goal** 让受管目标独立启动与关闭。
- **Requirements** R3、R4、KTD2、KTD3
- **Dependencies** U1
- **Files** `lua/nvim-pilot/init.lua`、`lua/nvim-pilot/cockpit/`、`plugin/nvim_pilot_cockpit.lua`、`lux.toml`、`lux.lock`、`tests/cockpit/minimal_init.lua`、`tests/cockpit/scripts/test.lua`、`tests/cockpit/smoke.lua`、`tests/cockpit/unit/test_boot.lua`
- **Approach** 迁入完整测试、fixture、帮助与依赖解析器。更新内部 require、package.loaded、健康检查及路径。保留 :Cockpit 延迟入口，旧 require 在迁移文档列出替换方式。同名命令冲突时提示停用旧插件。
- **Test scenarios**
  - 核心在最低版本启动时未加载 rx 或 Cockpit。
  - 0.13 上启用、重复 setup、shutdown 后核对资源数。
  - 缺 rx、旧插件冲突或目标无效时原有配置和实例连接保持可用。
- **Verification** 原生 mini.test 和 smoke 证明生命周期，MCP 沙箱留给计划 2。

### U4. Route CLI commands

- **Goal** 从 Pilot 调用 Forge 并保留脚本兼容性。
- **Requirements** R2、R5、KTD1、KTD4
- **Dependencies** U2
- **Files** `src/main.rs`、`src/forge.rs`、`forge/src/nvim_forge/result.py`、`forge/src/nvim_forge/cli.py`、`tests/forge_cli.rs`
- **Approach** 以现有 Commands 路由 new、init、templates、sync、doctor、dev、test、verify、docs、build、publish。交互式 dev 透传终端和退出状态，不经过 JSON 解析。默认服务启动及 setup 保持原义。Forge 只回调当前受信 Pilot 的版本和 skills 子命令，禁止重入工程路由。
- **Test scenarios**
  - 含空格路径、非 ASCII 名称、失败退出码在两个入口一致。
  - 损坏 JSON、超限、协议版本错、超时均报告失败且不重复写入。
  - 交互式 dev 接收终端输入，退出时返回原状态且无 JSON 解析错误。
  - 模拟 PATH 上其他 Pilot，确认使用本次安装的二进制。
- **Verification** 真实子进程和故障替身均通过，普通 MCP 启动不拉起 Python。

### U5. Ship matching assets

- **Goal** 从干净机器安装并安全升级。
- **Requirements** R1、R3–R6、KTD2、KTD5
- **Dependencies** U3、U4
- **Files** `install.sh`、`flake.nix`、`Cargo.toml`、`.github/workflows/release.yaml`、`src/skills/catalog.rs`、`skills/nvim-forge/SKILL.md`、`skills/nvim-pilot/SKILL.md`、`README.md`、`docs/release.md`、`tests/skills_cli.rs`、`tests/release_checks.sh`
- **Approach** 安装清单绑定版本和资产摘要。将 Forge Skill 收入 Pilot 目录并调整 wheel 引用，保留原工程级与全局 Skill 的范围差异。doctor 分别报告 lx、rx、Neovim 和 Python 环境。
- **Test scenarios**
  - Git、Cargo、Nix 和发布包在仓库外验证资源定位。
  - 损坏包或锁不匹配时旧版本可用，修复后升级成功。
  - 临时 Skills 目录全新安装及升级，检查模板引用和缺依赖示例。
- **Verification** 发布物可离线检查，未执行渠道单列，禁止以源码树成功代替。

---

## Verification Contract

- U1–U2 在导入前后比较文件清单与五模板结果。在 `forge/` 下执行 `uv lock --check`、`uv run ruff check .`、`uv run ty check src tests` 和 `uv run pytest`。
- U3 在 Pilot 根目录验证 `lx sync --lua-version 5.1`，迁入后的运行器分别覆盖 unit、integration、ui、all 和 smoke。截图差异须人工确认。
- U4–U5 使用 `scripts/run-test.sh`、`scripts/check-skills-package.sh`、`tests/install_migration.sh`、`tests/release_checks.sh` 和 `tests/workflow_checks.sh`。安装后分别走一次生成成功及缺依赖失败流程。

---

## Definition of Done

U1–U5 均有前后对照。仅改 Python 模板和 Lua 文件时，分别验证修改可见且没有 Rust 构建。安装说明列出旧工程迁移和回退路径。
逐项附上 U 编号对应的验证证据，标明未执行项，移除试验代码、临时目录及本次创建的子进程。
