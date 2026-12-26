# 09 插件管理器安装与可用性验收报告

日期：2026-12-18

计划：`docs/development/2026-12-18-2122-feat-plugin-manager-verification-plan.md`

## 摘要

已按 U1–U5 实现并提交：

- U1 `4552cf9`：生成项目的独立入口 `scripts/verify.lua`、共享管理器库
  `scripts/verify/managers.lua`、basic 模板功能断言与独立验收测试。
- U2 `40f90c7`：lazy.nvim / vim-plug 的 Git 安装、远程 HTTPS HEAD 校验、
  卸载与清理、超时、断网、路径逃逸、同名全局插件隔离与连续运行测试。
- U3 `d507d15`：五个模板的 lazy.nvim / vim-plug 本地与远程安装指南、
  首次操作、诊断、安全卸载、无需 Forge 的发布清单与功能断言；同时补充
  README 安装片段提取重放测试和旧项目缺失脚本补齐测试。
- U4 `20eb83e`：新增 `nvim-forge verify` 工作流与 CLI、报告结构与必需阶段
  校验、退出码优先级、部分失败保留、超时清理状态、日志脱敏以及原生脚本与
  Forge 阶段结果对照测试。
- U5 `9fac10c`：更新 README、安装/测试/模板/发布/工具兼容文档，固定 CI
  管理器版本与校验值，新增 `verify-remote` 手动任务及发布证据门禁测试。

## 真实命令执行证据

### 质量门禁

```text
$ uv run ruff check .
All checks passed!
$ uv run ruff format --check .
136 files already formatted
$ uv run ty check src tests
All checks passed!
```

### 验收/回归测试

```text
$ uv run pytest -q tests/integration/test_verify_native.py \
    tests/integration/test_verify_managers.py \
    tests/unit/test_verify_workflow.py tests/unit/test_cli.py \
    tests/unit/test_publish_workflow.py tests/unit/test_template_catalog.py
134 passed in 67.87s (0:01:07)
```

覆盖：五个模板 × 两种管理器的 local/git 正例与反例、README 本地/远程安装
片段重放（20 组）、Git/HTTPS 远程实际 HEAD 与不存在提交失败归因、发布证据
门禁（候选提交不匹配、缺少一方、仅 local 通过、清理失败、报告损坏）、
`nvim-forge verify` 参数/报告/脱敏/超时/部分失败、发布 dry-run 无命令无写入
以及模板目录/文档检查。

### 独立验收矩阵（无 Forge、无开发依赖 PATH）

使用临时 HOME/XDG/TMPDIR 与仅含 nvim、git 及基础系统工具的 PATH 运行
`nvim -l scripts/verify.lua --manager all --source <local|git> --json`，
逐条核对功能证据、卸载反向检查和项目树未变化。真实输出摘要：

```json
{
  "total": 56,
  "passed": 56,
  "failed": 0,
  "blocked": 0,
  "local": 28,
  "git": 28,
  "cleanup_ok": 56,
  "tree_unchanged": 56
}
```

分版本结果：

| Neovim | local | git | 结果 |
|---|---|---|---|
| 0.13.0 | 10 | 10 | 全部 passed（五模板×两管理器） |
| 0.12.4 | 10 | 10 | 全部 passed（含 tui） |
| 0.10.2 | 8 | 8 | 全部 passed（basic/library/agent/rpc；tui 最低要求 0.12.0 未运行） |

每次运行均含 `prepare`、`install`、`startup`、`first_use`/`feature`、
`config`、`health`、`uninstall`、`post_uninstall`、`cleanup`（library 按
设计省略命令相关阶段），manager `cleanup.status=passed`、临时根目录残留
数为 0、项目树哈希与运行前一致。

### 发布工具固定与资源交付

```text
$ RUNNER_TEMP=... bash .github/scripts/fetch-verify-tools.sh
verification tools:
  lazy.nvim  ... (306a05526ada86a7b30af95c5cc81ffba93fef97)
  vim-plug   .../plug.vim (4c4e56b5f7384369927a075804b6a17de7644edd,
    sha256 f2e856512c982063d0f4353744a29208e98fc622a474209e3a022969c974654a)
  morph.nvim ... (3d3d5ca1dfa52f3bad8cb90c18eb1c2c6baca6ba)
```

该脚本实际退出码为 0，并校验 `plug.vim` SHA-256；固定值与选择依据见
`docs/compatibility/tools.md` 与 `.github/workflows/ci.yml`。

Wheel 构建检查：

```text
wheel nvim_forge-0.1.0-py3-none-any.whl verify resources 7 / 7
```

## 失败与未覆盖项（如实记录）

- 本地完整 `uv run pytest -q` 结果：**352 passed, 4 failed, 41 skipped**。
  4 个失败位于本次未修改的既有测试：
  `tests/integration/test_headless_validation.py` 两项（本机 bob 管理的 nvim
  在隔离 HOME 下无法启动）、`tests/unit/test_bootstrap.py` 两项（bootstrap
  固定校验和仅面向 Linux x86_64 资产，本机为 macOS）。本次新增/修改的
  验收测试全部通过。
- 41 个 skipped 主要因本机未安装 `lx`（Lux 相关 real-tools 用例）及
  `tests/unit/test_bootstrap.py` 的 Linux 资产用例；`tests/integration/
  test_release_packaging.py` 未在本地执行（需 `lx`/网络）。
- **真实外部 GitHub 远程仓库下载未执行**：已通过本地可信 HTTPS 镜像验证
  两种管理器的真实 HTTPS 克隆、实际提交 HEAD 校验以及不存在提交失败归因；
  外部公网仓库的远程验收保持“未验证”，不得用本地/ Git 结果替代。
- GitHub Actions 矩阵（最低 Neovim 0.10.x、tui 0.12.x、稳定 0.13.0）尚未在
  本机运行；`.github/workflows/ci.yml` 已配置固定管理器与依赖校验值及独立
  `verify-remote` 手动任务，待 CI 执行确认。
- 远程/网络相关限制、插件代码拥有系统权限而非沙箱等边界已在生成项目
  README 与 `docs/testing.md` 明确记录。

## 结论

本地可执行范围内，五个模板在 lazy.nvim 与 vim-plug 下的 local/git 安装、
首次使用、配置生效、功能结果、健康检查、卸载清理与发布证据门禁均已通过
真实命令验证；未执行的远程外部仓库与远程 CI 项已明确列示为待验证。
