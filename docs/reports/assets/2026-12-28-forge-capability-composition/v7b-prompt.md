# v7b sanitized user prompt and exchange

插件连接本地长驻 Python 子进程服务，硬性要求换行分隔 JSON Lines 协议，禁止 Content-Length 帧与 JSON-RPC 信封，真实 server.py 自测与插件直连，关闭只清理自有子进程。
