# Forge 与 Cockpit 对抗性审查及联合验证报告

- 计划：[2026-12-27-1202-test-forge-cockpit-adversarial-plan.md](../plans/2026-12-27-1202-test-forge-cockpit-adversarial-plan.md)
- 基线提交：`f8a4d6000e047e4596982ede031c473820fc6771`（分支 `main`，未做分支操作、提交或发布；本批变更留在工作区）
- 实测环境：macOS arm64；Neovim `0.13.0`；cargo/rustc `1.100.1`；uv `0.6.9`；Lux（`lx`）`0.55.10`；系统 Python `3.14.7`（含 `tomllib`）；Forge venv Python `3.13.2`
- 方法：KTD1 独立审查计划并交叉引用 CP 编号；KTD2 先写预期与反例再核对实现与基线断言，静态疑点经独立复现才升级为确认缺陷；KTD3 每个样本工程只生成一次并记录根目录、文件清单与内容摘要（J14 从固定历史提交副本升级，符合计划特例）；KTD4 以测试端业务值、磁盘摘要、外部 `rpc.sock` / 干净 Neovim 中的 `debug.getinfo` 来源与 sha256、操作次数独立对照；KTD5 关键断言均配只改该观察值的错误对照。
- 边界遵守：只用私有 TMPDIR/XDG、临时工程与隔离 Neovim；未修改产品接口、模板实现或分发 Skill；未操作工作编辑器、全局安装目录或真实插件原件。产品缺陷按计划另行决定修复，本批交付审查记录、回归测试与证据门禁。
- 原始机器证据位置（gitignored）：`target/adv-j-evidence/*.json`、`target/adv-cp-pr-evidence/*.json`、`target/adv-cp-pr-evidence-summary.json`。本报告内嵌可复核结论与关键值；测试体内在临时根删除前已断言外部 PID 与目录清理。

---

## 1. U1 承诺与反例映射（实测终态）

覆盖图例：已覆盖（承诺与失败分支均有独立断言）；部分覆盖（仍有未承诺/未断言边界，已指明）；反例确认（复现出承诺不成立或语义分歧，编号见第 2 节）。相关单元编号 `U1–U10` 与 `CP` 沿用原计划与可靠性计划交叉引用。

### 1.1 Forge 写盘、预览与回滚

| 编号 | 承诺来源 | 实现位置 | 失败分支 | 基线断言 | 最小反例 / 正常对照 / 实测终态 | 终态判定 |
|---|---|---|---|---|---|---|
| F-01 | `run_new`、R2 | `scaffold.py:276-340` 暂存目录 + `os.rename` 发布 | `finally` 清理暂存；SIGKILL 不走 Python `finally` | 常规 dry-run / 目标存在拒绝 | 暂存写完后注入 `os.rename` 错误：目标未发布、父目录零残留、重试成功（U2）；在 `os.rename` 处确定性自 SIGKILL：目标未发布、恰剩 1 个含 Lua 文件的 `.nvim-forge-*` 暂存目录，外部清理后重试成功 | 已覆盖（含强制终止单列观察） |
| F-02 | R2、AE1、U2 | `run_init` 预览/应用/`preserved` 规则 | `ScaffoldConflictError` 先冲突拒绝 | `test_cockpit.py` 既有预览测试 | 用户自定义 `nvim-pilot.toml`（含中文注释/自定义 trigger）、缺文件、非默认选择：预览前后快照完全一致、应用后用户配置逐字节保留、二次 init 零差异（U2/J14）；若配置无法在交接启动，交接处拒绝由 J12/J14 验证 | 已覆盖 |
| F-03 | R2、AE5 | `_Transaction`：`created_files` 校验 sha+dev+inode，`backups` 只校验 sha | `except Exception: tx.rollback()` | 单元级 `_Transaction` 测试 | 真实 `run_init` 在 `after_creates` 与 `after_metadata_replace` 两个位置×`untouched`/`in_place_edit`/`file_replace` 三态：未触碰全部回滚；原地改写与替换后用户字节均保留，剩余差异集合精确等于 `{managed.lua, .nvim-forge.json}`；原地编辑文件 inode 保持 Forge 写入时的 inode（证明回滚未动它）；未触碰恢复 metadata 字节恢复但 inode 变化（`atomic_write_bytes` 换目录项）。带残留用户元数据时重试被 `ScaffoldConflictError` 零写入拒绝；恢复有效元数据后重试成功（6 参数组合全过） | 已覆盖 |
| F-04 | 路径安全、R2 | `ensure_within_root` vs `safe_join` | `run_init:705` 先 `ensure_within_root` 解析目标 | 既有软链接冲突测试 | 指向工程内部同字节文件软链接：`dest.is_symlink()` 因已解析为 False，被标 `unchanged` 且软链接保留（Q-SYMLINK-1）；外部逃逸由 `ensure_within_root` 拒绝 | 部分覆盖（Q-SYMLINK-1） |
| F-05 | R6、R4 | `_require_variant` + 五模板 manifest | `managed_unsupported`（exit_code=2） | 拒绝后零写入 | 四非 basic 模板在同一临时目录拒绝 managed 且零写入后立即普通生成，原生 smoke 全过；basic 接受 managed。library 额外跑 `pure_lua_spec` 且无 `vim.*` API；agent 跑 mock prompt 输出 chunk/done；rpc 真跑 `slow` 请求取消回调断言 `ERRORS.CANCELLED`；tui 在指定 `morph.nvim v0.2.4` 下 smoke 通过且核对 Git-only 边界（`verify_install: skipped`、`luarocks_publishable: false`、`github:jrop/morph.nvim`） | 已覆盖 |
| F-06 | `sync` 契约 | `workflows/sync.py` | Lux 失败保留部分写入并告警 | `test_pilot.py` 成功路径 | 实测 GitHub libgit2 克隆 Broken pipe 失败时 `state=failed`、`lock_written=true`、`partial_writes` 与 `partial_writes_preserved` warning 明确报告（E-3）。契约是显式报告部分写入，非“失败零写入” | 已覆盖（契约语义确认） |

### 1.2 Cockpit 代次、快照与资源回收

| 编号 | 承诺来源 | 实现位置 | 失败分支 | 基线断言 | 最小反例 / 对照 / 实测终态 | 终态判定 |
|---|---|---|---|---|---|---|
| C-01 | R3、状态表 | `reload.lua` `precheck`（190-257 与 512-540） | `precheck_failed` 保留旧实例 | 语法错误 CP06 | 删除开发入口实测 `precheck_failed`、`reason_code=missing_file`、旧代 `generation/revision` 不变、旧业务快照仍可读（J8）；覆盖 `snapshot()` 抛错在卸载前返回 `precheck_failed`/`snapshot_failed` 且旧按键/Enter 计数仍工作（U3） | 已覆盖 |
| C-02 | R3、AE2 | `M.perform` + `fail_new_generation` | `require/setup/verify/health` 失败恢复旧缓存 | CP07/CP08 | 固定 B（title B、selected 3、counter 1）后连续注入语法错误、注册部分资源后抛错（并改 `ui.lua` 为 ui-v2）、health `{ok=false}` 拒绝：分别为 `precheck_failed`（原代）与两次 `recovered`（各产生更大新恢复代、revision 仍为 B、快照与固定 B 完全相等、无 `partial_extra` 资源、旧代资源非活跃、延迟 `require('demo_panel.ui').revision_label()` 仍读 `ui-v1` 旧缓存）；最后 C 为 `ok` 且只保留 C 资源。模板 `managed.lua` 恢复代另有 `items` 丢失（D-TPL-1） | 已覆盖（D-TPL-1 单独列缺陷） |
| C-03 | `snapshot()` 业务探针 | `reload.lua` verify（689-695）+ `util.is_plain_data` | verify 失败 → `fail_new_generation` | 正常 table / 抛错 | `nil`、`false` 判为 plain data 导致 verify 返回 `ok` 后，下一轮 `precheck_failed`/`snapshot_failed` 且修好磁盘也无法再热加载（D-SNAP-1）；`{}` 返回 `ok` 且下一轮一致；循环表/抛错 `recovered` 后恢复正常（5 组参数化测试全过） | 反例确认（D-SNAP-1） |
| C-04 | CP09/CP21、U3 | `scope.lua` `is_active`/schedule 守卫 + `reload.lua` `check_current` | 旧代回调发 `stale_callback` | CP09/CP21 | 同一 Lua 事件循环 turn 内排入旧代 schedule 并立即同步 reload 到 C：回调命中计数保持 0；`vim.loader` 开/关两态下恢复代码均服务旧 `revision` 与旧 title（U3 原生测试） | 已覆盖 |
| C-05 | CP22、状态表 | `Scope:deactivate` 逆序释放 + `cleanup_instance` | 清理失败 → `restart_required` | CP22 | 一个自定义 release 抛错 + 另一个 release 正常：正常 release 仍执行 1 次（逆序释放继续）、`run.status=restart_required`、`reason_code=cleanup_failed`、`auto_reload_disabled=true`、自动请求被拒 `watch_off`、非目标 scratch buffer 及其内容存活（`vim.loader` 开/关各一次全过） | 已覆盖 |
| C-06 | `runs.lua` | `runs.lua` `start/finish/_evict/count/last_for` | `_evict` 淘汰最旧非 running | `test_runs.lua` 3 例 | 新增单测确认：`count()` 含 running（100 完成 + 1 running 时暂为 101，finish 后回 100）；某 target 全部 run 被淘汰后 `last_for(target)` 仍返回已淘汰 run_id；同一 run 二次 `finish` 无条件覆盖终态（代码 77-80 行冗余 `if` 后直接赋值）。另真实 99/100/101 边界见 J6/AE8 | 部分覆盖（Q-RUNS-OBS） |

### 1.3 Rust 请求登记、批次与交接

| 编号 | 承诺来源 | 实现位置 | 失败分支 | 基线断言 | 实测终态 | 终态判定 |
|---|---|---|---|---|---|---|
| R-01 | R10、工具 docstring | `CockpitRegistry`（`cockpit.rs:188-355`） | 淘汰/过期键应拒绝重放 | 50ms/2 条小容量单测 | 255/256 全保留、257 首个被淘汰返回 `request_expired`；`expired` 集合 4095/4096 正常拒绝；**4097 溢出后第 4097 个被淘汰键不在 `expired` 也不在任何 `records`，`begin` 返回 `Ok(None)`，执行计数 1→2**（D-REG-1）。真实 MCP 默认容量 257 请求中 255/256 重放去重无新副作用、257 后首个请求明确 `request_expired` 零副作用（J6/J7） | 反例确认（D-REG-1） |
| R-02 | R9、AE7 | `marker_in_value`（637-644） | 不匹配报 `marker_not_found` | 嵌套子串单测 | `JointV20`、列表项含 marker 而 title 不符、title 精确命中但 items 为空三类在真实生成工程上工具均 `verdict="passed"`，独立精确字段比较拒绝。工具宽松契约明确，归为验收盲点 B-MARK-1 | 已确认宽松契约（B-MARK-1） |
| R-03 | R13、AE11 | `iterate` reload eval（946-970） | `eval_json` 失败 `failed_outcome` | CP13 非阻塞发送但仍读了响应 | `eval_timeout` 500ms 超时后原 run（1300ms setup）仍执行并以 `run_id=2, status=ok` 完成；首次结果 `failed/cockpit_eval_failed` 且 `evidence.run_id=null` 被 `complete` 固定，重发 `deduplicated=true` 不重复执行，迟到终态可由 `status`+`run` 查到但首记录不关联 run_id（Q-COMMIT-LINK-1）。传输层丢弃已完成响应后查询服务端 `run` 为 `ok`、重发返回原记录、改参 `request_conflict`（J10 已验证） | 部分覆盖（Q-COMMIT-LINK-1） |
| R-04 | R14、R16、AE12/AE13 边界 | `batch_digest` 与 `iterate` 顺序 | 超上限 `batch_unavailable` 且 `registry.abort` | 仅断言 digest 长度 64 | AE12 确定性 swap 后工具 `passed` 且 `batch_digest` 为 A、`revision` 为 B（J11 归为跨进程非事务边界下的证据错配盲点）；R16 文件数 4999/5000 通过、5001 `batch_unavailable` 零新 run、移除超额后新 ID 通过；32 MiB 检查长度减 1 与恰好相等通过、加 1 拒绝零 run、移除填充后新 ID 通过（J13） | 已覆盖（B-BATCH-1 单独记录） |
| R-05 | R15、J12 | `sandbox.rs` `parse_managed_toml`（1297-1385） | 解析/字段错误先于启动 | 部分配置用例 | 默认值 agent、`modules` 参数整体替换且须含 entry、多目标须选名且只加载选定目标、`trigger` 参数覆盖 TOML、显式 editor 真实保存触发均验证。与 `tomllib` 双向分歧：重复键/重复表 Pilot 静默接受而 `tomllib` 拒绝；跨行数组 Pilot 拒绝而 `tomllib` 接受（Q-TOML-1） | 已覆盖（Q-TOML-1） |
| R-06 | R17、AE13 | `resolve_managed_resource_root` / `find_rx_lua_source` / `resolve_managed` | 版本不匹配或清单错误拒绝；layout 无效回退 | `resources_cli` 安装回退测试（未测受管） | 全新 `pack+install` 包无 `.lux` 导致受管预检缺 rxlua 失败且优先于源码 checkout（D-PKG-1）；版本不匹配硬拒绝无回退、清单损坏拒绝、layout 损坏回退源码 checkout、指针移除回退 checkout、补入 rx 后安装包实际加载包内 Cockpit/rx、`find_rx_lua_source` 字典序选候选且不校验版本均独立核验 | 反例确认（D-PKG-1） |

### 1.4 验收汇总（`tests/accept_cockpit.py`）与交接状态判定表核对

- 基线汇总器盲点 B-ACC-1 已在本批加固（见 2.2），30/30 自测全过；本机真实 PR 矩阵非 CP24 的 70/70 样本在精确测试名、精确 Neovim/提交版本与外部清理证据下 `validate_reports.ok == true`。
- 原计划状态判定表逐行核对：
  - 合法编辑 `ok`：J1/J2/J3/J4/J12/J14 均验证新标记、运行恰好加一、旧代无活跃资源、后继操作正常。
  - 语法错误 `precheck_failed`：J1/J2（原生）与 J8 验证原代、revision 与业务状态不变、修复后新请求成功。
  - 新 setup 抛错或 health 拒绝 `recovered` 且编辑失败：J1 与 U3 均验证新恢复代跑旧 revision、候选资源清零；但基本模板恢复代业务 `items` 变为空（D-TPL-1），后继操作（修磁盘 + 新请求）成功且恢复完整 items。后继操作按 AE3 重发旧请求得原失败、新请求才加载修复（J2 已验证）。
  - 旧版重建失败 `restart_required`：U3 清理抛错样本验证 `auto_reload_disabled=true`、自动请求 `watch_off`、非目标资源存活；旧 setup/health 恢复失败已由基线 CP08 覆盖并在 70/70 本机矩阵中通过。
  - 清理不完整 `restart_required`：J14-J15 同名插件导致启动失败返回 `sandbox_start_failed`（服务自报 `process_reaped=true, directory_removed=true`）且外部零实验、零残留沙箱目录；长路径超时与 SIGKILL 清理缺口单列 E-4/U8 观察。

---

## 2. 问题清单（按 R8 分类）

### 2.1 产品缺陷

#### D-PKG-1（高：正式安装资源包无法直接运行受管实验，且遮蔽可用源码 checkout 回退）

- **影响**：用户按文档执行 `resources pack` / `resources install` 后，受管开发直接预检失败，报 `managed experiment requires rxlua ... run lx sync --lua-version 5.1 in the nvim-pilot runtime checkout`。同时有效的安装包目录会被 `resolve_managed_resource_root` 优先选中，即使系统存在带已同步 `.lux` 的可用源码 checkout 也不会回退。R4 的“构建与隔离安装交接”和 Skill 指引的“安装匹配 resources”对受管模式断裂；而源码 checkout 下所有 J1–J13 都能通过，容易让只在 checkout 下验证的人漏掉。
- **根因与责任边界**：
  - `src/resources.rs` `collect_bundle_files`（342-380）只收 `forge/src`、`lua`、`skills`、`plugin` 与固定文件，不含 `.lux`；`install`（831-907）只写打包文件、不同步 rxlua。
  - `src/server/debug/sandbox.rs` `find_rx_lua_source`（1410-1429）只在 `resource_root/.lux/5.1` 下找含 `rxlua@` 且含 `src/rx.lua` 的目录；`resolve_managed_resource_root`（1392-1408）只凭两个文件判断 layout 有效，不看 rx 可用性；`resolve_managed`（1601-1622）选定后才查 `rx_src` 并把缺 rx 放进 `preflight_errors`。
- **最小反例**：干净私有 `XDG_DATA_HOME` → `nvim-pilot resources pack --from .` → `resources install`（自报 `status=ok`）→ 对生成 basic 工程做 `debug_sandbox` plan 或 `nvim-pilot dev --managed`。实测 `plan.managed.resource.kind="installed"`、`preflight_ok=false`、`preflight_errors` 含 rxlua 提示；`dev` 退出码 1；create 拒绝且零实验、零沙箱目录残留。
- **正常对照 / 独立观察**：移除 `current.json` 指针后同一工程 plan 的 `resource.kind` 变为 `"source"`、`preflight_ok=true`，实际 `debug.getinfo(cockpit.setup).source` 与 `package.searchpath('rx')` 均落在源码 checkout 与其 `.lux/5.1`；把锁定的 rxlua 复制进私有安装包 `.lux/5.1` 后，同一安装包可正常创建实验，且实际加载的 Cockpit `init.lua` 与 `rx.lua` 路径均在安装包目录内。
- **可推翻结论的观察值**：若全新 pack/install 后安装包内自带可用 `.lux/5.1/rxlua` 且 `preflight_ok=true`，或缺 rx 的安装包在存在合规源码 checkout 时回退并加载 checkout 资源，则推翻。
- **复验命令**：`cargo test --locked --test resources_cli j15_fresh_installed_bundle_missing_rx_preflight_block_and_pointer_fallback -- --exact`

#### D-REG-1（高：`expired` 记忆达到 4096 后，后续被淘汰请求 ID 可静默重放执行）

- **影响**：违反 R10“已有请求不得因证据被淘汰而静默再执行”。长会话累计超过 4096 个被淘汰/过期的不同 `request_id` 后，第 4097 个及之后被淘汰的请求 ID 被服务端彻底遗忘（既不在 `records` 也不在 `expired`），重发同 ID、同参数且不带旧基线时会被当作新请求再次执行，产生第二次业务副作用。另外每次对未知 ID 调 `begin` 在 `records` 满时还会连带淘汰一条仍保留的记录，加速其它记录落入遗忘区。
- **根因与责任边界**：`src/server/debug/cockpit.rs` `prune_locked`（229 行）与 `begin`（296 行）均只在 `expired.len() < MAX_EXPIRED_IDS` 时插入 `expired`，但两条路径都无条件从 `records` 删除键；`expired` 是无序 `HashSet` 且无淘汰顺序，满容量后没有兜底拒绝策略（如拒绝新记录或显式 `registry_full`）。
- **最小反例（控制变量）**：固定 `TTL=3600s`（排除时间因素），仅将 `max_records` 缩为 4 以加速真实逐出过程，`MAX_EXPIRED_IDS` 保持生产常量 4096；按同一参数 digest 完成 N 个唯一请求。N=4095 时第 1 与第 4095 个被淘汰 ID 返回 `request_expired` 且执行计数保持 1；N=4096 时第 1 与第 4096 个仍拒绝且计数保持 1；N=4097 时 `real-4097` 既不在 `records` 也不在 `expired`，重发后执行计数从 1 变为 2；相邻仍记住的 4095/4096 保持拒绝（计数 1），仍在保留区的 4098/4101 命中原记录（计数 1）。
- **正常对照**：默认 `max_records=256` 下 255/256 个请求后重发首请求仍 `deduplicated` 返回原结果；257 个后首请求明确 `request_expired` 零副作用；真实 MCP 在 255/256/257 重复请求边界（`tests/cockpit_faults.rs` `j6_j7_...`）行为符合预期，总耗时 12s，远小于默认 1800s TTL，排除 TTL 提前过期干扰。
- **可推翻结论的观察值**：第 4097 个被淘汰 ID 重发时 `begin` 返回 `request_expired` 错误且 `exec_count` 保持 1。当前表征测试 `registry_expired_set_capacity_4095_4096_and_known_overflow_at_4097` 断言观测到的执行次数为 2；产品修复后该断言应改为 1。
- **复验命令**：`cargo test --locked --lib registry_expired_set_capacity -- --test-threads=1`

#### D-SNAP-1（中高：`snapshot()` 返回 `nil`/`false` 被判 `ok` 后，热重载永久卡在伪 `precheck_failed` 且仍显示 `active`）

- **影响**：候选版本的 `snapshot()` 返回 `nil` 或 `false` 时，Cockpit 本次验证返回 `ok` 并将其设为当前实例；此后目标永远无法再通过重载恢复（包括把正确源码写回磁盘后手动 `reload` 或 watch 自动重载），每次都在预检旧实例快照时失败为 `precheck_failed`/`snapshot_failed`，而目标对外仍报 `state="active"`、`auto_reload_disabled=false`。R3 要求区分可修复的 `precheck_failed` 与必须重启的终态，此处 `precheck_failed` 的“修好磁盘后新请求成功”后继动作失效，watch 用户每保存一次就产生一次失败运行。
- **根因与责任边界**：`lua/nvim-pilot/cockpit/util.lua:31` 把 `nil` 与 boolean 判为 `is_plain_data`；`reload.lua:689-694` verify 只用 `util.is_plain_data(snapshot)` 判断、不要求 table；下一轮 `reload.lua:156-163` `run_snapshot` 返回 `snapshot`（nil/false），调用处 516 行 `if not snapshot then` 判失败。`precheck` 在加载新代码前执行（476 行），旧实例内存中的坏 `snapshot` 无法被磁盘修复替换。
- **最小反例 / 正常对照**：同一 fixture 分别覆写 `M.snapshot()` 返回 `nil`、`false`、`{}`、循环表、抛错五种输入（各自独立子进程）：`{}` 首 reload `ok` 且下一次 `ok`；循环表与抛错首 reload `recovered` 且恢复后可正常加载；`nil` 与 `false` 首 reload `ok`，写入正常 `AfterFixed` 源码后第二次 `precheck_failed`（`snapshot_failed`），第三次仍 `precheck_failed`，`target.state=="active"`、`auto_reload_disabled==false`。
- **可推翻结论的观察值**：`nil`/`false` 在 verify 阶段被判失败（`recovered`）或第二次 reload 返回 `ok` 加载新代码。当前表征测试锁定上述观测值。
- **复验命令**：`nvim --headless -u tests/cockpit/minimal_init.lua -l tests/cockpit/scripts/test.lua --suite integration`（测试名前缀 `AD3 snapshot return mode`）

#### D-TPL-1（中：basic 受管模板在恢复代丢失业务 `items` 列表）

- **影响**：生成工程的 `snapshot()` 文档（`docs/managed-development.md` 模板第 15 行）声明业务探针字段为 `ready/title/selected/items/resources`。候选 setup 失败触发恢复后，`ready=true`、title（源字面量）与 `selected` 正确恢复、scope 资源数 3，但 `items` 变成 `[]`（空列表），不再是故障前 B 的 `["One","Two","Three"]`。AE2 明确规定“若列表为空，恢复正确性也判失败”。工具 `iterate` 因 `recovered_old_revision` 判本次 `verdict=failed`（这一点符合失败语义），但只核对 title/selected/resources 或只看界面不查 items 的验收器会误判恢复无损；下一次成功热加载新模块表后 items 恢复。
- **根因与责任边界**：模板 `lua_managed.lua.j2` `register_state` 注册的 release 回调把模块表共享的 `M.state.items` 赋为 `{}`（59 行）；旧实例清理（`cleanup_instance`）执行这些回调后，恢复路径 `fail_new_generation` 通过 `restore_cache` 重新挂回同一个旧模块表 `old_entry` 并调用 `old_entry.setup`，而模板 `M.setup`（85-102 行）只从 `previous_state.selected` 恢复 `selected`，从不恢复 `previous_state.items` 或默认 items。责任在 Forge basic 模板的状态恢复逻辑。
- **最小反例**：原生测试直接读取真实模板 `lua_managed.lua.j2`（仅替换项目名占位）并设置 `selected=2`、title `"TplB"` → 候选 setup 在状态注册后抛错 → `recovered`，快照为 `{ready=true, title="TplB", selected=2, items={}, resources=3}`。独立同源验证：J1 在真实 `nvim-pilot new ... --managed` 生成工程上走同样失败恢复，`iterate` verdict 为 `failed`、`reasons` 含 `recovered_old_revision`，而测试端用固定 B 快照逐项精确比对时唯一差异字段为 `items`（其余 `ready/title/selected/resources` 全部相等），观测 `items == []`。
- **正常对照 / 可推翻观察值**：恢复代 `snapshot.items` 等于故障前固定 B 的 `{"One","Two","Three"}` 时推翻（此时本测试中的表征断言也会相应更新）；下一次成功 reload 的 C 快照已验证恢复完整 items。
- **复验命令**：原生 `--suite integration`（`AD3 rendered basic managed template...`）与 `cargo test --locked --test cockpit_iteration j1_cli_link_agent_full_r4_same_project_end_to_end_and_install_attribution -- --exact`

### 2.2 测试盲点（含验收器自身）

#### B-ACC-1（基线 `tests/accept_cockpit.py` 证据门禁盲区 —— 本批已加固）

- **基线实测问题**：变体按 `sample_id` 展开，但 `run_sample` 只传 CP 前缀且用 `"1 passed" in output` 判定（例如 `11 passed` 也包含子串 `1 passed`）；如 CP03 的 `debounce` 与 `save_during_reload`、CP21 的 `loader_off` 与 `loader_on` 实际跑的是同一个组合 Rust 测试函数，基线无法从记录看出这一点。`cleanup` 三个布尔直接抄 `passed`；`neovim_version` 命令行省略时无强制校验；`retry_of` 样本无条件跳过；CP24 未核验 `NVIM_PILOT_CP24_AUTHORIZED`；业务成功但目录残留与业务失败已清理无法分开表达。
- **本批修复与责任边界（仅改测试/脚本）**：
  - 新增显式 `VARIANT_TESTS` 映射，逐变体绑定唯一 Rust 测试函数并用 `--exact` 运行；解析输出中的 `test <name> ... ok/FAILED/ignored` 与汇总计数，`passed` 要求退出码 0、无超时、失败 0、ignored 0、`executed_tests` 集合等于预期且非空、`passed_count == len(executed_tests)`。对历史共享一个组合 Rust 函数的变体（CP03、CP08、CP11、CP16、CP21 的多变体），如实记录共享映射，并让每个变体独立进程执行、带唯一 `execution_id`；汇总器拒绝任何两个样本共用 `execution_id`、同一 shard 内重复 `sample_id`、跨 shard 不同内容重复或记录复用（保留同 `shard_id` 完全相同分片重传去重兼容）。
  - 每个样本使用 runner 创建的短路径 `/tmp/cp-*` 独立 TMPDIR（避免长路径 socket 越界，且 `/tmp` realpath 归一）与独立外部 XDG 目录；子进程以新进程组启动，超时 `killpg`。在 runner 兜底清理**之前**用 `ps` 匹配该私有 TMPDIR 路径的进程和目录中的 `nvim-pilot-dbg-*` 目录/剩余条目做首次外部观察，结果写入 `cleanup`（`source="external_observation"`）；随后兜底杀进程/删目录（含外部 XDG）单独记入 `runner_fallback`，绝不覆盖首次观察。仅业务通过且首次外部清理三项为真才给 `status="passed"`；同时保留 `business_ok` 以便分母分列。
  - 核验 shard 与 sample 的 `candidate_commit`、`platform`、`neovim_version`（均非空且一致；`--run` 不传版本时自动探测本机 `nvim --version` 和 git HEAD）。CP24 无 `NVIM_PILOT_CP24_AUTHORIZED=1` 时**不执行 cargo**，直接记 `status="blocked"` 且 `command=[]`、`cp24_authorization.verified=false`；`validate_reports` 拒绝任何未验证授权的 CP24 `passed`，`blocked` 仍进 `first_failures` 使全量 `ok=false`（但不误报 `conflicts`/`cleanup_failures`）。
  - 新增 `find_first_diff`（精确字符串、列表保序与长度、键集逐项）与样本一致性核验：拒绝 `status="passed"` 但 `business_ok=false`、携带的 `expected/actual` 有差异（如正确标题配空列表、错误安装来源路径或 sha）、`evidence.batch_digest != batch_digest`、`evidence.run_id != run.run_id`、`ui.frame_id == ui.baseline_frame_id`（旧帧）；对 `initial_timed_out=true` 要求 `first_observation.status=="timeout"`，迟到成功标记 `late_completed=true` 时才能同时保留而不算覆盖；对 `project.origin` 或 `initial_sha256 == preexisting_sha256` 拦截旧工程冒充新生成工程。`validate_reports` 输出分列 `status_counts`、`business_ok_count`、`normal_success_samples`、`cleanup_failures`、`unknown_process_samples`、`business_mismatches`、`evidence_or_provenance_mismatches`、`first_failures`、`diagnostic_retries`。
- **自测与错误对照**：`python3 tests/accept_cockpit.py --self-test` 共 30/30 通过，覆盖正常对照、原 8 项语义以及零匹配、变体错配、跨样本复用 `execution_id`、shard 内重复记录、缺版本（shard 与 sample 两级）、跳过必测、自报清理、四种业务×清理组合、正确标题+空列表、列表乱序、旧帧、错误安装来源、A 摘要配 B 记录、超时覆盖与正确保留对照、旧工程冒充，以及 Cargo 输出解析器对 0/1/11 passed 的区分。自测在编写过程中还真实抓出了本批初版 `ui` 检查误嵌套在 `if evidence` 内的分支 bug，证明错误对照能捕获测试自身漏检（KTD5 正对照）。
- **接线**：`tests/workflow_checks.sh` 新增静态断言检查 `VARIANT_TESTS`、`--exact`、`external_observation` 接线；`scripts/test-plugin-development.sh` 把 `target/debug` 放到 PATH 最前（保证 Forge `nvim-pilot` 查找使用同一候选二进制而非 PATH 上旧版）、JUnit 门禁纳入 `tests/integration/test_scaffold_basic.py`、Rust 目标加入 `--test resources_cli`、末尾运行 `python3 tests/accept_cockpit.py --self-test`。静态 `workflow_checks.sh` 与 `release_checks.sh` 均通过。

#### B-MARK-1（宽松 `marker` 与 `verdict` 验收语义落差 —— 工具契约明确，验收端必须独立精确核对）

- **事实与分类**：`cockpit.rs:637` `marker_in_value` 对快照任意字符串字段做子串匹配并递归数组/对象，文件内单测明确测试该行为。按计划 U4 指示，这归为验收盲点而非接口缺陷。
- **独立实测（J2，真实生成工程，同一实验依次执行）**：
  - 标题改为 `JointV20`、请求 `marker="JointV2"`：工具 `verdict="passed"`，`probe.snapshot.title="JointV20"`，精确 `title == "JointV2"` 为假。
  - 标题改为 `WrongTitle`、items 中放入 `"JointV2"`：工具 `verdict="passed"`，递归列表子串命中。
  - 标题精确为 `JointV2`、源码 `items = {}`：工具 `verdict="passed"`，`first_business_diff` 在 `items` 给出首差（预期 `["One","Two","Three"]`，实际 `[]`）。
- **责任边界**：验收调用方不能用 `verdict` 替代 R9 的精确字段与列表顺序核对；`skills/shared/managed-development.md` 中 `marker is checked ... on the new generation` 未说明是递归子串（见第 5 节受影响入口）。

#### B-BATCH-1（批次摘要与执行版本证据错配不被工具自检发现 —— J11/AE12）

- **实测**：独立 Rust 复算 `batch_digest`（含排序、排除 `.git/.lux/node_modules/target`/软链接、`相对路径 + NUL + 内容 + \n` 的精确字节布局与 `bytes.len()+data.len()` 检查点）在稳定 A 与稳定 B 基线上与工具输出完全一致，且 A→B→A 字节恢复时摘要与 Cockpit `revision` 均精确回到稳定值。随后在沙箱内包装 `cockpit.reload`，确保在 Rust 算完摘要之后、Cockpit 读模块之前以 `os.rename` 原子替换 `managed.lua`（测试端确认 `_G.__j11_swapped == true`，时序变体确认命中而非猜测）：
  - 实际执行模块来源文件 sha256 = B 文件 sha、`probe.snapshot.title = "JointBatchB"`、`run.status = "ok"`、`evidence.revision == rev_B_stable`（≠ `rev_A`）。
  - 工具 `outcome.batch_digest`（与 `evidence.batch_digest`）= 稳定 A 的 `batch_digest`（`82d601ec...`），而当前磁盘 B 的摘要 = `84fe1ecf...`；工具 `verdict = "passed"`，`reasons = []`，`explicit_rejection = false`。
- **其它精确核对**：改普通 `README.md` 后 `batch_digest` 变化且等于独立复算值，而 `evidence.revision` 不变（`revision` 只覆盖声明模块）；`node_modules` 内 4096 字节文件对两个摘要均无影响。J13 排除目录 6000 个文件同样不计入 5000 上限。
- **责任边界与分类**：按 U9/J11 说明，跨进程摘要采集与模块加载之间不存在事务锁承诺，并发写入本身超出既有保证；归为证据错配验收盲点（不能拼接不同批次证据声称一次通过，R14）。验收方应以“执行后磁盘摘要/加载文件 sha 与声明模块 revision 各自对应稳定基线”为判据，而非只看 `batch_digest` 非空与 `verdict`。本测试已把 mismatch 精确捕获并记录。

#### B-TPL-INSTALL-1（Lux 安装布局包含未声明源码文件的事实澄清）

- **事实**：`lux.toml.j2` 的 `[build.modules]` 只有 `<ns>`、`<ns>.config`、`<ns>.health` 三项；Forge `build.py` 的 `build_source_archive` 把 `lua/` 下所有 runtime 文件（含未声明的 `<ns>/managed.lua`）打进源码 tar.gz，Lux `install-rockspec` 解包后 `managed.lua` 物理存在于 `<rock>/src/` 且 `lx path lua` 指向该 `src/`。
- **结论**：按计划 AE6“安装树缺少未声明的开发模块不构成失败”及 KTD4“不能用开发入口作为安装探针”，本批核验只对三个声明模块逐一验证“实际来源路径在隔离安装树内且 sha256 等于最终源码文件”并验证 `<ns>.status()`/`<ns>.setup({enabled=false})` 公共行为与 `package.loaded["<ns>.managed"] == nil`（运行探针不依赖开发模块）。J1 证据记录 `dev_module_present_in_unpackaged_src = true` 作为事实观察，不把它当作失败或新增打包规则。AE6 三类错误对照（旧包路径前置、源码目录回退前置、同路径错误 sha）均被独立安装核对器拒绝。

### 2.3 环境阻塞

- **E-1（本机授权与跨平台矩阵缺口）**：本机 `NVIM_PILOT_CP24_AUTHORIZED` 未设置且非固定授权环境，CP24 样本在本批 runner 中记为 `blocked`（`command=[]`，未执行测试），因此本机全量 PR 汇总 `ok=false`（`passed: 70, blocked: 1`），这是按设计阻止未授权放行。旧可靠性计划要求的 Linux 与 macOS 双平台 Nightly 各 10 次重复、PR 3 次重复、最低 0.11.3/stable 矩阵、授权固定环境 CP24 三次独立记录及远端 CI 状态均未在本机完成，不能据此放行跨平台发布。
- **E-2（Nix 缺席）**：本机 `PATH` 中无 `nix`，未跑 Nix flake 构建/`nix develop` 测试（与复核报告记录一致）。原生与 Rust 测试直接使用本机 Neovim 0.13.0、Lux 0.55.10、uv 0.6.9。
- **E-3（外网 Git 克隆与 libgit2 波动；部分写入契约）**：本机首次在无预置 `.lux` 的生成工程上执行 `nvim-pilot sync`，Lux 用 libgit2 克隆 `mini.nvim` 报 `error receiving data from socket: Broken pipe`，回退下载 `mini-nvim-v0.18.0-1.src.rock` 在 luarocks.org 返回 404，73s 后 `sync` 退出 1；同时写入 `lux.lock` 与部分 `.lux` 树（`partial_writes.lock_written=true`，`partial_writes_preserved` warning）。同一工程第二次 `sync` 6s 成功（`lock_changed` 进一步变化）。对比系统 `/usr/bin/git clone --depth 1` 仅 1.7s 成功，指向 libgit2 传输在该网络下不稳定。为避免把网络波动混入对抗断言，本批测试驱动对 basic 工程使用仓库根已锁定 `lux.lock` 与已安装 `.lux`（相同 `mini-nvim v0.18.0` 源与约束）作为离线种子，实测 `sync` 3.2s 成功（重写 lock 无需联网）、`test --suite all` 0.34s 通过。TUI 所需 Git-only `morph.nvim` 使用系统 git 浅克隆固定 tag `v0.2.4`（commit `3d3d5ca1dfa52f3bad8cb90c18eb1c2c6baca6ba`）后注入 runtimepath，smoke 通过。
- **E-4（长 TMPDIR 超时的根因与边界已查明；超时启动残留）**：计划与复核报告中的“长临时路径超时待查”已由本批探针精确定位到 Unix domain socket 路径长度上限。macOS `sockaddr_un.sun_path` 为 104 字节（含结尾 NUL 则最大路径字符串 103 字节），而沙箱 `rpc.sock` 路径字节数 = `canonical(TMPDIR)` 字节数 + 42 字节固定后缀（`/nmcp-501/nvim-pilot-dbg-<id>/rpc.sock`）。在保持候选、工程与参数不变、只改 `TMPDIR` 长度的实测中：
  - `TMPDIR` 42 字节（`rpc.sock` **84** 字节）：0.53s 启动 `ready`，销毁后子进程与目录外部核验消失。
  - `TMPDIR` 61 字节（`rpc.sock` **103** 字节）：0.46s 启动 `ready`（边界内最大值通过）。
  - `TMPDIR` 62 字节（`rpc.sock` **104** 字节）：30.28s 报 `response timeout`（调用方 MCP 客户端 `McpSession.call_response` 固定 30s 超时，早于服务端 `startup_timeout_ms=60000` 自身的 60s 启动超时）；30.30s 时刻外部观察发现 Neovim 子进程已 spawn 且存活、私有沙箱目录已创建，但 RPC socket 未可用；随后调用方 `session.close()` 杀掉并回收 MCP 服务端后 300ms，子 Neovim PID 仍存活、目录仍在；外层驱动只对命令行确认包含该唯一 TMPDIR 的进程执行 SIGKILL 并删除目录后，残留进程归零、TMPDIR 删除完成。
  - `TMPDIR` 78 字节（`rpc.sock` **120** 字节）：同样 30.28s `response timeout`、子进程与目录在服务断开后续存、外层兜底清理成功。
  - 结论：根因是 `TMPDIR` 过长使监听路径越过 103 字节字符串上限（第 104 字节起失败）；同时确认启动卡死/超时路径在服务端被强杀后遗留孤儿 Neovim 与私有目录，不能靠“调用方收到 timeout”推断资源已回收。测试 runner 与样本构造须保持短 TMPDIR 根。
- **E-5（TUI smoke 执行阶段要求）**：用 `nvim -c "luafile tests/smoke.lua" -c "qa!"` 调用 TUI smoke 会在 `VimEnter` 前执行（实测 `vim.v.vim_did_enter == 0`），morph `when_buffer_ready` 把挂载推迟到 `VimEnter` 后 `qa!` 立即退出，报 `title missing`/`count missing`；改回 Forge 官方 `test_runner.py` 的 `-l tests/smoke.lua` 方式（`--cmd`/`-c` 只做 rtp 注入，`-l` 在 `VimEnter` 后执行）后通过。这属于调用方式约束记录（模板 `tests_minimal_init.lua.j2` 也会重置早期 `--cmd` 设置的 runtimepath，外部 morph 应在 init 后经 `-c` 注入或用 `.lux` 提供）。

### 2.4 契约歧义与边界观察

- **Q-TOML-1（`nvim-pilot.toml` 的 TOML 解析器范围）**：`src/server/debug/sandbox.rs:1297` 的手写逐行解析器与 Python `tomllib` 存在双向分歧（J12 实测）：
  - `[dev]` 中写两行 `trigger = ...`：`tomllib` 抛 `TOMLDecodeError`，Pilot 接受并取最后一个值。实测最终创建出的实验 `trigger="editor"`（原本先写的 `"agent"` 被静默覆盖为编辑器自动重载）。
  - 重复 `[targets.<ns>]` 表头：`tomllib` 拒绝，Pilot 通过 `entry(...).or_default()` 合并接受。
  - 合法的跨行字符串数组 `modules = [\n ... \n]`：`tomllib` 接受，Pilot 因单行不以 `]` 结尾报 `expected an array of strings` 拒绝。
  - 其余显式子集规则（单双引号转义、禁数组表 `[[...]]`、未知字段拒绝、`schema_version` 缺省为 1 且非 1 拒绝、`root` 相对且不逃逸）均一致且拒绝零写入、零实验。责任边界：`sandbox.rs` 解析器与模板/文档声明的 `nvim-pilot.toml` TOML 语义范围；可选语义为“在文档中明确声明子集并拒绝重复键”或“改用完整 TOML 解析并统一错误”。
- **Q-LOCK-1（并发拒绝的错误码与锁粒度）**：`cockpit.rs:1448` 在 `action == "iterate"` 前对实验 `handle.inner.try_lock()`（实验级互斥）加锁，抢锁失败直接返回 `target_busy: another operation is already running for this experiment`。J10 实测慢 setup 已确认运行中时并发发送同 ID 与异 ID 请求，两者收到完全相同的 `target_busy` 文案与 `error_type`，工具 docstring/Skill 提到的 `request_in_progress` 在此入口不可达（仅 `CockpitRegistry` 单元层可触发）；且锁粒度是整个实验而非单个 target，同实验不同 target 并发 `iterate` 也会互斥为 `target_busy`。正面观察：原慢请求独立完成后 `verdict="passed"`、状态 `active`，竞争请求零覆盖；只读查询不在该 `iterate` 分支的 try_lock 中。维护者需明确 J10 表“区分同 ID 进行中与其他 ID 忙碌”是要求 MCP 可区分（则需改外层锁映射）还是仅登记层内部区分（则文档需说明）。
- **Q-COMMIT-LINK-1（已提交但 eval 等待超时的首记录内容）**：J10 实测 `timeout_ms=150`（`eval_timeout` 下限 500ms）提交 1300ms 慢 setup：首次返回 `verdict="failed", reason="cockpit_eval_failed", evidence.run_id=null, run=null`，failure message 明确 `"Timeout: no answer within 500 ms; the Lua code may still be running in Neovim and was not retried"`。稍后原 run 在 Neovim 完成，经 `status` 找到 `last_run_id=2`（初值 1）并 `action:"run"` 查到 `status="ok", generation=2, revision=...`。重发同 ID 同参返回 `deduplicated=true` 的原始首次超时（未被迟到成功覆盖），`last_run_id` 保持 2（无第二次执行）；迟到终态与首次超时分别可查。未闭环点：`failed_outcome` 把 `runs_after` 写成 `pre_runs_count` 且不事后查询找回已创建的 `run_id`，仅凭该存储的 `iterate` 记录无法把它关联到后来的 run 2；调用方需按 Skill 指引额外做只读 `status`/`run` 查询。可视为满足 AE11 的分离保留要求但首条 iterate 记录自描述不完整，交维护者决定是否补事后关联。
- **Q-SYMLINK-1（`run_init` 对工程内部软链接模块的分类）**：`scaffold.py:705` 的 `ensure_within_root` 返回已解析路径使后续 `dest.is_symlink()` 失效；指向工程内同内容普通文件的 `lua/link_basic/managed.lua` 软链接在 `init` 中报告 `unchanged` 并保持软链接，不报 `path_type_conflict`。因 `ensure_within_root` 限制仍在 `root` 内，未发生越界读写；但 `precheck`（Cockpit `symlink_escape`/`shadowed` 逻辑）与 Forge 对软链接文件的口径可能不同，交维护者确认是否要把“软链接路径”视为类型冲突。
- **Q-REG-TTL（`CockpitRegistry` TTL 起算点）**：`prune_locked` 用 `record.created.elapsed() >= self.ttl`（创建时刻而非 `complete` 完成时刻）。实测 `ttl=60ms`，begin 后等 45ms 才 `complete`，再等 25ms（完成仅 25ms）即报 `request_expired`，与 `cockpit.rs:32` 注释“How long completed iteration records remain available ... before returning explicit expired”的字面起算点不一致。`in_progress` 记录超 TTL 也会移入 `expired` 使后续同键 `begin` 返回 `request_expired`（拒绝二次并发执行，方向安全；迟到 `complete` 不会复活记录）。`ITERATION_RECORD_TTL` 常量实测为 1800s。
- **Q-RUNS-OBS（Cockpit `runs` 小契约观察）**：`test_runs.lua` 新增用例确认：① `runs.count()` 计入 running 记录，100 完成 + 1 running 时 `status.runs.count` 短暂为 101（`iterate` 的 `runs_count` 判断用 `>` 上界所以不会误报单提交）；② 某 target 的全部 run 被其它 target 挤出历史后，`runs.last_for(target)` 仍返回已淘汰的 `run_id`（`status.targets.last_run_id` 会指向 `runs.get` 为 `found=false` 的编号，多 target 共享 100 条历史且某 target 长期无新运行时可见）；③ `runs.finish` 对已终态记录再次调用会覆盖 `status`（77-79 行的 `if` 是死代码，下一行无条件赋值）。计划 U3 单 target 热重载场景不受影响，列为低优先级契约观察。
- **Q-STATUS-RUNNING-FIELD（无效证据字段）**：`cockpit.rs:432` `COCKPIT_STATUS_LUA` 读 `status.targets[name].running_run_id` 赋给 `out.target_running_run_id`，但 `lua/nvim-pilot/cockpit/init.lua` 的 `status()` target 表未输出 `running_run_id`，因此该字段恒为 null（在途判断测试须改用 `runs.get(last_run_id).status == "running"`）。影响低，属未填充证据字段。
- **字段命名对照（KTD4 清单核对）**：`ProjectNames.entry_module` 在 Forge `naming.py:101` 取值为 `namespace`（如 `joint_hyphen`），而受管 `nvim-pilot.toml` 的 `entry` 是 `{{ namespace }}.managed`（`joint_hyphen.managed`），运行时 Lux 清单入口又是 `<namespace>`（`lua/<namespace>/init.lua`）。三者命名相近但含义不同，本批同源驱动已分别核对：开发探针用 `<ns>.managed`、安装探针用 Lux 声明的 `<ns>` 等模块，避免拿开发入口当安装探针。

---

## 3. J1–J15 与 AE1–AE13 独立执行记录

### 3.1 J1–J15 执行矩阵

分母口径：每个列明变体在本机 macOS + Neovim 0.13.0 独立执行至少一次（共 J1–J15 全部编号；其中 J5 含 AB/BA 两个启动顺序变体、J8 含 3 个回滚/写入模式变体、J9 含 6 种中断方式变体、J10 含 4 个请求边界变体、J12 含 12 个 TOML 子变体与覆盖/默认值正向组、J15 含 8 个来源子变体）。所有最终通过样本均在临时根删除前断言外部 PID 消失与私有目录消失（测试内 `assert!`），下表清理列记录该外部核验；服务自报清理列如适用单独列出。

| J 编号 | 变体与样本来源（每工程仅生成一次） | 预期与实际业务值（精确核对） | 工具判定 vs 独立核对（首差） | 运行/代次/版本与来源证据 | 清理（服务自报 / 外部观察） |
|---|---|---|---|---|---|
| J1 | `cli-link-agent`；CLI `new joint-j1.nvim --template basic --managed` 生成一次；CLI `dev --managed --source link` | 默认模板初值 `selected=1,title="joint-j1.nvim"` 对照通过；设第二项后 `selected=2` 读回确认；JointV2、语法错修复后 JointV2、setup 恢复后修复为 JointV3 的最终快照 `{ready:true,title:"JointV3",selected:2,items:["One","Two","Three"],resources:3}` 与干净 Neovim 冷启动（重放 selected=2）完全相等 | 正常步骤工具 `passed` 且精确匹配；语法错 `precheck_failed`；setup 失败工具 `failed`/`recovered_old_revision`，独立快照唯一首差 `items: expected ["One","Two","Three"] != []`（D-TPL-1） | 每次合法提交 `runs_after=runs_before+1`、`old_generation_active=false`；运行时加载 `joint_j1` 路径 canonical 等于宿主工程文件且 sha 匹配最终源注释；构建全部 9 阶段（validate/sync/tests/check/source_tag/rockspec/source_archive/verify_install/artifacts）`passed`；隔离 Lux tree 三个声明模块路径在树内且 sha 与最终源码一致 | `destroy` 自报 `process_reaped/directory_removed=true`；外部 PID 死亡、`sandbox_dirs` 为空 |
| J2 | `mcp-link-agent`；`joint-j2.nvim`；MCP `project` init plan/apply → `debug_sandbox` plan/create | 初始默认 selected=1 → 设 2；最终 `JointFixed` 快照完整精确匹配、冷启动一致；构建 + 隔离安装声明模块 sha/路径核对通过 | AE7 三类宽松 marker 工具均 `passed` 而精确 oracle 拒绝（B-MARK-1）；AE3 失败响应传输层丢弃后：`status`/`run` 查到 `recovered` 原 run，重发原请求 `deduplicated=true` 返回原失败、同 ID 改参 `request_conflict`；修复磁盘后重发旧 ID 仍返回原失败且内存快照仍为 `JointV2`（不加载修复），新 ID 才加载 `JointFixed` | `runs.count` 在每次拒绝与重放后不变（精确计数比较），`evidence.run_id` 与原记录一致；`loaded sha` 与 `init.lua` 注释 sha 一致；隔离安装探针用 `<ns>` 而非 `<ns>.managed` | 服务端 `cleanup` 双 true；外部 PID/目录消失、`list_experiments` 空 |
| J3 | `mcp-copy-agent`；`joint-j3.nvim`；`plugin_source=copy` | 宿主改 `HostMarker` 后 200ms 内私有快照仍为初值且 `last_run_id` 不变；私有副本改 `CopyMarker` 显式提交后快照精确匹配；销毁前保存私有源冷验 title `CopyMarker`；重建 copy 读取宿主 `HostMarker`，宿主冷验 `HostMarker` | 工具 `passed` 与精确快照一致；`debug.getinfo` 入口 canonical 路径在私有 copy 根内、宿主磁盘 sha 保持宿主版本 | 私有 copy root 位于 `private_root` 内且 != 宿主 canonical 根 | 两次实验 destroy 自报通过；外部 PID/目录消失 |
| J4 | `mcp-link-editor`；`joint-j4.nvim`；TOML `trigger="editor"`；预声明版本字段入口/依赖模块 | 防抖窗口内两次保存只产生 1 次 auto run（`last_run_id` 增量恰 1）且读 A2/A2；跨窗口先存入口 B → 快照 `entry_version="B", dep_version="A2"`（混合但语法正确），再存依赖 B → `B/B`；慢重载中 3 次保存后总运行增量恰 2（1 慢 run + 1 合并补排），最终 `Slow1`/`D3`、`selected=2` | AE9 混合 B/A2 时：工具 `iterate` 因 title 命中 `JointB` 返回 `verdict="passed"`、`reasons=[]`；独立模块版本核对报告 `entry_version != dep_version`（混合版本） | 每次核对 `runs` 与 `last_run_id`；`generation` 递增；快照字段含 `entry_version/dep_version` | 自报双 true；外部 PID/目录消失 |
| J5 | 两个独立 MCP 会话，`same-name.nvim`（同末段目录、同 namespace `same_name`、同目标名、同请求 ID `shared-req-id`），启动顺序 `AB` 与 `BA` 两个变体 | 双方各见 `AlphaOne`/`BetaTwo` 与自身模块 sha，加载 canonical 路径各在自身工程根；同请求 ID 双方均 `passed` 且互不串；销毁甲后乙下一次编辑 `BetaThree` 仍 `passed` | 跨会话传对方相同字符串 `experiment_id`（两边都是 `exp-0001`）在会话 A 解析到 A 自己的 root（会话局部编号）；传入仅 A 存在的编号在会话 B 拒绝 status 与 iterate | 会话 A、B 服务端 PID 与实验 PID 均不同；`target.root` 分别为各自 canonical 工程根 | 每次 destroy 外部 PID/目录核验通过；最终 `sandbox_dirs` 空 |
| J6 | `mcp-link-agent`；`joint-cap.nvim`；默认 Cockpit `max_completed=100` 历史 | 含初始 setup 完成数到 99/100/101 时 `runs.count` 分别为 99/100/100；第 101 完成 run 时 `run_id` 恰 +1、业务 `_G.__j6_setup_effects` 每次提交恰 +1、Cockpit `runs.get(1)` `found=false` 而最新 `found=true`；保留 100 条后重发同请求 `deduplicated=true`，run 与业务副作用均不再增加 | 工具 `verdict` 与精确业务计数全部一致 | 记录 99/100/101 checkpoints 的 `last_run_id/effects`（99/99、100/100、101/100 计数封顶）；总耗时 12s（远小于 1800s TTL） | 自报双 true；外部 PID/目录消失 |
| J7 | 同一 `joint-cap.nvim` 实验连续至 257 个唯一 iterate 请求 + 重放；默认 `CockpitRegistry max_records=256` | 255、256 时重发最早 `cap-req-1` 均 `deduplicated=true` 且 run_id 与首次一致、零副作用；257 后重发 `cap-req-1` 明确 `request_expired`（两次重发均拒绝），业务效果计数与 `last_run_id` 不变；最新请求重放去重，新 ID 执行一次成功 | 默认容量重放/过期/新 ID 行为符合契约；登记层缩小 `max_records` 加速但保持 4096 上限的 4095/4096 拒绝与 4097 溢出重执行反例另见 D-REG-1（不抵扣默认容量真实样本） | 请求级 `deduplicated`、`evidence.run_id` 与外部业务计数三列核对 | 自报双 true；外部 PID/目录消失 |
| J8 | `mcp-link-agent` + Forge `init`；`joint-j8.nvim`；3 变体：`normal`、`rollback_untouched`、`rollback_user_adopted` | 删除 `managed.lua` 后缺文件 `iterate` 为 `precheck_failed`（`reason_code=missing_file`）、旧代 `generation` 不变、旧 `J8BaseTitle` 业务快照可读；Python 子进程在 `write_new` 写完后以文件屏障确定性暂停：此时磁盘 sha == 模板 sha，沙箱内仍跑旧代旧标题（agent 模式未提交不热载） | 正常路径释放后 init 成功、装载模块 sha == 恢复文件 sha 且新迭代 `passed`；未触碰回滚后 `managed.lua` 被删除、旧代仍活，CLI `init` 重试恢复后新请求 `passed`；用户接手修改回滚时 `managed.lua` 用户字节精确保留，新请求加载的模块 sha == 用户存活文件 sha | 同步点用屏障文件而非固定 sleep 猜顺序（超时保护 30s）；`module_identity` sha 与磁盘/用户文件 sha 核对 | 各变体 destroy 自报通过；外部 PID/目录消失 |
| J9 | 同名 `same-name.nvim` 甲/乙不同标记；6 变体：`explicit_destroy`、`cli_eof`、`cli_sigint`、`mcp_eof`、`mcp_sigkill_idle`、`mcp_sigkill_inflight` | 显式销毁、CLI EOF、CLI SIGINT、MCP 客户端 stdin EOF：首次外部观察全部 `child_alive=false, dir_exists=false`，服务端退出码 0（CLI 发 `event:"destroyed"` 清理双 true）；MCP SIGKILL 空闲与在途（在途先经外部 rpc 确认 `run.status="running"`）首次观察均 `child_alive=true, dir_exists=true`（子进程存活与目录残留，不假设退出钩子执行） | 甲宿主被 SIGKILL 后乙立即下一次编辑均 `passed`；旧甲孤儿按归属回收后全新实例打开甲，读取的磁盘标题恰为各自最后保存值（空闲/其它为 `MarkAlphaA`，在途已落盘编辑为 `MarkAlphaPending`），A `nvim-pilot.toml` sha 全程不变，不接管乙 | SIGKILL 存活子进程存在时 `list_orphans` `reclaimable=false`（沿基线契约）；只杀确认归属子 PID 后 `cleanup_orphan` 返回 `status=cleaned, directory_removed=true, processes_verified_exited=true` | 服务自报与外部首次观察两列分开记录；SIGKILL 变体外层兜底回收另列，最终所有模式 PID/目录与 `sandbox_dirs` 外部清零，乙存活对照通过 |
| J10 | 4 个独立变体（各自独立 `ForgeLab` 生成工程）：`stale-baseline`、`target-busy-vs-same-id`、`submitted-timeout-late`（AE11）、`completed-response-dropped` | 过期基线 `stale_baseline` 且 `last_run_id` 零变化；`abort` 后同 ID 换新基线成功。慢 run 确认在途后并发同 ID/异 ID 均得外层 `target_busy`（Q-LOCK-1），原慢 run 最终 `passed`。提交后超时：首次 `failed/cockpit_eval_failed`、`run_id=null`；迟到 run 2 以 `ok` 完成；重发 `deduplicated=true` 仍返回首次超时且 `last_run_id` 不变（首次超时未被迟到成功覆盖，业务零重复）。完成后传输层丢响应：服务端 `run` 为 `ok`，重发返回同一 `run_id`，改参 `request_conflict` | 业务执行、版本归属与调用方所见结果三列分别记录（详见各 evidence JSON） | 精确核对 `last_run_id`、`runs.count`、`run` 记录 | 各自 destroy 自报通过；外部 PID/目录消失 |
| J11 | `mcp-link-agent`；`joint-j11.nvim`；摘要后 `reload` 前确定性原子替换 | 独立 `batch_digest` 复算与稳定 A/A、B/B、A 还原摘要及 `revision` 完全一致；AE12 swap 后工具 `passed`、实际执行 B（sha/revision/标题均为 B）但工具 `batch_digest` 是 A；独立核对报告 mismatch | 工具未拒绝、证据错配由独立核对检出（B-BATCH-1）；README 改动只改 `batch_digest` 不改 `revision`；`node_modules` 忽略 | 各阶段记录 `batch_digest`、`revision`、加载文件 sha 与路径 | 自报双 true；外部 PID/目录消失 |
| J12 | `forge_mcp` + 真实 MCP 实验；`joint-j12.nvim`（预览/计划失败/应用/恢复在同一工程，配置最终逐字节恢复） | 模板默认与 `tomllib`、Pilot plan、create、实际 agent 行为一致；缺 `trigger` 默认 agent 且外部写盘不重载；显式参数 `trigger=editor` 覆盖 TOML 且真实 `BufWritePost` 触发 `auto` run；`modules` 参数替换而非合并；多目标无名拒绝、指定 `name` 只加载选定目标；`schema_version` 缺省 1 可创建、为 2 拒绝；10 个错误/分歧子用例逐个核对 | 拒绝场景全部零新实验（`list_experiments` 空）且工程文件 sha 快照零变化；重复键/重复表与跨行数组的解析器分歧逐项记录（Q-TOML-1） | 计划字段、创建结果 `managed` 字段、Lua `status.targets` 三方对照 | 各创建样本 destroy 外部核验通过；结束时配置字节恢复、无残留实验 |
| J13 | `mcp-link-agent`；`joint-j13.nvim`；`payload_files/` 常规文件 + 排序最后的大填充文件 | 文件数 4999 与恰好 5000 均正常提交且 `runs` +1、digest 与独立复算相等；5001 拒绝 `batch_unavailable` 且零新 run、标题不变；仅移除超额填充后新 ID 成功。32 MiB 检查长度减 1 与恰好相等均通过（含恰好相等时工具 digest 与复算一致）、超出一字节拒绝 `batch_unavailable` 且 `last_run_id` 不变；移除大文件后新 ID 成功；`node_modules` 6000 文件不计入且通过 | 边界拒绝原因与零重载均精确核验；未超限时正常提交 | 每阶段 `last_run_id` 与 `runs` 计数、文件计数精确核对 | 自报双 true；外部 PID/目录消失 |
| J14 | 从 git 提交 `50def55897536a7e086b75779db33c09f2c463e8` 用 `git archive` 导出历史 Forge 源码并在子进程断言 `nvim_forge.__file__` 来自该目录，用历史 `run_new` 生成旧 basic（无 `variant`、无 `nvim-pilot.toml`、无 `managed.lua`）；固定副本升级 | 预览目录快照不变；应用后用户 `nvim-pilot.toml`/`init.lua`/`README.md` 逐字节保留；`.nvim-forge.json` `variant=managed`、names 保留；`README.md` 出现在 `migration_differences`；二次 init 零差异；原生 `test --suite all` `passed`；自定义 `trigger="editor"` 实际 1 次保存触发 1 次 `auto` run 且装载路径/ sha 对应 | 升级兼容差异显式报告；实际触发行为与加载路径经 `debug.getinfo`/`snapshot` 核对而非只读配置 | 记录来源提交、generator、origin 未改动 sha、最终模块来源 canonical 与 sha | 自报双 true；外部 PID/目录消失、origin 样本摘要不变 |
| J15 | 独立私有 `XDG_DATA_HOME` 下真实 pack/install；多组子变体 | ① 全新安装包缺 `.lux` → `kind=installed, preflight_ok=false`、缺 rxlua 错误、CLI `dev` 退出 1、零实验零沙箱目录；移除指针回退 `kind=source` 且实际加载 checkout Cockpit/rx；恢复指针再次失败。② 版本改 `9.9.9-mismatch` 硬拒绝（无回退）；manifest 改坏 JSON 拒绝；安装包补入 rx 后实际从安装包加载 Cockpit 与 `rx.lua`；layout 文件移走时回退源码 checkout；加 `0000-zfake-rxlua@0.0.1` 候选目录后实际加载字典序第一的该候选且 sha 与标记文件一致，移除后恢复原 rx | 拒绝原因、实际选用的包身份与 Lua 文件路径/摘要逐项记录（D-PKG-1 与 R17 事实） | `resource.kind/version/digest` 与 `debug.getinfo`/`package.searchpath`/`sha256` 对照 | 预检/拒绝失败路径断言 `list_experiments` 空与 `sandbox_dirs` 空；其它样本 destroy 外部核验通过 |
| J14+J15 联合 | J14 升级后可兼容工程叠加同名 decoy `plugin_dirs`，再恢复无干扰配置 | decoy 干扰导致 create 拒绝（服务报 `sandbox_start_failed` 且服务自报 `process_reaped/directory_removed=true`），外部 `list_experiments` 空、`sandbox_dirs` 空、用户配置字节与工程 sha 快照不变；移除干扰后同一工程重启，单次保存 `auto` run 增量仍为 1（与无干扰基线相同），装载路径 canonical 与基线一致 | 避免两个单项各自通过但组合漏检（AE13） | 实际触发次数（`run_id` 增量）、`run.trigger`、加载源 canonical 与 sha 逐项比较 | 自报双 true + 外部零实验/零沙箱目录核验 |

### 3.2 AE1–AE13 对照索引

| 验收示例 | 覆盖位置与结论 |
|---|---|
| AE1（预览与应用保留用户配置） | U2 `test_cockpit.py` / `test_scaffold_basic.py` 与 J14 历史升级实测通过；自定义配置启动拒绝由 J12/J14 覆盖 |
| AE2（B 后连续故障对照固定 B，items 空判失败） | U3 原生 `demo_panel` 序列完全保持固定 B 通过；真实模板恢复代 `items` 变空被独立核对判失败（D-TPL-1，产品缺陷单列，工具本轮编辑仍判 `failed`） |
| AE3（失败丢响应后修磁盘再重发旧请求） | J2 实测：返回原失败记录、不加载修复，只有新请求加载修复，运行数与业务状态不变（通过） |
| AE4（两变体复用同一执行记录或零匹配拒绝） | U5 自测 `reused_exec` 与 `zero_match`、变体错配均拒绝；正向非 CP24 70/70 样本通过（通过） |
| AE5（init 回滚保留用户接手文件，重试前列剩余差异） | U2 真实 `run_init` 2 位置×3 干预共 6 组通过；原地编辑保持 inode、替换文件为新 inode 均验证，未解决残留元数据前重试被零写入拒绝（通过） |
| AE6（安装态版本交接失败检测与未声明 dev 模块） | J1 声明运行时模块 sha/路径/行为与最终源码一致且未加载 dev 模块；三类错误对照（旧包路径、源码回退、错 sha）均被核对器拒绝；安装包补入 rx 后实测可用，全新未补 rx 安装包失败见 D-PKG-1 |
| AE7（`JointV20`/列表含/旧代命中不算成功） | `JointV20` 与列表含两种工具宽松 `passed` 被独立精确断言判为验收盲点（B-MARK-1）；旧代命中由 `run.status != ok`/`recovered_old_revision` 挡住（工具判 `failed`）；正确标题+空列表由独立 `items` 比较拒绝 |
| AE8（100 条完成后新 run 与副作用各一次、重发不增） | J6 在 99/100/101 边界实测通过；`test_runs.lua` 补单元边界 |
| AE9（入口 B 依赖 A 混合报告，写完 B/B） | J4 实测工具对 B 标题 `passed` 而独立版本核对报告混合（B/A2），补齐后 B/B（验收器独立检查生效；工具无混合检测，记 B-MARK/B-BATCH 类盲点） |
| AE10（同名工程中断甲，乙不受影响，重开甲读最后保存源） | J9 六种中断方式实测全部满足：乙在甲中断后继续下一次编辑，甲重开只读各自最后保存磁盘源，甲工程配置字节不变（通过） |
| AE11（等待超时后原 run 完成，首次超时与最终结果分别保留，重发不增） | J10 实测首次超时记录被保留（重发 `deduplicated=true` 返回首次失败）且迟到终态 run 2 `ok` 可查询、无第二次执行；首记录 `run_id=null` 链接缺口单列 Q-COMMIT-LINK-1 |
| AE12（摘要 A 后文件换 B 不能声称 A 生效） | J11 确认时序命中后实测 B 生效、revision=B，工具记录 A 摘要且判 `passed`；本批独立核对拒绝拼接通过（工具/证据边界列 B-BATCH-1） |
| AE13（自定义触发、同名插件、升级后核对字节/行为/路径） | J14 用户配置字节保留+自定义 editor 触发行为实测通过；J15 同名插件/包来源逐项核对；J14+J15 联合验证通过 |

### 3.3 KTD5 错误对照汇总（“证明测试能失败”）

| 被保护的正向断言 | 只改该观察值的错误对照 | 检出结果 |
|---|---|---|
| 安装模块来源在隔离树内且 sha 匹配最终源 | (a) 在 `lua_path` 前置旧包目录（旧 `init.lua`）；(b) 前置工程源码 `lua/` 目录（源码回退）；(c) 路径正确但期望 sha 改错 | 三个对照全部被 `verify_installed_module` 拒绝（分别命中 `source_path` 或 `source_sha256` 首差），J1 正向通过有效 |
| 快照业务字段精确匹配（非子串/非空表替代） | `JointV20`、列表项含 marker、title 对但 items 空、items 顺序颠倒 | 精确比较器全部给出非空首差（`title` 或 `items`/`items.length`）；J2 与 U5 自测确认 |
| 跨模块批次一致（非混合版本） | 先只保存入口 B 使 entry=B/dep=A2，其余条件与正向 B/B 完全相同 | 独立 `entry_version != dep_version` 检出混合（J4），即使工具 `verdict=passed` 也不影响验收判定 |
| 批次摘要与执行版本一致（J11） | 确定时序原子替换使磁盘 B、工具摘要 A | 独立比较 `batch_digest` vs 执行后磁盘摘要检出不相等（正向稳定 A/A、B/B 相等） |
| 回滚只撤销 Forge 未触碰部分 | 在 `write_new` 与 `write_replace` 后对用户文件原地改写或换 inode 替换，再注入失败 | 若回滚误删/覆盖用户文件，测试的用户字节与 inode 断言会失败；实测未触碰全恢复、用户文件全保留（正反向分离） |
| 历史旧工程来源真实性 | 断言子进程导入的 `nvim_forge.__file__` 必须在 `git archive` 导出目录内、旧工程无 `variant`/`nvim-pilot.toml`/`managed.lua` | 若改用手写删文件或加载当前 Forge 即触发断言失败（J14 正向通过） |
| 证据汇总门禁（U5） | 30 个自测中的 25 个反例输入（含正常对照防无条件拒绝） | 全部按预期接受/拒绝；自测过程中真实抓出并修正了本批自写校验器的一处 `ui` 分支缩进错误 |
| 原生快照/回滚表征锁定的已知缺陷 | D-SNAP-1、D-TPL-1、D-REG-1 用精确观测值断言缺陷签名 | 若产品行为改变（例如修复或进一步恶化），测试会立即失败提示复核报告状态，避免把缺陷无声固化为“正常” |

### 3.4 分层执行结果与本机分母

- **Forge**：`uv lock --check`、`ruff check .`、`ruff format --check .`、`ty check src tests` 全通过；`uv run --locked pytest -q` 全量结果 **475 passed, 2 skipped**（408.04s），2 个 skip 均为 `tests/unit/test_bootstrap.py` 中仅针对 Linux x86_64 固定 Lux 资产的校验夹具（与基线相同的平台不适用项，非本批新增）。联合 JUnit 门禁范围内的 Forge 文件零跳过（见下方联合脚本结果）。
- **Cockpit 原生**：`--suite all` 在本批新增后 **90 passed, 0 failed, 0 skipped**（基线 78，新增 12 个用例组/实例；后续 stylua 与全量重跑亦 0 fails）；`--suite smoke` 输出 `smoke: ok`；`stylua --check` 修改过的 Lua 文件通过。
- **Rust 单元**：串行 `cargo test --locked --lib -- --test-threads=1` **573 passed, 0 failed**（165.26s），含新增 5 个 registry 测试（默认容量 255/256/257、4095/4096/4097 溢出、TTL 起算与进行中保护）。`cargo clippy --locked --all-targets --all-features -- -D warnings` 全目标零告警通过，`cargo fmt` 已执行。
- **Rust 集成（独立串行目标）**：`cockpit_faults` **15 passed, 0 failed**（68.42s，含 J6/J7 与 J10）；`cockpit_e2e` **10 passed, 0 failed**（14.51s）；各新增 J 测试首次单独验证全部通过（见 3.1，首次失败与修正记录见 3.6）。
- **CP 证据矩阵（本机 PR mode）**：`python3 tests/accept_cockpit.py --run --mode pr --platform macos --out-dir target/adv-cp-pr-evidence` 在独占构建窗口运行 3m19s：71 个预期样本中 **70 个 `passed`、1 个 `blocked`（CP24）**。汇总核验：
  - 非 CP24 分片用 `validate_reports(..., scenarios=CP01..CP23)` 验证：`ok: true`、`expected_samples=70`、`observed_samples=70`、`status_counts={"passed":70}`、`normal_success_count=70`、`cleanup_failures=[]`、`conflicts=[]`、`wrong_context=[]`、`missing=[]`。
  - 全量 71 样本 `validate_reports`：`ok: false`，`status_counts={"passed":70,"blocked":1}`，`cleanup_failures=[]`、`conflicts=[]`、`wrong_context=[]`、`missing=[]`，`first_failures` 仅含 CP24 一条：`status="blocked"`，`first_failure="CP24 requires NVIM_PILOT_CP24_AUTHORIZED=1 in an authorized fixed environment"`，且 `command=[]`（CP24 未执行）。
  - 自测 `--self-test` **30/30 通过**；`bash tests/workflow_checks.sh` 与 `bash tests/release_checks.sh` 通过。
- **长 TMPDIR 探针外部清理**：所有失败长度样本最终 `remaining_procs_after_fallback=0`、`fallback_tmpdir_removed=true`，测试结束断言探针目录不存在；全局 `ltp-*` 临时目录零残留。
- **官方联合脚本**：`bash scripts/test-plugin-development.sh`（在 J4 测试字符串修正后，于无并发 cargo 的独占窗口完整从头执行）退出码 **0**（`JOINT_EXIT=0`，耗时 7m07s）。各分项实测：
  - Forge 必测 pytest 合并 JUnit 门禁（含新增的 `test_cockpit.py` 全量、`tests/e2e/test_pilot.py`、`tests/integration/test_scaffold_basic.py` 全量）：`junit gate: 41 tests, 0 failures, 0 errors, 0 skipped`（零跳过门禁通过）。
  - 原生 Cockpit：`--suite all` `Fails (0) and Notes (0)`，`--suite smoke` 输出 `smoke: ok`。
  - 6 个 Rust 集成目标串行全部 `ok`（合计 43 项通过、0 失败、0 ignored）：`cockpit_iteration` 11/11（115.51s）、`debug_trace_record` 4/4（4.47s）、`forge_cli` 8/8（9.89s）、`forge_mcp` 7/7（14.89s）、`resources_cli` 5/5（21.94s）、`sandbox_lifecycle` 8/8（166.34s，含 J9 六变体、J14 与长路径探针）。
  - 证据门禁 `--self-test`：`30/30 evidence gate self-tests passed`。
  - 离线 Trace Viewer 验收：`52 passed, 0 failed`。

### 3.5 首次失败保留记录（不以后来通过覆盖首次失败）

按 Verification Contract“首次失败后重跑成功，原批保留首次失败”，本批迭代过程中的首轮失败如实分类保留如下；测试代码错误的修正只改测试侧，未改产品实现。

| 批次/测试 | 首次观察到的失败 | 根因分类 | 后续处理与当前状态 |
|---|---|---|---|
| 探针首次 `nvim-pilot sync`（非测试） | 73s 退出 1，GitHub libgit2 Broken pipe + luarocks `mini-nvim` src.rock 404；留下部分 `lux.lock`/`.lux` | 环境网络/libgit2（E-3），并实测确认 `partial_writes` 显式报告而非零写入 | 第二次原样 `sync` 6s 成功；测试驱动改用根锁定树离线种子避免外网干扰 |
| U2 首轮回滚 6 组 + TUI 组 | 6 组回滚在断言阶段通过但重试仍触发注入异常；TUI 报 `title missing`/`count missing` | 测试侧 monkeypatch 未在重试前撤销；TUI 用 `-c luafile` 在 `VimEnter` 前执行并提前 `qa!`（E-5） | 修正测试后 8/8 与完整 `test_cockpit.py` 9/9 通过；首次失败原因保留于本表 |
| `test_cockpit.py` 后续两轮命名/字面量断言 | `rpc` 路径硬编码 `local_rpc`（实际命名空间 `rpc_demo`）；`names.entry_module` 期望 `<ns>.managed`（实际 `<ns>`） | 测试侧对命名规则与字段语义假设错误 | 按实现事实修正断言后通过，未改 Forge |
| U3 Lua 首轮 | 多语句字符串传给只收表达式的 `child.lua_get`；`M.health` 注入在文件前部被后文 `function M.health()` 覆盖而返回 `ok`；schedule 跨 RPC 边界在旧 scope 仍活跃时先执行使计数为 1；模板标题字面量只替换了初始表一处 | 测试侧 Lua chunk 包装、注入位置与事件循环边界 | 修正为 IIFE 表达式、尾部覆盖 `M.health`、同 Lua turn 内 schedule+reload、替换双引号字面量后 90 例全过 |
| U4 J1 首轮 | 主体全过，最后断言安装树找不到 `<ns>.managed` 失败（实际 Lux rock `src/` 下存在该文件） | Lux 解包布局事实（见 B-TPL-INSTALL-1） | 按 AE6/KTD4 改为核对声明运行时模块与 dev 未加载事实，记录 `dev_module_present_in_unpackaged_src=true`，随后通过 |
| U4 J2 首轮 | `via_lua["sha"]` 为 null | `run_steps` lua 步骤按 chunk 执行，`lua_eval` 代码需 `return` 前缀 | 补 `return` 后通过（13.34s） |
| U4 J3 首轮 | `created.data.managed.source` 为 null | 字段名误写（实际 `target_source`） | 改字段后通过 |
| U6 登记层 4096 测试前两轮 | 第一轮对仍保留的 `id-4098` 调 `unwrap_err` 失败；第二轮保留检查放在 `begin(overflow)` 探测之后，探测本身连带淘汰了 `4098` | 测试侧对固定容量缓存淘汰机制理解偏差 | 把保留检查移到插入探测前并核对 4098/4101，最终 5 项 registry 测试全过；真实 J6/J7 前两次分别因 wrapper 命中 `"return M.snapshot()"` 前缀与裸数字返回值包装导致初值 0，改为 `"\nreturn M\n"` 与 `{count=...}` 表后 13.05s 通过 |
| U7 J4 首轮两轮 | 第一轮混合依赖实际为上一轮 `A2` 而断言写 `A`；第二轮慢保存步骤 5s 超时且伴随 `WARNING: The file has been changed since reading it` | 第一轮测试期望值笔误（实际混合行为已正确发生）；第二轮测试先用 Rust `atomic_write` 改写已打开的 buffer 磁盘文件，触发 Nvim 0.13 `autoread` 与嵌套 `nvim_buf_call`/`vim.wait` 冲突超时 | 修正期望；去掉预写、每次 buffer 写后关闭 buffer、用非阻塞 `send_call` 投递并在同进程收集响应后，J4 9.45s 通过，慢重载补排恰 1 次。首轮超时还发现 Neovim 在超时后于稍晚时刻才处理后续排队的 4 个 RPC（约 5.0s 同时返回），作为超时期间事件阻塞事实记录 |
| U7 J5 首轮 | `id_a == id_b` 均为 `exp-0001` 触发 `assert_ne!` 失败 | 发现会话局部 `experiment_id` 计数语义 | 改测“同字符串编号在各自会话只解析到自身 root”与“仅在对方会话存在的编号被拒绝”，AB/BA 两种顺序通过 |
| U8 长路径探针首轮 | 成功分支探针自建 `TMPDIR` 根未删导致最后存在性断言失败（更早一轮 3 组 CP01 用深层 TMPDIR 前缀全部 30s `response timeout` 并残留子进程） | 测试侧目录清理遗漏 + **长 socket 路径真实边界（E-4）** | 长 TMPDIR 失败的外部证据（子进程存活、目录残留、杀服务端后仍在、外层兜底回收清零）被保留并转化为正式 E-4 探针测试，4 个长度点全部核验通过；早前 `/tmp/cp-*` 测试自建临时根均已清理 |
| U8 J9 首轮 | 编译期字符串注释与类型错误（未运行） | 测试源码书写错误 | 编译后一次运行 6 模式全过（91.45s） |
| U9 J10 首轮两轮 | 第 1 轮在途检查读 `status.targets[].running_run_id` 恒为 nil（Q-STATUS-RUNNING-FIELD）导致 `saw_running=false`；第 2 轮两个竞争者都返回 `target_busy` 而断言期待 `request_in_progress` | 第一轮发现未填充证据字段；第二轮发现外层实验锁遮蔽内部错误码（Q-LOCK-1） | 改用 `runs.get(last_run_id).status=="running"` 精确确认在途；按实测外层锁语义断言并记录 Q-LOCK-1 后 4 变体通过（33.70s） |
| U10 J15 第二轮首轮 | 安装包内 Cockpit 已加载但 `starts_with` 因 `/var` vs `/private/var` 前缀比较失败 | 测试侧路径符号链接规范化不一致 | 两侧统一 Rust `canonicalize` 后比较并补测 layout 损坏回退后通过 |
| U5 首次后台 PR 矩阵（第 1 次尝试） | CP08 尾至 CP12 大量样本在 ~0.9s 快速失败，CP01 前段通过 | **批次受到外部并发 cargo 命令污染**：矩阵后台运行期间前台执行了 `cargo check --tests` 与手动 `cargo test`，抢构建目录锁并改变目标二进制（已用任务停止与进程清理终止该批次，删除未写完的部分证据目录，不计入通过或干净失败分母） | 随后在**独占 cargo 窗口**完整重跑 3m19s 得到干净的 70 passed + 1 CP24 blocked 结果（分母 70/70 与 71 分别如上） |
| 第一次官方联合脚本（`bash scripts/test-plugin-development.sh`） | 3m34s 后 `JOINT_EXIT=101`：前面 Forge JUnit 41 项零跳过与原生 all/smoke 已过，但 `cockpit_iteration` 报 `10 passed, 1 failed`，唯一失败为 J4 Lua 步骤语法错 `ambiguous syntax (function call x new statement) near '('` | 我在 J4 单独通过后做 clippy 清理时，把 `combo` 改为两条相邻 `(function()...end)()` 直接换行拼接（Lua 语法要求显式 `;` 分隔），且改后只跑过 clippy 未重跑 J4 就启动联合脚本（纯测试代码错误，非产品问题） | 该次失败同时遗留 1 个确认归属（PPID=1 且含 `fjl-`）的沙箱 Neovim PID 40651，已在外层核验归属后清理。修复为两条语句间加 `;` 后先单独跑 `cockpit_iteration` 全目标 11/11 通过，再从零完整跑官方联合脚本得到上一条 `JOINT_EXIT=0` 记录 |
| U5 `cargo test --lib` 首轮全量 | 572 passed, 1 failed：`u5_debug_get_environment_reports_server_build_separately`（`startup_exe_digest != current_exe_digest`） | 前台同时并发运行 `cargo test --test cockpit_faults` 触发 `target/debug/nvim-pilot` 重编译，替换了运行中的主程序二进制 | 单独串行复跑该用例 0.46s 通过；随后完全串行重跑全量 `--lib` 573/573 通过 |

开发迭代及失败联合运行中因断言失败/提前退出由 `kill_on_drop` 杀掉 MCP 服务端遗留的孤儿 Neovim（先统计 12 个，后含失败 J4 的 PID 40651 共 **13 个**，全部核实 PPID=1 且命令行带本批 `fjl-*` 与 `nvim-pilot-dbg-` 私有路径参数），已逐一核对归属后用 SIGKILL 清理并复核 `nvim-pilot-dbg-` 进程数为 0；用户自身的 `nvim-pilot --connect auto` 服务进程（PPID 非 1、无测试私有参数）未触碰。

---

## 4. Skills 适配影响评估

按 AGENTS 与计划 Verification Contract 评估，本批未改变命令、权限或默认值，且计划规定“本计划不改变命令、权限或默认值，无需修改已分发 Skill”，因此未修改 `skills/` 文件。但实测发现共享文档 `skills/shared/managed-development.md` 的下列表述与当前产品行为存在落差，后续维护者修复或修订文档时须同步三个内嵌引用它的 Skill 与安装副本：

- 分发链路：`src/skills/catalog.rs:31-32,68,144,214` 用 `include_str!` 把 `skills/shared/managed-development.md` 作为 `references/managed-development.md` 内嵌进 **`nvim-pilot`、`nvim-debug`、`nvim-plugin-dev`** 三个 Skill；`skills/nvim-forge/SKILL.md:178` 也指引读者查阅它；生成工程另有 `docs/managed-development.md`（来自 `docs_managed_development.md.j2`）。
- 具体受影响条目与依据：
  1. **第 4 节 `marker` 与 `Judge only from verdict` / 结果表 `passed` 行**：文档未说明 `marker` 是跨任意字段的递归子串，且 `passed` 不保证精确标题或同批次版本一致（B-MARK-1、B-BATCH-1、J4 混合 B/A2 仍 `passed`）。若维护者采纳验收精确字段建议，需在此补充 `marker` 子串语义及“判通过前还须核对业务精确字段与加载模块来源/sha”的指引，或明确链接到专门的验收断言。
  2. **第 4 节 `request_in_progress` 与 `base_run_id` 后并发说明**：文档写“并发请求返回 `target_busy` 或 `request_in_progress`”，而 MCP `iterate` 外层锁实际总是先返回 `target_busy`（Q-LOCK-1）。若保留外层锁行为，文档宜说明 MCP 上同 ID 进行中也会看到 `target_busy`，不要期待 `request_in_progress`。
  3. **第 4 节结果表 `precheck_failed` → “fix the source; submit a new batch and request_id”**：对大多数语法/预检失败成立（本批多次验证），但对 D-SNAP-1（`snapshot()` 曾返回 `nil/false` 被接受后产生的 `snapshot_failed`）改磁盘无效；若产品修复 D-SNAP-1 则该行恢复普遍成立，否则需提示用 `reason_code` 或 `last_failure.reason_code` 区分。
  4. **第 1 节安装资源指引与第 3 节 `preflight_ok: false` 提示**：文档建议缺运行时资产时用 `resources install` 安装匹配资源，且把 `preflight_ok:false` 的解决方向指向 `lx sync`；但全新 pack/install 的资源包本身不含 `.lux` RxLua（D-PKG-1），仅执行文档命令会让用户落入已安装包缺 rx 且不回退源码 checkout 的状态。修复 D-PKG-1 后此落差自然消除；若产品行为先改，文档需同步说明回退顺序。
  5. **第 7 节 `accept_cockpit.py` 描述**：本批加固后，单个样本用 `--exact` 运行对应 Rust 测试，`--validate-dir` 除原有校验外还强制非空且一致的 `neovim_version`、唯一 `execution_id`、精确 `executed_tests` 匹配与 `external_observation` 来源的清理核验，并在 shard 内拒绝重复 `sample_id`、在未核验 `NVIM_PILOT_CP24_AUTHORIZED=1` 时不运行 CP24 而记 `blocked`（原“identical duplicate sample IDs are deduplicated”仅保留给同 `shard_id` 且内容完全相同的分片重传）。第 7 节建议补一句说明精确测试绑定、外部清理来源字段与 CP24 授权门禁，避免本地维护者误以为无授权运行 `accept_cockpit.py` 会顺带执行 CP24。
  6. **生成工程文档 `docs_managed_development.md.j2` 第 15 行**：声明 `snapshot()` 包含 `items` 字段，但模板恢复代 `items` 为空（D-TPL-1）。修复模板后一致；此外第 23 行“agent 模式一次 managed reload 使部分多文件状态不被观察”在 J8 中的准确含义是“未显式提交 reload 前外部写盘中间态不会自动加载到运行代”，而非磁盘写文件具备跨进程事务锁（本报告 J8 观察与此一致）。
- 安装后复验要求（后续若修改上述 Skill/共享文档）：按 `docs/development/skills.md` 与 `scripts/check-skills-package.sh` 检查内嵌引用一致性；在隔离 `--dir` 下用候选二进制执行 `nvim-pilot skills install --dir <tmp> --force`，核对三个 Skill 的 `references/managed-development.md` 与源文件字节一致；重跑 `python3 tests/accept_cockpit.py --self-test` 与本批受管 J1/J2/J11 对照。

---

## 5. 结论与放行声明

- **审查工作（U1–U3 与承诺-反例映射）：已完成。** 每个模块均从公开承诺反向追踪到实现、失败分支与现有断言，给出了最小反例、正常对照与可推翻观察值；静态疑点均经独立测试复现或证伪（证伪的例子如“scope schedule 守卫泄漏回调”经核查是测试跨 RPC 事件循环交错导致、`Scope:schedule` 守卫本身正确；`run_new` 暂存回滚与 SIGKILL 行为、`_Transaction` 原地/替换归属语义均按实测区分）。
- **联合验证（作为放行意义的矩阵全通过）：未通过，不能据此放行。** 原因明确分列如下：
  1. 确认存在 4 项产品缺陷（D-PKG-1 全新安装资源包受管预检阻断且遮蔽源码回退；D-REG-1 4097 过期集合溢出后请求 ID 静默重执行；D-SNAP-1 `snapshot()` 返回 `nil/false` 判 `ok` 后永久锁死热重载且仍报 `active`；D-TPL-1 模板恢复代丢失 `items`），按计划“产品修复另行决定”本轮未修产品，相关测试以精确表征/独立核对方式保留证据。
  2. 本机无 CP24 授权固定环境，CP24 被核验门禁按契约记为 `blocked`（未执行），全量 71 样本汇总 `ok=false`；非 CP24 的 70/70 样本通过。
  3. 多项契约歧义（Q-TOML-1、Q-LOCK-1、Q-COMMIT-LINK-1、Q-REG-TTL 等）与验收盲点（B-MARK-1、B-BATCH-1）需维护者确认语义；并发/外部写入的跨进程事务锁未被本计划预设，相关结论已按 R8 分类。
  4. 跨平台（Linux）重复、双平台 Nightly 10 次矩阵、最低 0.11.3/stable 核心矩阵、Nix 产物与远端同提交 CI/Nightly 均未在本机执行；本机结果只证明本机 macOS + Neovim 0.13.0 环境。
- **本机已验证通过的分母汇总**：官方 `scripts/test-plugin-development.sh` 完整运行退出码 0（Forge JUnit 41 项零跳过零失败、原生 all/smoke、6 个 Rust 集成目标共 43 项全过、Viewer 52/52、证据自测 30/30）；此外 Forge 全量 pytest 475 通过（2 个 Linux 专属跳过单列）、Rust `--lib` 573/573、额外 `cockpit_faults` 15/15 与 `cockpit_e2e` 10/10 全过、非 CP24 PR 样本 70/70、Clippy `-D warnings` 与 Forge 静态检查通过、工作流与发布静态检查通过。
- **清理与归属（DoD）**：所有最终测试临时根、沙箱私有目录和实验进程均在断言前核验回收；测试断言失败期间遗留的 13 个确认归属（PPID=1 且命令含本批 `fjl-` 与 `nvim-pilot-dbg-`）孤儿 Neovim 已分批全部清理至 0（其中 12 个集中一次清理，1 个为失败联合运行中的 J4），长路径探针临时目录也已清理；最终复查确认无本批遗留测试进程或临时根。越界写入为 0（用户工程、宿主配置目录未动）；本批未遗留后台任务。本批会话全程未执行任何 `git commit`、分支或推送操作（遵守“分支操作和发布须经用户明确授权”）；定稿前后的外部并发 git 活动见下方附记。

### 附记：定稿前后的外部并发会话活动（不由本报告背书）

本批交付定稿于 2026-12-27 13:42:04（官方联合脚本 `JOINT_EXIT=0` 完成时刻）。在完成基线 `f8a4d60` 上的本计划执行后，发现有**外部并发会话**（非本批代理执行的操作）在同一仓库/工作目录活动：

- 外部提交记录：本批编写的审查计划与测试文件、报告骨架、`tests/common/forge_lab.rs`、`tests/accept_cockpit.py`、Lua 测试等被外部进程先后提交为 `0fdb565`（`test(forge,cockpit): add adversarial regression tests and joint verification`）与 `d42dcc6`（`test(cockpit,forge): add boundary, capacity and transport fault regression tests`）；随后外部进程又把独立 worktree 分支 `feat/forge-cli-template`（`7b74982`）合并进 `main` 形成 `ad4face`，并把 `main` 推送到了 `origin/main`。
- 外部正在进行的后续修复：约 13:42:40–13:44:31 起，外部并发 `kimi` 会话（观察到 PID 75737 及其运行中的 `cargo test` 子进程）正在工作区修改产品实现（`lua_managed.lua.j2`、`reload.lua`、`src/resources.rs`、`src/server/debug/cockpit.rs`、`scripts/build-resources.sh` 等）以及对应的测试断言（把本批 D-TPL-1、D-SNAP-1 的“复现缺陷”表征断言改为期望已修复行为），并同步修改了 `skills/shared/managed-development.md` 与 `docs/release.md` 等文件。
- **边界声明**：本报告第 1–5 节记录的是**本批在基线 `f8a4d60` + 本批测试变更上完成独立验证时的实测结果**。上述外部提交、合并推送与未提交的产品修复均非本批所为；本批遵守计划“产品修复另行决定”的边界，未修改任何产品实现，也未覆盖、回滚或并发测试外部会话正在编辑的文件。工作区中本批留下的少量未提交非冲突改动（报告定稿、`docs/development/acceptance.md` 同步、`forge_lab.rs` 静默 `kill -0` stderr、`cockpit_iteration.rs` J4 的 `;` 分隔修复）保留在外部会话工作树中供其或维护者统一处理；外部修复后的测试结果须由维护者在外部会话结束后另行独占验证。

---

## 6. 产品缺陷修复补记（后续修复批次，基线 e627b33 工作区）

第 2 节列出的 4 项已确认产品缺陷（D-PKG-1、D-REG-1、D-SNAP-1、D-TPL-1）已全部修复，同时修复了 Q-REG-TTL 起算点偏差并同步了相关 Skill/发布文档与此前锁定缺陷行为的表征测试。第 1–5 节保留修复前基线审查原貌。

| 编号 | 修复内容 | 更新后的断言与复验结果 |
|---|---|---|
| D-REG-1 | `src/server/debug/cockpit.rs` 删除 `MAX_EXPIRED_IDS=4096` 静默丢弃上限；淘汰或 TTL 过期的 `request_id` 作为墓碑在本会话级 `CockpitRegistry` 生命周期内一直保留于 `expired` 集合，重发永远返回 `request_expired` 而不再进入新执行。 | 原 `registry_expired_set_capacity_4095_4096_and_known_overflow_at_4097` 改为 `registry_expired_set_capacity_4095_4096_and_beyond_never_replays`（覆盖 4095/4096/4097/4200 容量淘汰与 4200 条 TTL 过期，最早/中间/最后淘汰 ID 均拒绝重放，保留区仍去重）。 |
| Q-REG-TTL | `IterationRecord` 改为记录 `completed_at`，TTL 仅从完成时刻起算且只清理已完成记录；`in_progress` 记录不再因超 TTL 被移入 `expired`。 | 新单测 `registry_ttl_measured_from_completion_and_in_progress_protected` 通过（完成后 25ms 在 60ms TTL 内仍可读、超 60ms 后过期；进行中 45ms 仍返回 `request_in_progress` 而非过期，完成后结果可读且同参去重）。 |
| D-SNAP-1 | `lua/nvim-pilot/cockpit/reload.lua` verify 要求候选 `snapshot()` 返回顶层 `type(snapshot) == "table"` 且 `is_plain_data`；`nil`/`false` 在候选 verify 失败并走恢复，不再成为当前实例锁死后续预检。`docs/cockpit/README.md` 同步返回契约。 | 原生 `AD3 snapshot return mode nil/false` 改断言：首 reload `recovered`，写入 `AfterFixed` 后下一次 reload `ok`、`state="active"`、标题更新为 `AfterFixed`；`{}` 仍允许。原生 `--suite all`（90 例）与 `smoke` 通过。 |
| D-TPL-1 | `lua_managed.lua.j2` 在模块加载时深拷贝保存源码初始 `items` 为 `initial_items`，`M.setup` 每次用 `vim.deepcopy(initial_items)` 重建 `M.state.items`（不沿用 `previous.items`，因此源码改 `items` 字面量后重载正常生效，且 `selected` 交互状态照旧保留）。 | 原生 `AD3 rendered basic managed template restores items on recovery generation` 断言恢复代 `items == {"One","Two","Three"}`；J1 改断言恢复代与固定 B 的 `first_business_diff == None`；Forge `test_cockpit.py` 独立 `teardown` 后 `setup({})` 断言默认 `items` 重建。`cockpit_iteration` 全 11 项（含 J1/J2）与 Forge JUnit 41 项零跳过通过。 |
| D-PKG-1 | `src/resources.rs` `collect_bundle_files` 把已同步的 `.lux/5.1/<rxlua@...>/src/` 运行时源码按原 rock 目录名打包进资源包（未同步 `.lux` 时不强制打包失败）。`scripts/build-resources.sh` 在缺 rxlua 时先执行 `lx sync --lua-version 5.1`（无本地 `lx` 走 `nix develop`）并在打包前后双重核验；`scripts/check-release.sh assets` 强制资源归档含 `.lux/5.1/*rxlua@*/src/rx.lua`。保留“人为缺 rx 的不完整安装包必须预检失败”的显式保护，未引入静默回退。 | `experiment_tests` 的 `install_unpacked_runtime_resources_without_rx` 在打包后显式删除 `.lux` 以继续覆盖缺 rx 拒绝路径；`tests/resources_cli.rs` J15 改为验证全新安装包直接从包内加载 Cockpit 与 rx 且 `preflight_ok=true`、移除 `.lux` 后仍显式预检拒绝且零实验零目录残留、无指针回退源码正常、恢复指针后安装包再次可直接运行。`resources_cli` 5/5 通过；实测 `build-resources.sh` 归档含 rx 且隔离 `resources install` `verified=true`；`release_checks.sh` 新增缺 rx 归档拒绝用例并通过。 |

- Skills 同步：`skills/shared/managed-development.md`（经 `src/skills/catalog.rs` 内嵌进 `nvim-pilot`、`nvim-debug`、`nvim-plugin-dev`）补充 `marker` 为递归子串匹配、验收须核对精确字段/列表与加载来源、MCP 外层锁并发返回 `target_busy` 的说明，并把第 7 节更新为 `--exact` 绑定、`external_observation` cleanup flags、shard 内重复拒绝与 CP24 授权 `blocked` 门禁描述。`plugin_dev_eval.py` 29/29 通过；隔离 `skills install` 后三个 Skill 的 `references/managed-development.md` 与源文件字节一致；`bash scripts/check-skills-package.sh` 输出 `check-skills-package: OK`（Nix 因本机无 `nix` 仍未验证）。`tests/skills_catalog.rs` 的共享引用白名单补上 `managed-development.md` 后对应测试通过（该文件另有 3 项针对 `nvim-forge` 第 11 个 Skill 数量与安全引用旧期望的既有失败，属此前遗留，未在本批扩大处理）。

### 本批修复后本机已执行的验证

- `bash scripts/test-plugin-development.sh`：**退出码 0**（Forge JUnit 41 项零跳过零失败、原生 all 90/smoke、Rust 6 目标 43 项全过——含 `cockpit_iteration` 11/11、`sandbox_lifecycle` 8/8、`resources_cli` 5/5、证据自测 30/30、Viewer 52/52）。
- 额外通过：`cargo clippy --locked --all-targets --all-features -- -D warnings`、`cargo test --locked --test cockpit_faults`（15/15，含 J6/J7/J10）、`--lib` 的 registry 5/5 与受管沙箱 4/4 单测、`skills_cli` 14/14、`skills_install` 18/18、`plugin_dev_eval.py` 29/29、`tests/release_checks.sh`、`tests/workflow_checks.sh`、`cargo fmt --check`、`git diff --check`。
- 本批验证范围仍为本机 macOS + Neovim 0.13.0；CP24 授权样本、双平台 Nightly/CI、Linux 矩阵与 Nix 产物未因本批修复而自动获得验证。本批改动已提交在 `4276cc5`（提交前工作区内容与本批链式验证通过的代码一致；未推送）。

---

## 7. 遗留项收尾补记（第 2 批修复与验证）

在 `4276cc5`（代码）/`90e440f`（仅新增无关计划文档）工作树上完成第 2.4 节契约歧义、2.2 节相关文档落差、`tests/skills_catalog.rs` 既有失败及第 4 节剩余 Skill 文档落差的收尾。第 2、4、5 节原文继续作为首次审查基线保留。

### 7.1 已修复或明确闭环的条目

| 原条目 | 处理方式与结果 | 验证 |
|---|---|---|
| `Q-TOML-1` TOML 解析分歧 | 不新增 TOML crate，采纳“声明子集并拒绝重复键”方案。`src/server/debug/sandbox.rs` `parse_managed_toml` 用规范化节键拒绝重复 `[dev]`、`[targets.<name>]` 表头（`duplicate section`）和重复字段（含根 `schema_version`，`duplicate field`）；多行数组错误信息明确提示 `multi-line arrays are not supported`。子集语法（双引号字符串与 `\" \\ \n \t` 转义、单行字符串数组、`#` 注释、拒绝 `[[...]]`/单引号/未知字段）写入 `docs/development/managed.md`、模板 `docs_managed_development.md.j2` 与 `skills/shared/managed-development.md`。J12 删除 `__ACCEPTS_` 放行分支，新增根重复键、重复 `[dev]` 用例并断言重复项 Pilot 与 `tomllib` 双双拒绝、零写入零实验。 | `forge_mcp` 7/7（含更新后的 J12）通过 |
| `Q-COMMIT-LINK-1` 提交后 eval 超时首记录不自描述 | `cockpit.rs` 在 reload `eval_json` 失败（`cockpit_eval_failed`）后做有界只读查询（status 2s、run 0.5s），当发现比 `pre_last_run_id` 更新的 `last_run_id` 且记录仍在历史中时，把实际 `run` 与 `evidence.run_id`/`generation`/`revision` 及 `runs_after` 写入首条 `failed_outcome`，并记 `failure.linked_submitted_run`；不改变首次 `verdict=failed`、不二次重载，重发同 ID 仍原样返回该存储首记录且不被迟到成功覆盖。 | J10 变体 3 断言 `first_out.evidence.run_id == late_run_id`、`run.run_id` 一致、`runs_after == base_run+1`，且 replay `deduplicated=true` 保留；`cockpit_faults` 15/15 通过 |
| `Q-RUNS-OBS` ② `last_for` 返回已淘汰 ID、③ 二次 `finish` 覆盖终态 | `runs.lua` `last_for` 在缓存指向已淘汰 ID 时倒序扫描保留队列自愈并更新缓存，无保留记录返回 `nil`；`finish` 对非 `running` 记录直接返回原记录深拷贝，不再覆盖 `status`、字段或 `finished_ns`。① `count()` 计入 running 记录保留原语义（`iterate` 用 `>` 上界判断不误报），并在 `docs/tools.md` 写明。 | `test_runs.lua` 相关用例改断言 `last_for("t1") == nil` 及二次 finish 不变；原生 `all`（90 例）与 `smoke` 通过 |
| `Q-STATUS-RUNNING-FIELD` `running_run_id` 恒空 | `init.lua` `status()` 与 `COCKPIT_STATUS_LUA` 的 `targets[name]` 都输出真实 `running_run_id`（运行中为非空 run_id，空闲为 null/省略）。 | J10 变体 2 在真实慢重载期间外部 RPC 断言 `t.running_run_id == t.last_run_id`；`cockpit_faults` 15/15 通过；`docs/tools.md` 与工具描述同步 |
| `Q-SYMLINK-1` 内部软链接被报 `unchanged` | Forge `scaffold.py` 在 `ensure_within_root` 逃逸校验后保留词法路径用于 `lexists`/`is_symlink`/`is_file`/`read_bytes`：工程内指向相同字节普通文件的软链接现在也按设计报 `path_type_conflict`（抛 `ScaffoldConflictError`，零写入、软链接原样保留）；指向工程外的软链接仍报 `path_escape`。恢复原普通文件后 `init` 成功。 | 重写 `test_init_internal_symlink_module_classification_and_target_bytes` 覆盖三种情形；Forge 软链接/回滚相关测试 7/7 及联合脚本 Forge JUnit 41 项零跳过通过 |
| `Q-LOCK-1` MCP 外层锁把同/异 ID 并发统一返回 `target_busy` | 保持实验级互斥行为不变（避免并发写同一 Neovim 会话引发交错），在 `cockpit` 工具 `description`（MCP `tools/list` 可见）、`docs/tools.md` 与 `managed-development.md` 明确写明：MCP `iterate` 同实验并发（含在途同 `request_id`）返回 `target_busy`，`request_in_progress` 仅来自内部登记层；不同 target 同实验互斥同属该边界。 | `cockpit_faults` J10 变体 2 断言并发 `target_busy` 且不干扰原慢请求 |
| `B-MARK-1` 宽松 marker、`B-BATCH-1` 摘要非事务锁 | 按原 U4/U9 分类不改为接口强约束（避免破坏子串 marker 既有契约）；除第 6 节已更新的 Skill 文档外，本次在 MCP 工具 `description` 与 `docs/tools.md` 同步写明 `marker` 为递归子串匹配、`batch_digest` 为重载前文件摘要且不构成跨进程写锁，验收须核对精确字段与加载来源/执行后摘要。 | `plugin_dev_eval.py` 29/29、文档静态检查通过 |
| 模板文档 `agent` 模式措辞（第 4 节第 6 条后半） | `docs_managed_development.md.j2` 将 `trigger = "agent"` 说明精确为“提交前写盘的中间态不会自动加载进运行代（Cockpit 不锁定外部进程写盘）”。 | 模板相关 pytest 20/20 通过 |
| `tests/skills_catalog.rs` 4 项既有失败 | 按 `src/skills/catalog.rs` 自带测试与 `docs/skills/setup.md` 既定契约修正：目录共 **11** 个 Skill（10 个项目级 + 1 个全局专用 `nvim-forge`），`skills list` 列 11 项；`nvim-forge` 豁免 `connection-safety.md`/`connection-operations.md` 而必须引用 `references/cli.md`；共享文件白名单补入 `managed-development.md`（第 6 批已加）。 | `skills_catalog` **11/11**（基线 7/11）、`skills_cli` 14/14、`skills_install` 18/18 通过 |
| 第 4 节 6 项 Skill 文档落差 | 第 1、2、5 项已在第 6 节与本次工具/CLI 文档同步；第 3 项随 D-SNAP-1 修复恢复普遍成立；第 4 项随 D-PKG-1 全新安装包自带 rxlua 修复而消除；第 6 项随 D-TPL-1 修复与模板文档措辞修正闭环。 | 隔离安装字节一致性、`check-skills-package: OK` 验证 |

### 7.2 本批收尾完整串行验证结果（工作树最终内容 = `4276cc5` 代码树）

在同一独占 cargo 窗口内串行执行，全部退出码 0：

1. `cargo fmt --check`：通过。
2. `cargo clippy --locked --all-targets --all-features -- -D warnings`：通过。
3. `bash scripts/test-plugin-development.sh`：Forge JUnit **41/41**（0 skipped）、原生 `all`（90 例）0 fails 与 `smoke: ok`、Rust 6 目标 **43/43**（`cockpit_iteration` 11、`debug_trace_record` 4、`forge_cli` 8、`forge_mcp` 7、`resources_cli` 5、`sandbox_lifecycle` 8）、证据自测 **30/30**、Viewer **52/52**。
4. `skills_catalog` 11/11、`skills_cli` 14/14、`skills_install` 18/18。
5. `tests/workflow_checks.sh`、`tests/release_checks.sh`（含新增无 rx 归档拒绝用例）、`plugin_dev_eval.py`（29/29）全部通过。
6. 非 CP24 PR 证据矩阵 `CP01–CP23`（`--scenarios` 排除未授权 CP24）在 `target/local-postfix-pr-evidence` 独立运行：**70 passed / 0 failed**（28 shards，外部清理观察全过）；随后 `--validate-dir` 汇总返回 `{"ok": true, "expected_samples": 70, "observed_samples": 70, "status_counts": {"passed": 70}, "first_failures": [], "cleanup_failures": [], "conflicts": []}`。
   - 归属说明：该矩阵运行时 `candidate_commit` 自动取当时 `git rev-parse HEAD`（`e627b33`），而测试读取的磁盘代码即随后提交为 `4276cc5` 的同一工作树内容；这是本地未提交状态验证记录，不冒充干净提交或 CI 发布证据。
7. `bash scripts/check-skills-package.sh`：`check-skills-package: OK`（离线打包、解包树外 62 测试、skills 二进制 12 项离线检查通过；Nix 仍因本机无 `nix` 跳过）。

### 7.3 仍无法在本机闭环的外部环境/授权门禁（非代码或文档缺口）

- **CP24 授权样本**：设计上要求固定授权环境且 `NVIM_PILOT_CP24_AUTHORIZED=1`；本机不具备该授权，执行器按契约记 `blocked` 而不运行。本批不自行设置该变量伪造授权，全量含 CP24 的 `accept_cockpit.py` 全量汇总仍应按设计返回 `ok=false`（CP24 单样本 `blocked`）。
- **Linux / 双平台 Nightly（10 次）与 PR（3 次）重复矩阵、干净候选提交上的远端 GitHub CI 结果**：本机为 macOS arm64，未获推送/远端工作流触发授权，不能在本地产出远端或 Linux 证据。需由维护者提交并推送候选后，在远端 CI/Nightly 收集。
- **Nix flake 构建 / Nix 二进制资源包安装**：本机 `nix` 不存在，`check-skills-package.sh` 与 `release` 相关 Nix 检查按脚本记录为跳过（未验证）。
- **E-3 外网 libgit2 克隆波动与 E-4 Unix socket 路径长度上限**：E-3 是外网传输环境因素，Forge 已显式报告 `partial_writes`（非静默零写入）；E-4 属 OS `sockaddr_un.sun_path` 上限（macOS 最大 103 字节路径字符串），测试 runner 已统一使用短路径 `/tmp/cp-*` TMPDIR 规避，`accept_cockpit.py` 超时与外部清理核验均在本次 70/70 样本中实测通过。
- 后续另有并行验证提速计划 `docs/plans/2026-12-27-1424-test-parallel-verification-chain-plan.md`（`90e440f`，`status: proposed`、`execution: not-started`），与本批缺陷/契约收尾相互独立，未在本批混入实现。本第 7 节补记保留在工作区未提交，供维护者审阅后决定是否提交。
