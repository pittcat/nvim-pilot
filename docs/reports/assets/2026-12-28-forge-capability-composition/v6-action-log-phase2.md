# v6 Phase 2 Action Log（按用户确认 cli 模板初始化 packages/nvim）

## 用户确认（原文要点）
- 选 B（`cli` 模板方向）；`scripts/mock_cli.lua` 是以前遗留示例可保留；`lua/nvim/panel.lua` 是用户写的别删。
- 只在 `packages/nvim` 里补齐工程文件，不往仓库根写插件文件；README 都别动。

## 执行步骤与真实退出码
1. 基线 SHA-256 记录：根 `README.md`、`go.mod`、`packages/nvim/README.md`、`panel.lua`、`mock_cli.lua`（操作后复核全部一致）。
2. 预览：`nvim-forge init --path <target> --template cli --dry-run --json` → exit `0`，`conflicts=[]`，`would_create=36`，`preserved=2`（`README.md`、`scripts/mock_cli.lua`），`names`（namespace `nvim`、command `NvimStatus`）匹配。
3. 应用：`nvim-forge init --path <target> --template cli --json` → exit `0`，`create=36`，`preserved=2`，`conflicts=[]`。`.mcp.json`、`.codex/config.toml` 与项目 skills 已写入（MCP 客户端信任待用户在客户端批准，未阻塞）。
   - **元数据说明**：目标目录原本无 `.nvim-forge.json`，属于 metadata-free legacy `init`。按 Skill §4.3，init 只补齐文件、**不生成 `.nvim-forge.json`**；复核确认该文件仍不存在，未手工伪造。
4. 离线同步（带 `GIT_CONFIG_GLOBAL=<ISO_ACCEPT>/mirror-gitconfig` 与 `env -u` 去代理）：
   `nvim-forge sync --lua-version 5.1 --json` → exit `0`，`state=synced`，写入 `lux.lock`，`mini-nvim v0.18.0` 安装到 `.lux/5.1`。
5. 初次测试与环境排障：
   - 初次 `test --suite smoke` exit `4`、`test --suite all` exit `3`（`environment_error`，report 未生成）。
   - 原生 `nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite all` 显示 `mini.test` 模块找不到。
   - 根因：`scripts/lib/dependencies.lua` 的 `add_entry` 用子串 `"-" .. package .. "@"` 排除本项目 rock，而包名 `nvim` 拼成 `"-nvim@"` 误杀了 `mini-nvim@v0.18.0-1` 目录（包名由目录名 `nvim` 推导）。
   - 处理：仅修改本次 init 新生成的辅助脚本 `scripts/lib/dependencies.lua`（非用户原有文件），改为精确解析 rock 名比较 `rock_name == package`。
6. 修复后原生测试（同样离线环境，`nvim-forge test`）：
   - `unit` → exit `0`，11 通过 / 0 失败（`tests/unit/test_runner.lua`）。
   - `smoke` → exit `4`（`state=failed`，native exit `1`）。默认 demo 脚本为 `scripts/mock_cli.lua`，现为保留的旧桩文件（只 `return {}`、无 stdout），`parse` 阶段报 `invalid_output`（`stdout did not match the result parser contract`）。
   - `integration` → exit `4`，1 通过（AE2 缺失可执行文件检查）/ 9 失败，均在 `tests/integration/test_cli.lua`。测试期望模板 `mock_cli.lua` 的 `mock:sleep:*`、`mock:exit:*`、`mock:badjson` 等模式及 JSON `{text=...}` 契约，旧桩文件不支持。
   - `all` → exit `4`，总计 21：12 通过、9 失败（unit 11/11，integration 1/10，ui 0 文件）。
   - 按用户要求与 Skill §6（不改 stand-in 伪装、不覆盖用户文件）**未改动也未删除** `scripts/mock_cli.lua`、`lua/nvim/panel.lua` 或测试文件，如实报告失败。

## Skill Phase B 文档与规则链接（仅改本次新生成文件）
- `AGENTS.md` 与 `CLAUDE.md`：在 Task→rules 表加入 `.agents/rules/composition.md` 和 `docs/architecture.md` 链接，并注明 `scripts/mock_cli.lua` 为保留旧桩、`lua/nvim/panel.lua` 为用户保留面板模块；两文件保持一致（diff 为空）。
- `docs/architecture.md`：新增 §5 记录用户确认的 `cli` 选择、metadata-free init 不写 `.nvim-forge.json`、保留文件清单、`dependencies.lua` 修复说明、真实基线测试退出码和 Open items。
- `packages/nvim/README.md`、外层 `README.md` 均未触碰（用户明确 README 都别动）。

## 最终合规检查
- `readme_hashes_unchanged` = **True**（两个 README 的 SHA-256 与基线完全一致）。
- `user_files_sha256_verified` = **True**（`go.mod`、`panel.lua`、`mock_cli.lua` 也哈希不变）。
- `nested_git_created` = **False**（`packages/nvim` 内无 `.git`）。
- `outer_root_clean` = **True**（外层根目录现有条目：`.git, README.md, go.mod, packages`；无 `lux.toml`、`plugin/`、`lua/` 等插件文件；根 `README.md`、`go.mod` 字节不变）。
- `.nvim-forge.json` 不存在（符合 metadata-free init 预期，未伪造）。
