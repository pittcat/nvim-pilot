-- Local instance handoff: user-triggered copy and source-window info surface.
--
-- Commands never write the clipboard during setup, never read the clipboard
-- back to verify a write, and exclude buffer text, selection, environment
-- variables and process arguments from their payloads.

local M = {}

M.PREFIX = "@nvim-pilot"

local plugin_server_address = nil
local commands_registered = false

M._info = nil
M._manual = nil

local function is_local_ipc(address)
    if type(address) ~= "string" or address == "" then
        return false
    end
    if
        address:match("^%d+%.%d+%.%d+%.%d+:%d+$")
        or address:match("^%[.-%]:%d+$")
        or address:match("^localhost:%d+$")
    then
        return false
    end
    return true
end

local function trim_trailing_newline(value)
    return (value:gsub("[\r\n]+$", ""))
end

local function realpath(path)
    if vim.uv and vim.uv.fs_realpath then
        local ok, resolved = pcall(vim.uv.fs_realpath, path)
        if ok and type(resolved) == "string" and resolved ~= "" then
            return resolved
        end
    end
    return nil
end

local function relative_path(file_path, root)
    if type(file_path) ~= "string" or type(root) ~= "string" or root == "" then
        return nil
    end
    local prefix = root:sub(-1) == "/" and root or (root .. "/")
    if file_path:sub(1, #prefix) == prefix and #file_path > #prefix then
        return file_path:sub(#prefix + 1)
    end
    return nil
end

--- Choose a currently listening local IPC address without starting servers.
---@return string|nil target, string|nil reason
function M.resolve_target()
    local ok, servers = pcall(vim.fn.serverlist)
    if not ok or type(servers) ~= "table" then
        return nil, "could not read the active Neovim listen list"
    end
    local listening = {}
    for _, addr in ipairs(servers) do
        if type(addr) == "string" then
            listening[addr] = true
        end
    end

    local servername = vim.v.servername
    if is_local_ipc(servername) and listening[servername] then
        return servername, nil
    end
    if is_local_ipc(plugin_server_address) and listening[plugin_server_address] then
        return plugin_server_address, nil
    end

    local server_part
    if type(servername) ~= "string" or servername == "" then
        server_part = "v:servername is empty"
    elseif not is_local_ipc(servername) then
        server_part = "v:servername is not a local IPC address"
    else
        server_part = "v:servername is not in the active listen list"
    end
    local plugin_part
    if not is_local_ipc(plugin_server_address) then
        plugin_part = "plugin socket address is not recorded"
    else
        plugin_part = "plugin socket address is not listening"
    end
    return nil, server_part .. " and " .. plugin_part
end

--- Collect position and file context from a specific source window.
---@param win integer source window handle
---@return table context
function M.collect_context(win)
    local cwd = vim.fn.getcwd(win)
    local project = cwd
    local ok_git, git_result = pcall(function()
        return vim.system({ "git", "-C", cwd, "rev-parse", "--show-toplevel" }, { text = true }):wait(2000)
    end)
    if ok_git and type(git_result) == "table" and git_result.code == 0 and type(git_result.stdout) == "string" then
        local root = trim_trailing_newline(git_result.stdout)
        if root ~= "" then
            project = root
        end
    end

    local buf = vim.api.nvim_win_get_buf(win)
    local name = vim.api.nvim_buf_get_name(buf)
    local buftype = vim.bo[buf].buftype
    local file = vim.NIL
    if buftype == "" and name ~= "" and not name:match("^%w+://") then
        local absolute = vim.fn.fnamemodify(name, ":p")
        local rel = relative_path(absolute, project)
        if not rel then
            local real_file = realpath(absolute)
            local real_project = realpath(project)
            if real_file and real_project then
                rel = relative_path(real_file, real_project)
            end
        end
        file = rel or absolute
    end

    local cursor = vim.api.nvim_win_get_cursor(win)
    return {
        project = project,
        file = file,
        line = cursor[1],
        byte_col = cursor[2] + 1,
        modified = vim.bo[buf].modified == true,
    }
end

--- Collect the handoff payload for one window.
---@param win integer source window handle
---@param with_context boolean include context fields
---@return table|nil payload, string|nil reason
function M.collect(win, with_context)
    if not win or not vim.api.nvim_win_is_valid(win) then
        return nil, "source window is not valid"
    end
    local target, reason = M.resolve_target()
    if not target then
        return nil, reason
    end
    local payload = {
        pid = vim.fn.getpid(),
        target = target,
    }
    if with_context then
        payload.context = M.collect_context(win)
    end
    return payload, nil
end

--- Encode a payload as one `@nvim-pilot <json>` line.
---@param payload table
---@return string
function M.encode(payload)
    return M.PREFIX .. " " .. vim.json.encode(payload)
end

--- Write `text` to the `+` register through the configured provider.
--- Never reads `+` back; reports provider handoff on synchronous success only.
---@param text string
---@return boolean ok, string|nil reason
function M.write_clipboard(text)
    local original_clipboard = type(vim.g.clipboard) == "table" and vim.g.clipboard or nil
    local original_copy = nil
    if original_clipboard and type(original_clipboard.copy) == "table" then
        original_copy = original_clipboard.copy["+"]
    end
    local wrap_fn = type(original_copy) == "function"
    local fn_failed = false

    if wrap_fn then
        -- Neovim 0.11 swallows Lua errors raised inside a provider callback
        -- called through Vimscript setreg(), echoing the command line into
        -- message history. Catching inside the wrapper avoids both. vim.g
        -- returns table copies, so write a fresh table back to g:clipboard.
        local copy_map = {}
        for key, value in pairs(original_clipboard.copy) do
            copy_map[key] = value
        end
        copy_map["+"] = function(lines, regtype)
            local ok, result = pcall(original_copy, lines, regtype)
            if not ok or result == false then
                fn_failed = true
                return false
            end
            return result
        end
        local wrapped_clipboard = {}
        for key, value in pairs(original_clipboard) do
            wrapped_clipboard[key] = value
        end
        wrapped_clipboard.copy = copy_map
        vim.g.clipboard = wrapped_clipboard
    end

    local ok_exe, provider = pcall(function()
        return vim.fn["provider#clipboard#Executable"]()
    end)
    local available = ok_exe and type(provider) == "string" and provider ~= ""
    if type(vim.g.loaded_clipboard_provider) ~= "number" or available ~= (vim.g.loaded_clipboard_provider == 2) then
        -- Mirror clipboard.vim's flag so setreg('+') dispatches to the provider
        -- Executable() just validated, and refuses when none is available.
        vim.g.loaded_clipboard_provider = available and 2 or 0
    end

    local ok_set, ret = true, 0
    if available then
        ok_set, ret = pcall(vim.fn.setreg, "+", text)
    end

    if wrap_fn then
        vim.g.clipboard = original_clipboard
        pcall(function()
            vim.fn["provider#clipboard#Executable"]()
        end)
    end

    if not available then
        local ok_err, provider_err = pcall(function()
            return vim.fn["provider#clipboard#Error"]()
        end)
        local reason = (ok_err and type(provider_err) == "string" and provider_err ~= "") and provider_err
            or "no clipboard provider is available"
        return false, reason
    end
    if fn_failed then
        return false, "clipboard provider callback failed or returned false"
    end
    if not ok_set then
        return false, "clipboard provider write failed: " .. tostring(ret)
    end
    if ret ~= 0 then
        return false, "clipboard provider write returned an error status: " .. tostring(ret)
    end
    return true, nil
end

local function clamp_size(width, height)
    local max_w = math.max(1, vim.o.columns - 4)
    local max_h = math.max(1, vim.o.lines - 4)
    return math.max(1, math.min(width, max_w)), math.max(1, math.min(height, max_h))
end

local function center_float_config(width, height, title)
    local width, height = clamp_size(width, height)
    local row = math.max(0, math.floor((vim.o.lines - height) / 2) - 1)
    local col = math.max(0, math.floor((vim.o.columns - width) / 2))
    local opts = {
        relative = "editor",
        anchor = "NW",
        row = row,
        col = col,
        width = width,
        height = height,
        border = "single",
        style = "minimal",
        focusable = true,
        zindex = 210,
    }
    if title and width >= #title + 4 then
        opts.title = title
        opts.title_pos = "center"
    end
    return opts
end

local function close_manual()
    local manual = M._manual
    M._manual = nil
    if not manual then
        return
    end
    local source_win = manual.source_win
    if manual.win and vim.api.nvim_win_is_valid(manual.win) then
        pcall(vim.api.nvim_win_close, manual.win, true)
    end
    if manual.buf and vim.api.nvim_buf_is_valid(manual.buf) then
        pcall(vim.api.nvim_buf_delete, manual.buf, { force = true })
    end
    if source_win and vim.api.nvim_win_is_valid(source_win) then
        pcall(vim.api.nvim_set_current_win, source_win)
    end
end

--- Open a read-only scratch buffer holding the full line for manual yanking.
---@param text string
---@param source_win integer|nil window to return to when closed
---@return integer win, integer buf
function M.open_manual(text, source_win)
    close_manual()
    if M._info then
        M.close_info()
    end

    local buf = vim.api.nvim_create_buf(false, true)
    vim.api.nvim_buf_set_lines(buf, 0, -1, false, { text })
    vim.bo[buf].buftype = "nofile"
    vim.bo[buf].bufhidden = "wipe"
    vim.bo[buf].swapfile = false
    vim.bo[buf].modifiable = false
    vim.bo[buf].readonly = true

    local width = math.max(24, vim.fn.strdisplaywidth(text) + 2)
    local config = center_float_config(width, 1, " nvim-pilot manual copy ")
    local win = vim.api.nvim_open_win(buf, true, config)
    vim.wo[win].wrap = false
    vim.wo[win].cursorline = false

    M._manual = { win = win, buf = buf, source_win = source_win }

    local function on_close()
        close_manual()
    end
    vim.keymap.set("n", "q", on_close, { buffer = buf, nowait = true, silent = true, noremap = true })
    vim.keymap.set("n", "<Esc>", on_close, { buffer = buf, nowait = true, silent = true, noremap = true })

    vim.api.nvim_create_autocmd("WinClosed", {
        pattern = tostring(win),
        once = true,
        callback = function()
            if M._manual and M._manual.win == win then
                M._manual = nil
            end
            if vim.api.nvim_buf_is_valid(buf) then
                pcall(vim.api.nvim_buf_delete, buf, { force = true })
            end
        end,
    })

    return win, buf
end

local function close_info_entry(entry, restore_focus)
    if M._info == entry then
        M._info = nil
    end
    if entry and entry.win and vim.api.nvim_win_is_valid(entry.win) then
        pcall(vim.api.nvim_win_close, entry.win, true)
    end
    if entry and entry.buf and vim.api.nvim_buf_is_valid(entry.buf) then
        pcall(vim.api.nvim_buf_delete, entry.buf, { force = true })
    end
    if restore_focus and entry and entry.source_win and vim.api.nvim_win_is_valid(entry.source_win) then
        pcall(vim.api.nvim_set_current_win, entry.source_win)
    end
end

function M.close_info()
    local entry = M._info
    close_info_entry(entry, true)
end

local function info_lines(source_win, source_buf, target, target_reason, context)
    local display_file = context.file
    if display_file == vim.NIL then
        display_file = "null"
    end
    return {
        string.format("  source window: %d  buffer: %d  pid: %d", source_win, source_buf, vim.fn.getpid()),
        "  target: " .. (target or ("unavailable (" .. tostring(target_reason) .. ")")),
        "  project: " .. tostring(context.project),
        "  file: " .. tostring(display_file),
        string.format(
            "  line: %d  byte_col: %d  modified: %s",
            context.line,
            context.byte_col,
            tostring(context.modified)
        ),
        "  keys: y = copy identifier, c = copy context, q = close and return",
    }
end

local function copy_from_info(with_context)
    local entry = M._info
    if not entry or not vim.api.nvim_win_is_valid(entry.win) then
        return false
    end
    if not vim.api.nvim_win_is_valid(entry.source_win) then
        vim.notify(
            "nvim-pilot: source window is closed; reopen :NvimPilotInfo in the target window",
            vim.log.levels.WARN
        )
        return false
    end
    if vim.api.nvim_win_get_buf(entry.source_win) ~= entry.source_buf then
        vim.notify("nvim-pilot: source window changed buffer; reopen :NvimPilotInfo", vim.log.levels.WARN)
        return false
    end

    local target, reason = M.resolve_target()
    if not target then
        vim.notify(
            "nvim-pilot: cannot copy identifier: " .. tostring(reason) .. "; clipboard left unchanged",
            vim.log.levels.WARN
        )
        return false
    end

    local payload = {
        pid = entry.snapshot.pid,
        target = target,
    }
    if with_context then
        payload.context = vim.deepcopy(entry.snapshot.context)
    end
    local text = M.encode(payload)
    local ok, write_err = M.write_clipboard(text)
    if ok then
        close_info_entry(entry, true)
        vim.notify(
            "nvim-pilot: instance identifier handed to clipboard provider (+); check before sharing",
            vim.log.levels.INFO
        )
        return true
    end

    local source_win = entry.source_win
    close_info_entry(entry, true)
    M.open_manual(text, source_win)
    vim.notify(
        "nvim-pilot: clipboard unavailable (" .. tostring(write_err) .. "); manual copy view opened",
        vim.log.levels.WARN
    )
    return false
end

--- Open the source-window info float. Repeated calls do not stack buffers.
---@return integer win
function M.open_info()
    if M._info and vim.api.nvim_win_is_valid(M._info.win) then
        if vim.api.nvim_get_current_win() == M._info.win then
            return M._info.win
        end
        close_info_entry(M._info, false)
    elseif M._info then
        close_info_entry(M._info, false)
    end

    local source_win = vim.api.nvim_get_current_win()
    local source_buf = vim.api.nvim_win_get_buf(source_win)
    local context = M.collect_context(source_win)
    local target, target_reason = M.resolve_target()
    local lines = info_lines(source_win, source_buf, target, target_reason, context)

    local max_width = 1
    for _, line in ipairs(lines) do
        max_width = math.max(max_width, vim.fn.strdisplaywidth(line))
    end

    local buf = vim.api.nvim_create_buf(false, true)
    vim.api.nvim_buf_set_lines(buf, 0, -1, false, lines)
    vim.bo[buf].buftype = "nofile"
    vim.bo[buf].bufhidden = "wipe"
    vim.bo[buf].swapfile = false
    vim.bo[buf].modifiable = false
    vim.bo[buf].readonly = true

    local config = center_float_config(max_width + 2, #lines, " nvim-pilot info ")
    local win = vim.api.nvim_open_win(buf, true, config)
    vim.wo[win].wrap = false
    vim.wo[win].cursorline = true

    local entry = {
        win = win,
        buf = buf,
        source_win = source_win,
        source_buf = source_buf,
        snapshot = {
            pid = vim.fn.getpid(),
            target = target,
            context = context,
        },
    }
    M._info = entry

    vim.keymap.set("n", "y", function()
        copy_from_info(false)
    end, { buffer = buf, nowait = true, silent = true, noremap = true, desc = "Copy nvim-pilot instance identifier" })
    vim.keymap.set(
        "n",
        "c",
        function()
            copy_from_info(true)
        end,
        { buffer = buf, nowait = true, silent = true, noremap = true, desc = "Copy nvim-pilot identifier with context" }
    )
    vim.keymap.set("n", "q", function()
        close_info_entry(entry, true)
    end, { buffer = buf, nowait = true, silent = true, noremap = true, desc = "Close nvim-pilot info and return" })
    vim.keymap.set("n", "<Esc>", function()
        close_info_entry(entry, true)
    end, { buffer = buf, nowait = true, silent = true, noremap = true })

    vim.api.nvim_create_autocmd("WinClosed", {
        pattern = tostring(win),
        once = true,
        callback = function()
            if M._info == entry then
                M._info = nil
            end
            if vim.api.nvim_buf_is_valid(buf) then
                pcall(vim.api.nvim_buf_delete, buf, { force = true })
            end
        end,
    })

    return win
end

--- Copy the identifier (with or without context) for a source window.
---@param with_context boolean
---@param win integer|nil source window (defaults to current window)
---@return boolean ok, string detail (encoded text on success, reason otherwise)
function M.copy(with_context, win)
    win = win or vim.api.nvim_get_current_win()
    local payload, collect_err = M.collect(win, with_context)
    if not payload then
        vim.notify(
            "nvim-pilot: cannot copy identifier: " .. tostring(collect_err) .. "; clipboard left unchanged",
            vim.log.levels.WARN
        )
        return false, collect_err
    end

    local text = M.encode(payload)
    local ok, write_err = M.write_clipboard(text)
    if ok then
        vim.notify(
            "nvim-pilot: instance identifier handed to clipboard provider (+); check before sharing",
            vim.log.levels.INFO
        )
        return true, text
    end

    M.open_manual(text, win)
    vim.notify(
        "nvim-pilot: clipboard unavailable (" .. tostring(write_err) .. "); manual copy view opened",
        vim.log.levels.WARN
    )
    return false, write_err
end

--- Register local handoff state and user commands on normal instances.
---@param opts { server_address?: string }|nil
function M.setup(opts)
    opts = opts or {}
    if type(opts.server_address) == "string" and opts.server_address ~= "" then
        plugin_server_address = opts.server_address
        M._server_address = opts.server_address
    end
    if commands_registered then
        return
    end
    commands_registered = true

    vim.api.nvim_create_user_command("NvimPilotCopy", function()
        M.copy(false)
    end, { desc = "Copy this Neovim instance's PID and local socket address for nvim-pilot" })

    vim.api.nvim_create_user_command("NvimPilotCopyContext", function()
        M.copy(true)
    end, { desc = "Copy this Neovim instance's identifier and source window context for nvim-pilot" })

    vim.api.nvim_create_user_command("NvimPilotInfo", function()
        M.open_info()
    end, { desc = "Show source window nvim-pilot instance info with y/c/q shortcuts" })
end

return M
