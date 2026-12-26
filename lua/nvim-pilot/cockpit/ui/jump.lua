local uv = vim.uv or vim.loop
local util = require("nvim-pilot.cockpit.util")
local targets_mod = require("nvim-pilot.cockpit.targets")

local M = {}

local function parse_location(location)
  if type(location) ~= "table" then
    return nil, "invalid_location"
  end
  local target = location.target
  if type(target) ~= "string" or target == "" then
    return nil, "unknown_target"
  end
  local path = location.path
  if type(path) ~= "string" or path == "" then
    return nil, "path_rejected"
  end
  if path:sub(1, 1) == "/" or path:match("^%a:[/\\]") or path:sub(1, 1) == "~" then
    return nil, "path_rejected"
  end
  if path:find("\\", 1, true) then
    return nil, "path_rejected"
  end
  for segment in path:gmatch("[^/]+") do
    if segment == ".." or segment == "." then
      return nil, "path_rejected"
    end
  end
  local line = location.line
  if line == nil then
    line = 1
  end
  line = tonumber(line)
  if not line or line ~= math.floor(line) or line < 1 then
    return nil, "line_out_of_range"
  end
  return {
    target = target,
    path = path,
    line = line,
  }
end

function M.validate_location(location)
  local parsed, parse_err = parse_location(location)
  if not parsed then
    return nil, parse_err
  end
  local target = targets_mod.get(parsed.target)
  if not target then
    return nil, "unknown_target"
  end
  local root = target.root
  local candidate = root .. "/" .. parsed.path
  local stat = uv.fs_stat(candidate)
  if not stat or stat.type ~= "file" then
    return nil, "source_unavailable"
  end
  local canonical = util.canonical(candidate)
  if not canonical or not util.is_under(canonical, root) then
    return nil, "path_rejected"
  end
  local content, read_err = util.read_file(candidate)
  if not content then
    return nil, read_err == "unreadable" and "source_unavailable" or tostring(read_err)
  end
  local content_stat = uv.fs_stat(candidate)
  if not content_stat or content_stat.type ~= "file" then
    return nil, "source_unavailable"
  end
  local line_count = 0
  if #content > 0 then
    line_count = select(2, content:gsub("\n", "\n"))
    if content:sub(-1) ~= "\n" then
      line_count = line_count + 1
    end
  end
  if line_count > 0 and parsed.line > line_count then
    return nil, "line_out_of_range"
  end
  return {
    target = parsed.target,
    path = parsed.path,
    line = parsed.line,
    abs = canonical,
  }
end

function M.jump(location)
  local validated, reason = M.validate_location(location)
  if not validated then
    return nil, reason
  end
  local ok, err = pcall(function()
    vim.cmd("noautocmd edit " .. vim.fn.fnameescape(validated.abs))
    local max_line = math.max(1, vim.api.nvim_buf_line_count(0))
    local line = math.min(validated.line, max_line)
    vim.api.nvim_win_set_cursor(0, { line, 0 })
    pcall(vim.cmd, "normal! zv")
  end)
  if not ok then
    return nil, "edit_failed: " .. tostring(err)
  end
  return {
    target = validated.target,
    path = validated.path,
    line = validated.line,
    abs = validated.abs,
  }
end

return M
