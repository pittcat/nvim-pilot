---
title: "lazy.nvim 与 vim-plug 插件安装及可用性验收 - Plan"
type: feat
date: 2026-12-18
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# lazy.nvim 与 vim-plug 插件安装及可用性验收 - Plan

## Goal Capsule

让插件作者在发布前知道用户能否按 README 安装插件、首次调用功能并安全卸载。让用户遇到问题时能区分安装失败、加载失败和功能异常。

以生成项目中的独立 Neovim 验收脚本为准，Forge 提供统一入口和报告。以仓库安全规则、现有模板契约及用户确认的两种管理器范围为约束。若不能隔离用户配置、确认源码来源或限制清理范围，停止相应检查并报告原因。

---

## Product Contract

### Summary

为五个模板提供 lazy.nvim 和 vim-plug 的本地与远程安装指南、独立验收脚本及发布前检查。每份结果明确指出验证了哪个版本、哪种安装方式、哪项功能。

### Problem Frame

开发测试通过 `tests/minimal_init.lua` 引入源码与 Lux 依赖。用户通过插件管理器安装时可能缺少入口文件、运行依赖或正确的加载顺序。此前只用两个管理器手动加载过本地 basic 示例，其他模板、远程下载和卸载仍缺少同等证据。已有 rockspec 检查只验证独立 Neovim 能否加载模块，TUI 还会跳过这一检查。

### Requirements

- R1. 生成的英文 README 先说明运行环境、最低版本、运行依赖和用户能做什么，再给出两种管理器的本地路径、远程仓库、配置、首次操作、预期结果、诊断和卸载说明。明确替换仓库所有者和版本的方式。
- R2. 作者能在临时环境用单个或两个管理器验收，区分当前工作目录、从 Git 安装的候选提交和真正的远程安装。生成项目不依赖 Python、uv、Forge 或 mini.test 即可执行验收。
- R3. 每个适用组合必须经过新进程启动、首次使用、配置生效、可观察的功能结果及卸载后重启。library 只要求通过模块 API 使用。
- R4. 人和自动化工具均能读出每一步的状态、失败原因和修复建议。任何必需步骤缺失都不能报成功。
- R5. 发布清单要求两种管理器对同一候选提交的 Git 安装验收通过。保留现有构建、发布预演和 LuaRocks 资格规则。

### Scope Boundaries

仅覆盖 Neovim 中的 lazy.nvim 与 vim-plug。保留原生 pack 测试。排除 Vim 编辑器、其他管理器、性能基准、真实外部 AI 服务、自动发布和对用户现有安装的操作。旧项目按需补齐缺失文件，已有 README 和自定义脚本由作者合并。

---

## Planning Contract

### Key Technical Decisions

- KTD1. 完整交付文档、独立验证和发布验收 (session-settled: user-directed — chosen over docs-only or matrix-only delivery: cover both user installation and author verification). 对应 R1–R5。将管理器逻辑放在生成模板共享的 Lua 脚本中，Python 只负责调用和解析，避免两套验收条件逐渐分叉。
- KTD2. 分开报告三种来源。默认 local 只引用工作目录，git 使用临时只读本地 Git 镜像和固定提交，由管理器实际安装；remote 必须显式指定可信 HTTPS 仓库和完整提交。后两者核对安装目录的 HEAD 和模块实际来源。离线 Git 可验证漏提交文件，无法证明远程地址可达。首次发布无需提前推送标签，远程可访问后补验并单列结果。
- KTD3. 先安装，再以同一隔离目录启动全新进程。按 [lazy.nvim 规格](https://lazy.folke.io/spec) 显式指定 main 和触发命令，首次调用前禁止主动 require 或运行健康检查，以免掩盖延迟加载错误。按 [vim-plug 文档](https://github.com/junegunn/vim-plug#commands) 在 plug#end 后配置，等待安装完成。两者都要验证功能结果，命令存在或进程退出码为零均不足以判定成功。
- KTD4. 发布前检查作为独立的 CI 和发布清单步骤。现有 `publish --dry-run` 保持离线且无副作用，`publish --execute` 不新增隐式安装。Forge 自身的 Python 包发布与生成插件的发布分开处理。

### 验收矩阵

每行分别通过两种管理器运行。插件类还需等待 `:checkhealth` 完成，确认本模块的成功项且无错误。保留警告文本。

| 模板 | 用户首次操作 | 成功证据 | 特有失败用例 |
|---|---|---|---|
| basic | 执行生成的状态命令 | 通知包含项目名和自定义 prefix | 代理命令存在但入口损坏 |
| tui | 打开面板、操作并关闭 | 计数变化，窗口与缓冲区清理 | 缺少固定版本 morph.nvim |
| agent | 打开流式会话 | 本地模拟响应到达终态，关闭后无活动任务 | 模拟传输中断 |
| rpc | 查看状态并发起本地请求 | 响应匹配请求，客户端和子进程退出 | 服务端超时 |
| library | require 后调用 clamp | 数值按边界截断，无需插件命令 | 模块被同名文件遮蔽 |

### 隔离和信任边界

使用显式提供的管理器路径和运行依赖，CI 固定来源与提交并记录版本。缺失时给出准备步骤，禁止静默安装。TUI 使用 morph.nvim v0.2.4，离线时提供对应本地副本。模拟服务使用验收端夹具，不能靠开发目录补全插件运行文件。

每个组合单独创建临时 HOME、XDG、管理器根目录、锁文件和缓存。从项目外启动，清除继承的 Lua 搜索路径、启动配置与 Git 重写，禁用自动更新和项目本地管理器配置。仅允许显式依赖和待验插件进入加载路径。离线任务在无外网环境验收。管理器通过显式参数调用，所有进程有 cwd、环境、超时和清理责任。

目录隔离无法限制插件代码的系统权限。仅运行可信提交，远程检查使用无凭据的隔离执行环境，禁止在不可信 PR 上运行带密钥的任务。拒绝路径穿越、符号链接逃逸及含凭据的 URL。删除前复核目录所有权和真实路径，禁止对用户目录执行批量清理。

---

## Implementation Units

### U1. 固定独立入口与验证结果格式

覆盖 R2、R4。无前置依赖。先让 basic 在两种管理器下走通最小的本地验证。

- 在 `src/nvim_forge/templates/_shared/files/scripts_verify.lua.j2` 新增独立入口，先接入 `src/nvim_forge/templates/basic/manifest.json`。参考共享的 `scripts_test.lua.j2`，使用独立子进程运行用户配置，避免继承测试初始化。
- 约定生成项目从根目录调用 `nvim -l scripts/verify.lua --manager all --source local`。管理器取 lazy、vim-plug 或 all。通过 `--lazy-path` 与 `--plug-path` 指定管理器目录和 plug.vim 文件，`--morph-path` 提供离线依赖。git 只验证已提交 HEAD，remote 要求 `--repo` 与 `--commit`。明确标出未提交修改不参与 Git 验收。
- 结果包含 schema 版本、模板、命名空间、管理器及版本、Neovim 版本、来源、实际提交、阶段、状态、耗时、诊断和清理结果。状态为 passed、failed、blocked、skipped。独立脚本和 CLI 的 JSON 模式只向标准输出写一个对象，日志走标准错误。
- 在 `tests/unit/test_manifest_render.py` 和新增 `tests/integration/test_verify_native.py` 验证自定义命名、含空格路径、缺少管理器、无 Forge 环境和错误配置。两种管理器均能返回可解析的 basic 功能结果后进入 U2。

### U2. 验证 Git 安装、冷启动和卸载

覆盖 R2–R4。依赖 U1。在共享脚本旁新增 `scripts_verify_managers.lua.j2` 并登记生成路径。参考 `tests/integration/test_isolated_consumer.py` 的异常清理和 `tests/integration/test_build_release_real.py` 的独立消费流程。

- 对 git 和 remote 分别生成管理器原生安装声明。git 使用指向临时镜像的 `file://` URL，禁止把镜像作为本地开发目录挂载。等待安装结束，确认托管目录独立于镜像和源码，校验实际提交、模块路径和适用的插件入口。安装失败时跳过依赖步骤，仍执行清理。不得失败后改用本地目录。
- 移除声明和 setup 后，对托管副本只在专用临时根内执行管理器清理，确认副本消失。local 仅解除引用，确认原目录完好。再次启动验证命令消失、模块不可加载，保留哨兵依赖。最终回收临时目录及进程，清理失败单独报错。
- 新增 `tests/integration/test_verify_managers.py`。覆盖两个管理器的本地 Git 安装、错误提交、缺文件、启动报错、断网、超时、清理失败、路径逃逸、同名全局插件和连续两次运行。联网用例只接受预先准备的可信仓库，验证远程实际 HEAD，缺少输入明确标记未验证。

### U3. 为五个模板生成用户指南和功能断言

覆盖 R1、R3。依赖 U2。修改 `src/nvim_forge/templates/{basic,tui,agent,rpc,library}/` 各自的 `manifest.json`、`files/readme.md.j2`、`files/doc.txt.j2`，新增各自的 `files/scripts_verify_feature.lua.j2`。复用现有模板的公开 API 和模拟协议，按验收矩阵定义断言。说明作者修改核心功能时应同步更新断言。

- lazy.nvim 示例包含依赖声明和正确的模块名。vim-plug 示例包含安装、重启和配置顺序。TUI 两侧都固定依赖版本。library 给出模块调用示例。提供实际生成的命令、期望输出、常见错误及安全卸载方法，避免建议用户无条件强制清理。
- 扩展 `tests/unit/test_template_catalog.py`、`tests/integration/test_templates_real.py` 和 `tests/integration/test_verify_managers.py`。逐项验证矩阵及反例，从生成 README 提取安装片段替换测试仓库和路径，在独立 Neovim 中重放，防止文档与脚本各自通过但互不一致。
- 验证模板资源随 wheel 交付，初始化已有项目时不会覆盖用户文件。若旧项目缺少脚本，报告缺失路径和补齐方法。

### U4. 提供 Forge 命令和诊断

覆盖 R2、R4。依赖 U1、U2。新增 `src/nvim_forge/workflows/verify.py`，通过 `src/nvim_forge/adapters/neovim.py` 和 `src/nvim_forge/adapters/runner.py` 调用独立脚本。业务层返回 Result，`src/nvim_forge/cli.py` 负责参数、文本、JSON 和退出码。

- `nvim-forge verify --manager all --source git --json` 与原生入口共享参数含义。默认 all 和 local。使用现有项目定位规则。汇总时保留每个管理器的结果，首个失败不阻止另一个独立检查。
- 沿用 `src/nvim_forge/errors.py`，成功为 0，内部错误或报告损坏为 1，用法错误为 2，环境不足为 3，功能或卸载失败为 4。混合结果优先报告内部错误，其次为已发生的验证失败，再次为环境不足。必需阶段跳过且缺少原因视为报告损坏。
- 在新增 `tests/unit/test_verify_workflow.py` 和现有 `tests/unit/test_cli.py` 覆盖单选、全选、无效参数、损坏或缺失 JSON、子进程异常、部分失败、日志脱敏。对照原生脚本与 CLI 的阶段结果，允许计时和外层 Result 包装不同。

### U5. 建立发布前证据和回归检查

覆盖 R1–R5。依赖 U3、U4。更新 `README.md`、`docs/templates.md`、`docs/testing.md`、`docs/release.md`、`.github/workflows/ci.yml`。将两种管理器的结果分别归档，标明来源、候选提交和未覆盖项。为生成项目提供无需 Forge 的发布清单。

- Forge CI 在模板最低支持版本和当前支持的稳定版本运行本地与 Git 矩阵。固定管理器版本和依赖校验值，记录选择依据。若最低版本不兼容，明确报告具体组合，不得静默抬高模板门槛。联网验收使用独立、显式启用的任务。
- 生成项目的发布任务在候选提交上重新执行 all 和 git，逐条核对两个管理器的实际提交与发布任务给定的提交，要求两份结果齐全且所有必需阶段通过。将该判定写入发布清单的 CI 示例，避免依赖历史报告或仅凭文件存在就放行。
- 在 `tests/integration/test_verify_managers.py` 验证报告与候选提交一致，过期报告、缺少一方、仅 local 通过或清理失败均不可作为发布通过证据。在 `tests/unit/test_publish_workflow.py` 保留预演无网络、无写入以及 Git-only 限制的回归覆盖。
- 若引入 CI 不稳定，单独停用联网任务并保留离线检查。撤回 CLI 接入不影响原生脚本，旧版项目原有测试、构建和发布路径保持可用。

---

## Verification Contract

1. 在无用户配置、无 Forge、无开发依赖的环境，重放生成指南。五个模板乘两种管理器，每个 Neovim 版本分别记录 10 个 local 和 10 个 git 结果。每项都要有对应功能证据和卸载后的反向检查。
2. 使用已知可访问的固定远程提交验证两种管理器的真实下载，再人为指定不存在的提交检查失败归因。远程未执行时明确写明未验证，禁止沿用 git 结果。
3. 对照运行前后的源码、用户配置和哨兵文件，确认内容未变，检查无残留子进程。测试中途终止后仍报告清理状态。
4. 提交前依次运行 `uv run ruff check .`、`uv run ruff format --check .`、`uv run ty check src tests`、`uv run pytest`。中文验收报告只引用真实命令输出，分别列出通过、失败、阻塞和跳过。

---

## Definition of Done

- 用户照生成的 README 可用任一管理器安装、确认核心功能、定位常见故障并安全卸载。
- 作者可独立运行原生脚本，Forge 返回相同结论。矩阵正例和对应反例均有可追溯的实际记录。
- 发布清单可区分当前源码、候选提交、远程可用性和 rockspec 安装结果。只有同一候选提交在两个管理器下均通过必需阶段，才可声明双管理器 Git 安装验收通过。
