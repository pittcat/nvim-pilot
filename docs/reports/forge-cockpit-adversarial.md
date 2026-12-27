# Forge 与 Cockpit 对抗性审查及联合验证报告

- 计划：[2026-12-27-1202-test-forge-cockpit-adversarial-plan.md](../plans/2026-12-27-1202-test-forge-cockpit-adversarial-plan.md)
- 基线提交：`f8a4d60`（执行分支 `main`，未执行分支操作或发布）
- 平台与环境：macOS（arm64），Neovim 0.13.0，cargo 1.100.1，uv 0.6.9，Lux 0.55.10（`lx`），系统 Python 3.14.7（Forge venv 为 uv 锁定 Python）
- 方法：KTD1 独立审查计划；KTD2 先写预期与反例再核对实现与测试；KTD3 每个工程样本内只生成一次、记录根目录与摘要；KTD4 测试端独立业务值/磁盘摘要/`debug.getinfo` 来源/操作次数对照；KTD5 关键断言配错误对照。
- 边界：只使用私有 XDG/TMPDIR、临时工程与隔离 Neovim；不修复产品接口或模板，不操作工作编辑器与全局安装目录。未验证的跨平台（Linux）与发布放行不在本机结论内。

---

## 1. U1 承诺与反例映射

判定说明：「已覆盖」指公开承诺与失败分支均有独立断言；「部分覆盖」指只验证了终态或宽松字段；「缺失」指现有测试无对应断言；「反例确认」指独立复现证明承诺在该输入下不成立（详见第 2 节对应编号）。

### 1.1 Forge 写盘、预览与回滚

| 编号 | 公开承诺来源 | 生产者与实现位置 | 失败分支 | 基线现有断言 | 最小反例 / 正常对照 / 可推翻观察值 | 初始判定 |
|---|---|---|---|---|---|---|
| F-01 | `scaffold.py` `run_new` docstring/契约、`docs/development/forge.md` | `run_new` 在父目录建 `.nvim-forge-*` 暂存目录，`os.rename` 发布 | 暂存写入或校验失败走 `finally` `rmtree`；强制 SIGKILL 不执行 Python `finally` | 常规 `dry_run` 与目标已存在拒绝 | 反例：暂存写完后 `os.rename` 抛错；对照：正常生成；观察：目标目录不出现、父目录无 `.nvim-forge-*` 残留、重试成功；SIGKILL 单列残留观察 | 部分覆盖 |
| F-02 | R2、AE1、U2 | `run_init` 预览（`dry_run=True`）→ 应用（`managed=True`）→ 再次 init | `conflicts` 非空抛 `ScaffoldConflictError`；`role` 为 `implementation`/`config` 的差异保留为 `preserved` | `test_cockpit.py` 的 `test_init_previews_missing_managed_files...` | 反例：用户改写 `nvim-pilot.toml`、删除部分受管文件、非默认选择；对照：未改模板；观察：三轮逐字节快照、用户配置字节与 `.nvim-forge.json` variant | 已覆盖（本轮补非默认与缺文件组合） |
| F-03 | R2、AE5 | `_Transaction`（`created_files` 按 inode+dev+sha 校验；`backups` 仅按 sha 校验） | `except Exception: tx.rollback()` | `test_scaffold_safety.py` 单元级回滚 | 反例：真实 `run_init` 在 creates 后 / 元数据替换后注入错误，回滚前原地改写或 `os.replace` 替换；对照：无人干预；观察：未触碰文件消失/恢复、用户接手文件保留、重试前列出剩余差异、未触碰恢复文件的 inode 变化 | 部分覆盖（缺真实 init 多位置与文件身份核对） |
| F-04 | `scaffold.py` 路径安全、R2/R15 | `safe_join` 拒绝软链接组件；`rendered.files` 用 `ensure_within_root` | `ensure_within_root` 返回 `resolved` 目标路径，已解析软链接的 `is_symlink()` 恒为 False | `test_transaction_skill_rollback_*`、路径逃逸测试 | 反例：工程内指向另一个工程内文件的软链接模块文件（内容与模板相同 vs 不同）；观察：是否报 `path_type_conflict` 还是 `PathSafetyError`/`unchanged`、有无写入 | 部分覆盖 |
| F-05 | R6、R4 | `_require_variant` + 五模板 manifest `variants` | `managed_unsupported`（exit_code=2）先于写盘 | `test_managed_request_rejected_for_unsupported_templates_without_writes` 只查拒绝与零写入 | 反例：四模板在同一临时目录拒绝 `managed` 后立即跑普通生成与能力验证；观察：拒绝原因、零写入、普通工程原生测试/纯 Lua 断言可用 | 部分覆盖（拒绝后普通工作流未在同一样本串联） |
| F-06 | `docs/development/managed.md` | `nvim-pilot sync` → `workflows/sync.py` | Lux 失败时保留 `partial_writes`（`lock_written=true`）并给 `partial_writes_preserved` warning | `test_pilot.py` 只测成功 `sync` | 反例：断网/远端拉取失败（实测 GitHub libgit2 Broken pipe）；观察：sync 非原子，失败报告显式列出 `partial_writes` 而非零写入。属已声明部分写入语义，不能当作“失败零写入”证据 | 已覆盖（契约确认：显式报告部分写入） |

### 1.2 Cockpit 代次、快照与资源回收

| 编号 | 公开承诺来源 | 生产者与实现位置 | 失败分支 | 基线现有断言 | 最小反例 / 正常对照 / 可推翻观察值 | 初始判定 |
|---|---|---|---|---|---|---|
| C-01 | R3、状态判定表 | `reload.lua` `precheck`（文件存在、软链接、`check_conflicts`、Lua 语法、旧快照） | 返回 `precheck_failed`（含 `missing_module`、`syntax_error`、`snapshot_failed`），保留旧实例与代次 | `test_hot_reload.lua` 语法错误；`cockpit_faults.rs` CP06 | 反例：缺受管开发入口、旧实例 `snapshot()` 抛错/返回非 plain data；观察：旧代 generation/revision 不变、旧 scope 未提前释放、下一次业务回调可用 | 部分覆盖（缺旧快照抛错保护断言） |
| C-02 | R3、AE2 | `reload.lua` `M.perform` + `fail_new_generation` | `require`/`setup`/`verify`/`health` 失败 → 清理候选 → 恢复 `old_cache` 的 `old_entry` 在新 recovery 代重跑 → `recovered` | CP07、CP08、`test_hot_reload.lua` | 反例：同实例先 B 成功，再连续语法错误、注册后抛错、health 拒绝，最后 C；每步对照固定 B 而非上一次返回值；延迟 `require` 必须读旧模块缓存 | 部分覆盖（缺同一固定 B 连续对照与完整 items/selected 断言） |
| C-03 | `snapshot()` 业务探针契约（`run_snapshot`/`verify`） | `reload.lua` verify（行 689-695）与 `util.is_plain_data` | `pcall(snapshot)` 抛错或 `not is_plain_data` → `verify` 失败 | 现有测试只测正常 table 或抛错 | 反例：`snapshot()` 返回 `nil`、`false`、空表 `{}`、循环表、函数；`is_plain_data(nil)`/`(false)` 为 true，可能 verify 通过但下一轮 `old_state` 采集失败或恢复失败 | 待核实（静态疑点 S-1） |
| C-04 | CP09、U3 | `scope.lua` `is_active` + `reload.lua` `check_current` | 旧代 timer/schedule/keymap 回调经 `guarded` 拦截并记 `stale_callback` | `test_lifecycle.lua`、CP09、CP21 | 反例：恢复后（非一次成功切换后）再触发旧回调，再输入一次新按键；开启/关闭 `vim.loader` 各跑一次连续失败恢复；观察业务计数只增一次、`require` 源版本正确 | 部分覆盖（缺恢复代后的 vim.loader 双态组合） |
| C-05 | CP22、状态判定表 | `scope.lua` `deactivate`（逆序、单条失败不中断）+ `cleanup_instance`（先 teardown 再 scope deactivate） | 候选清理失败或旧清理失败 → `restart_required`、`auto_reload_disabled=true` | CP22 测单次清理抛错 | 反例：一个 release 抛错 + 旧版恢复也失败；另置非目标窗口；观察其余资源逆序释放、非目标资源存活、`state=restart_required`、自动/手动请求不再成功 | 部分覆盖 |
| C-06 | `runs.lua` 历史保留 | `runs.lua` `start`/`finish`/`_evict`/`count` | `_evict` 只淘汰非 running 的最早记录，`max_completed` 默认 100 | `test_runs.lua`（`max_completed=2` 单元） | 反例：100 条完成 + 1 运行中（`count()` 变 101）→ finish 后回到 100；某 target 的 run 全被淘汰后 `last_for(target)` 仍返回已淘汰 ID；同一 run 二次 `finish` 覆盖终态；executor 先 `done(ok)` 再抛错触发二次 `finish_task` | 部分覆盖 |

### 1.3 Rust 请求登记、批次与交接

| 编号 | 公开承诺来源 | 实现位置 | 失败分支 | 基线现有断言 | 最小反例 / 正常对照 / 可推翻观察值 | 初始判定 |
|---|---|---|---|---|---|---|
| R-01 | R13、工具 docstring（`cockpit.rs:1558`） | `CockpitRegistry`（`max_records=256`、`MAX_EXPIRED_IDS=4096`） | 超 TTL 或超 256 条记录移入 `expired` 并返回 `request_expired` | 单元测试 50ms TTL + 2 条记录；CP12、CP13 真实重发 | 反例：构造 4095/4096/4097 个被淘汰 ID，`expired` 满 4096 后新淘汰键直接丢弃，重发时 `begin` 返回 `Ok(None)`（静默再执行）。另查 `prune_locked` 按 `record.created` 而非完成时刻计 TTL，且未排除 `in_progress` | 反例确认（静态确定，待测试固化）D-REG-1 |
| R-02 | AE7、R9 | `iterate` 中 `marker_in_value`（递归字符串子串） | 不匹配则 `marker_not_found` | `marker_matching_searches_nested_snapshot_values` | 反例：预期 `JointV2`，实际 title 为 `JointV20`、或 title 不符但列表项含 `JointV2` → 工具判 `passed`，独立精确字段比较拒绝。U4 指定归为宽松匹配契约下的验收盲点，不直接算接口缺陷 | 已确认宽松契约，需验收层补精确字段核对 B-MARK |
| R-03 | R13、AE11 | `iterate` reload 阶段 `eval_json(COCKPIT_RELOAD_LUA, eval_timeout)` | `eval_json` 失败 → `failed_outcome`（`evidence.run_id=null`）并 `registry.complete` | CP13 模拟丢响应（`send_call` 后仍读取了响应内容） | 反例：setup 阻塞超过 `eval_timeout`（min 500ms），Neovim 内 run 仍执行并落终态，Rust 记录 `run_id=null` 的 failed；重发同请求返回该记录、不重复执行，但真实终态只能靠额外 `status` 查 `last_run_id` 找回 | 待实测确认 J10 |
| R-04 | R14、AE12 | `iterate`：`batch_digest`（行 923）→ `capture_baseline_frame`（可选）→ `COCKPIT_RELOAD_LUA`（行 946） | `batch_digest` 超 5000 文件或 32 MiB → `batch_unavailable` 且 `registry.abort`（零重载） | `iterate` 成功时只断言 `batch_digest` 长度 64 | 反例：摘要完成后、Cockpit `reload` 读模块前原子替换文件为 B，标题为 B → 工具可能判 `passed`，`batch_digest` 却是 A 的摘要；字节边界：检查量为 `bytes.len()+data.len()`（不含当前文件末尾换行），精确等于 32 MiB 可通过 | 待实测确认 J11/J13 |
| R-05 | R15、J12 | `sandbox.rs` `parse_managed_toml`（手写逐行子集解析器） | 非支持字段/节/转义报错；`parse_managed_toml` 不检测重复 key/重复节 | `sandbox.rs` 单元与 `resources_cli`/`sandbox_lifecycle` 部分配置用例 | 反例：重复 `trigger` 键或重复 `[targets.x]` 节：Python `tomllib` 抛 `TOMLDecodeError`，Pilot 静默采用最后值/合并；多行数组被拒。未指定 `trigger` 默认 `agent`；`modules` 参数为整体替换而非并集，且必须含 `entry` | 部分覆盖（重复键分歧待实测） |
| R-06 | R17、AE13 | `resolve_managed_resource_root`（`current_bundle_root` 优先于 exe 祖先源码 checkout）+ `find_rx_lua_source` | 已安装包 layout 有效但版本≠二进制版本 → 直接拒绝（即使存在源码 checkout 回退）；layout 无效或 pointer 缺失 → 回退 checkout | `resources_cli.rs` 测资源包安装/回退，未测 managed 选择组合 | 反例：同名插件放进 `plugin_dirs`、旧/损坏资源包、伪 `rxlua@*` 目录（`find_rx_lua_source` 按目录名字典序取第一个，不校验 rx 实际版本）；观察：实际 `debug.getinfo` 来源、包身份与加载模块 sha256 | 部分覆盖 |

### 1.4 验收与汇总证据（`tests/accept_cockpit.py`）

| 编号 | 公开承诺来源 | 实现位置 | 基线现有断言 | 最小反例 / 错误对照 | 初始判定 |
|---|---|---|---|---|---|
| A-01 | R7、AE4 | `run_sample` 按 CP 前缀跑 `cargo test`，各变体共用前缀 | 8 项自测只测分片合并、缺样本、重复、旧 commit、重试保留首败 | 两个变体（如 CP03 `debounce` 与 `save_during_reload`）执行同一前缀命令、拿到同一测试身份；`"1 passed"` 子串匹配未核对实际测试名与变体身份；`neovim_version` 默认 None 可不传；`cleanup` 直接等于 `passed` | 反例确认（测试盲点）B-ACC-1 |
| A-02 | R7、R9、U5 | `validate_reports` | 缺样本、冲突重复、错误上下文、清理 false、非 passed | 缺实际测试名/版本核对、缺业务首差字段、业务成功但目录未删等组合仅由调用方自填 `cleanup` 布尔；`retry_of` 样本无条件从 `seen` 排除且不校验 `status` 或是否抵消必测变体；CP24 授权环境变量未核验 | 部分覆盖，本轮加固并配自测 |

---

## 2. 问题清单（按 R8 分类：产品缺陷 / 测试盲点 / 环境阻塞 / 契约歧义）

> 实测结果与证据在全部测试单元执行后回填；编号在本报告内保持稳定。

（待回填）

---

## 3. J1–J15 独立执行记录与错误对照

> 每个样本记录工程来源/根目录标识、变体、重复序号、业务预期/实际、首差、run/代次/revision、来源摘要核对以及服务自报与外部清理两列观察。

（待回填）

---

## 4. 结论与放行声明

（待回填：分别声明审查工作是否完成、联合验证是否通过。）
