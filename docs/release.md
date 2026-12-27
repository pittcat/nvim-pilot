# Nvim Pilot 发布记录与操作手册

本文档记录独立发布的前置条件、许可核对结论、受控发布流程和渠道恢复规则。
规划与本地准备不授权远端操作；解除 Fork、仓库改名、公开 Release 和 Cargo
发布必须由有权限的维护者明确授权后执行。

## 1. 许可状态（已解决：Apache-2.0）

**当前状态：RESOLVED — 统一采用 Apache License 2.0，已解除许可元数据阻塞。**

维护者决策记录（2026-12-22）：Nvim Pilot 作为独立维护项目，仓库级许可统一采用
**Apache-2.0**。依据与处理如下：

- 根 `LICENSE` 由上游作者林玮（Jade Lin）提交 `3db2598`（2025-08-07）添加，正文是
  **Apache License 2.0**（201 行）。`Cargo.toml` 原先沿用上游更早的
  `license = "MIT"` 声明，造成两者不一致；现已将 `Cargo.toml` 的 `license`
  改为 `"Apache-2.0"`，与根 `LICENSE` 一致。
- 已新增根目录 `NOTICE`，明确写明 Nvim Pilot 现在由 `pittcat/nvim-pilot` 独立
  维护、拥有自己的 Git 历史，并明确感谢原作者 **Jade Lin（林玮 / `@linw1995`）**
  及上游贡献者。重置提交历史不改变原作者的版权归属与署名义务。
- `NOTICE` 已加入 `Cargo.toml` 的 `include`、`release.yaml` 的发布压缩包以及
  `scripts/check-release.sh` 的必需文件检查。README 的致谢章节同样保留上游
  来源链接与感谢说明。
- 旧 `vt100` 私有终端实现及其归属说明已随可选后端迁移移除；当前外部终端
  能力仅通过可选安装的 `agent-tty` CLI 提供，本仓库不再分发该第三方终端代码。
- 测试夹具 `src/testdata/` 中的第三方代码保留各自的 `LICENSE` 与版权头。
- 原冲突核对基线 `4d29479`（对应上游 `linw1995/nvim-mcp` 的 `0.7.2` 开发状态）：
  原提交作者统计为林玮 (Jade Lin) 215 次、`pittcat` 154 次、dependabot[bot]
  56 次、GitHub Copilot 相关 10 次、Steffen Beyer 1 次（`e40b429`，2 行）。
  这些历史统计保留在此作为来源核对记录；独立仓库的 `git log` 不再逐条展示，
  但贡献归属与感谢通过本节、README 和 `NOTICE` 明确保留。

`scripts/check-release.sh preflight` 仍会校验 `Cargo.toml` 与 `LICENSE` 的一致
性以及 `NOTICE` 存在性；任何后续改回冲突声明都会拒绝发布。公开发布仍需满足第
4 节的 CI、标签和发布环境门禁，并取得维护者授权。

## 2. 迁移前快照与冻结（U1）

远端切名前记录以下信息并确认可恢复：

- 记录默认分支、全部远端分支、标签、仓库设置、描述、Actions 状态、保护规则、
  环境、Secrets 名称（**不导出秘密值**）、Webhooks/Dependabot、Release、Wiki、
  Discussions、订阅与自托管 Runner。
- 记录 Git 基线：当前 436 条提交的 `main` 快照作为核对基线；确认 `git rev-list
  --count HEAD`、`git rev-parse HEAD` 与所有 refs。备份可用 `git bundle create`
  导出全部 refs，并在空目录 `git clone --mirror` 后逐项比对 SHA 以验证可恢复。
- 冻结旧 CD 的标签触发：在解除 Fork 与改名完成前，禁止旧 `CD.yaml` 的标签
  发布入口和旧发布凭据参与；旧工作流不能继续对 `v*` 标签发布。
- 快照后若出现新推送、子 Fork 或需要保留的平台元数据，暂停切换，重新快照或
  联系 GitHub Support。

## 3. 远端切换步骤（U8，需维护者授权）

当前进度（2026-12-22 经维护者明确指令执行并核实）：`pittcat/nvim-pilot` 已是独立
仓库（`isFork=false`、`parent=null`、`fork=false`）。无父提交的独立根提交已覆盖
远端 `main`，10 个引用旧历史的 `dependabot/*` 远端分支已全部删除（对应 #1–#10
依赖 PR 已关闭），远端只剩 `main` 且没有任何标签。本地回滚 tag
`backup/pre-history-reset-20261222` 仅保留在本机，不得推送为公开分支或标签，否则
旧提交仍可通过该 ref 在 GitHub 上访问。

1. 复核 `pittcat/nvim-pilot`、`pittcat/nvim_pilot` 在 GitHub 和 crates.io 的
   可用性（包括下划线变体），确认发布账号权限和标签冲突；冲突时暂停并报告。
2. 暂停旧发布和不受信任的桌面任务；确认没有旧版自托管 Runner 和发布凭据。
3. 通过 GitHub 的 detach fork 操作解除 Fork（永久生效；Git 历史保留，Fork
   关联元数据丢失，Git 备份无法恢复该关系）。
4. 确认 `fork=false` 后原地重命名为 `pittcat/nvim-pilot`，更新描述、主页、
   主题、默认分支与保护规则，核对 refs/标签历史、origin、Actions、环境和
   Secrets；恢复托管 Actions 后再提交/合并迁移 PR。
5. 若改名失败：保留已经独立的仓库，暂停后续发布，不要回滚到旧仓库。
6. 合并后核验 push 与手动运行；合并前不开放标签发布；再按 U7 签发候选版和
   正式版。

## 4. 受控发布流程（U7）

- `.github/workflows/CD.yaml` 已移除，由 `.github/workflows/release.yaml` 取代。
  旧标签发布入口不再存在。
- 标签 `v*` 只启动验证；发布权限只交给通过保护环境（`release`）审批的作业。
  构建作业使用只读权限，不持有 `CARGO_REGISTRY_TOKEN` 等发布凭证。
- 发布作业共享同一工作流、同一标签 SHA；标签发布在标签实际 SHA 上复用
  `CI.yaml`（作为可复用工作流调用）。普通分支或 `workflow_dispatch --dry-run`
  只允许无发布权限的预演，不能携带发布凭据。
- 版本规则：`Cargo.toml` 版本必须与标签一致（去掉前缀 `v`）；当前准备树为
  `0.8.0-rc.1`；候选版
  `v0.8.0-rc.1` 标记为预发布；正式版使用独立版本提交更新为 `0.8.0` 后重新验证
  并发布。
- 四个平台分别构建并原生冒烟：`linux-x86_64`、`linux-arm64`、`macos-x86_64`、
  `macos-arm64`。产物包含 `nvim-pilot`、`LICENSE`、`NOTICE`（来源与致谢）、
  `README.md`、插件安装说明和迁移说明，并生成每个压缩包的 SHA256 清单。
- 发布顺序：先验证草稿资产（下载并核对全部摘要）→ 公开 GitHub Release →
  发布 Cargo 并验证索引条目。只有 `.packaged-commit` 允许作为额外文件注入
  `cargo publish --allow-dirty`，其他脏文件被脚本拒绝。
- 校验脚本：`scripts/check-release.sh` 包含 `preflight`、`assets`、
  `plan-channels`、`record-channel`、`desktop-status`、`verify-cargo-index` 等
  子命令；`tests/release_checks.sh` 覆盖成功与失败路径。

### 渠道中断与恢复

一个渠道（GitHub Release / Cargo）成功、另一个失败时，重试先核对已成功渠道的
版本和摘要：记录文件中的版本或摘要不一致时立即停止（同一版本内容不同不得覆盖）；
一致则只补缺失渠道。Cargo 已发布版本不可覆盖，索引暂不可用时保留已发布资产并
记录未完成渠道，错误版本停止推广；必要时撤回推荐或 yank 并发布修订版，不改写已
发布标签。

## 5. 兼容性与真实桌面验收

- 最低支持 Neovim 0.11.3；依据见 `docs/development.md`，CI 在 Linux/macOS 上
  分别验证最低版和稳定版的核心连接与 UI，Nix 固定环境运行全量测试。
- 真实桌面（macOS Screen Recording 权限、Wayland Portal）验收与常规 CI 分离：
  `.github/workflows/desktop-acceptance.yaml` 仅支持 `workflow_dispatch`，校验
  提交 SHA 必须属于 `main`，不接受 PR 改写工作流或调度私人桌面 Runner。默认由
  维护者在受控本地运行并提交脱敏结果；自动调度仅在独立受限仓库可用时启用。
- 验收记录字段：`sha`、`platform`、`status`（`PASS`/`FAIL`/`BLOCKED`）、
  `cases`、`passed`、`failed`、`skipped`、`blocked_reasons`。
  - 缺权限、未执行或零个可执行目标用例为 `BLOCKED`；
  - 实际断言失败为 `FAIL`；
  - 执行且通过才是 `PASS`。
- 发布允许在仅有桌面 `BLOCKED` 时公开未验证范围（Release 说明必须列出该范围）；
  已知桌面 `FAIL` 必须修复后才能发布。桌面缺席不得计作通过，也不得影响常规 CI。

## 6. 验证清单与证据

- 发布 SHA 的 `CI.yaml` 核心汇总必须成功；连续五次真实主分支推送结果单独记录，
  不用重复手动运行替代。
- Codecov 上传在测试之后独立报告状态，不决定核心测试结果；新仓库首次成功
  上传后再核实并启用 README 徽章。
- 记录并保留：SHA、运行链接、版本、平台、用例数、耗时、跳过原因、JUnit/
  覆盖率/诊断与复现 JSON、脱敏日志及可用的截图与轨迹（真实桌面只上传隔离样本，
  并设置保留期限）。
- 使用 `scripts/check-skills-package.sh` 验证 Cargo/Nix 包离线安装十项 Skills，
  使用 `scripts/check-release.sh assets` 核对四平台摘要。
- 公开安装验收（U8）：从空环境按版本安装公开 Cargo 包、Nix、源码、lazy.nvim
  及四个发行包，核对来源、版本、校验和、插件连接、Skills 安装与读操作，并将
  结果和桌面限制写入发布记录。

## 7. 正式发布记录模板

```markdown
### vX.Y.Z (candidate|stable) — YYYY-MM-DD

- Tag / SHA:
- Core CI run (success required):
- Platforms and SHA256 digest:
  - linux-x86_64:
  - linux-arm64:
  - macos-x86_64:
  - macos-arm64:
- GitHub Release URL:
- Cargo version / index verification:
- Skills offline check (Cargo/Nix):
- Desktop acceptance: PASS|FAIL|BLOCKED (evidence link, unverified scope):
- License decision record:
```

当前候选版状态：许可元数据冲突已解决（统一 Apache-2.0）；远端历史覆盖与公开发布
仍待维护者明确授权，并须通过第 4 节的 CI、标签和发布环境门禁。

## 8. 本地准备验证记录（2026-12-22，基线工作树）

以下检查已在本机执行并记录；未执行或受限项目明确标记为 BLOCKED，不计作
通过：

- **格式与 Clippy**：`cargo fmt --all -- --check`、
  `cargo clippy --offline --all-targets --all-features -- -D warnings` 通过。
- **发布校验脚本单测**：`bash tests/release_checks.sh` 通过（许可冲突拦截、缺失
  `NOTICE` 拦截、版本/标签/摘要/渠道恢复/桌面状态/索引校验；测试脚本中的
  `sed -i` 已改为跨平台 `sed -i.bak` 以兼容 macOS BSD sed）。
- **工作流静态检查**：`bash tests/workflow_checks.sh` 通过。
- **安装与迁移隔离测试**：`bash tests/install_migration.sh` 通过（仅影响新
  服务、未知端口不杀进程、旧文件保留、launchd 新标签）。
  本次服务/来源批次还要求 `bash tests/service_status.sh` 通过（隔离 HOME、
  临时 unit/plist 与 stub systemctl/launchctl 验证：同版本不同构建只有旧摘要
  标记 stale、无启动记录旧进程仍列出且 stale 为 unknown、在途请求排空后再由
  管理器重启、stdio 与其他服务存活、排空超时恢复接收且不强杀、无 drain 能力
  旧服务返回手动升级指引且不发信号、定义/PID 启动标识不符拒绝、替换启动失败
  返回可操作指引）。
- **Skills 打包与解包验证**：`bash scripts/check-skills-package.sh` 的
  Cargo 路径通过（离线十项安装、旧目录保留、解包后 71 个终端/UI 测试通过）；
  Nix 路径 **BLOCKED**（本机无 nix）。
- **CLI/Skills/发现/恢复/UI 集成**：见 `docs/skills/scenarios.md` 的
  2026-12-22 记录；除基线已知失败外通过，旧名仅出现在负向测试、迁移说明、
  历史记录和来源致谢（README/NOTICE）中。
- **`--lib` 全量（跳过 integration_tests）**：
  `cargo test --offline --lib -- --skip=integration_tests` 为 345 通过 /
  9 失败；同 9 项在未修改基线 `4d29479` 复现（Neovim 0.13 提示交互时序、
  目录 inode 复用、随机 token 伪造测试），非本次改名回归。
- **其余集成目标**：`debug_*`（除基线提示用例外）、`location_scope`、
  `resource_subscriptions`、`desktop_*`、`ssh_debug`、`ui_stress` 通过；
  `sandbox_lifecycle` 的目录变更用例如同在基线 `4d29479` 上因 inode 复用
  失败。确定性诊断/归约验收各 23/23 通过；`plugin_dev_eval.py` 25/25；
  `live_debug_eval.py` 4/5（A04 真实 PTY 提示在 Neovim 0.13 上超时，属上述
  基线提示时序问题）。
- **Nix 构建 / flake check**：**BLOCKED**（本机无 nix）。
- **真实桌面验收（macOS/Kitty/Wayland）**：**BLOCKED**（未在真实桌面执行；
  需维护者受控环境并通过 `desktop-acceptance.yaml` 提交结果）。
- **许可阻塞解除与 NOTICE（2026-12-22）**：`Cargo.toml` 统一为 `Apache-2.0`，新增
  `NOTICE` 并纳入 crate 与 Release 压缩包；`bash tests/release_checks.sh`、
  `bash tests/workflow_checks.sh` 等验证结果见本次本地提交记录。
- **远端历史重置（U8 部分）**：detach fork 与改名为 `pittcat/nvim-pilot` 已完成；
  干净历史根提交已于 2026-12-22 经维护者授权强制推送到 `main`，10 个旧
  `dependabot/*` 远端分支已删除。GitHub 历史 PR 的 `refs/pull/*` 或缓存提交链接
  仍可能由平台保留至回收清理，不影响 `main` 分支历史与提交列表。

本次未公开 Release、未执行 `cargo publish`。

## Optional external backend and trace records

The release does not bundle, download or auto-install `agent-tty`; terminal
TUI support is an explicitly selected optional integration against the
released 0.5.x CLI. The offline trace viewer exports are self-contained HTML
files produced by the release binary and require no Node, browser service or
network. Release gates run fake-CLI and archive acceptance without external
runtime dependencies; the separate external integration job verifies the
released CLI and real media when available.

## 服务与构建来源发布前核查

发布前除上述固定脚本外，核查以下接口与安装包一致性：

- `debug_get_environment.data.server_build` 能区分 MCP 进程与目标 Neovim：
  `git_sha`、`git_dirty`/`dirty`（无 Git 时 `dirty` 为 null，不伪造 clean）、
  `built_time_source`（区分 `SOURCE_DATE_EPOCH` 与 `build_clock`）以及
  `startup_exe_digest` 与 `current_exe_digest` 比较得出的 `stale_binary`
  （无启动证据为 null/unknown）。构建脚本监听 `.git/HEAD`、分支引用与
  `.git/index`，工作树变化会刷新 dirty 元数据。
- 每个受管 Skill 安装后在 `<dir>/<skill>/.nvim-pilot-skill.json` 原子写入
  manifest（`git_sha`、`catalog_version`、`content_digest`、逐文件哈希与
  `files_complete`），只记录磁盘上实际完成且匹配的文件；中断后不为未写文件
  背书。无 manifest 的旧安装报 `unknown`，本地改动报 `modified`。
- `service status` 与 `service restart` 仅覆盖本用户可验证归属的
  nvim-pilot HTTP 服务；重启前必须有本机受保护控制通道确认排空，禁止退化为
  直接发信号。脚本 `scripts/check-skills-package.sh` 同步校验打包后离线安装
  的每个 Skill 都带有合法 manifest（Cargo 路径可跑；无 Nix 环境时记录 Nix
  产物未验证，不得声称双产物均已验证）。


## 5. 配套资源包与离线安装（0.8.0 组件整合）

- 发布物除四个平台二进制压缩包外，还包含同版本资源包
  `nvim-pilot-resources-v<version>.tar.gz` 与 `.sha256`。资源包含 `forge/`
  源码、模板与 `uv.lock`，`lua/nvim-pilot/`（核心与 Cockpit），根
  `lux.toml`/`lux.lock`，`skills/`（含全局专用的 `nvim-forge` Skill）以及
  `LICENSE`、`NOTICE` 和各组件 MIT 许可，并带 `manifest.json`
  （`nvim-pilot-resources/v1`，逐文件 SHA-256 与 bundle 摘要）。
- `scripts/check-release.sh assets` 在原有四平台校验之外，强制要求资源包存在、
  校验和匹配，且归档内含 `manifest.json`、`forge/pyproject.toml`、
  `forge/uv.lock`、Lua/Cockpit 入口、Lux 清单、`.lux/5.1/` 下打包的 rxlua
  `src/rx.lua`、许可与两份核心 Skill。资源包打包会把仓库已同步的 rxlua
  `src/` 运行时放入 `.lux/5.1/`（`.lux` 内不需要同步其他依赖），因此全新
  `resources pack` / `resources install` 可直接运行受管实验。
- `release.yaml` 的 `resources` 作业使用 `scripts/build-resources.sh` 生成资源包；
  该脚本在 `.lux/5.1` 缺少 rxlua 时先执行 `lx sync --lua-version 5.1`（无本地
  `lx` 时经 `nix develop` 调用），打包后再次核对归档含 rxlua 文件，缺失即失败；
  `release-github` 的资产与摘要校验包含该归档。`nvim-pilot resources install
  --from <目录或归档或源码树>` 先逐文件校验，再写入版本目录并原子切换
  `current.json`；校验失败（损坏包、锁文件漂移、版本不符、符号链接、路径逃逸）
  不会触碰旧版本，`resources rollback` 可切回上一套完整版本。
- `install.sh` 在从源码树安装时自动执行 `resources install --from <checkout>`；
  Nix 构建通过 `postInstall` 以同一 `resources pack` 内容安装到
  `$out/share/nvim-pilot/resources/<version>`；Cargo 单独安装二进制没有资源，
  必须按报错提示或 README 执行 `nvim-pilot resources install` 安装配套资源包。
  `uv` 环境、Python 字节码缓存（`PYTHONPYCACHEPREFIX`）与缓存位于可写用户目录
  （`XDG_CACHE_HOME`/`~/.cache/nvim-pilot`），不向已安装资源树写入 `__pycache__`；
  资源包目录/归档校验同样忽略 `__pycache__` 与 `.pyc`/`.pyo`，同时仍拒绝任何清单内
  文件的改动或额外非缓存文件。
- `forge/` 的 Python wheel/sdist 通过 `hatch_build.py` 从 `skills/nvim-forge`
  打包 Skill；`nvim-pilot skills list` 现为 11 项，其中 `nvim-forge` 是全局
  专用项，生成工程仍只安装 10 个项目级 Skill。
- 未在本机执行的发布渠道（真实 crates.io 上传、GitHub Release 发布、远端
  `nix flake check`）需在具备凭据/网络的维护者环境补齐；本地均已由
  `tests/release_checks.sh`、`tests/workflow_checks.sh`、
  `tests/resources_cli.rs` 与 `scripts/check-skills-package.sh` 做了离线替代
  验证，不得以源码树直接运行代替安装后验证。

## Cockpit 联调证据门槛

PR、Nightly 和正式发布都先运行 `bash scripts/test-plugin-development.sh`。
该命令用本次构建的 Pilot 验证模板、原生 Lua、受管迭代、CLI/MCP 和离线证据；
它先串行构建并预编译全部测试二进制，再在受限并发池中运行独立作业（`NVIM_PILOT_JOBS` /
`--jobs`，默认 `min(4, max(1, cpu_count / 2))`），每个作业保留独立日志、退出码和首次失败。
`cargo-nextest` 最小版本为 0.9.140。Forge 必测报告为空、有跳过或失败时该作业失败。
具体操作与并行回退见[联合验收](development/acceptance.md)。
接下来的 CP 矩阵另行验证重复性和故障恢复。

发布候选（同一提交）必须同时具备以下证据，缺项、超时、清理未核验或首次失败均不能放行：

- **PR 快速门**：`.github/workflows/CI.yaml` 的 `cockpit-acceptance` 在 Linux +
  Neovim 0.13.0 上运行 `python3 tests/accept_cockpit.py --run --mode pr`，
  按计划对 CP01–CP04、CP06–CP14、CP16–CP18、CP23 独立重复 3 次，其余场景至少一次，
  再以 `--validate-dir` 聚合校验并上传证据分片。
- **Nightly**：`.github/workflows/nightly.yaml` 的 `cockpit-matrix` 在 Linux 与 macOS
  上分别运行 `--mode nightly`（CP01–CP23 每个适用变体独立重复 10 次，CP05 每平台
  一次 1000 轮，CP21 单列不抵扣 CP01/CP07；CP24 在授权的固定环境独立运行 3 次并
  写入 `NVIM_PILOT_CP24_AUTHORIZED` 环境）；`compat-core` 对最低 0.11.3 与 stable
  只跑核心回归，低于 0.13 不验证受管能力，且不得替代 0.13+ 矩阵。
- **Release 证据门**：`.github/workflows/release.yaml` 的 `evidence-gate` 先运行
  `tests/accept_cockpit.py --self-test`（去重、缺分片、首次失败保留、旧提交拒绝、
  清理核验），非 dry-run 时要求同一候选 SHA 存在成功的 Nightly 运行、运行
  `--mode release` 覆盖 CP24 并运行五模板安装工程测试
  `forge/tests/e2e/test_pilot.py`，同时检查基线报告
  `docs/reports/cockpit-baseline.md` 与开发者基准报告
  `docs/reports/pilot-development-benchmark.md`。`build`、`resources`、
  `release-github`、`release-cargo` 均依赖该作业。

聚合器由 `tests/accept_cockpit.py` 实现：预期样本按场景、变体、平台和重复次数展开；
`--run` 先串行执行一次 `cargo nextest list --locked --tests --message-format json`
预编译 CP 目标，再以 `cargo nextest run --profile accept --message-format libtest-json
--no-fail-fast --retries 0` 和精确 filterset `test(=name)` 执行每个样本，并记录实际
`cargo-nextest` 版本与每样本独立 stdout/stderr 日志。`--jobs N` 控制有限并发，
同一 `(scenario, variant)` 的重复样本串行；`--runner cargo-test` 保留为诊断回退路径，
`--jobs 1` / `NVIM_PILOT_JOBS=1` 可用单并发复现。
同一 `sample_id` 的完全重复上传会去重，冲突重复、缺分片、缺失独立重复、跨提交或
跨平台混入、清理未核验、非 `passed` 状态（含 blocked/skipped/incomplete/timeout）
都会使门槛失败；诊断性重试单独列出，不清除原始首次失败。CP24 缺少授权样本时记为
blocked，禁止用合成 `demo_panel` 代替。开发者基准（U5）在脚本化 oracle 下每项每模式
10 次，未观察到提速时如实记录 `speedup_observed: false`；只有正确率不降且两项中位
耗时均下降时才可报告提速，并公开样本量、分布和缺失 token 的不可用记录。
