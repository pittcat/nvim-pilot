---
title: "Reproducible Plugin Workflows - Plan"
type: refactor
date: 2026-12-20
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Reproducible Plugin Workflows - Plan

## Goal Capsule

**目标**　开发者和 Agent 拿到任一模板后，都能从空目录走到真实安装验收，换到干净机器仍能复现结果，发布者能查明交付物来自哪个提交。

**手段**　显式同步依赖、统一隔离启动、复用原生脚本、按提交验证交付物，逐项消除重复规则（KTD1–KTD6）。

**权限与交付**　遵守 `AGENTS.md` 和只读的 `docs/plans/00-ROADMAP.md`。按一个 PR 的范围组织，分阶段独立验收。实施者负责代码、测试和中文证据，维护者决定合入及发布。本计划不授权分支操作、推送、安装全局工具或上传产物。

**停止条件**　遇到现有文件冲突、路径越界、来源无法证明时停止相关写入。缺工具时标明受阻的能力和恢复办法，其余独立验证继续。

---

## Product Contract

### Summary

让五个模板共用清晰的工程流程。把环境故障定位到具体工具，把安装与发布验证绑定到源码，并让维护者只在一处修改同一条通用规则。

### Problem Frame

上一轮本机评估中，Bob 启动器能通过版本探测，切换 HOME 后却无法启动。原生 smoke 能加载临时用户插件。新项目没有锁文件，`build --sync` 在同步前就拒绝继续。真实 MCP 安装产生 59 个文件，测试固定要求 33 个。

另有两项静态风险。共享 Lua 初始化脚本遍历多个 Lux profile，可能掩盖缺失依赖。构建验证 Tag 后仍从工作区打包，归档内容可能偏离 Tag。前轮机器缺少 lx，尚未实测多 profile 和完整发布路径。

### Key Decisions

- **覆盖完整生命周期，保留现有接口并渐进重构。** Governs R1, R4, R7, R8, R9. (session-settled: user-directed — chosen over fixes alone or a public template composition system: cover all three priorities while preserving existing projects)

### Requirements

**工作流闭环**

- R1. 五个模板保留原命令和原生入口，`new/init` 告知下一步，依赖安装由用户显式触发。
- R2. 新项目可用 `sync` 创建锁和安装树，缺锁时 `build --sync` 也能进入同步，后续独立构建条件仍然有效。
- R3. 开发者可独立运行 smoke，能区分环境受阻、功能失败、报告无效和安装验收失败。
- R4. 正式交付必须证明源码、锁、验收记录、归档与 Tag 对应同一提交。保留本地预演和禁止实际上传的限制。

**环境可复现**

- R5. 工具诊断反映隔离运行能力。原生与 Forge 路径均不加载用户插件，不改用户配置。
- R6. 每种运行模式只加载目标 Lua profile 及获准的依赖组。MCP 的可用性按必需能力判定。
- R7. 真实工具、脱离 Forge 的开发和三平台验证均提供可核对证据，缺失证据不得标成支持。

**复杂度控制**

- R8. 项目识别、依赖选择、发布来源判定各有唯一维护位置，CLI 只处理参数和呈现。
- R9. 五个模板共用通用说明和启动逻辑，保留各自的功能断言。旧项目补齐文件时保护用户修改。

### Scope Boundaries

保留 uv、Typer、Jinja2、Lux、Neovim、mini.test 和可选 MCP。维持默认 MCP 预检与 `--no-mcp`。不引入持久化阶段数据库，实际文件和本次报告足以判断当前能力。没有跨进程恢复需求前不增加后台服务。

#### Deferred to Follow-Up Work

新增业务模板、公开能力组合参数、自动升级旧模板和真实发布均另行设计。平台任务仅覆盖实际执行的组合，远程仓库验证仍需显式选择可信来源。

---

## Planning Contract

### High-Level Technical Design

下表说明用户运行阶段和工具分工。开发者可独立调用某个阶段，只有正式交付需要完整证据。

| 阶段 | 入口与责任方 | 输入与交接条件 |
|---|---|---|
| 环境 | doctor 诊断，bootstrap 提供工具准备方案 | 版本、真实启动结果、缺失能力和操作提示 |
| 初始化 | new / init，Jinja2 渲染，Neovim 检查语法 | 名称、模板、目标目录 → 项目文件、冲突清单和同步提示 |
| 同步 | sync，Lux 解析并安装 | lux.toml → lux.lock 和本机 .lux 树 |
| 开发 | dev，Neovim 运行，MCP 按需观察 | 加载实时源码，退出后清理隔离目录 |
| 质量 | fmt、check、docs、test | StyLua 格式、Selene 静态检查、帮助索引、Lua 行为分别报告 |
| 验收 | verify，lazy.nvim 和 vim-plug | 安装、加载来源、模板功能、卸载和清理结论 |
| 构建 | build，Git 确认来源，Lux 生成 rockspec | 版本、提交、运行时归档、摘要和分发限制 |
| 预演 | publish --dry-run | 复核来源和目标，列出计划与阻断原因，无上传 |

**组件边界**

```mermaid
flowchart TB
  C[Typer CLI] --> W[Workflows]
  W --> P[Project metadata]
  W --> E[Isolated environment]
  W --> A[Adapters]
  E --> A
  A --> L[Lux]
  A --> G[Git]
  A --> N[Neovim]
  D[Native developer] --> N
  N --> S[Project scripts]
  S --> T[mini.test]
  S --> M[Plugin managers]
  W --> R[Result]
  R --> C
```

**依赖准备与失败路径**

```mermaid
flowchart TD
  I[Read manifest] --> V{Valid project?}
  V -->|no| F[Report error]
  V -->|yes| Q{Sync requested?}
  Q -->|yes| X[Lux sync]
  X -->|failure| F
  X -->|success| K[Reload lock]
  Q -->|no| K
  K --> H{Valid lock?}
  H -->|no| F
  H -->|yes| B[Continue requested checks]
```

**命令与副作用**

| 调用 | 允许同步 | 缺锁处理 | 交付含义 |
|---|---|---|---|
| new / init | 否 | 给出准备提示 | 仅生成 |
| sync | 是 | 创建 | 依赖已准备 |
| test --suite smoke | 否 | 只检查必要运行依赖 | 快速验证 |
| build | 否 | 失败并提示同步 | 沿用现有 Tag 要求 |
| build --sync | 是 | 同步后重读 | 不自动创建 Tag |
| build --release（新增） | 否 | 阻断 | 严格验证 |
| publish --dry-run | 否 | 允许列出准备步骤 | 单独报告是否具备发布条件 |

### Key Technical Decisions

- KTD1. 在现有适配器上增加共享隔离探测。保留显式路径和环境变量优先级，启动失败时提供 `NVIM_FORGE_NVIM` 指向真实二进制的提示。避免猜测 Bob 私有目录或恢复用户 HOME。
- KTD2. 生成项目持有原生执行逻辑。Python 只负责进程、隔离、超时和报告校验。保留 `nvim-forge.test/v1` 对 mini.test 的约束，smoke 使用独立的 `nvim-forge.smoke/v1` 数据，沿用外层 `nvim-forge/v1`。
- KTD3. 按 `docs/compatibility/lux.md` 的 5.1 基线复用 LuxAdapter.sync。锁文件的有效性与安装树可用性分别检查，避免只有锁文件就宣称测试可运行。
- KTD4. 先抽取被两个以上流程重复解析的字段和共享片段，保留各流程自己的必需条件。统一入口放在现有层次内，避免大规模目录搬迁。（R8, R9）
- KTD5. 严格交付采用显式 `build --release`。保留普通构建行为，旧清单可预览但不能证明已验收。复用 `scripts/verify.lua` 的 Git 来源和报告校验，避免用工作区测试结果替代提交验收。
- KTD6. 以模板 manifest 决定适用套件、最低版本、分发能力和必需工具。静态模板信息与实际项目的 lux.toml 分开，用户新增依赖仍由项目声明决定。

### Delivery Order

阶段一 U1–U3 建立项目识别和可信启动。阶段二 U4–U6 打通依赖、测试和旧项目兼容。阶段三 U7–U8 固定发布来源。阶段四 U9 验收安装包、平台和文档。每阶段保留前一阶段的回归覆盖。

---

## Implementation Units

### U1. Project metadata

**目标**　统一识别模板和项目名称，防止 library 被误判为缺插件入口。　**需求**　R8, R9　**依赖**　无

**文件**　`src/nvim_forge/project.py`（新增）、`src/nvim_forge/workflows/scaffold.py`、`src/nvim_forge/workflows/checks.py`、`src/nvim_forge/workflows/verify.py`、`src/nvim_forge/scaffolding/manifest.py`

**方案**　先用现有 _read_project_metadata 和 _detect_template_id 的行为建立基线，再按 KTD4、KTD6 提取只读解析。显式模板与已知元数据冲突时说明差异并停止写入。只在 init 需要推断模板时要求消除歧义。

**测试**　`tests/unit/test_template_catalog.py`、`tests/integration/test_scaffold_basic.py`

- 五模板在 new 后重复 init，名称、命令和文件内容不变。
- 旧项目缺元数据且存在多个候选，提示指定模板，目录无变化。
- 损坏元数据或越界链接被拒绝，合法纯库在 check 中跳过插件入口。

**验收**　目录识别测试覆盖回退行为，实际加载交给 U3。三个调用点共用同一解释。

### U2. Sandbox preflight

**目标**　让 doctor 提前发现隔离启动故障。　**需求**　R5, R8　**依赖**　U1

**文件**　`src/nvim_forge/adapters/neovim.py`、`src/nvim_forge/workflows/doctor.py`、`src/nvim_forge/workflows/isolated_env.py`、`src/nvim_forge/workflows/dev.py`、`src/nvim_forge/workflows/test_runner.py`、`src/nvim_forge/workflows/checks.py`、`src/nvim_forge/workflows/verify.py`

**方案**　按 KTD1 复用现有命令运行器和环境白名单。区分可发现、版本兼容、隔离可启动三个结果。探测使用空目录和无项目脚本的最小调用。真实工具测试统一读显式路径，保留单独的 PATH 发现用例。 将 `tests/integration/test_headless_validation.py` 内直接查找 nvim 的辅助函数改为遵守 NVIM_FORGE_NVIM。

**测试**　`tests/unit/test_doctor.py`、`tests/unit/test_isolated_env.py`、`tests/integration/test_headless_validation.py`

- 模拟启动器依赖原 HOME，宿主探测通过但隔离失败，doctor 返回 3 并保留原因。
- 显式指定真实二进制后 dev 和 health 成功，测试进程及其子进程使用同一版本。
- 超时只清理本次进程树，旁路 Neovim 存活，日志不泄漏完整环境。

**验收**　模拟器证明错误分类，真实 Bob 环境另存路径覆盖前后证据。缺 lx 不应掩盖 Neovim 诊断。

### U3. Native isolation

**目标**　消除原生入口、Forge 和 UI 子进程之间的加载差异。　**需求**　R3, R5, R9　**依赖**　U2

**文件**　`src/nvim_forge/templates/_shared/files/tests_minimal_init.lua.j2`、`src/nvim_forge/templates/_shared/files/scripts_dev.lua.j2`、`src/nvim_forge/templates/_shared/files/scripts_test.lua.j2`、`src/nvim_forge/workflows/test_runner.py`、`src/nvim_forge/workflows/dev.py`、`src/nvim_forge/workflows/checks.py`

**方案**　按 KTD2 在启动前禁用用户插件，初始化时限制 runtimepath、packpath 和 Lua 搜索路径，保留 VIMRUNTIME 与项目入口。原生说明采用 --clean 并验证 -u、-l 的组合。子进程显式继承隔离设置，避免重复注册。

**测试**　`tests/integration/test_dev_test_workflow.py`、`tests/integration/test_templates_real.py`

- 在临时配置和数据目录放入写标记的插件，原生 smoke、Forge、mini.test child 均无标记。
- 给用户目录放同名模块，实际模块来自项目，帮助和内置模块仍可用。
- 重复启动命令只注册一次，故意抛出 Lua 错误时退出非零且保留位置。

**验收**　真实进程验证可见行为，不能仅比较 argv。五模板分别覆盖适用入口。

### U4. Explicit sync

**目标**　让新项目有可恢复的依赖准备入口。　**需求**　R1, R2, R8　**依赖**　U1, U2

**文件**　`src/nvim_forge/cli.py`、`src/nvim_forge/workflows/sync.py`（新增）、`src/nvim_forge/adapters/lux.py`、`src/nvim_forge/workflows/build.py`、`src/nvim_forge/workflows/scaffold.py`

**方案**　新增 sync --lua-version 5.1 和 --json。沿用 Result，返回目标版本、锁是否变化、安装状态和下一步。按 KTD3 将构建拆成清单预检、可选同步、重读锁和构建校验。拒绝越界的 .lux 和锁路径。失败时保留 Lux 原因并报告部分写入，不清空已有依赖。

**测试**　`tests/unit/test_cli.py`、`tests/unit/test_build_artifacts.py`、`tests/integration/test_offline_workflows.py`、`tests/integration/test_real_tools.py`

- 空安装树首次同步成功，再次同步锁字节相同，mini.test 可加载。
- 无锁的 build --sync 完成同步后才检查 Tag，普通 build 缺锁不联网。
- 非法清单不启动 lx，缺工具退出 3，网络失败返回同步失败，后续测试与打包均未启动。
- new --no-mcp 和 init --dry-run 不调用同步，输出原生等价提示。

**验收**　离线用例证明无隐式下载，真实 Lux 验证锁和安装树。同步本身不要求 Git Tag。

### U5. Lua profiles and smoke

**目标**　让快速检查和完整测试使用各自需要的依赖。　**需求**　R2, R3, R6, R8　**依赖**　U3, U4

**文件**　`src/nvim_forge/templates/_shared/files/scripts_dependencies.lua.j2`（新增）、`src/nvim_forge/templates/_shared/files/tests_minimal_init.lua.j2`、`src/nvim_forge/templates/_shared/files/scripts_test.lua.j2`、`src/nvim_forge/scaffolding/render.py`、`src/nvim_forge/workflows/test_runner.py`、`src/nvim_forge/cli.py`

**方案**　五份 manifest 注册 scripts/lib/dependencies.lua。按 KTD3 默认限定 .lux/5.1 和对应测试子树，排除项目安装副本及构建依赖。dev 和 smoke 只用运行时组，mini.test 额外启用测试组。新增 test --suite smoke，执行 tests/smoke.lua 并检查明确完成标记。all 继续只表示原有 mini.test 集合。 保留普通 build 支持的 Lua 版本，严格验收仅接受与生成项目运行时匹配的 5.1，其他版本明确报参数错误。

**测试**　`tests/unit/test_test_runner_workflow.py`、`tests/integration/test_templates_real.py`、`tests/integration/test_dev_test_workflow.py`

- 多个 profile 含同名模块时只命中目标版本，只有其他版本可用时给出同步提示。
- 无 mini.nvim 时 basic smoke 成功，完整测试退出 3，TUI 缺 morph.nvim 时说明运行时依赖。
- 异常终止或断言失败返回 4，空成功输出不能通过，mini.test 旧 JSON 仍可解析。
- 旧项目缺新 helper 时保留原脚本，提示按 U6 的迁移说明更新。

**验收**　人工目录能证明选择顺序，真实安装树验证 Lux 版本布局。确认运行时无法引用测试专用模块。

### U6. Shared templates and MCP

**目标**　消除五份重复说明和上游文件总数耦合。　**需求**　R1, R6, R8, R9　**依赖**　U5

**文件**　`src/nvim_forge/scaffolding/render.py`、`src/nvim_forge/scaffolding/mcp.py`、`src/nvim_forge/adapters/nvim_mcp.py`、`src/nvim_forge/templates/_shared/files/`、`src/nvim_forge/workflows/scaffold.py`

**方案**　按 KTD4 对五个模板的 files/readme.md.j2、files/rule_testing.md.j2 抽取共用同步、测试和隔离说明。保留模板特有依赖与断言。沿用 EXPECTED_SKILLS 和安装前后摘要，移除固定数量和英文计数断言。用临时新项目对比列出旧项目迁移差异，init 只补缺。

**测试**　`tests/unit/test_manifest_render.py`、`tests/unit/test_mcp_config.py`、`tests/integration/test_real_tools.py`、`tests/integration/test_scaffold_basic.py`、`tests/integration/test_templates_real.py`

- 同版 MCP 增加参考文件仍通过，缺必需 SKILL.md 或引用资源则失败。
- 重复安装不改变文件摘要，修改过的技能和配置保留并报告冲突。
- 五模板从已安装 wheel 渲染无缺失资源，--no-mcp 不创建客户端配置。
- 旧项目部分更新后重复 init 不产生新差异，用户脚本保持原样。

**验收**　渲染测试证明内容一致，真实安装证明幂等。客户端授权和实际工具调用单列，不能由安装成功推断。

### U7. Release source

**目标**　将正式归档和插件管理器验收固定到同一提交。　**需求**　R4, R8　**依赖**　U4, U5, U6

**文件**　`src/nvim_forge/adapters/git.py`、`src/nvim_forge/workflows/release_source.py`（新增）、`src/nvim_forge/workflows/build.py`、`src/nvim_forge/workflows/verify.py`、`src/nvim_forge/cli.py`

**方案**　按 KTD5 在 --release 下拒绝用户同时指定 --sync、脏树、缺锁、Tag 与 HEAD 不符。用 Git 读取固定提交的跟踪文件到临时目录，拒绝越界、链接和不支持的子模块。仅在副本准备依赖，锁变化立即停止。在副本运行 check、smoke、all 和生成 rockspec。使用原仓库的 verify --source git --manager all，核对双方实际 commit。归档读取原始提交内容，写入前重新检查引用。 临时副本按已提交锁执行内部 Lux 同步，不得回写项目。Git 验收从现有环境变量读取管理器路径，缺失时给出具体变量名。

**测试**　`tests/unit/test_build_artifacts.py`、`tests/integration/test_build_release_real.py`、`tests/integration/test_verify_managers.py`

- 带注释和轻量 Tag 均解析到目标提交，重复构建同一输入和时间基准得到相同摘要。
- 忽略目录内额外 Lua 文件不进入归档，脏工作区或构建期间 Tag 移动阻止写入。
- 缺管理器返回受阻，任一卸载失败、旧报告、local 报告不能通过发布验收。
- 准备依赖改锁时拒绝交付，项目原锁和既有 dist 不变。

**验收**　单测覆盖引用竞态，真实 Git 与双管理器验证来源。沿用 docs/release.md 的候选提交门禁。

### U8. Publish evidence

**目标**　让预演区分可列出步骤和已满足发布条件。　**需求**　R4, R8　**依赖**　U7

**文件**　`src/nvim_forge/workflows/release_artifacts.py`、`src/nvim_forge/workflows/publish.py`、`src/nvim_forge/workflows/build.py`

**方案**　延续现有清单结构，追加来源模式、Tag、commit、锁摘要、两种管理器的提交与阶段结论。沿用原子写入与回滚。预演按目标复核本地 Tag、当前 HEAD、锁与产物摘要，输出 ready 和阻断原因。仅 U7 严格构建可标为就绪，记录只证明本地一致性。

**测试**　`tests/unit/test_publish_workflow.py`、`tests/unit/test_build_artifacts.py`、`tests/integration/test_build_release_real.py`

- 普通构建、旧清单、缺清单或 OWNER 占位符可以预览但 ready 为假。
- 替换归档或更改 Tag 后预演拒绝就绪，错误指出具体对象。
- TUI 只允许 Git 交付，LuaRocks 目标仍受限，不要求 Git 用户安装 Lux。
- 写第二个产物失败时恢复已有内容，预演无文件或网络副作用。

**验收**　清单测试覆盖兼容，构建至预演的集成用例验证证据传递。--execute 保持禁用。

### U9. Platform acceptance

**目标**　让支持矩阵、用户说明和实际交付能力一致。　**需求**　R1, R3, R7, R9　**依赖**　U6, U8

**文件**　`.github/workflows/ci.yml`、`.github/scripts/check_junit.py`、`README.md`、`docs/testing.md`、`docs/release.md`、`docs/compatibility/platforms.md`、`skills/nvim-forge/references/cli.md`、`skills/nvim-forge/references/testing.md`

**方案**　保留 Linux 最低版、TUI 和完整矩阵。新增 macOS、Windows 原生任务，分离 Linux 专用 MCP 构建依赖。各平台先覆盖无 MCP 的安装包生成、同步、隔离和 smoke，记录支持范围。对照实际 CLI、模板能力及 CI 配置检查文档。

**测试**　`tests/integration/test_installed_cli.py`、`tests/integration/test_isolated_consumer.py`、`tests/integration/test_release_packaging.py`、`tests/unit/test_skill_installer.py`

- 从 wheel 在仓库外生成五模板，移除 Forge 环境后仍可按 README 运行原生测试和验收。
- 路径含空格与中文，超时后无残留进程。Windows 单独检查目录释放。
- 故意让必需场景跳过或移除平台任务，JUnit 门禁或矩阵一致性检查失败。
- 仅依靠 Skill 说明完成同步和故障诊断，缺失工具时不自动安装。

**验收**　CI 配置检查不能代替真实 runner 记录。每个平台都要标出版本、执行范围和未覆盖能力。

---

## Verification Contract

### Quality Gates

每次提交前按 `AGENTS.md` 顺序执行。保留真实输出、退出码、工具版本和跳过原因。

| 检查 | 适用范围 | 通过条件 |
|---|---|---|
| `uv run ruff check .` | U1–U9 | 无 lint 错误 |
| `uv run ruff format --check .` | U1–U9 | 无格式差异 |
| `uv run ty check src tests` | U1–U9 | 类型检查通过 |
| `uv run pytest` | U1–U9 | 无失败，缺工具跳过项在对应真实任务补验 |
| 安装包、原生脚本与管理器验收 | U3–U9 | 必需用例无跳过，报告与实际退出一致 |

### Acceptance Matrix

每个模板都验证首次生成、重复 init、同步两次、原生与 Forge 运行结果、双管理器 Git 来源安装和卸载。完整组合在 Linux 运行，其他平台按 U9 记录实际子集。

| 模板 | 专有断言 | 负向场景 |
|---|---|---|
| basic | setup 幂等，命令与 health 正常 | 用户插件无法替代项目模块 |
| library | 无插件入口，纯 Lua spec 可独立运行 | 加入 vim 依赖时独立解释器用例失败 |
| tui | 实际窗口、按键和关闭清理 | 移除 morph.nvim 后准确报缺依赖 |
| agent | 本地 fixture 驱动流式会话 | 取消后迟到消息不污染下次会话 |
| rpc | 本地 stdio 请求与响应关联 | 超时、取消、关闭后不留子进程 |

**证据**　实施阶段在 `reports/` 保存中文汇总，标出系统、架构、实际版本、源码提交、脱敏命令、退出码、JUnit 与原生报告位置。分别记录通过、失败、受阻和不适用。未执行的远程 CI 不得引用本地结果替代。

### Risks and Recovery

- U1–U3 若隔离导致内置模块缺失，收窄搜索路径改动并重验污染样例。保留真实二进制覆盖入口。
- U4–U6 若 Lux 实际布局与兼容记录不同，阻断该 profile，依据真实安装补适配。绝不回退到扫描全部版本。回退生成器不会替换已生成文件，旧项目按差异手动迁移。
- U7–U8 若来源或写入校验失败，保留上次完整产物并报告恢复结果。撤回严格模式时预演不得把历史构建提升为就绪。
- U9 若某平台工具不可用，保留失败证据和明确的受阻范围。禁止通过删除必需断言或放宽跳过策略获得绿色结果。

---

## Definition of Done

- 每个 U 单元的验收结论可追到测试与证据，R1–R9 均有覆盖。必要环境受阻时只报告已完成部分。
- 新手和 Agent 能从生成提示完成 Forge 与原生两条路径，按错误提示恢复缺依赖状态。
- 现有 CLI 参数、JSON 消费者、五个模板和用户已修改的文件通过兼容性检查。
- 发布预演可追溯到实际验收提交，平台声明与实测范围一致。
- 清除被替换的重复规则、试验代码和临时文件。保留明确需要的兼容入口、迁移说明及验收证据。
