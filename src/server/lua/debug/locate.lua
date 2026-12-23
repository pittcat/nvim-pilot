-- Read-only window/buffer locator shared by query, wait, assert and keys.
-- It never changes focus, buffers or options.
local params = vim.json.decode(...)
local criteria = params.locator or {}
local function has(value)
    return value ~= nil and value ~= vim.NIL
end

local function float_title(cfg)
    local raw = cfg.title
    if type(raw) == "string" then
        return raw
    end
    if type(raw) == "table" then
        local parts = {}
        for _, chunk in ipairs(raw) do
            if type(chunk) == "string" then
                table.insert(parts, chunk)
            elseif type(chunk) == "table" and type(chunk[1]) == "string" then
                table.insert(parts, chunk[1])
            end
        end
        return table.concat(parts)
    end
    return ""
end

local function relative_name(name)
    if name == nil or name == "" then
        return ""
    end
    local ok, value = pcall(vim.fn.fnamemodify, name, ":.")
    if ok and type(value) == "string" and value ~= "" then
        return value
    end
    return name
end

local current = vim.api.nvim_get_current_win()
local mode = vim.api.nvim_get_mode().mode or ""
local criteria_window = nil
if has(criteria.window) then
    criteria_window = tonumber(criteria.window)
elseif has(criteria.win) then
    criteria_window = tonumber(criteria.win)
end
local stale_window = nil
if criteria_window ~= nil and not vim.api.nvim_win_is_valid(criteria_window) then
    stale_window = criteria_window
end

local candidates = {}
for _, win in ipairs(vim.api.nvim_list_wins()) do
    if vim.api.nvim_win_is_valid(win) then
        local buf = vim.api.nvim_win_get_buf(win)
        local cfg = vim.api.nvim_win_get_config(win) or {}
        local rel = cfg.relative or ""
        local is_float = rel ~= ""
        local title = is_float and float_title(cfg) or ""
        local filetype = vim.bo[buf].filetype or ""
        local bufname = relative_name(vim.api.nvim_buf_get_name(buf))
        local focused = win == current
        local match = true
        if criteria_window ~= nil and win ~= criteria_window then
            match = false
        end
        if match and has(criteria.buffer) and buf ~= tonumber(criteria.buffer) then
            match = false
        end
        if match and has(criteria.filetype) and filetype ~= criteria.filetype then
            match = false
        end
        if match and has(criteria.float) and is_float ~= (criteria.float == true) then
            match = false
        end
        if match and has(criteria.relative) and rel ~= criteria.relative then
            match = false
        end
        if match and has(criteria.anchor) and (cfg.anchor or "") ~= criteria.anchor then
            match = false
        end
        if match and has(criteria.focused) and focused ~= (criteria.focused == true) then
            match = false
        end
        if match and has(criteria.bufname_contains) then
            local needle = tostring(criteria.bufname_contains)
            if needle == "" or bufname:find(needle, 1, true) == nil then
                match = false
            end
        end
        if match and has(criteria.float_title) then
            local needle = tostring(criteria.float_title)
            if needle == "" or title:find(needle, 1, true) == nil then
                match = false
            end
        end
        if match then
            table.insert(candidates, {
                window = win,
                buffer = buf,
                filetype = filetype,
                bufname = bufname,
                float = is_float,
                relative = rel,
                anchor = cfg.anchor or "",
                title = title,
                focused = focused,
                mode = mode,
            })
        end
    end
end

return {
    data = {
        source = "rpc_read_only_locator",
        criteria = criteria,
        current_window = current,
        mode = mode,
        invalid_window = stale_window,
        count = #candidates,
        candidates = candidates,
        basis = "nvim_list_wins, nvim_win_get_config, buffer filetype/name and nvim_get_mode",
    },
}
