# D02 平台与 Neovim 版本矩阵

执行日期：2026-12-26。当前环境：macOS Darwin 27.3.0 arm64；Neovim
0.13.0（LuaJIT 2.1.1795877850）；GitHub latest stable 查询结果为 v0.13.0。

| 平台 | Neovim 版本 | 状态 | 证据 |
|---|---|---|---|
| macOS arm64 | 0.13.0 | 通过 | `nvim-forge test --suite smoke --json`、`--suite all --json`（72/72），`nvim-forge check --json`（16 pass / 1 legacy skip / 0 fail） |
| macOS arm64 | 最新稳定版 | 与 0.13.0 同一版本，不重复执行 | 查询 `releases/latest` 返回 v0.13.0；按“同一版本只跑一次”执行一次 |
| Linux | 0.13.0 | 未验证 | 当前机器无 Linux 测试环境 |
| Linux | 最新稳定版 | 未验证 | 当前机器无 Linux 测试环境 |

已知限制：macOS/Linux 跨平台矩阵中的 Linux 组合未执行，不标记为通过。
