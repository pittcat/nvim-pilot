# 可复现插件工作流计划验收报告（2026-12-20）

对应计划：`docs/development/2026-12-20-1405-refactor-reproducible-plugin-workflows-plan.md`
（U1–U9）。

## 1. 环境与源码基线

| 项目 | 实际值 |
|---|---|
| 系统 / 架构 | macOS arm64，Darwin 24.6.0 |
| 源码基线提交 | `e01cb3ddea38c2a8916dd79d523b56c8160e6a16`（`e01cb3d`），另有本轮未提交工作区改动 |
| 项目环境 | Python 3.13.2（`uv run python --version`），uv 0.6.9 |
| Neovim | `NVIM v0.13.0`（bob 启动器；已在隔离 HOME/XDG 下验证，修复方式为安全环境保留 `USER`） |
| Git | `git version 2.50.1 (Apple Git-155)` |
| StyLua | 2.4.0 |
| nvim-mcp | 0.7.2（sha:2a76e07c...） |
| Lux (`lx`) | **缺失**（`lx: command not found`） |

`lx` 缺失只阻塞真实 Lux 同步/打包/管理器矩阵；其余单元、假工具流程、隔离和
文档验证继续执行。未执行项均标为受阻，不记为通过。

## 2. 本地质量门禁（实际命令与退出码）

所有命令在仓库根目录执行；退出码来自真实进程结果。

| 命令 | 退出码 | 结果 |
|---|---|---|
| `uv run ruff check .` | 0 | All checks passed |
| `uv run ruff format --check .` | 0 | 干净 |
| `uv run ty check src tests` | 0 | All checks passed |
| `uv run pytest -q` | 0 | **376 passed, 46 skipped**（103.48s） |
| `uv run python .github/scripts/check_ci_matrix.py` | 0 | 必需 Linux/macOS/Windows 覆盖存在 |

跳过项分组（均来自测试自身的 `pytest.skip`）：

- 40 个真实工具用例因缺少 `lx` 跳过（`test_build_release_real`、`test_dev_test_workflow`、
  `test_isolated_consumer`、`test_offline_workflows`、`test_real_tools`、
  `test_release_packaging`、`test_scaffold_basic`、`test_skill_real`、
  `test_templates_real`、`test_tui_mcp_debug`）。
- 2 个 unit 校验因固定 Linux x86_64 Lux 资产夹具在 macOS 跳过。
- 其余 4 个为真实工具用例内部的平台/前置条件跳过（总 46 个，未当作通过）。

本地直接运行 `pytest` 未生成 JUnit XML；CI 配置中的 Linux、macOS、Windows
任务均通过 `.github/scripts/check_junit.py` 强制执行“无失败、无跳过”门禁，
矩阵一致性由 `.github/scripts/check_ci_matrix.py` 检查。

## 3. 额外功能验证（真实执行，非仅静态推断）

| 验证内容 | 命令/方式 | 结果 |
|---|---|---|
| 生成项目（无 MCP）+ 原生隔离 smoke | 临时目录 `nvim-forge new demo.nvim --no-mcp --json`，随后 `nvim --headless --clean -u tests/minimal_init.lua -l tests/smoke.lua` | 退出 0，输出 `smoke: ok` |
| 用户插件/模块隔离 | 隔离 HOME 下放置 `config/nvim/plugin/evil.lua` 与同名 `lua/demo.lua`，运行原生 smoke 与检查脚本 | `user_plugin_loaded == nil`、`EvilCmd` 不存在、`require("demo")` 来自项目 |
| Forge smoke 与缺 mini 区分 | `nvim-forge test --suite smoke --json`；`nvim-forge test --suite unit --json` | smoke 退出 0，schema `nvim-forge.smoke/v1`，`marker_seen=true`；无 `lux.lock` 的完整测试退出 3 `test_environment_error` |
| `sync` 行为 | 假 `lx` 写入 `lux.lock`/`.lux`；同步两次；非法清单；缺工具；`.lux` 符号链接 | 首次 `lock_changed=true`、第二次 `false` 且锁字节相同；非法清单不调用 `lx`；缺工具退出 3 `lx_missing`；符号链接被 `PathSafetyError` 拒绝 |
| `build --sync` 顺序 | 无锁项目 `run_build(run_sync=True)` 与普通 `run_build()` | `--sync` 先通过 validate/sync 再到 `source_tag_missing`；普通构建直接 `build_validation` 失败且未调用 `lx` |
| 严格源码与引用竞态 | 真实 Git 仓库（带注释 Tag）调用 `resolve_release_source`、`revalidate_release_source`、归档确定性 | 注释 Tag 解析到目标提交；归档重复构建字节一致；脏树 `release_worktree_dirty`；Tag 移动 `release_source_changed`；符号链接 `release_source_symlink` |
| 发布预演就绪 | 构造严格发布清单 + 真实 Git Tag/HEAD/锁 | `ready=true`、`blocking_reasons=[]`；移动 Tag 后 `ready=false` 且指出 `release tag v0.1.0`；改锁后指出 `lux.lock sha256 mismatch`；替换归档退出非 0 `artifacts_invalid` |
| 医生隔离探测 | 假 nvim 在真实 HOME 下通过、隔离 HOME 下失败 | `run_doctor` 退出 3，记录 `discoverable=true`、`version_compatible=true`、`isolated_ok=false`、诊断 `nvim_isolated_failed`，提示设置 `NVIM_FORGE_NVIM` |
| MCP 资源完整性 | 合成技能树增加额外参考文件/删除被引用资源 | 增加文件通过；缺失 `references/guide.md` 失败并列出 `missing_resources` |

上述新增自动化覆盖位于 `tests/unit/test_reproducible_workflows.py`，并随
`uv run pytest -q` 一起通过。

## 4. 失败、受阻与未覆盖

| 项目 | 分类 | 说明 |
|---|---|---|
| 真实 Lux 0.55.10 `sync`/`generate-rockspec`/`build --release` | 受阻 | 本机没有 `lx`；相关真实工具测试在 pytest 中跳过，未宣称通过 |
| 真实 `lazy.nvim`/`vim-plug` 双管理器 Git 验收 | 受阻 | 依赖 `lx` 的提交夹具及测试文件在本机跳过 |
| GitHub Actions Linux/macOS/Windows 实际运行 | 未执行 | 仅配置并本地验证 YAML 关键矩阵检查；CI 未触发 |
| 远程 HTTPS 仓库验收 | 未执行 | 需显式可信远程与 `workflow_dispatch`，本地不替代 |
| Windows 目录释放 | 未在本机执行 | Windows 分支代码存在，需由 `platform-smoke` 的 `windows-latest` 任务给出真实记录 |
| MCP 客户端真实授权/工具调用 | 未执行 | 静态检查只证明配置/资源文件；客户端信任与调用需单独验证 |

## 5. 兼容性与文档

- 保留现有 CLI 命令、JSON 外层 `nvim-forge/v1` 与退出码；新增 `sync`、
  `test --suite smoke`、`build --release`，`publish` 追加 `ready` /
  `blocking_reasons` 与本地复核明细。
- 五个模板共享 README/测试规则片段（`shared/files/readme_common.md.j2`、
  `shared/files/rule_testing_common.md.j2`）、共享依赖发现
  `scripts/lib/dependencies.lua`；旧项目 `init` 只补缺，保留并报告用户修改
  的工程文件迁移差异。
- 更新文档：`README.md`、`docs/testing.md`、`docs/release.md`、
  `docs/compatibility/platforms.md`、`docs/compatibility/nvim-mcp.md`、
  `skills/nvim-forge/references/{cli,testing,release,mcp-integration}.md`。
- 移除固定 MCP 文件数断言/说明，改为按 `EXPECTED_SKILLS` 和
  SKILL.md 引用资源校验；允许同版本新增参考文件。
- 无障碍通过项可复核位置：`reports/REPRODUCIBLE_WORKFLOWS_REPORT.md`（本文件）、
  `docs/compatibility/platforms.md`、CI `.github/workflows/ci.yml`。
