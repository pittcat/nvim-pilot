# 共同使用一个工程

在已准备好 Lua 依赖的开发环境中，用同一个候选二进制执行下列命令。
选择空工作目录，保留 `joint.nvim` 原有文件保护。

```bash
nvim-pilot new joint.nvim --template basic --managed --no-mcp --json
(cd joint.nvim && nvim-pilot sync --json && nvim-pilot test --suite all --json)
nvim-pilot dev --managed --project "$PWD/joint.nvim" --source link --ui-backend persistent --json
```

1. 等待 `ready`，核对目标 `joint`、入口 `joint.managed` 和资源版本。
   在外部把 `lua/joint/managed.lua` 的标题字符串 `"joint.nvim"` 改成 `"JointV2"`。
2. 在上述进程标准输入中发送一行
   `{"action":"iterate","target":"joint","request_id":"edit-1","marker":"JointV2","timeout_ms":5000}`。
   核对 `result.verdict` 为 `passed`、快照标题和运行增量。发送 `{"action":"destroy"}`
   清理，检查目录和进程。下一批修改使用新 ID。响应丢失先查询，重发时保持原 ID 和参数。
3. MCP 路径用 `project` 计划并确认工程操作，再用 `debug_sandbox` 计划和创建实验，
   在同一会话用 `cockpit` 提交和读取结果。核对授权摘要，禁止接管 CLI 实验。
   [完整请求示例](../../skills/shared/managed-development.md)由多个 Skill 共享。
4. 修改宿主文件用 `link`，隔离副本用 `copy`。外部批量修改在 `agent` 模式只提交一次，
   `editor` 模式由实验内保存触发。缺依赖或授权失效时停止受管操作，禁止切到用户编辑器。

## Managed plugin development loop

Projects using the `--managed` basic variant generate `nvim-pilot.toml`,
`lua/<namespace>/managed.lua`, unit tests and `docs/managed-development.md`.
The shared skill reference `skills/shared/managed-development.md` documents the
workflow and is installed as `references/managed-development.md` in
`nvim-plugin-dev`, `nvim-pilot` and `nvim-debug`.

`nvim-pilot.toml` uses a documented TOML subset (parsed without external
crates): optional top-level integer `schema_version` (must be 1), optional
`[dev]` table with double-quoted string `trigger` (`"agent"` default or
`"editor"`), and one or more `[targets.<name>]` tables (`root` relative path
string, `entry` module string, `modules` and `tests` arrays of strings on a
single line). `tests` is declared selection metadata surfaced in plan
output; `cockpit iterate` itself checks `snapshot()`/`marker` and optional
UI frames rather than running mini.test suites. The generated
`docs/managed-development.md` is a self-contained guide to the full MCP and
CLI managed loops and to adapting `managed.lua` to real plugin state. Supported string escapes are `\"`, `\\`, `\n` and `\t`; `#`
starts a comment outside strings. Duplicate fields or duplicate table
headers are rejected like standard TOML (`tomllib` parity on duplicates);
multiline arrays, single-quoted strings, array tables `[[...]]` and unknown
fields/tables are rejected explicitly with the line number and write nothing.
`modules` in `managed` parameters replaces the TOML list (it is not merged)
and must include `entry`.

MCP flow (session-owned): `project` plan/apply prepares the project;
`debug_sandbox` plan/create with `mode: "custom"` and
`managed: { target, config?, name?, trigger?, modules? }` starts the embedded
Cockpit runtime (Neovim >= 0.13 and rxlua required); `cockpit` `status`,
`run`, `events`, `resources` inspect state, and `iterate` submits exactly one
reload with `request_id`, `marker`, optional `visible_marker`/`base_run_id`
and a bounded timeout, returning verdict, resource diff and evidence. With an
authorized `debug_trace_record` active, iterate writes a versioned correlation
record visible in the offline trace Viewer.

CLI-owned flow: `nvim-pilot dev --managed --project <dir> --source link
--ui-backend persistent` holds its own experiment and accepts newline JSON
commands (`iterate`, `status`, `run`, `events`, `resources`, `destroy`). EOF or
`destroy` cleans only the CLI session; default `nvim-pilot dev` without
`--managed` remains the Forge terminal route.


## 执行预算、隔离与业务证据补充契约

- `debug_sandbox` `create`/`run` 支持可选 `compact: true`（默认 `false` 保持完整结构）：
  精简 `create` 只保留一份 `capabilities` 与精简 `managed` 摘要，完整计划用 `action: "plan"`；
  精简 `run` 只保留一份去重 `failure_context`（以 `gap_codes` 替代重复策略长文）。
- 顶层 `timeout_ms` 是单步默认预算（默认 5000，范围 100–30000 ms），`lua`/`command`
  步骤 `timeout_ms` 覆盖同样限 100–30000 ms；长测试用 `debug_run_tests` 或 `tests`
  步骤的 runner 预算（100–600000 ms）。超界值、未知步骤字段、`Trigger` 上的
  `timeout_ms` 以及非 `bisect` 模式的非空 `plugins` 都在执行第一步前拒绝（替代参数：
  `plugin_dirs` 与 `tests` 步骤）。
- Plenary 在同一 headless 进程调用 `plenary.busted.run`；非 Mini 状态区分 `passed`、
  `failed`、`timeout`、`empty`、`incomplete`、`unparsed` 与 `error`（含
  `cleanup_unconfirmed`），测试进程组在 leader 退出后仍核验并清理。
- 写 RPC 超时返回 `step_timeout`（`status: "timeout"`、`quarantined: true`）与
  `editor_state`（`mode`/`blocking`、`keys_sent: 0`，零自动按键）并隔离后续写；只读
  `query`/`assert` 和 `destroy` 仍可用，取得同一操作终态且实例身份一致才解锁。Lua 返回值在
  Lua 侧先做纯数据编码校验（不触发 `E1502`），错误区分 `syntax_error`、`runtime_error`、
  `return_value_not_encodable`；消息只带本运行/本步骤新增块（时间正序）并在清历史/滚动时声明 `gaps`。
- `cockpit` `action: "run"` 返回 `result.business_probe`（该 `run_id` 记录在 `verify`
  冻结的业务快照或明确的不可用 `reason`），当前 `target`/`resources` 标为 `current_live_*`
  并附采样时间；`iterate` 的 `probe` 同样取自记录而非事后重采 `snapshot()`。丢响应后用只读
  `status`/`run` 查询，显式 `target` 不符报 `target_mismatch`，记录淘汰报 `unknown_run`。
- `list_instances` 新增可选 `restrict_to_targets: true`：只探测非空 `targets`，`all: true`
  仅放宽项目过滤；精确 `target` 的 `resolve_instance`/`inspect_instance` 也不再探测 `$NVIM`
  或目录来源。双地址别名核验旧服务缺该参数时停止自动交接，禁止退回全机扫描。
