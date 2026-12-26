# Phase 08 报告 — 全链路验收、缺陷收敛与交付

- 状态：**PASS**（Linux 全链路 13 场景与全量回归通过；macOS/Windows 及 GitHub Actions 矩阵按 07 状态标记 BLOCKED / 未验证）
- 日期：2026-12-17
- 平台：Linux x86_64（实际执行）；macOS / Windows 未本地执行
- 基线：Phase 07 PASS，commit `a39403b`；验收修复 commit `1af6d3d`

## 1. 全链路验收执行

验收驱动从本地已构建 wheel（`dist/nvim_forge-0.1.0-py3-none-any.whl`）用 `uv tool install` 安装到仓库外临时工具目录，在仓库外 cwd、隔离 HOME/XDG 下逐项执行；真实工具：Neovim 0.13.0-dev（LuaJIT 2.1.1774896198）、Lux 0.55.10、nvim-mcp 0.7.2、StyLua 2.7.0、Git 2.43.0、uv 0.11.7。证据写入 `reports/acceptance/`（`results.json` + 各场景 JSON + JUnit/log）。

| 场景 | 结果 | 实际验证要点 | 证据 |
|---|---|---|---|
| 1 CLEAN-INSTALL | PASS | 仓库外 `--version`/`--help`/`doctor --json`（exit 0）；空 PATH 缺工具 `doctor --json` exit 3，`nvim`/`lx` 均 `missing` 并给出建议 | `acceptance/1-clean-install-doctor.json`, `1-clean-install-doctor-missing.txt` |
| 2 CREATE-BASIC | PASS | `工作 空间` Unicode+空格目录；dry-run 零写入；重复 new 拒绝 `target_exists` 且不改项目；Git 自动初始化；默认 MCP 配置+33 Skills×2；两次 `lx sync` lockfile hash 稳定；Neovim `require` 成功；`dev --headless`；`test --suite all` 11 passed（含 UI） | `acceptance/2-create-basic.json`, `logs/3-DEV-TEST.log` |
| 3 DEV-TEST | PASS | `test_dev_test_workflow.py` 6 passed（headless dev、unit/integration/UI、真实按键/屏幕、超时清理、失败传播）；注入必败用例退出 4 且 counts.failed=1，删除后恢复通过 | `acceptance/3-dev-test.json`, `junit/3-DEV-TEST.xml` |
| 4 DEPENDENCY | PASS | 真实 LuaRocks 纯 Lua 包 `inspect@3.1.3`：`lx add/sync` 成功、lockfile 变化、二次 sync 稳定、Lux tree require 成功；`lx generate-rockspec` 写入 `inspect==3.1.3`；独立主机仅用 `lx install-rockspec --tree` 安装后 require `demo` 与 `inspect` 成功，删除 tree 后 require 失败；PATH 无 nvim-forge | `acceptance/4-dependency.json` |
| 5 TEMPLATES | PASS | `test_templates_real.py` 5 passed（library/tui/agent/rpc 业务测试、错误/取消/超时/退出、消费者）；另由 wheel 生成四模板并静态确认 rpc/agent 无 TCP/listen 端口 | `junit/5-TEMPLATES.xml`, `logs/5-TEMPLATES.log` |
| 6 EXISTING-PROJECT | PASS | `test_scaffold_basic.py` 12 passed；手工 fixture 含未提交修改/额外文件/第三方 Skill/自定义 MCP 服务；dry-run 零写入；init 保留业务与配置并合并，重复 init 幂等；冲突项目不改任何文件 | `acceptance/6-existing-project.json`, `junit/6-EXISTING-PROJECT.xml` |
| 7 SKILL | PASS | `test_skill_real.py` 2 passed；显式临时目录 dry-run 零写入、安装 9 文件+manifest hash 全匹配、按 Skill 引导执行 templates/new/doctor/sync/test/init 预览、卸载仅移除自有文件且保留用户 notes.txt；Agent 客户端范围按 06（Claude Code 2.1.351/Codex 0.177.4 配置发现已验证，客户端工具调用 client-unverified） | `acceptance/7-skill.json`, `junit/7-SKILL.xml` |
| 8 BUILD-RELEASE | PASS | dist wheel/sdist/skill zip/本地插件示例 hash 与 manifest 匹配；wheel/sdist/skill zip 解包检查；真实项目 `build --verify-install`；`publish --dry-run` 计划 2 artifacts 且目录快照无变化；`publish --execute --confirm` exit 5 且无副作用 | `acceptance/8-build-release.json` |
| 9 PLATFORM | PASS（Linux）/ BLOCKED（macOS、Windows） | Linux 工具版本与路径/HOME/XDG/symlink/进程清理/离线/C 模块边界测试 82 passed；CI YAML 已配置但未执行，macOS/Windows 不声明通过 | `acceptance/9-platform.json`, `junit/9-PLATFORM.xml`, `docs/compatibility/platforms.md` |
| 10 SECURITY/REGRESSION | PASS | 无权限目录新 now 返回 exit 2 `target_not_writable` 且无写入；缺 nvim 返回 exit 3 `nvim_missing` 无写入；路径穿越与 shell 元字符拒绝；`SECRET_API_TOKEN` 不泄漏；全量回归 249 passed；依赖树无 mise/nvelope | `acceptance/10-security.json` |
| 11 PROJECT-AGENT | PASS | wheel 默认 MCP 生成全部五模板：AGENTS/CLAUDE 相同、5+ 规则、双客户端配置、每目录 33 Skills 文件、无项目级 Forge Skill；缺 nvim-mcp 默认 new 退出 3，`--no-mcp` 可用，后续 init 补齐且不覆盖业务；重复 init 通过 | `acceptance/11-project-agent.json` |
| 12 MCP-DEBUG | PASS | `tests/e2e/test_tui_mcp_debug.py` 通过：重新检出 tui 项目，真实 nvim-mcp 沙箱复现按键回归、失败/超时/缺 runner 分支、修复后重建实验验证并通过、清理与工作实例不变；无全局 Forge Skill | `junit/12-MCP-DEBUG.xml`, `logs/12-MCP-DEBUG.log` |
| 13 WITHOUT-FORGE | PASS | 干净 PATH/HOME（无 nvim-forge、无 nvim-mcp、无全局 Skills、无 Forge 仓库/Python 环境）按 README 原生命令：`lx sync`、新增 `describe()` 功能并注入 bug→原生命令非零失败→修复后 `scripts/test.lua` 通过、smoke、`stylua --check .`、Lua 语法检查、`git tag` + `lx generate-rockspec`、本地 tarball+`lx install-rockspec` 独立 Neovim require 及卸载回滚 | `acceptance/13-without-forge.json` |
| FINAL-REGRESSION | PASS | `tests/unit tests/integration tests/e2e` → **249 passed in 57.81s**（0 failed / 0 skipped） | `junit/FINAL-REGRESSION.xml`, `logs/FINAL-REGRESSION.log` |

最终门禁复跑：`uv lock --check`、`uv run ruff check .`、`uv run ruff format --check .`、`uv run ty check src tests`、`uv run pytest -q` → **249 passed in 67.55s**。

## 2. 缺陷记录与闭环

| ID | 级别 | 复现 | 预期 / 实际 | 影响 | 修复 commit | 回归 |
|---|---|---|---|---|---|---|
| D-01 | P1 | `chmod 500 ro`; `nvim-forge new blocked.nvim --path ro --no-mcp --json` | 预期结构化 JSON 错误且无写入；实际输出 `internal error: PermissionError`（无 JSON envelope，exit 1） | 无权限目录场景错误不可按契约解析，影响自动化判断 | `1af6d3d`（`scaffold.py` 捕获 mkdtemp PermissionError/OSError 转为 `target_not_writable`；`cli.py` 捕获 PermissionError 输出结构化 exit 2） | `tests/integration/test_scaffold_basic.py::test_new_permission_denied_parent_reports_clean_error` PASS；验收场景 10 JSON `target_not_writable` |
| D-02 | P1 | 读取生成的 basic README 查找无需 Forge 的构建/发布步骤 | 预期各模板 README 明确 tag、`lx generate-rockspec`、本地消费验证；实际 basic 缺少发布步骤，agent/rpc 未给出显式 `git tag` 命令 | WITHOUT-FORGE 场景“仅依据生成项目说明”不完整 | `1af6d3d`（补齐 basic/agent/rpc/tui/library README 发布步骤） | `tests/unit/test_template_catalog.py::test_readmes_document_native_release_steps_without_forge` PASS；验收场景 13 PASS |
| D-03 | P2 | 生成 rpc README 中命令 `lsx sync --lua-version 5.1` | 预期 `lx sync`；实际拼写错误 | 复制粘贴命令失败 | `1af6d3d`（rpc README 修正 `lx sync`，测试禁止 `lsx`） | 同上模板 README 测试 PASS |
  
- P0：无。P1：D-01、D-02 全部关闭。P2：D-03 关闭。
- 未发现需要通过调整测试预期掩盖的功能失败；验收中 13 场景最终全部一次通过（在 D-01/D-02 修复后的 wheel 上执行）。

## 3. 交付物与证据路径

- 验收总结果与命令记录：`reports/acceptance/results.json`
- 各场景数据：`reports/acceptance/{1,2,3,4,6,7,8,9,10,11,13}-*.json`；JUnit/log：`reports/acceptance/junit/`、`reports/acceptance/logs/`
- 最终交付报告：`reports/FINAL_REPORT.md`；阶段状态：`reports/STATUS.md`
- 最终 `dist/` 产物（gitignored，本地保留）：见 `reports/FINAL_REPORT.md` 文件/hash 表。

## 4. 已知限制与未完成验证

- GitHub Actions 未执行；macOS/Windows 平台与 Neovim 0.10.4/0.12.7 最小版本矩阵为 **BLOCKED / 未验证**（CI YAML 已就绪，需 push 后实际运行确认）。
- Agent 客户端（Claude Code/Codex）仅验证配置发现，实际工具调用与 Skill 自动加载为 client-unverified。
- Lux 在 `.lux` 缺失且远端不可达时无通用离线解析回退；真实上传（PyPI/LuaRocks/Git push）按约束未执行，项目状态为“发布准备完成”，未上线。
