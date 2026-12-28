# v4a sanitized user prompt and exchange

多语言同仓：Rust（纯 std）CLI 在 cli/（rsearch --dir --query 输出 JSON matches），独立纯 Lua 排序/汇总核心（无 vim、lua5.1 可独立测），basic 插件在 plugin/（namespace rsort）调用刚构建真实二进制；同输入含空格中文在 CLI/Lua API/编辑器命令一致，缺失报 spawn_error，旧 schema 报 invalid_output。
