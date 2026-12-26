local M = {}

local helpers_dir = vim.fn.fnamemodify(debug.getinfo(1, "S").source:sub(2), ":p:h")
local project_root = vim.fn.fnamemodify(helpers_dir, ":h:h:h")

function M.project_root()
  return project_root
end

function M.copy_fixture(name)
  local root = vim.fn.tempname()
  vim.fn.mkdir(root, "p")
  local source = project_root .. "/tests/cockpit/fixtures/" .. (name or "demo_panel")
  local result = vim.fn.system({ "cp", "-R", source .. "/.", root .. "/" })
  if vim.v.shell_error ~= 0 then
    error("failed to copy fixture: " .. tostring(result))
  end
  return root
end

function M.read_file(path)
  local handle = assert(io.open(path, "rb"))
  local content = handle:read("*a")
  handle:close()
  return content
end

function M.write_file(path, content)
  local dir = vim.fn.fnamemodify(path, ":h")
  vim.fn.mkdir(dir, "p")
  local handle = assert(io.open(path, "wb"))
  handle:write(content)
  handle:close()
end

function M.replace_file(path, search, replacement, count)
  local content = M.read_file(path)
  local index, last = content:find(search, 1, true)
  if not index then
    error("pattern not found in " .. path .. ": " .. tostring(search))
  end
  if count ~= 1 then
    content = content:gsub(vim.pesc(search), vim.pesc(replacement):gsub("%%", "%%"))
    -- gsub replacement with % chars could be tricky; do plain loop instead.
    content = M.read_file(path)
    local parts = {}
    local position = 1
    while true do
      local start_idx, end_idx = content:find(search, position, true)
      if not start_idx then
        parts[#parts + 1] = content:sub(position)
        break
      end
      parts[#parts + 1] = content:sub(position, start_idx - 1)
      parts[#parts + 1] = replacement
      position = end_idx + 1
    end
    content = table.concat(parts)
  else
    content = content:sub(1, index - 1) .. replacement .. content:sub(last + 1)
  end
  M.write_file(path, content)
  return content
end

function M.setup_opts(root, extra)
  local opts = {
    targets = {
      demo_panel = {
        root = root,
        entry = "demo_panel",
        modules = { "demo_panel", "demo_panel.ui" },
        mode = "managed",
        watch = true,
      },
    },
    reload = { debounce_ms = 30 },
    blackbox = { enabled = true, capacity = 1000, max_bytes = 2097152, max_event_bytes = 4096 },
  }
  if extra then
    opts = vim.tbl_deep_extend("force", opts, extra)
  end
  return opts
end

function M.lua_literal(value)
  return vim.inspect(value)
end

function M.install_child_api(child, root)
  child.lua(([[
      _G.__cockpit_test_root = %q
      require("tests.cockpit.helpers.child_api").install(_G.__cockpit_test_root)
    ]]):format(root))
end

function M.setup_child(child, root, opts, extra_code)
  M.install_child_api(child, root)
  local code = ([[
    local api = require("tests.cockpit.helpers.child_api")
    local cockpit = require("nvim-pilot.cockpit")
    local ok, result = pcall(cockpit.setup, %s)
    if not ok then
      return { ok = false, error = tostring(result) }
    end
    return { ok = true, config = result }
  ]]):format(vim.inspect(opts))
  local result = child.lua(code)
  if not result.ok then
    error("setup failed: " .. tostring(result.error))
  end
  if extra_code then
    return child.lua_get(extra_code)
  end
  return result
end

function M.child_code(code, ...)
  local args = { ... }
  local parts = {}
  for _, value in ipairs(args) do
    parts[#parts + 1] = vim.inspect(value)
  end
  if #parts > 0 then
    return code:format(unpack(parts))
  end
  return code
end

function M.wait_done(child)
  return child.pid
end

return M
