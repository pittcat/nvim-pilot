---
title: Nvim Pilot 独立迁移与首版发布 - Plan
type: feat
date: 2026-12-22
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Nvim Pilot 独立迁移与首版发布 - Plan

## Goal Capsule

**目标** 用户从独立仓库安装 Nvim Pilot，能在自己的 Neovim 上完成一次自动化操作，并从版本号追溯到源代码和实际测试结果。

**交付** 维护者负责仓库迁移和公开发布。一个迁移 PR 同步切换 Rust、Lua、Skills、文档与工作流，避免在主分支混用两个发现协议。合并后由维护者签发候选版，再用独立的版本提交发布正式版。建议版本为 0.8.0-rc.1 和 0.8.0。

**权限和停止条件** 以用户确认的更名范围为准，按 AGENTS.md 验证。规划不授权远端操作。解除 Fork、改名和公开发布由有权限的维护者明确授权后执行。名称冲突、历史快照不完整时暂停远端切换。许可未核实、制品不一致或核心检查未通过时暂停发布，其他本地工作可继续。

---

## Product Contract

### Summary

从现有仓库保留历史，独立维护 pittcat/nvim-pilot。统一分发 Neovim 插件、MCP 服务、CLI 和配套 Skills，提供一次性手动迁移指南及可核查的跨平台验收记录。

### Problem Frame

基线 4d29479 的 README 和包元数据仍将用户导向上游。原仓库查询时 Actions 启用但运行记录为零，自托管 Runner 为零。现有工作流让真实桌面和普通 PR 共用触发条件，标签又能直接触发旧包发布。用户无法通过安装说明和徽章判断拿到哪个版本，也缺乏验证功能的运行证据。

### Requirements

- R1. 解除与 linw1995/nvim-mcp 的 Fork 关系，保留所有 Git 引用对应的历史、作者、来源说明及适用许可证。
- R2. 项目、仓库、包、命令、Lua、服务及运行时标识统一更名。移除旧入口，不提供兼容层。保留 MCP 工具名称、参数、权限和资源语义。
- R3. 主 Skill 改名，九个功能型 Skill 保持现名。离线安装、更新、引用与失败提示一致。
- R4. 文档区分首次安装和手动迁移。用户能停用旧服务、替换客户端配置、验证连接和恢复旧环境。
- R5. 常规 CI 独立完成，按提交展示实际测试与失败证据。真实桌面、兼容性和压力测试各自记录状态。
- R6. GitHub Releases、Cargo、Nix、源码和 lazy.nvim 均指向同一发布源。提供 Linux 与 macOS 的 x86_64 和 ARM64 二进制及校验文件。

### Key Decisions

- 全面采用 Nvim Pilot，直接切换并提供迁移说明。Governs R2, R4. (session-settled: user-directed — chosen over retaining nvim-mcp and transitional aliases: one public identity from the first independent release)
- 仅更名主 Skill。Governs R3. (session-settled: user-directed — chosen over prefixing every skill: preserve functional skill names)

### Scope Boundaries

不增加旧命令转发、旧 Lua 模块、环境变量回退、双 Socket 发现、服务别名或旧 Skill 映射。保留历史文档和上游致谢中的真实名称。旧文件可能来自另一套仍在使用的上游安装，禁止按名称批量删除。自动迁移仅在另有明确需求和可靠归属证据时再考虑。

#### Deferred to Follow-Up Work

Trace Viewer、长期 Flaky 统计、性能趋势、历史缺陷语料评测和 Homebrew 分发留给后续版本。首版保留现有诊断与最小复现验收。

---

## Planning Contract

### Key Technical Decisions

- KTD1. 先准备本地变更和快照，再在短维护窗口内原地解除 Fork 并重命名。相比删除重建，该路径不需先释放旧地址。[GitHub 的解除规则](https://docs.github.com/en/pull-requests/how-tos/work-with-forks/detaching-a-fork)说明此操作永久生效，Git 历史保留，关联元数据会丢失。Git 备份无法恢复 Fork 关系。
- KTD2. 以新名称贯穿生产者与消费者。逐类清点连字符、下划线、大小写、点分服务名和生成模板。禁止对整个历史或第三方源码做全局替换。
- KTD3. 以实际发布包验证来源。[Cargo 多来源依赖规则](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html#multiple-locations)意味着本地路径依赖发布时改用注册表版本。先比对提交 bd10556 引入的 vendor/vt100 与注册表 0.15.2。无差异则统一使用注册表，有必要的修复则将所需实现作为保留许可与归属的内部模块打包并验证，避免悄悄丢失终端行为。
- KTD4. PR 只用托管环境。真实桌面在受控环境中由维护者手动运行，限制到审查过的主分支 SHA。按 [GitHub 安全指南](https://docs.github.com/en/actions/reference/security/secure-use) 隔离 Runner 和凭证。桌面缺席不得影响常规 CI，也不得计作通过。
- KTD5. [Cargo 已发布版本无法覆盖](https://doc.rust-lang.org/cargo/reference/publishing.html)。标签只启动验证，发布权限仅交给通过保护环境审批的作业。所有渠道记录同一提交，按已经完成的渠道恢复中断的发布。

### High-Level Technical Design

| 边界 | 新标识 | 切换校验 |
|---|---|---|
| 仓库和插件源 | pittcat/nvim-pilot | 新地址可克隆，默认分支与快照一致 |
| Cargo、CLI、Nix | nvim-pilot | 新包仅提供新命令，Rust 导入为 nvim_pilot |
| Lua 和发现 | nvim-pilot、nvim-pilot.*.sock | 插件创建的 Socket 可由同项目 CLI 发现 |
| 环境 | NVIM_PILOT_* | 运行时、沙箱子进程、测试脚本一致 |
| 服务及状态 | com.github.pittcat.nvim-pilot、nvim-pilot | 新服务独立管理，旧状态不被接管 |
| Agent | nvim-pilot 主 Skill 与服务显示名 | 客户端重新授权，工具清单语义不变 |

### Open Questions

- **阻塞公开分发** Cargo.toml 声明 MIT，LICENSE 是 Apache 2.0，vendor/vt100 单独声明 MIT。核对 3db2598、上游对应版本、贡献来源与通知要求。由维护者记录依据，无法确定时寻求权利方澄清，禁止擅自改授许可。
- **切换时复核** GitHub 目标地址查询返回 404，Cargo 稀疏索引未见对应条目，crates.io API 返回 403。均不代表名称已保留。执行前核实账号、目标名及下划线变体、发布权限和标签冲突，冲突时暂停相关操作并报告。

---

## Implementation Units

### U1. 准备迁移清单和发布前置条件

**Requirements** R1, R6。**Dependencies** 无。

**Files** LICENSE、Cargo.toml、vendor/vt100/LICENSE、新增 docs/release.md。沿用 build.rs 的提交来源记录。

**Approach** 记录许可核实结果、远端分支与标签、默认分支、未合并工作、Release、Wiki、讨论、订阅和设置。导出可恢复的配置清单，不导出秘密值。刷新并离线恢复验证 Git 备份。现有 436 条提交的 main 快照只作基线。冻结旧 CD 的标签入口，切换前禁止旧发布凭据参与。

**Verification** 人工核验覆盖平台数据，Git 恢复演练只验证代码。

1. 从备份恢复并逐项比对引用与 SHA，确认当前 main 可追溯。
2. 快照后有新推送、子 Fork 或待保留元数据时暂停，重新快照或联系 GitHub Support。

### U2. 统一构建、命令与发布包

**Requirements** R2, R6。**Dependencies** U1 的基线清单。

**Files** Cargo.toml、Cargo.lock、build.rs、flake.nix、src/main.rs、src/lib.rs、src/server/debug/terminal/pty.rs、scripts/run-test.sh、scripts/run-cov.sh、tests/server_cli.rs、tests/terminal_pty.rs、tests/ui_regions.rs。

**Approach** 按 KTD2 更新包、二进制、Rust 引用、构建产物路径和 Nix 默认应用，覆盖全部测试及脚本中的编译期二进制变量。按 KTD3 消除路径依赖差异。审查 Cargo include 和 Nix 源过滤，确保嵌入资源齐全。CLI 保留现有版本来源展示。

**Test scenarios** CLI 测试覆盖参数，解包测试补足源码树外行为。

1. Cargo 和 Nix 在干净目录报告相同版本与可核对的 SHA，未安装旧命令。
2. 在仓库外解包构建，验证组合字符、宽字符、PTY 截图和区域断言。
3. 缺少嵌入文件或版本来源不符时拒绝发布。

**Verification** 发布预演产物独立可运行，构建不依赖工作区未打包文件。

### U3. 同步切换 Neovim 和 MCP 运行时

**Requirements** R2。**Dependencies** U2。

**Files** lua/nvim-mcp/ 整体迁至 lua/nvim-pilot/，覆盖 init.lua、runtime.lua、ui.lua、recorder.lua。联动 src/neovim/discovery.rs、src/server/core.rs、src/server/lua_tools.rs、src/server/debug/{sandbox,recovery,tests}.rs、src/server/reduction.rs、tests/instances_cli.rs、tests/sandbox_lifecycle.rs、src/server/integration_tests.rs、src/neovim/integration_tests.rs。

**Approach** 沿用项目根目录校验与所有权检查，同步改注册、发现、清理、日志、沙箱禁用标记、调试恢复标记和复现脚本。比对更名前后的 MCP 初始化、工具和资源清单，区分品牌字段与协议标识。

**Test scenarios** 真实 Neovim 集成覆盖发现，桌面授权另由 U6 验证。

1. 新插件启动后自动连接到正确项目，读取缓冲区并执行一次 UI 断言。
2. 只有旧 Socket、旧变量、旧恢复文件时不自动接管，旧 Lua 模块在纯新环境加载失败。
3. 并存实例各自隔离，沙箱不注册为用户实例，退出时不清理其他实例。
4. 生成的复现脚本在纯新环境能运行，拒绝未授权写入和截图的行为保持一致。

**Verification** 客户端只需按文档更新连接配置即可使用原工具集合。

### U4. 更新十个 Skills 的分发和验证

**Requirements** R3。**Dependencies** U2, U3。

**Files** skills/nvim-mcp/SKILL.md 迁至 skills/nvim-pilot/SKILL.md，审核 skills/*/SKILL.md、skills/shared/*.md、skills/generate-safe-nvim-lua/templates.json、src/skills/{catalog,install,mod}.rs、scripts/check-skills-package.sh、tests/skills_catalog.rs、tests/skills_cli.rs、tests/skills_install.rs、tests/skills_lua.py。

**Approach** 以 catalog.rs 的嵌入清单为准，逐份核对主入口、交叉链接、共享引用、模板、CLI 示例和权限提示。保留其余九项名称及原工作流安全规则。所有新资源同时进入清单和安装断言。

**Test scenarios** 安装测试验证文件归属，使用安装后的 Skill 补充行为验证。

1. 在隔离目录从 Cargo 及 Nix 产物离线安装，清单恰好十项，主入口和引用全部可读。
2. 模拟旧目录含自定义文件，未强制时报告冲突，备份后强制更新九个同名项，旧主目录不被自动删除，旧名查询失败。
3. 从已安装说明执行实例查询、插件测试与主题检查。无实例或拒绝授权时得到明确失败，未越权操作。

**Verification** 发布包、展示内容和磁盘安装内容相符，重复安装可预期。

### U5. 迁移服务、安装指南及开发约定

**Requirements** R1–R4, R6。**Dependencies** U3, U4。

**Files** install.sh、AGENTS.md、README.md、CHANGELOG.md、docs/{usage,development,features-explained,neovim-config-zh,instructions}.md、docs/skills/{setup,scenarios}.md、新增 docs/migration.md、tests/surface_cli.rs、新增 tests/install_migration.sh。

**Approach** 重写项目定位、架构和上游致谢。统一 Clone、Cargo Git、源码、Nix、lazy.nvim、客户端与 hook 示例。说明二进制与 Lua 插件的安装边界。旧环境先备份、停用旧 LaunchAgent 或 systemd 服务、移出旧主 Skill，再同步替换插件、命令、环境变量和客户端授权。冲突时保留原数据，明确端口和 PATH 排查方式。未发布的安装入口显式标记。

**Test scenarios** 临时 HOME 校验生成文件，真实服务生命周期在对应系统复核。

1. 新装、启动、停止、卸载仅影响新服务，配置示例能被全新客户端使用。
2. 旧服务占用端口时给出处理路径，不停止未知进程。按指南迁移后只启动一份服务。
3. 用备份恢复原插件、配置、Skills 与服务，旧版可独立工作。

**Verification** 当前文档中残留的旧标识均有迁移或归属依据，用户无需猜测配置变更。

### U6. 建立可追溯 CI

**Requirements** R5。**Dependencies** U2–U5。

**Files** .github/workflows/CI.yaml、.github/actions/setup-nix/action.yaml、新增 .github/workflows/desktop-acceptance.yaml 和 .github/workflows/nightly.yaml、tests/{desktop_capture,desktop_terminal,ui_scenarios,resource_subscriptions,ui_stress}.rs、tests/{accept_diagnostics,accept_reduction}.py、README.md。

**Approach**

1. 保留 main push、PR 并增加手动触发。沿用 lint、Nix、覆盖率、Linux/macOS PTY、虚拟 X11、插件和实时调试验收，纳入 Skills 包验证。先完成测试再上传 Codecov，独立报告上传状态，核实新仓库徽章后启用。
2. 从项目支持声明和所用 API 确定最低 Neovim 版本，记录版本依据。Linux/macOS 最低版与稳定版跑核心连接和 UI，固定 Nix 环境跑全量。每日运行 nightly 及隔离压力测试，报告实际可执行路径和版本，防止矩阵被 Nix 覆盖。
3. 按 KTD4 将 macOS 屏幕权限和 Wayland Portal 验收分离。公开仓库不直接注册个人桌面 Runner，避免 PR 改写工作流绕过触发限制。默认由维护者在受控本地运行并提交脱敏结果，手动工作流校验 SHA 和结果并展示。自动调度仅在独立受限仓库可用时启用。缺权限、未执行或零目标用例为 BLOCKED，实际断言失败为 FAIL，执行且通过才是 PASS。
4. 始终汇总 SHA、运行链接、版本、平台、用例数、耗时与跳过原因。保存 JUnit、覆盖率、诊断及复现 JSON、脱敏日志和可用的截图与轨迹。真实桌面仅上传隔离样本，设置保留期限。

**Test scenarios** 工作流静态检查覆盖触发和权限，真实 Actions 记录验证执行结果。

1. PR 无秘密、无桌面 Runner 时核心检查可完成，外部 PR 无法调度私人桌面。
2. 人为失败的验收仍生成证据，核心汇总失败，上游取消或跳过不能变绿。
3. 手动触发、主分支推送、定时任务各自可查，桌面权限拒绝与用例失败能区分。

**Verification** 新仓库首次成功后将稳定的核心汇总设为合并必需检查。连续五次真实主分支推送的结果单独跟踪，不以重复手动运行代替。

### U7. 准备受控发布流程

**Requirements** R5, R6。**Dependencies** U2, U4, U6。

**Files** 替换 .github/workflows/CD.yaml 为 .github/workflows/release.yaml，复用 CI.yaml、build.rs、scripts/check-skills-package.sh，新增 scripts/check-release.sh 和 tests/release_checks.sh，更新 docs/release.md。

**Approach** 校验仓库身份、受保护标签、版本与主分支来源，在标签实际 SHA 上复用核心 CI。仅对预期的 .packaged-commit 注入放行，拒绝其他脏文件。四个平台分别构建、原生冒烟、生成 SHA256 清单，附插件安装指引和许可。验证草稿资产后审批公开 GitHub Release，随后发布 Cargo 并验证索引。候选版标记预发布，正式版重新验证。构建作业不持有发布凭证。

**Test scenarios** 脚本覆盖输入与校验，真实渠道由 U8 验收。

1. 普通分支只允许无发布权限的预演。版本不符、缺平台、摘要不符、核心 CI 失败均阻止发布。
2. 一个渠道成功后另一个失败，重试先核对已有摘要和版本，仅补缺失渠道。相同版本内容不同立即停止。
3. 仅有桌面 BLOCKED 时公开未验证范围，已知桌面失败需修复后再发。

**Verification** 旧工作流不再可触发，候选版预演可追溯到同一个 SHA。

### U8. 完成远端切换和公开验收

**Requirements** R1–R6。**Dependencies** U1–U7 本地准备完成。远端操作先于迁移 PR 合并。

**Files** docs/release.md、CHANGELOG.md、README.md、scripts/check-release.sh。远端证据保存在 Actions 和 Release 页面。

**Approach**

1. 重核 U1，暂停旧发布和不受信任桌面任务，确认授权后解除 Fork，确认 fork=false，再改名。逐一核对 refs、默认分支、origin、仓库描述、权限、Actions、保护规则、环境、Secrets、Codecov 与 Runner。若更名失败，保留已独立的仓库并暂停后续发布。
2. 确认没有旧版自托管 Runner 和发布凭据，恢复托管 Actions 后再开迁移 PR，检查实际触发的工作流。合并后核验 push 与手动运行。合并前不开放标签发布。
3. 验证候选版各渠道，更新正式版本、锁文件、变更记录及安装说明，待正式提交通过后按 U7 发布。将公开安装结果和桌面限制写入发布记录。

**Test scenarios** 远端验收覆盖本地脚本无法证明的事实。

1. 新地址可匿名克隆，迁移前所有分支和标签历史均可追溯，仓库无父 Fork。
2. 从空环境按版本安装公开 Cargo 包、Nix、源码、lazy.nvim 及四个发行包，核对来源、版本、校验和、插件连接、Skills 安装与读操作。
3. 索引暂不可用时保留已发资产并记录未完成渠道。错误版本停止推广，必要时撤回推荐或 yank 并发修订版，不改写已发布标签。

**Verification** 用户可从 README 进入对应版本、测试证据和迁移指南。

---

## Verification Contract

- 在仓库固定的 Nix 环境运行格式、全目标全特性 Clippy 零警告、pre-commit、完整 Rust 集成、Python 验收和 Nix 构建检查。记录缺失依赖与被阻断场景。
- 扫描受版本控制的文件，包括隐藏工作流和生成模板。旧名仅允许出现在迁移说明、历史与归属记录、明确的负向测试中。
- 按 AGENTS.md 在隔离安装和升级验收后，从锁文件强制重建并安装新二进制。盘点所有已安装目录，备份个人修改后使用新 CLI 强制同步内置 Skills，核对每处清单。旧主 Skill 按手动迁移指南处理。
- 分别记录主分支、标签、发布包与真实桌面的 SHA 和证据链接。历史无记录不推断失败，未执行不报告通过。

---

## Definition of Done

- R1–R2 由 U1、U2、U3、U8 的历史核对、许可结论、新名称和隔离验证证明。
- R3–R4 由 U4、U5 的十项安装清单、新装、升级、失败与恢复记录证明。
- R5 由 U6 的连续五次主分支成功记录、兼容矩阵、可下载证据和独立桌面状态证明。积累期间只报告已验证次数，首发要求发布 SHA 的核心 CI 成功。
- R6 由 U7、U8 的正式 Release、四平台摘要、公开安装及实际连接结果证明。任何渠道待验时保留未完成标记。
