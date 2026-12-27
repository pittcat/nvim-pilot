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
