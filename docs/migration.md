# 从 nvim-mcp 手动迁移到 Nvim Pilot

本指南面向已经安装 `linw1995/nvim-mcp`（或更早的 `nvim-mcp` 自建版本）的用户。
迁移是**一次性手动操作**：Nvim Pilot 不提供旧命令转发、旧 Lua 模块、旧环境变量、
旧 Socket 发现、旧服务别名或旧 Skill 映射，也不自动删除旧文件。

MCP 工具名称、参数、权限和资源语义保持不变；客户端里的 MCP server 键名
（例如 `nvim`）可以继续使用，只需要更新启动命令、插件和授权。

## 1. 标识对照

| 类别 | 旧标识（nvim-mcp） | 新标识（nvim-pilot） |
| --- | --- | --- |
| 仓库 / 插件源 | `linw1995/nvim-mcp` | `pittcat/nvim-pilot` |
| Cargo 包 / 二进制 / 命令 | `nvim-mcp` | `nvim-pilot` |
| Rust crate 导入 | `nvim_mcp` | `nvim_pilot` |
| Lua 模块 | `require("nvim-mcp")` | `require("nvim-pilot")` |
| 插件 Socket | `/tmp/nvim-mcp.*.sock` | `/tmp/nvim-pilot.*.sock` |
| 环境变量 | `NVIM_MCP_*` | `NVIM_PILOT_*` |
| macOS 服务 | `com.github.linw1995.nvim-mcp` | `com.github.pittcat.nvim-pilot` |
| systemd 服务 | `nvim-mcp.service` | `nvim-pilot.service` |
| 数据目录（服务日志） | `~/.local/share/nvim-mcp` | `~/.local/share/nvim-pilot` |
| 主 Skill | `nvim-mcp` | `nvim-pilot` |
| 调试 / 沙箱目录 | `nvim-mcp-dbg-*` | `nvim-pilot-dbg-*` |
| 所有权记录文件 | `.nvim-mcp-ownership.json` | `.nvim-pilot-ownership.json` |
| 本地调试命令 | `:NvimMcpDebug*` | `:NvimPilotDebug*` |

九个功能型 Skill 的名称保持不变：`nvim-context`、`nvim-debug`、
`nvim-plugin-dev`、`nvim-theme-dev`、`nvim-config-fix`、`nvim-lsp-debug`、
`nvim-performance`、`generate-safe-nvim-lua`、`rewrite-unsafe-nvim-lua`。

插件 Socket 的完整格式是
`/tmp/nvim-pilot.<escaped-root>.<pid>.sock`，Lua 子模块为
`nvim-pilot.ui`、`nvim-pilot.recorder` 和 `nvim-pilot.runtime`。

## 2. 迁移前备份

先记录当前状态，不要批量删除任何按旧名称匹配的文件；它们可能来自另一套仍在
使用的上游安装。

```bash
STAMP="$(date +%Y%m%d%H%M%S)"
BACKUP="$HOME/nvim-mcp-backup-$STAMP"
mkdir -p "$BACKUP"

# MCP 客户端配置（按实际客户端替换）
cp -a "$HOME/.claude.json" "$BACKUP/" 2>/dev/null || true
cp -a "$HOME/.codex/config.toml" "$BACKUP/" 2>/dev/null || true

# Neovim 配置和插件目录
cp -a "$HOME/.config/nvim" "$BACKUP/nvim-config"
# lazy.nvim 插件目录按实际路径备份
old_plugin_dir="$HOME/.local/share/nvim/lazy/nvim-mcp"
cp -a "$old_plugin_dir" "$BACKUP/nvim-mcp.plugin" 2>/dev/null || true

# Skills
for dir in "$HOME/.agents/skills" "$HOME/.claude/skills"; do
  [ -d "$dir" ] && cp -a "$dir" "$BACKUP/$(basename "$(dirname "$dir")")-skills"
done

# 旧服务和旧数据
old_plist="com.github.linw1995.nvim-mcp.plist"
cp -a "$HOME/.config/systemd/user/nvim-mcp.service" "$BACKUP/" \
  2>/dev/null || true
cp -a "$HOME/Library/LaunchAgents/$old_plist" "$BACKUP/" \
  2>/dev/null || true
cp -a "$HOME/.local/share/nvim-mcp" "$BACKUP/nvim-mcp-data" \
  2>/dev/null || true

# 旧二进制（只记录路径，不需要复制时删除这行）
command -v nvim-mcp >"$BACKUP/old-binary-path.txt" 2>/dev/null || true
```

## 3. 停止旧环境

1. **停止旧服务。** 只停止旧的 `nvim-mcp` 服务，不改系统服务管理器里的其他单元。

   ```bash
   # systemd（Linux）
   systemctl --user stop nvim-mcp.service
   systemctl --user disable nvim-mcp.service
   systemctl --user status nvim-mcp.service || true

   # launchd（macOS）
   launchctl bootout "gui/$(id -u)/com.github.linw1995.nvim-mcp" 2>/dev/null || true
   launchctl list | grep -E 'linw1995.*nvim-mcp' || true
   ```

   如果服务文件仍存在，保留备份后移到备份目录；不要覆盖或删除未知服务。

2. **确认端口。**

   ```bash
   lsof -nP -iTCP:8080 -sTCP:LISTEN
   # 或者：ss -ltnp 'sport = :8080'
   ```

   如果端口仍被旧进程占用，确认 PID 后只停止你自己的旧进程；安装脚本不会停止
   未知进程。若无法确定归属，改用另一个端口（例如 `--port 9090`）。

3. **关闭旧的 Neovim 实例**，避免旧 Socket 和新实例同时存在：

   ```bash
   nvim --server "$SOCKET" --remote-send '<C-\><C-n>:qa!<CR>'  # 按需逐一关闭
   ```

4. **移出旧主 Skill。** 先保留备份，再将 `nvim-mcp` 主 Skill 目录从客户端实际
   读取的目录移到备份目录；九个同名功能型 Skill 会在下一步用新版本覆盖：

   ```bash
   # 示例：~/.agents/skills；Claude Code 通常是 ~/.claude/skills
   mv "$HOME/.agents/skills/nvim-mcp" "$BACKUP/old-skill-nvim-mcp"
   ```

## 4. 安装 Nvim Pilot

二进制和 Neovim 插件分别安装。仓库、Nix 和 `lazy.nvim` 入口现已可用；crates.io
包随 `0.8.0` 发布。发布前可直接从 Git 安装：

```bash
cargo install --git https://github.com/pittcat/nvim-pilot.git nvim-pilot --locked
```

或在本地源码目录执行 `cargo install --path .` 构建安装。

插件（`lazy.nvim`）示例：

```lua
return {
    {
        "pittcat/nvim-pilot",
        build = "cargo install --path .",
        opts = {},
    },
}
```

迁移旧插件条目时，把 `linw1995/nvim-mcp` 改为 `pittcat/nvim-pilot`。如果配置
里有显式调用，替换为：

```lua
require("nvim-pilot").setup({})
```

旧的 `require("nvim-mcp")` 在新环境中会直接加载失败，这是预期的；不要创建同名
兼容模块。自定义工具（`opts.custom_tools`）继续通过 `setup(opts)` 传入即可。

安装二进制：

```bash
cargo install --path . --force --locked
nvim-pilot --version
```

如果旧二进制位于 `~/.local/bin/nvim-mcp`，从 PATH 中移除它（或保留在备份目录）；
新包只安装 `nvim-pilot`，不会删除旧文件。

## 5. 替换环境变量和客户端配置

把所有 `NVIM_MCP_*` 替换为对应的 `NVIM_PILOT_*`。常见的对应关系：

| 旧变量 | 新变量 |
| --- | --- |
| `NVIM_MCP_DISABLE` | `NVIM_PILOT_DISABLE` |
| `NVIM_MCP_PLUGIN_DIR` | `NVIM_PILOT_PLUGIN_DIR` |
| `NVIM_MCP_RUNTIME_DIR` | `NVIM_PILOT_RUNTIME_DIR` |
| `NVIM_MCP_PROMPT_AUTO_DISMISS` | `NVIM_PILOT_PROMPT_AUTO_DISMISS` |
| `NVIM_MCP_HTTP_PORT` | `NVIM_PILOT_HTTP_PORT` |
| `NVIM_MCP_HTTP_HOST` | `NVIM_PILOT_HTTP_HOST` |
| `NVIM_MCP_CONNECT` | `NVIM_PILOT_CONNECT` |

测试相关变量也同理改名，例如 `NVIM_MCP_BIN`、`NVIM_MCP_TEST_FILE`、
`NVIM_MCP_RESULT_PATH` 分别改为 `NVIM_PILOT_BIN`、`NVIM_PILOT_TEST_FILE`、
`NVIM_PILOT_RESULT_PATH`。

旧变量不会被读取。客户端注册示例：

```bash
# stdio
claude mcp add --transport stdio --scope local nvim -- nvim-pilot --connect auto
codex mcp add nvim -- nvim-pilot --connect auto

# HTTP
nvim-pilot --http-port 8080 --connect auto
claude mcp add -s local --transport http nvim http://127.0.0.1:8080
```

外部编辑 hook 也要把命令从 `nvim-mcp hook` 改为 `nvim-pilot hook`，见
`docs/skills/setup.md` 第 "Optional external edit hooks" 节。更新客户端命令后，
客户端会把它当作新的 MCP server，需要重新确认连接和授权；不要复用旧服务进程
或旧 LAUNCH 环境。

## 6. 安装 Skills

```bash
# 预览，不写文件
nvim-pilot skills install --dir "$HOME/.agents/skills" --dry-run

# 首次安装全部十项（会创建新的 nvim-pilot 主 Skill；旧 nvim-mcp 目录不会被自动删除）
nvim-pilot skills install --dir "$HOME/.agents/skills"

# 若检测到冲突，先备份个人修改后再强制更新
nvim-pilot skills install --dir "$HOME/.agents/skills" --force
```

如果目录里仍有旧的 `nvim-mcp` 目录，安装器会把它当作额外文件保留；确认新
`nvim-pilot` 主 Skill 可用后再按第 3 步手动移走旧目录。`nvim-pilot skills
install nvim-mcp --dir ...` 会因未知 Skill 而失败，这是预期的。

对每个客户端实际读取的目录（例如 `~/.agents/skills`、`~/.claude/skills`）重复
以上操作，并核对清单：

```bash
nvim-pilot skills list   # 恰好十项，主入口为 nvim-pilot
```

## 7. 启动并验证新环境

```bash
# 启动旧服务之外的唯一新服务（Linux）
./install.sh --binary "$(command -v nvim-pilot)" --port 8080
systemctl --user status nvim-pilot.service

# 或 macOS
./install.sh --binary "$(command -v nvim-pilot)" --port 8080
launchctl list | grep com.github.pittcat.nvim-pilot
```

确认只有一份新服务在运行，且端口监听者属于新进程：

```bash
lsof -nP -iTCP:8080 -sTCP:LISTEN
pgrep -af 'nvim-pilot (--http-port|--connect)'
```

然后在项目内启动带插件的 Neovim，验证：

```bash
nvim-pilot instances list --json
nvim-pilot instances inspect --project "$PWD" --json
```

在客户端中重新连接并确认实例（PID、工作目录、buffer）。`nvim-pilot setup`
会打印完整的离线说明和排错步骤。

旧环境留下的 `/tmp/nvim-mcp.*.sock`、旧的 `vim.g.nvim_mcp_*` 变量、旧的
`.nvim-mcp-ownership.json` 和旧调试目录**不会被新插件或服务器接管**；确认旧
Neovim 全部退出后，可按需从文件系统清理它们。旧的 `NvimMcpDebug*` 命令也不存在，
请使用 `NvimPilotDebugStatus`、`NvimPilotDebugStop`、`NvimPilotDebugRevoke` 和
`NvimPilotDebugMark`。

## 8. 恢复旧环境（回滚）

如果需要回到迁移前版本，只恢复备份，不要覆盖新环境以外的文件：

1. 停止并禁用新服务，移走 `nvim-pilot.service` / `com.github.pittcat.nvim-pilot.plist`。
2. 恢复备份的 Neovim 配置和旧插件目录（`nvim-mcp`）。
3. 恢复 MCP 客户端配置，并恢复旧 Skills 目录（把旧的 `nvim-mcp` 主 Skill 移回）。
4. 恢复旧二进制并重新安装/启动旧服务（使用旧服务单元或 plist 备份）。
5. 验证旧版本可独立工作：`nvim-mcp --version`、`nvim-mcp instances list --json`，
   并确认端口监听者属于旧进程。

如果旧服务和新服务使用同一端口，先确认新服务已停止；不要把两者同时指向同一个
端口或让两个插件在同一次 Neovim 会话中同时注册 socket。

## 9. 组件迁移：nvim-forge 与 nvim-cockpit

Nvim Pilot 0.8.0 之后把原来的两个独立仓库作为组件并入本仓库，并保留各自的
源提交历史、版权与许可证。合并前的行为基线以以下提交为准，完整快照（每个
文件的 SHA-256、未跟踪文件清单与归类）记录在 `docs/migration/sources.json`：

| 组件 | 源仓库 | 源提交 | 许可证 | 导入前缀 | 合并时最终位置 |
| --- | --- | --- | --- | --- | --- |
| `forge` | `pittcat/nvim-forge` (`master`) | `20aade73a59af5c954611ede7a7c466f31ef8d6e` | MIT（`forge/LICENSE`） | `forge/` | `forge/` |
| `cockpit` | `pittcat/nvim-cockpit` (`main`) | `a95bbbabdb3724644414c5d92b94bab0d9bf24ad` | MIT（`lua/nvim-pilot/cockpit/LICENSE`） | `lua/nvim-pilot/cockpit/` | `lua/nvim-pilot/cockpit/*.lua`、`plugin/nvim_pilot_cockpit.lua`、`tests/cockpit/`、`doc/`、`scripts/cockpit/` |

根目录继续使用 Apache-2.0；两个组件的 MIT 许可证全文分别保存在
`forge/LICENSE` 与 `lua/nvim-pilot/cockpit/LICENSE`，原第三方声明同时保留
（Cockpit 的 `THIRD_PARTY.md` 说明 rxlua 0.0.3 与仅测试用的 mini.nvim）。
源仓库的提交历史通过两次与大仓库的合并提交保留在 `git log` 中；导入时先
按前缀放入完整文件树，再在“嵌入 Cockpit”单元中按上表重排路径，原路径仍可
在历史中追溯。

### 路径映射

Forge 保持原目录结构：源路径 `P` → `forge/P`。

Cockpit 的源路径到最终路径映射如下（第一步先整体落在
`lua/nvim-pilot/cockpit/`，随后重排）：

| 源路径 | 最终路径 |
| --- | --- |
| `lua/nvim_cockpit/**` | `lua/nvim-pilot/cockpit/**`（模块名 `nvim-pilot.cockpit.*`） |
| `plugin/nvim_cockpit.lua` | `plugin/nvim_pilot_cockpit.lua` |
| `tests/**` | `tests/cockpit/**` |
| `scripts/test.lua`、`scripts/dev.lua`、`scripts/lib/dependencies.lua`、`scripts/verify*.lua` 等 | `scripts/cockpit/**` |
| `doc/nvim_cockpit.txt` | `doc/nvim-pilot-cockpit.txt` |
| `lux.toml` / `lux.lock` | 合并进根目录 `lux.toml` / `lux.lock` |
| `LICENSE`、`THIRD_PARTY.md` | `lua/nvim-pilot/cockpit/LICENSE`、`lua/nvim-pilot/cockpit/THIRD_PARTY.md` |
| 其余仓库元数据（`.agents/`、`.claude/`、`.codex/`、`docs/reports/` 等） | 仅保留在 Git 历史，不进入最终运行时目录 |

### 导入前核对与还原

`scripts/preserve-sources.sh` 是导入前的核对与回退工具：

```bash
# 1) 核对源工作区与清单完全一致；任何未追踪且未在清单中归类的文件都会阻止切换
scripts/preserve-sources.sh check --component forge \
  --source /path/to/nvim-forge
scripts/preserve-sources.sh check --component cockpit \
  --source /path/to/nvim-cockpit

# 2) 从本仓库历史中还原两个组件的迁移前快照，并与清单逐文件摘要对照
scripts/preserve-sources.sh restore --component forge --dest /tmp/restore-forge
scripts/preserve-sources.sh restore --component cockpit --dest /tmp/restore-cockpit
```

`check` 只读，不会删除或改写源仓库；存在未归属的已修改文件或未跟踪文件时
返回非零并保留全部源文件。导入时 `forge` 的 `session_control.json` 属于临时
会话状态，已在清单中归类为 `excluded_session_state`，不随组件导入。


### Cockpit 模块迁移到 `nvim-pilot.cockpit`

嵌入式 Cockpit 的 Lua 模块命名空间从 `nvim_cockpit` 改为 `nvim-pilot.cockpit`：

| 旧用法 | 新用法 |
| --- | --- |
| `require("nvim_cockpit")` | `require("nvim-pilot.cockpit")` |
| `require("nvim_cockpit.events")` | `require("nvim-pilot.cockpit.events")` |
| `require("nvim_cockpit.runs")` | `require("nvim-pilot.cockpit.runs")` |
| `require("nvim_cockpit.resources")` | `require("nvim-pilot.cockpit.resources")` |
| `require("nvim_cockpit.health")` | `require("nvim-pilot.cockpit.health")` |
| `plugin/nvim_cockpit.lua` 中的 `:Cockpit` / `:NvimCockpitStatus` | `plugin/nvim_pilot_cockpit.lua` 保留同名命令，按需加载 |
| `:checkhealth nvim_cockpit` | `:checkhealth nvim-pilot.cockpit`（或 `:checkhealth nvim-pilot`） |
| `doc/nvim_cockpit.txt` | `doc/nvim-pilot-cockpit.txt` |

启用方式也改为显式选择：`require("nvim-pilot").setup({ cockpit = { ... } })`
或 `require("nvim-pilot").setup_cockpit({ ... })`。Neovim 0.11.3–0.12 只运行
基础能力，不加载 Cockpit 或 `rx`；0.13+ 在缺 `rxlua`、检测到旧
`nvim-cockpit` 插件或目标配置无效时拒绝启用 Cockpit，但基础插件与实例连接
继续可用。旧 `nvim_cockpit` 模块不再提供兼容别名；同时安装旧插件时，新插件
入口会跳过命令注册并提示停用旧插件，`setup` 在启用 Cockpit 前检测到旧插件
已加载也会明确拒绝。

Cockpit 测试随主仓库运行（先 `lx sync --lua-version 5.1`）：

```bash
nvim --headless -u tests/cockpit/minimal_init.lua -l tests/cockpit/scripts/test.lua --suite unit
nvim --headless -u tests/cockpit/minimal_init.lua -l tests/cockpit/scripts/test.lua --suite integration
nvim --headless -u tests/cockpit/minimal_init.lua -l tests/cockpit/scripts/test.lua --suite ui
nvim --headless -u tests/cockpit/minimal_init.lua -l tests/cockpit/scripts/test.lua --suite smoke
```

### 回退路径

源仓库不在迁移过程中被删除或改写。如需回到合并前的状态：

1. 在 Nvim Pilot 中检出导入前的提交（或直接使用原仓库工作区继续工作）；
2. 若只回退某个组件，使用 `preserve-sources.sh restore` 从清单记录的历史快照
   导出到独立目录核对后替换；
3. 已安装的旧版 CLI/Skill 按发布文档使用上一版本二进制与 Skills 目录恢复。
