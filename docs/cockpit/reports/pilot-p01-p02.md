# nvim-pilot 联调记录（P01 / P02）

执行日期：2026-12-26（UTC 记录时间 2026-12-26T16:24–16:26Z）
环境：macOS arm64 (Darwin 27.3.0)，Neovim 0.13.0，nvim-pilot 0.8.0-rc.1
(sha 85d536f2f012babf232caa329a2ebd6a3a7f3275)。通过 MCP 工具
`debug_sandbox` 执行，未连接或修改用户的工作实例。

## 沙箱配置

- 模式：`mode=custom`、`ui_backend=persistent`、`allow_network=false`、
  `cols=100`、`rows=30`。
- plugin_dirs（link 试验）：仓库根目录、临时 rxlua 插件目录（安装树
  `src/rx.lua` 字节复制）、临时 `demo_panel` 副本、临时 harness 插件
  （启动时按 runtimepath 定位 demo_panel 根目录并调用
  `require("nvim_cockpit").setup({ targets.demo_panel = { watch=true, ... },
  reload.debounce_ms=30 })`）。
- 受控 harness 不修改仓库 fixture；P01/P02 link 试验仅改写临时目录中的
  `demo_panel` 副本。copy 模式由 Pilot 复制全部 plugin_dirs 到私有目录。
- 授权：用户在目标中明确要求使用 nvim-pilot 执行验收测试；各 plan 的
  `trust_digest` 与 `confirm_trusted=true` 已随 create 调用原样传递。

## P01：link 沙箱执行 H01（同帧断言与 run_id 关联）

实验 `exp-0001`：PID 55595，`plugin_source=link`，
`isolation_not_guaranteed=true`，private_root 为 Pilot 创建的
`/var/folders/.../nmcp-501/nvim-pilot-dbg-489d72f8`。
plan trust_digest：`c2bf59c2db46a3e8794e86dd9ba9dd2cb452cddc3f3a5c341557d155e8f33a1d`。

| 证据 | 结果 |
|---|---|
| 初始帧 | `screen` → `6811ac83:exp-0001:g1:f4`（seq 4）；`screen_wait` 命中同一帧 `Title: Alpha`，`screen_assert(pattern="> Three")` 通过 |
| 初始 Cockpit 状态 | run_id=1，generation=1，revision `4be18f8f…75b`，snapshot title=Alpha count=0 selected=3 |
| 实际保存源码 | 在沙箱内用临时 tab/`noautocmd edit` 打开私有 demo_panel `init.lua`，把 `M.default_title` 从 `"Alpha"` 改为 `"Beta"`，执行 `:silent write` 触发真实 `BufWritePost`；关闭临时 tab 恢复窗口 |
| 新 run | 轮询 `status()` + `runs.get(run_id)` 得到 run_id=2，`status=ok`，`trigger=auto`，`changed_paths={"lua/demo_panel/init.lua"}`，generation=2，新 revision `4150e1c0…c2` |
| 新标题/选中行同帧断言 | `screen_wait(text_present="Title: Beta")` → `6811ac83:exp-0001:g1:f6`（seq 6）；`screen_assert(frame_id="step:5", pattern="Title: Beta")` 与 `screen_assert(frame_id="step:5", pattern="> Three")` 均 matched=true |
| Enter 只执行一次 | 输入 `<CR>`；`screen_wait(text_present="Enter: 1")` → `6811ac83:exp-0001:g1:f7`（seq 7）；`screen_assert(frame_id="step:9", pattern="Enter: 1")` 通过；snapshot counter=1 selected=3 title=Beta，last_run_id 仍为 2，runs_total=2 |
| 清理 | `destroy exp-0001` → `process_reaped=true`、`directory_removed=true` |

关联关系：run_id=1（generation=1）渲染帧 `f4`；保存后的 run_id=2（ok，
generation=2）渲染帧 `f6`；Enter 增量发生在 run_id=2 的同一代（帧 `f7`），
没有产生额外 reload。原始 run/帧编号已在此保留（Pilot 原始 MCP 响应未
写入 `.trace.zip` 之外的自定义字段）。

## P02：新建干净实例重复用例

实验 `exp-0002`：PID 60599，link，同 trust_digest，fresh copy 从头启动；
`exp-0001` 已销毁。重置临时 demo_panel 副本为 Alpha 后执行同一套步骤：

- 初始帧 `6811ac83:exp-0002:g1:f3`（seq 3，Title: Alpha / > Three）。
- 保存后 run_id 1→2，status=ok，generation 1→2，revision 同上。
- Beta 帧 `6811ac83:exp-0002:g1:f5`（seq 5）；同帧断言 Title: Beta 与
  `> Three` 通过。
- `<CR>` 后 `Enter: 1` 帧 `6811ac83:exp-0002:g1:f6`（seq 6）；断言通过，
  snapshot counter=1 selected=3 title=Beta。
- 销毁 `exp-0002`：cleanup 完整。

## P02：copy 模式与旧副本隔离

实验 `exp-0003`：PID 62866，`plugin_source=copy`，
`isolation_not_guaranteed=false`，trust_digest
`f0b72e54d5165e4f2ca4eb861c8a4193f9302f15bb0e0650ba0a0bd3c4203758`。
目标根目录解析为私有副本
`/var/folders/.../nmcp-501/nvim-pilot-dbg-4e250d6f/plugins/plugin-2`。

- 干净实例从 Alpha 启动：初始帧 `6811ac83:exp-0003:g1:f3`（seq 3），
  `> Three` 断言通过。
- 私有副本内实际保存 Alpha→Beta：run_id 1→2 ok，generation 1→2；
  Beta 帧 `6811ac83:exp-0003:g1:f5`（seq 5），同帧 Title: Beta 与
  `> Three` 断言通过。
- `<CR>` 后 `Enter: 1` 帧 `6811ac83:exp-0003:g1:f6`（seq 6），断言通过；
  snapshot counter=1 selected=3 title=Beta。
- 旧副本不误报：修改宿主原始目录的临时 demo_panel（Alpha→HostV2）后，
  在沙箱内对宿主路径执行一次真实 `:write` 触发 `BufWritePost`，等待
  300ms：沙箱 last_run_id 仍为 2、runs_total=2、snapshot 仍为 Beta、
  私有副本文件仍为 Beta、宿主文件为 HostV2。带 `HostV2` 的负向
  `screen_assert` 按预期失败（actual false），随后正向
  `screen_wait(text_absent="HostV2")` 命中 `6811ac83:exp-0003:g1:f8`
  （seq 8），同帧断言 Title: Beta 和 `> Three` 通过。
- 销毁 `exp-0003`：`process_reaped=true`、`directory_removed=true`；
  `debug_sandbox list` 返回 `experiments: []`。

## 备注

- 除首次 GUI/屏幕断言外，关键判据均来自 `screen_wait` 匹配的同一
  `frame_id` 上的 `screen_assert`，以及 `runs.get` 的终态记录；未以命令
  返回成功替代渲染断言。
- 本次未新增 Pilot 的 Cockpit 专用 action 适配器（P1 候选），P0 通过
  公共 API 在沙箱内调用。
