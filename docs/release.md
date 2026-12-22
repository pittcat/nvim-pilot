# Nvim Pilot 发布记录与操作手册

本文档记录独立发布的前置条件、许可核对结论、受控发布流程和渠道恢复规则。
规划与本地准备不授权远端操作；解除 Fork、仓库改名、公开 Release 和 Cargo
发布必须由有权限的维护者明确授权后执行。

## 1. 许可状态（阻塞公开分发）

**当前状态：BLOCKED — 需要维护者或权利方确认后才能公开发布。**

核对结果（基线 `4d29479`，对应上游 `linw1995/nvim-mcp` 的 `0.7.2` 开发状态）：

- `LICENSE` 由提交 `3db2598`（作者：林玮 / Jade Lin，2025-08-07）添加，正文是
  **Apache License 2.0**（201 行），包含 Apache 2.0 的通知与署名要求。
- `Cargo.toml` 从提交 `0aaa405`（同一作者，2025-07-23）起声明
  `license = "MIT"`，与仓库根 `LICENSE` 不一致。
- 上游 `/vendor/vt100` 是 `vt100` 0.15.2，MIT（作者 Jesse Luehrs）；本地有
  组合字符（grapheme cluster）补丁。该实现已按 KTD3 迁入 `src/vt100/` 内部模块，
  保留 `src/vt100/LICENSE` 与 `src/vt100/UPSTREAM.md` 归属说明，发布时不会退回
  未打补丁的注册表版本。
- 提交作者统计：林玮 (Jade Lin) 215 次，`pittcat` 154 次，dependabot[bot]
  56 次，GitHub Copilot 相关 10 次，Steffen Beyer 1 次（`e40b429`，2 行）。
  仓库内未发现 CLA 或 NOTICE 文件。
- 贡献来源核对：上游的 `Cargo.toml` MIT 声明与 `LICENSE` Apache-2.0 声明存在
  冲突；不能由自动化流程擅自改授许可。若最终确认 Apache-2.0，需要保留版权与
  许可声明、在修改的文件中说明变更并附上适用的 NOTICE（当前仓库无 NOTICE）；
  若确认 MIT，也需保留版权许可文本。

**维护者待办**：确认权利归属与所选许可，记录依据（例如在提交或 `LICENSE`
中明确说明），然后使 `Cargo.toml` 的 `license` 与根 `LICENSE` 一致。无法确定时
联系权利方澄清。`scripts/check-release.sh preflight` 在非预演模式下会校验该一致
性并拒绝发布，直到此问题解决。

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
  `macos-arm64`。产物包含 `nvim-pilot`、许可、插件安装说明和迁移说明，并生成
  每个压缩包的 SHA256 清单。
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

当前候选版状态：发布阻塞于第 1 节的许可元数据冲突；远端切换与公开发布仍待维护者
明确授权。

## 8. 本地准备验证记录（2026-12-22，基线工作树）

以下检查已在本机执行并记录；未执行或受限项目明确标记为 BLOCKED，不计作
通过：

- **格式与 Clippy**：`cargo fmt --all -- --check`、
  `cargo clippy --offline --all-targets --all-features -- -D warnings` 通过。
- **发布校验脚本单测**：`bash tests/release_checks.sh` 通过（许可/版本/标签/
  摘要/渠道恢复/桌面状态/索引校验）。
- **工作流静态检查**：`bash tests/workflow_checks.sh` 通过。
- **安装与迁移隔离测试**：`bash tests/install_migration.sh` 通过（仅影响新
  服务、未知端口不杀进程、旧文件保留、launchd 新标签）。
- **Skills 打包与解包验证**：`bash scripts/check-skills-package.sh` 的
  Cargo 路径通过（离线十项安装、旧目录保留、解包后 71 个终端/UI 测试通过）；
  Nix 路径 **BLOCKED**（本机无 nix）。
- **CLI/Skills/发现/恢复/UI 集成**：见 `docs/skills/scenarios.md` 的
  2026-12-22 记录；除基线已知失败外通过，旧名仅出现在负向测试/迁移/历史
  记录。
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
- **远端切换/发布（U8）**：**未执行**：需维护者明确授权，且第 1 节许可
  阻塞未解除。

未执行远端操作、未公开 Release、未执行 `cargo publish`。
