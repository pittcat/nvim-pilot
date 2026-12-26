# Phase 06 报告 — 全局 nvim-forge Skill 与项目级 nvim-mcp 联调

- 状态：**PASS**
- 日期：2026-12-17
- 平台：Linux x86_64（本地已验证）；macOS / Windows 未本地验证
- 基线：Phase 05 PASS，commit `7211475`

## 1. 实施内容

### 全局 Forge Skill（可选，与项目级 nvim-mcp Skills 区分）

- 新增仓库顶层 `skills/nvim-forge/`：
  - `SKILL.md`：frontmatter `name: nvim-forge`、触发场景（选择模板、创建插件、初始化已有项目、诊断环境、使用 Forge CLI），声明不负责工作实例调试、进入生成项目后先读项目入口与规则并委派上游插件 Skills。
  - `references/{cli,templates,project-layout,dependencies,development,testing,mcp-integration,release}.md` 共 8 个按需引用。
  - 打包：`pyproject.toml` 增加 hatchling `force-include`，`skills/` 映射到 `nvim_forge/skills`；加载器优先 wheel 内资源，源码运行时回退仓库 `skills/nvim-forge`。
- `src/nvim_forge/skill_bundle.py`：
  - `load_bundle`：校验 frontmatter、8 个引用、无符号链接、无 `..` 逃逸，计算整包 hash。
  - `create_skill_zip`：确定性 zip 打包完整 Skill 树（固定时间戳、含 `.nvim-forge-manifest.json`、拒绝覆盖已有文件）。
  - `plan_install` / `install_skill`：安装目标必须显式 `--target-dir`；支持 `--dry-run`（零副作用）；写入管理清单（版本、文件列表与 sha256）；冲突检测不覆盖用户改动；更新保留用户额外文件；fresh/update 写失败事务回滚。
  - `uninstall_skill`：验证管理清单，仅删除 hash 与清单匹配的自有文件；保留被修改、未跟踪、symlink 指向外部的内容；清理空目录。
- `src/nvim_forge/workflows/skill.py` + `cli.py`：`nvim-forge skill list|show|install|uninstall`；安装器不自动注册账户、不启动 Agent、不修改全局 MCP 配置；`new/init` 永不触发全局安装。

### 项目调试指引（生成项目 `.agents/rules/rule_debugging.md`）

- 五个模板的 `rule_debugging.md.j2` 按真实 nvim-mcp 0.7.2 参数重写调试流程：
  - 区分配置存在、客户端授权、服务连接、工具实际调用成功；未授权时保留原生路径。
  - `debug_sandbox` custom 模式 plan：`plugin_dirs` 含当前插件和所需本地依赖，默认 `copy`；核对入口、风险与 `trust_digest`；配置/代码来源变化须重新规划。
  - 实验绑定 `experiment_id`，禁止把实验代码发给工作实例；`debug_run_tests` 建立基线，缺 runner、空集合、结果不完整均不判通过。
  - 用 `debug_sandbox run` 有界重放命令/按键复现故障并保存预期与实际；修改源码后重建 copy 沙箱而非依赖旧副本 reload；成功/失败/超时均 destroy 并确认清理。
  - 工作实例只读诊断参照上游 `nvim-debug`/`nvim-performance`；无法连接时回退 Phase 04 原生流程并记录缺失证据。
- `tui` 模板 `rule_neovim_api.md.j2` 记录 morph.nvim 懒创建模块级隐藏 textlock probe buffer 的上游行为及清理断言方式。

### 文档

- `docs/compatibility/nvim-mcp.md`：追加 Phase 06 验证细节（协议、sandbox/trust、runner 固定 mini.test commit、broken/fixed 结果、客户端发现实测与 `client-unverified` 声明）。
- `docs/testing.md`：追加全局 Skill 安装器与 MCP e2e 测试、本地 git mirror 说明。
- 根 `README.md`：追加 “Global nvim-forge skill (optional)” 用法。

## 2. 真实环境验证证据

### 自动化测试

- 新增：
  - `tests/unit/test_skill_installer.py`（12）：bundle/frontmatter/引用/hash、list/show、zip 完整性与确定性、dry-run 零副作用、install/幂等、升级保留额外文件、冲突不覆盖、symlink/目标安全检查、fresh/update 写失败回滚、uninstall 仅删未修改自有文件/保留修改与未跟踪文件/未管理清单拒绝/symlink 不跟随。
  - `tests/integration/test_skill_real.py`（2）：真实 CLI `skill list/show/install --dry-run/install/unchanged/conflict/uninstall`，用户全局目录不变；Skill 引导案例 `templates → new basic → doctor → lx sync → test unit → init --dry-run 保留手工文件 → init 补齐 MCP/Skills`，生成项目与全局 HOME 均无 Forge Skill。
  - `tests/e2e/test_tui_mcp_debug.py`（1，真实工具 + 网络，本地 git mirror 加速）：tui 项目 `lx sync → git commit → clone → lx sync`；启动独立 working nvim 记录 pid/marker/buffer/commands；注入 `-` 自增 bug；用项目 `.mcp.json` 的 `nvim-mcp --connect auto` 经 stdio JSON-RPC 驱动真实 MCP：
    - missing confirm / wrong digest → `confirmation_required`；
    - create copy sandbox；broken 基线 `debug_run_tests`（suite project_dir checkout）失败（total 7 fail 1）；
    - `run` 按键 `+` → 1，`-` 复现失败（expected 0 actual 2）；
    - timeout 分支返回 timeout / verdict invalid；
    - 无 mini.test 布局得 `runner_missing`；
    - 修复源码后重新 plan/create 新实验，测试 7 passed，按键 `+`/`-` 状态正确、`q` 清理完成，`assert is_open false`、wins/global keymaps/panel bufnr 恢复，verdict pass；
    - 每次 destroy 返回 `process_reaped: true`、`directory_removed: true`，`list experiments` 为空；工作实例观测值全程不变；全局 HOME 无 Forge Skill。
- 全量回归：`env -u HTTP_PROXY ... PATH=... NVIM_FORGE_STYLUA=... uv run pytest -q` → **229 passed in 33.40s**。
- 质量门禁：`uv run ruff check .`、`uv run ruff format --check .`、`uv run ty check src tests` 全部通过。
- 修复：`tests/unit/test_runner.py::test_timeout_kills_process_tree` 在进程退出竞态下读取 `/proc/<pid>/stat` 偶发 `ProcessLookupError`，改为将缺失/不可读的 `/proc` 条目视为进程已终止；`tests/conftest.py` monkeypatch 通过 `cast(Any, ...)` 消除 ty 赋值诊断。

### 客户端发现实测

- Claude Code 2.1.351：在生成项目内执行隔离环境 `claude mcp list`，输出 `nvim: nvim-mcp --connect auto - ⏸ Pending approval (run \`claude\` to approve)`，证实项目 `.mcp.json` 被发现，但未人工授权。
- Codex CLI 0.177.4：隔离 `CODEX_HOME` 执行 `codex mcp list` 输出 `No MCP servers configured yet`（项目未 trust；官方文档说明 project-scoped `.codex/config.toml` 仅受信项目加载）。
- 两个客户端的实际 MCP 工具调用与 Forge Skill 自动加载**未验证**，在兼容矩阵中标记为 `client-unverified`；协议与工具联调由本地真实 nvim-mcp stdio 驱动覆盖，全程无模型 API。

## 3. 已知限制与未验证项

- macOS / Windows 未在本地执行 Phase 06 场景（待 Phase 07 CI/08 记录）。
- Claude Code/Codex 的实际授权后工具调用、Skills 自动加载仅完成配置发现，未完成客户端内联调。
- morph.nvim 懒创建的隐藏 textlock probe buffer 属上游行为，无法由插件删除；清理断言限定为插件自有资源（窗口、全局映射、面板 buffer）。
- 真实 `publish`/上传仍为占位，Phase 07 实现。
