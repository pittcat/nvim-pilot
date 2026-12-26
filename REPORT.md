# nvim-cockpit 开发与验收报告

日期：2026-12-27（开发与验收执行跨 2026-12-26/27）
环境：macOS Darwin 27.3.0 arm64 与 Ubuntu 24.04.5 LTS arm64（本地内网 SSH 主机），
Neovim `v0.13.0`（LuaJIT 2.1.1795877850），
Lux `0.55.10`，nvim-forge `0.1.0`，nvim-pilot `0.8.0-rc.1`
（sha `85d536f2…`），lazy.nvim `bd97f99`，vim-plug `plug.vim`
sha256 `c2d8998469a0…`，LuaRocks `3.13.0`。

## 1. 交付物与范围

- 源码：`lua/nvim_cockpit/`（16 个运行时 Lua 模块）、`plugin/nvim_cockpit.lua`、
  帮助 `doc/nvim_cockpit.txt` + `doc/tags`、README、LICENSE。
- 依赖：`lux.toml` / `lux.lock`；运行时 `rxlua ==0.0.3`（`0.0.3-1`），
  测试专用 `mini.nvim v0.18.0`；第三方声明 `THIRD_PARTY.md`。
- 最小演示：`tests/fixtures/demo_panel/`（三项列表、可修改标题、延迟
  `demo_panel.ui` 子模块、Enter 计数器、异步回调辅助）。
- 自动化测试：`tests/smoke.lua`、`tests/unit/`（38）、
  `tests/integration/`（31）、`tests/ui/`（3）；runner
  `scripts/test.lua`；辅助 `scripts/d01_check.lua`、`scripts/d03_check.lua`、
  `scripts/bench.lua`。
- 文档/记录：开发计划、`docs/notes/lume-lurker-study.md`、
  `docs/notes/dependency-decision.md`、`docs/reports/pilot-p01-p02.md`、
  `docs/reports/platform-matrix.md`、原始 JSON 报告。
- 所有计划阶段 M0 → M5 均按功能单元提交（见 `git log --oneline`）。

## 2. 验收结果汇总

### 通过

- **M0 工程基线**：Neovim >= 0.13.0 在文档/规则/健康检查中统一；版本判断
  单测通过（含低版本升级提示）；RxLua 0.0.3-1 通过 Lux 锁定；demo_panel
  样例；lume（`98847e7`）/ lurker（`03d1373`）阅读与边界单测。
- **M1 事件与记录**：`evidence` `C01–C02`、`E01–E05`、`B01`、`B05`
  见测试映射；RxLua Subject/filter/map 封装、错误隔离、自取消、重入队列、
  有界环形缓冲、脱敏、冻结/恢复缺口与私有导出。
- **M2 资源管理**：scope 资源登记/逆序清理/失败继续/位置记录；资源
  snapshot/diff、旧代次与疑似增长告警、未受管统计；`C01–C02`、`L01–L03`
  使用样例生命周期验证。
- **M3 重载**：`H01–H10`、`E01/E02/E04`、`L01–L03` 全部通过；预检失败保持
  旧代次，候选失败完整恢复旧缓存并在新代次重建，清理/恢复失败报告
  `restart_required` 且停用自动重载；真实 `BufWritePost` 防抖与补跑。
- **M4 诊断界面**：`B02–B04`、`U01–U02` 通过；面板两页、中文标题、
  Tab/Enter/q、红色失败高亮、失效源文件提示不创建空文件、50 次开关与
  缩小终端重排后无孤儿窗口/缓冲/焦点正确恢复。
- **M5 联调与发布验证**：
  - **P01/P02(nvim-pilot)**：link 沙箱 `exp-0001` 完成 H01 同帧断言；
    新建干净实例 `exp-0002` 重复通过；copy 模式 `exp-0003` 通过且修改宿主
    原文件不再触发/不误报副本更新；全部实验销毁，`debug_sandbox list`
    为空。详见 `docs/reports/pilot-p01-p02.md`。
  - **D01 管理器消费验证**：`scripts/d01_check.lua` 在两个管理器（隔离
    HOME/XDG、无 `.lux`/无预装 rx、PATH 仅 `/usr/bin:/bin`）均通过：
    缺依赖有提示且状态/健康仍可用；按文档用 LuaRocks 安装 `rxlua 0.0.3-1`
    后真实 RxLua 流收到事件且 `rx`/插件来源核对正确（`lux_on_path=false`）；
    卸载后新进程无 `:NvimCockpitStatus`/`:Cockpit` 且 `require` 失败。
    原始报告 `docs/reports/d01-consumer-check.json`。
  - **D03 构建/安装验证**：隔离 tagged 副本中 `nvim-forge build --verify-install`
    此前在 `2321f2a` 通过；最终提交的隔离 `nvim-forge build` 产出 2 个
    artifacts（该次调用的 `verify_install` 因上游 rxlua 源站瞬时抓取超时
    标为 skipped，不作为通过依据）。`scripts/d03_check.lua` 对最终 artifacts
    在独立 Lua 5.1 树 `luarocks make` 安装成功：`rxlua 0.0.3` 自动解析，
    Lua 模块与 `rx` 均来自安装树，无 `mini.nvim`；源码归档含 `plugin/`、
    `doc/`、`LICENSE`（20 文件，不含 tests/fixtures）；配套 runtimepath
    目录提供入口/帮助/许可证，干净 Neovim 中命令、帮助 (`:help nvim_cockpit`)
    与 RxLua 流均通过（`docs/reports/d03-build-install.json`）。
    `nvim-forge publish --dry-run` 与 `--execute --confirm` 已执行本地发布
    计划校验：`luarocks_publishable=true`、无外部动作（Forge 明确禁用真实
    上传；ready=no 仅因非 strict `--release` 构建，发布前仍需确认真实
    owner/源码地址/标签；见 `publish-dry-run.json`、`publish-plan.json`）。
  - **性能**：100 次采样见下表；原始 `docs/reports/performance.json`。
  - **静态检查/文档**：`nvim-forge fmt --check`（47 文件）、
    `nvim-forge docs --check`、`nvim-forge check --json`（16 passed，
    1 legacy skipped）、`selene .`（Selene 0.33.0，0 errors / 0 warnings /
    0 parse errors；新增 `vim.yml` 标准库声明并以 `-- selene: allow(...)`
    处理测试辅助，均通过）通过，报告见 `docs/reports/selene.txt`。
  - **D02 平台矩阵**：macOS arm64 0.13.0 与 Ubuntu 24.04.5 LTS arm64
    （SSH 本地内网主机）0.13.0 均通过 smoke 与 72/72 全套测试；最新稳定版
    查询结果为 v0.13.0，与最低版本相同，每平台只执行一次。详见
    `docs/reports/platform-matrix.md`、`linux-0.13.0-all.json` 等。
  - **Forge 管理器验证**：在代码提交 `7da0ce2` 上
    `nvim-forge verify --manager all --source local` 与 `--source git`
    均为 lazy/vim-plug passed，cleanup passed；将 forge 包装报告中的原始
    `nvim-forge.verify/v1` 数据保存为 `verify-git-raw.json` 后，
    `scripts/verify.lua --gate --expected-commit 7da0ce2…` 返回 passed
    （`verify-gate.json`）。`verify-git.json` 中两管理器
    `commit=7da0ce22ca4f1d4921109d8ae214f8a80a8429ac`。

### 性能原始结果（macOS 0.13.0，预热 10 次后采样 100 次）

| 指标 | 中位数 | P95 | 最大 | 目标 | 结果 |
|---|---:|---:|---:|---:|---|
| 小样例 reload（不含防抖） | 2.511 ms | 3.065 ms | 3.532 ms | P95 ≤ 100 ms | 通过 |
| 空白目标 reload 基线 | 0.228 ms | 0.310 ms | 0.409 ms | — | 参考 |
| 最后保存到可见刷新（含 200ms 防抖） | 207.811 ms | 212.527 ms | 215.719 ms | P95 ≤ 350 ms | 通过 |
| 未监听/面板关闭空闲 1000ms 新建插件 timer | — | 0 | — | 无周期轮询 | 通过（0 个，scheduler pending=0） |

十轮打满 5000 条黑匣子缓冲后的 GC 堆（KB）：
`5499.25, 5632.32, 5644.67, 5644.68, 5646.81, 5646.84, 5646.84, 5646.84, 5646.84, 5646.91`。
第 3 轮起稳定在约 5647 KB（首末差 147.66 KB 为首轮填充），未持续增长。
基准过程中发现并修复了环形缓冲淘汰槽保留旧引用与超大事件截断可能丢失
信封字段的问题，并加入回归断言。

### 范围说明 / 未执行的外部动作

- **D02 / Selene**：均已完成（macOS + Linux Ubuntu 24.04.5 arm64 0.13.0；
  Selene 0.33.0 0 errors/0 warnings），不再列为未验证。
- **P1 候选能力**（外部编辑器文件监听、模块依赖图、Pilot 专用结构化
  action 适配器）：未实现，计划中列为 P1/后续；Pilot 通过公共 API 调用，
  未私改 `.trace.zip`。
- **真实远端发布（范围外）**：计划 §10 明确“开发计划不包含对外发布操作”，
  Forge `publish --execute --confirm` 也明确不执行外部动作；已执行
  `publish --dry-run` 与 `--execute --confirm` 本地发布计划校验（无上传、
  无网络发布请求），结果 `luarocks_publishable=true`，ready=no 仅因隔离
  副本不是 strict `--release` 构建且未确认真实 owner/标签。`lux.toml` 中
  `OWNER` 占位符保留，未提交生成 rockspec 到仓库根目录；正式发布仍需用户
  确认真实源码地址并打干净标签。

### 已知限制与说明

- `nvim-forge init --dry-run` 在已有工程上报告 72 个 scaffold conflict，
  按计划未覆盖现有工程；未创建 `.nvim-forge.json`。
- `rxlua` 上游 rockspec 使用 `git://github.com/`；本机通过
  `GIT_CONFIG_*` URL 重写与代理完成 `lx sync` / `luarocks`。D01/D03 报告
  记录了命令与重写环境；消费者可按 README 说明安装。
- LuaRocks 生成的 rockspec 仅安装 Lua 模块；README 与 D03 已明确配套
  runtimepath 安装步骤并在干净实例验证命令与帮助。
- lazy.nvim 自动 `rockspec` 构建需要 `*-scm/dev/git-1.rockspec` 可发现文件
  或 rocks server；本次未采用，改由显式 LuaRocks 安装实现跨管理器一致流程。
- 测试/基准会改写临时目录中的 fixture 副本；Pilot link 试验改写的也是
  临时副本，仓库 fixture 未被验收修改。

## 3. 验收清单映射

| ID | 覆盖测试/证据 | 结果 |
|---|---|---|
| C01 | `integration/test_lifecycle.lua`（无效配置、注入监听器准备失败） | 通过 |
| C02 | `test_lifecycle.lua`（50 轮 setup/shutdown/re-enable、状态只读） | 通过 |
| E01 | `test_lifecycle.lua` + `unit/test_scheduler.lua`（双文件 10 次保存/201ms 验证） | 通过 |
| E02 | `test_lifecycle.lua`（A 运行中 3 次保存 + B 独立，单次补跑无重叠） | 通过 |
| E03 | `unit/test_events.lua`（首订阅抛错、第二计数、重复取消、无递归错误） | 通过 |
| E04 | `unit/test_scheduler.lua` + `test_lifecycle.lua`（取消防抖/已排队任务、手动重载） | 通过 |
| E05 | `unit/test_events.lua`（回调内自取消） | 通过 |
| B01 | `unit/test_ring.lua` + `unit/test_events.lua`（容量/字节/单条上限、UTF-8、JSON、分页） | 通过 |
| B02 | `unit/test_events.lua` + `integration/test_blackbox.lua`（脱敏、冻结现场、私有导出、缺口、恢复） | 通过 |
| B03 | `integration/test_blackbox.lua`（关闭记录仍重载、隐藏渲染计数不变、忽略自身事件） | 通过 |
| B04 | `integration/test_blackbox.lua`（冻结/关闭记录时重载终态与历史不变） | 通过 |
| B05 | `unit/test_events.lua`（查询深拷贝、导出内容不变） | 通过 |
| L01 | `test_lifecycle.lua`（100 次 reload + Enter，计数/资源/旧代活跃=0） | 通过 |
| L02 | `test_lifecycle.lua` + `unit/test_scope.lua`（排队 timer 回调 stale_callback） | 通过 |
| L03 | `test_lifecycle.lua`（清理抛错继续、位置、无关资源、停用自动重载） | 通过 |
| H01 | `test_hot_reload.lua` + Pilot P01/P02 同帧证据 | 通过 |
| H02 | `test_hot_reload.lua`（语法错旧代/旧窗口保留，修复恢复） | 通过 |
| H03 | `test_hot_reload.lua`（半成品清理、健康检查、recovered；健康失败 restart_required） | 通过 |
| H04 | `test_hot_reload.lua`（新旧 setup 双失败、自动重载关闭、无重试） | 通过 |
| H05 | `test_hot_reload.lua`（同前缀目录/越界软链接/其他插件文件） | 通过 |
| H06 | `test_hot_reload.lua`（G3 使用 G1 revision，拒绝 G1/G2 回调） | 通过 |
| H07 | `test_hot_reload.lua`（同名模块双目标、preload/runtimepath 遮蔽） | 通过 |
| H08 | `test_hot_reload.lua`（require 顶层抛错无半加载缓存并恢复） | 通过 |
| H09 | `test_hot_reload.lua`（恢复后延迟子模块来自旧 revision） | 通过 |
| H10 | `test_hot_reload.lua`（vim.loader 开关分别运行 H01/H03/H09） | 通过 |
| U01 | `ui/test_panel_ui.lua`（时间线 Enter 跳转、删除文件提示、不建空文件） | 通过 |
| U02 | `ui/test_panel_ui.lua`（50 次开关、缩小终端、中文标题、焦点/无孤儿） | 通过 |
| P01 | nvim-pilot link 沙箱 `exp-0001`（见 `docs/reports/pilot-p01-p02.md`） | 通过 |
| P02 | nvim-pilot 新干净实例 `exp-0002` + copy 模式 `exp-0003` | 通过 |
| D01 | `scripts/d01_check.lua`，lazy.nvim + vim-plug 缺依赖/安装/首次使用/卸载 | 通过 |
| D02 | macOS arm64 + Linux Ubuntu 24.04.5 LTS arm64，Neovim 0.13.0（latest 同版本）；smoke + 72/72；`platform-matrix.md` | 通过 |
| D03 | 隔离构建 + `luarocks make` + 干净 Neovim 模块/命令/帮助 | 通过 |

## 4. 关键命令与退出码

```bash
# 依赖同步（本机使用 HTTPS 重写环境）
lx sync --lua-version 5.1                                  # 0
# 原生测试（隔离 Neovim 0.13.0）
nvim --headless --clean -u tests/minimal_init.lua \
  -l scripts/test.lua --suite all                          # 0，72/72
nvim --headless --clean -u tests/minimal_init.lua \
  -c "luafile tests/smoke.lua" -c "qa!"                    # 0，smoke: ok
# Forge 检查与套件
nvim-forge fmt --check                                     # 0
nvim-forge docs --check                                    # 0
nvim-forge check --json                                    # 0（16 pass / 1 skipped legacy）
selene .                                                   # 0（0 errors / 0 warnings / 0 parse errors）
nvim-forge test --suite smoke --json                       # 0
nvim-forge test --suite all --json --keep-artifacts        # 0，72/72
nvim-forge verify --manager all --source local ... --json  # 0，lazy/vim-plug passed
nvim-forge verify --manager all --source git ... --json    # 见 docs/reports/verify-git.json
# D01 / D03 / 性能
nvim --headless --clean -u NONE -l scripts/d01_check.lua \
  --lazy-path ... --plug-path ...                          # 0
nvim --headless --clean -u NONE -l scripts/d03_check.lua \
  --dist=<built dist> --version=0.1.0                      # 0
nvim --headless --clean -u tests/minimal_init.lua \
  -l scripts/bench.lua --report=docs/reports/performance.json # 0
```

原始报告文件：`docs/reports/forge-check.json`、`forge-test-smoke.json`、
`forge-test-all.json`、`verify-local.json`、`verify-git.json`、
`verify-git-raw.json`、`verify-gate.json`、`forge-build-d03.json`、
`d01-consumer-check.json`、`d03-build-install.json`、`performance.json`、
`docs-check.txt`、`selene.txt`、`linux-0.13.0-all.json`、
`linux-0.13.0-smoke.txt`、`linux-0.13.0-platform.txt`、`pilot-p01-p02.md`、
`platform-matrix.md`、`publish-dry-run.json`、`publish-plan.json`。
代码验证提交：`7da0ce22ca4f1d4921109d8ae214f8a80a8429ac`；本报告及
`docs/reports/` 的最终整理提交仅含文档/报告更新，不改变运行时代码。

## 5. 阻塞/失败记录

无未解决的代码失败。真实远端上传按计划 §10 与 Forge 设计保持禁用
（已提供本地发布计划/dry-run 验证），P1 能力保持后续范围；其余验收项
均通过。
