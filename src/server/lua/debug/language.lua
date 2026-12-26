-- Language service and parser state. Read-only: no client is started, no
-- formatting runs and no parser is installed.
local params = vim.json.decode(...)
local warnings = {}

local METHODS = {
    "textDocument/definition",
    "textDocument/references",
    "textDocument/hover",
    "textDocument/completion",
    "textDocument/rename",
    "textDocument/formatting",
    "textDocument/rangeFormatting",
    "textDocument/codeAction",
    "textDocument/semanticTokens/full",
}

local function opt(value)
    if value == nil or value == vim.NIL then
        return nil
    end
    return value
end

local function opt_id(value)
    value = opt(value)
    if type(value) ~= "number" then
        return nil
    end
    return math.floor(value)
end

local function fail(code, message)
    return { error = { code = code, message = message } }
end

local function buffer_scope(buf)
    local name = vim.api.nvim_buf_get_name(buf)
    if name == "" then
        return "buffer:<unnamed>"
    end
    return "buffer:" .. vim.fn.fnamemodify(name, ":p")
end

local function target_buffer(request)
    local buf = opt_id(request.buffer) or vim.api.nvim_get_current_buf()
    if not vim.api.nvim_buf_is_valid(buf) then
        return nil, "buffer is not valid: " .. tostring(buf)
    end
    return buf, nil
end

local function supports(client, method, buf)
    local ok, result = pcall(function()
        return client:supports_method(method, buf)
    end)
    if not ok then
        ok, result = pcall(function()
            return client:supports_method(method)
        end)
    end
    return ok and result == true
end

local function client_record(client, buf)
    local config = client.config or {}
    -- An in-process server has a function as its command.
    local cmd = type(config.cmd) == "table" and config.cmd or {}
    local record = {
        id = client.id,
        name = client.name,
        attached = client.attached_buffers ~= nil and client.attached_buffers[buf] ~= nil,
        root_dir = client.root_dir or config.root_dir,
        cmd = cmd,
        cmd_type = type(config.cmd),
        cmd_available = (#cmd > 0) and vim.fn.executable(cmd[1]) == 1 or nil,
        filetypes = config.filetypes,
        capabilities = {},
        source = "observed",
        basis = "vim.lsp.get_clients()",
    }
    for _, method in ipairs(METHODS) do
        record.capabilities[method] = supports(client, method, buf)
    end
    return record
end

local function lsp(request)
    local buf, err = target_buffer(request)
    if err then
        return fail("invalid_params", err)
    end
    local ok, clients = pcall(vim.lsp.get_clients)
    if not ok then
        return fail("lsp_unavailable", tostring(clients))
    end

    local data = {
        buffer = {
            id = buf,
            name = vim.api.nvim_buf_get_name(buf),
            filetype = vim.bo[buf].filetype,
            scope = buffer_scope(buf),
        },
        clients = {},
        attached = {},
        source = "observed",
        basis = "vim.lsp.get_clients(), client:supports_method() and vim.diagnostic.get()",
    }

    local formatters = {}
    local definition_supporters = {}
    for _, client in ipairs(clients) do
        local record = client_record(client, buf)
        table.insert(data.clients, record)
        if record.attached then
            table.insert(data.attached, record.name)
            if record.capabilities["textDocument/definition"] then
                table.insert(definition_supporters, record.name)
            end
            if
                record.capabilities["textDocument/formatting"] or record.capabilities["textDocument/rangeFormatting"]
            then
                table.insert(formatters, {
                    name = record.name,
                    kind = "lsp",
                    source = "observed",
                    basis = "attached client supports textDocument/formatting",
                })
            end
        end
    end

    if #data.attached == 0 then
        data.definition = {
            available = false,
            basis = "no language server client is attached to this buffer",
            source = "observed",
        }
    elseif #definition_supporters == 0 then
        data.definition = {
            available = false,
            basis = "attached clients do not support textDocument/definition: " .. table.concat(data.attached, ", "),
            source = "observed",
        }
    else
        data.definition = {
            available = true,
            basis = "clients supporting textDocument/definition: " .. table.concat(definition_supporters, ", "),
            source = "observed",
        }
    end

    -- External formatter plugins are reported from what is already loaded.
    local external = {
        { module = "conform", command = "ConformInfo" },
        { module = "null-ls", command = "NullLsInfo" },
    }
    for _, candidate in ipairs(external) do
        if package.loaded[candidate.module] ~= nil or vim.fn.exists(":" .. candidate.command) == 2 then
            table.insert(formatters, {
                name = candidate.module,
                kind = "plugin",
                command = candidate.command,
                source = "observed",
                basis = "module is loaded or its info command exists; formatting was not triggered",
            })
        end
    end
    data.formatters = {
        providers = formatters,
        duplicates = #formatters > 1,
        source = "observed",
        basis = "attached clients and loaded formatter plugins",
    }

    local severity_names = { [1] = "ERROR", [2] = "WARN", [3] = "INFO", [4] = "HINT" }
    local counts = { ERROR = 0, WARN = 0, INFO = 0, HINT = 0 }
    local diagnostics = {}
    local diag_ok, list = pcall(vim.diagnostic.get, buf)
    if diag_ok then
        for index, diagnostic in ipairs(list) do
            local name = severity_names[diagnostic.severity] or "UNKNOWN"
            counts[name] = (counts[name] or 0) + 1
            if index <= 20 then
                table.insert(diagnostics, {
                    severity = name,
                    message = vim.split(diagnostic.message, "\n", { plain = true })[1],
                    line = diagnostic.lnum,
                    col = diagnostic.col,
                    source = diagnostic.source,
                })
            end
        end
        if #list > 20 then
            table.insert(warnings, ("only the first 20 of %d diagnostics are listed"):format(#list))
        end
    else
        table.insert(warnings, "diagnostics could not be read: " .. tostring(list))
    end
    data.diagnostics = { counts = counts, items = diagnostics }

    local log_tail = opt_id(request.log_tail)
    if log_tail and log_tail > 0 then
        local wanted = math.min(log_tail, 200)
        local log = { included = true, available = false, requested_lines = wanted }
        local path_ok, path = pcall(vim.lsp.get_log_path)
        if path_ok and vim.fn.filereadable(path) == 1 then
            -- Read only the tail of the file instead of loading all of it.
            local MAX_BYTES = 64 * 1024
            local open_ok, fd = pcall(vim.uv.fs_open, path, "r", 0)
            if open_ok and fd then
                local stat_ok, stat = pcall(vim.uv.fs_fstat, fd)
                local size = stat_ok and stat and stat.size or 0
                local offset = math.max(0, size - MAX_BYTES)
                local read_ok, data = pcall(vim.uv.fs_read, fd, size - offset, offset)
                pcall(vim.uv.fs_close, fd)
                if read_ok and type(data) == "string" then
                    if offset > 0 then
                        local first_newline = data:find("\n", 1, true)
                        if first_newline then
                            data = data:sub(first_newline + 1)
                        end
                        table.insert(
                            warnings,
                            ("only the last %d KiB of the LSP log was read"):format(math.floor(MAX_BYTES / 1024))
                        )
                    end
                    local lines = {}
                    for line in (data .. "\n"):gmatch("(.-)\n") do
                        table.insert(lines, line)
                    end
                    if #lines > 0 and lines[#lines] == "" then
                        table.remove(lines)
                    end
                    local tail = {}
                    local first = math.max(1, #lines - wanted + 1)
                    for index = first, #lines do
                        table.insert(tail, lines[index])
                    end
                    if first > 1 then
                        table.insert(warnings, ("only the last %d of %d log lines were returned"):format(#tail, #lines))
                    end
                    log.available = true
                    log.path = path
                    log.lines = tail
                    log.returned_lines = #tail
                else
                    table.insert(warnings, "the LSP log could not be read: " .. tostring(data))
                end
            else
                table.insert(warnings, "the LSP log could not be opened: " .. tostring(fd))
            end
        end
        data.log = log
    else
        data.log = { included = false, basis = "pass log_tail to read the LSP log" }
    end

    return { data = data, warnings = warnings }
end

local function position(request, buf)
    local row = opt_id(request.row)
    local col = opt_id(request.col)
    if row == nil then
        local win = nil
        for _, candidate in ipairs(vim.api.nvim_list_wins()) do
            if vim.api.nvim_win_get_buf(candidate) == buf then
                win = candidate
                break
            end
        end
        if not win then
            return nil, nil, "the buffer is not shown in any window; pass row and col"
        end
        local cursor = vim.api.nvim_win_get_cursor(win)
        row = cursor[1] - 1
        col = cursor[2]
    end
    col = col or 0
    local line_count = vim.api.nvim_buf_line_count(buf)
    if row < 0 or row >= line_count then
        return nil, nil, ("row %d is outside the buffer (0..%d)"):format(row, line_count - 1)
    end
    local line = vim.api.nvim_buf_get_lines(buf, row, row + 1, false)[1] or ""
    if col < 0 or col > #line then
        return nil, nil, ("col %d is outside line %d (0..%d bytes)"):format(col, row, #line)
    end
    return row, col, nil
end

local function parsers_for(languages)
    local records = {}
    for _, language in ipairs(languages) do
        local ok = pcall(vim.treesitter.language.inspect, language)
        table.insert(records, {
            language = language,
            available = ok,
            source = "observed",
            basis = "vim.treesitter.language.inspect; no parser was installed",
        })
    end
    return records
end

local function treesitter(request)
    local buf, err = target_buffer(request)
    if err then
        return fail("invalid_params", err)
    end
    local row, col, pos_err = position(request, buf)
    if pos_err then
        return fail("invalid_position", pos_err)
    end
    local data = {
        buffer = {
            id = buf,
            name = vim.api.nvim_buf_get_name(buf),
            filetype = vim.bo[buf].filetype,
            syntax = vim.bo[buf].syntax,
            scope = buffer_scope(buf),
        },
        position = {
            row = row,
            col = col,
            coordinate_system = "zero_based_row_and_utf8_byte_column",
        },
        source = "observed",
        basis = "attached treesitter parser and query APIs (never creates a parser)",
    }

    local parser, state = TSProbe.locate(buf)
    data.parser_attached = state.parser_attached
    data.highlighter_active = state.highlighter_active
    data.highlighter = {
        active = state.highlighter_active,
        source = state.highlighter_active == vim.NIL and "unknown" or "observed",
        basis = "vim.treesitter.highlighter.active",
    }

    if not parser then
        local lang = vim.treesitter.language.get_lang(vim.bo[buf].filetype)
        data.parser = {
            available = false,
            parser_attached = state.parser_attached,
            source = state.source,
            basis = state.basis,
        }
        data.injections = {}
        data.parsers = parsers_for({ lang or vim.bo[buf].filetype })
        data.captures = {}
        data.node = vim.NIL
        table.insert(warnings, state.basis)
        return { data = data, warnings = warnings }
    end

    local ok, language = pcall(function()
        return parser:lang()
    end)
    if not ok or type(language) ~= "string" then
        data.parser = {
            available = false,
            parser_attached = state.parser_attached,
            source = "unknown",
            basis = "the attached treesitter parser did not report a language",
        }
        data.captures = {}
        data.parsers = parsers_for({ vim.bo[buf].filetype })
        return { data = data, warnings = warnings }
    end

    local captures, report = TSProbe.captures(parser, buf, row, col)
    local languages = { language }
    vim.list_extend(languages, report.injections)
    data.parser = {
        available = true,
        language = language,
        parser_attached = state.parser_attached,
        source = "observed",
        basis = state.basis,
    }
    data.injections = report.injections
    data.languages = report.languages
    data.parsers = parsers_for(languages)
    local files_ok, files = pcall(vim.treesitter.query.get_files, language, "highlights")
    data.query_files = files_ok and files or {}

    if report.stale then
        table.insert(warnings, "one or more treesitter trees were stale and re-parsed in place")
    end
    if report.unparsed then
        table.insert(
            warnings,
            "one or more treesitter languages had not been parsed yet and were parsed by the existing parser"
        )
    end
    for _, reason in ipairs(report.reasons) do
        table.insert(warnings, reason)
    end

    local node_ok, node = pcall(function()
        return parser:named_node_for_range({ row, col, row, col })
    end)
    if node_ok and node then
        local start_row, start_col, end_row, end_col = node:range()
        data.node = {
            type = node:type(),
            named = node:named(),
            range = { start_row = start_row, start_col = start_col, end_row = end_row, end_col = end_col },
            parent = node:parent() and node:parent():type() or vim.NIL,
            coordinate_system = "zero_based_row_and_utf8_byte_column",
            source = "observed",
            basis = "attached parser:named_node_for_range",
        }
    else
        data.node = vim.NIL
    end

    data.captures = captures
    data.captures_complete = report.complete
    data.captures_basis = "metadata-adjusted half-open byte ranges [start, end) over existing root and injected trees"
    if #captures == 0 and report.complete then
        table.insert(warnings, "no highlights capture applies at this position")
    end

    return { data = data, warnings = warnings }
end

local function collect_lsp(request)
    local buf, err = target_buffer(request)
    if err then
        return fail("invalid_params", err)
    end
    local ok, clients = pcall(vim.lsp.get_clients)
    if not ok then
        return fail("lsp_unavailable", tostring(clients))
    end
    local records = {}
    for _, client in ipairs(clients) do
        local config = client.config or {}
        local attached = {}
        if type(client.attached_buffers) == "table" then
            for attached_buf in pairs(client.attached_buffers) do
                if vim.api.nvim_buf_is_valid(attached_buf) then
                    table.insert(attached, buffer_scope(attached_buf))
                end
            end
        end
        table.sort(attached)
        local capabilities = {}
        for _, method in ipairs(METHODS) do
            capabilities[method] = supports(client, method, buf)
        end
        table.insert(records, {
            name = client.name,
            scope = "global",
            root_dir = client.root_dir or config.root_dir,
            attached_buffers = attached,
            capabilities = capabilities,
            source = "observed",
            basis = "vim.lsp.get_clients()",
        })
    end
    return { data = records, warnings = warnings }
end

local op = opt(params.op) or "lsp"
if op == "lsp" then
    return lsp(params)
elseif op == "treesitter" then
    return treesitter(params)
elseif op == "collect_lsp" then
    return collect_lsp(params)
end
return fail("invalid_params", "unknown op: " .. tostring(op))
