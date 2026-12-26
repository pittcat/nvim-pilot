local failures = {}

local function check(condition, message)
  if not condition then
    failures[#failures + 1] = message
  end
end

local function check_equal(actual, expected, message)
  if actual ~= expected then
    failures[#failures + 1] = message
      .. " (expected "
      .. tostring(expected)
      .. ", got "
      .. tostring(actual)
      .. ")"
  end
end

local function check_error(fn, fragment, message)
  local ok, err = pcall(fn)
  if ok then
    failures[#failures + 1] = message .. " (expected an error)"
    return
  end
  if fragment and not tostring(err):find(fragment, 1, true) then
    failures[#failures + 1] = message .. " (error was: " .. tostring(err) .. ")"
  end
end

local namespace = "nvim-pilot.cockpit"
local command_name = "NvimCockpitStatus"

-- 1. Plugin entry is lightweight: commands are registered without requiring the module.
local commands = vim.api.nvim_get_commands({})
check(commands[command_name] ~= nil, "plugin entry should register :" .. command_name)
check(commands["Cockpit"] ~= nil, "plugin entry should register :Cockpit")
check(package.loaded[namespace] == nil, "plugin entry must not require the module eagerly")

-- 2. Executing the command lazily requires the module and reports status.
local original_notify = vim.notify
local notifications = {}
vim.notify = function(message, level)
  notifications[#notifications + 1] = { message = message, level = level }
end
local ok_cmd, cmd_err = pcall(vim.cmd, command_name)
vim.notify = original_notify
check(ok_cmd, "command :" .. command_name .. " failed: " .. tostring(cmd_err))
check(package.loaded[namespace] ~= nil, "command should require the module")
check(#notifications == 1, "command should notify once")
if notifications[1] then
  check(
    tostring(notifications[1].message):find("nvim-cockpit", 1, true) ~= nil,
    "status notification should include project name"
  )
  check(
    tostring(notifications[1].message):find("prefix:", 1, true) ~= nil,
    "status notification should include prefix"
  )
end

local plugin = require(namespace)
check(type(plugin) == "table", "module should return a table")
check(type(plugin.setup) == "function", "setup should be a function")
check(type(plugin.status) == "function", "status should be a function")
check(type(plugin.show) == "function", "show should be a function")
check(type(plugin.reload) == "function", "reload should be a function")
check(type(plugin.watch) == "function", "watch should be a function")
check(type(plugin.freeze) == "function", "freeze should be a function")
check(type(plugin.resume) == "function", "resume should be a function")
check(type(plugin.export) == "function", "export should be a function")
check(type(plugin.shutdown) == "function", "shutdown should be a function")
check(type(plugin.open) == "function", "open should be a function")
check(type(plugin.toggle) == "function", "toggle should be a function")
check(type(plugin.close) == "function", "close should be a function")

-- 3. Configuration validation and idempotent setup.
check_error(function()
  plugin.setup("invalid")
end, "expected a table", "setup rejects non-table")
check_error(function()
  plugin.setup({ unknown_option = true })
end, "unknown option", "setup rejects unknown option")
check_error(function()
  plugin.setup({ enabled = "yes" })
end, "must be boolean", "setup rejects wrong type")

local configured = plugin.setup({ enabled = false, prefix = "custom" })
check_equal(configured.enabled, false, "setup merges enabled")
check_equal(configured.prefix, "custom", "setup merges prefix")
check_error(function()
  plugin.setup({ enabled = 1 })
end, "must be boolean", "invalid setup after valid")
check_equal(plugin.config.prefix, "custom", "invalid setup must not mutate config")

local again = plugin.setup({ enabled = false, prefix = "custom" })
check_equal(again.prefix, "custom", "repeated setup keeps values")
local command_count = 0
for name in pairs(vim.api.nvim_get_commands({})) do
  if name == command_name then
    command_count = command_count + 1
  end
end
check_equal(command_count, 1, "setup keeps a single command registration")

local defaults = plugin.setup(nil)
check_equal(defaults.enabled, true, "setup(nil) restores defaults")
check_equal(defaults.prefix, namespace, "default prefix equals namespace")

-- 4. Status snapshot.
local status = plugin.status()
check_equal(status.name, "nvim-cockpit", "status name")
check_equal(status.initialized, true, "status initialized")
check(type(status.lua) == "string", "status reports lua runtime")
check_equal(status.config.prefix, namespace, "status exposes config copy")

-- 5. Health check API with a stub collector.
local health = require(namespace .. ".health")
local original_health = vim.health
local records = {}
local function record(kind)
  return function(message)
    records[#records + 1] = { kind = kind, message = message }
  end
end
vim.health = {
  start = record("start"),
  ok = record("ok"),
  warn = record("warn"),
  error = record("error"),
  info = record("info"),
}
local ok_health, health_err = pcall(health.check)
vim.health = original_health
check(ok_health, "health.check failed: " .. tostring(health_err))
local ok_count = 0
local error_count = 0
for _, item in ipairs(records) do
  if item.kind == "ok" then
    ok_count = ok_count + 1
  elseif item.kind == "error" then
    error_count = error_count + 1
  end
end
check(ok_count >= 2, "health check should report ok entries")
check_equal(error_count, 0, "health check should report no errors")

-- 6. Panel opens, switches pages and closes without leaving buffers or windows.
vim.cmd("Cockpit timeline")
local panel = require(namespace .. ".ui.panel")
check(panel.is_open(), "Cockpit timeline should open the panel")
local panel_buf = vim.api.nvim_get_current_buf()
check(vim.bo[panel_buf].filetype == "nvim_cockpit_panel", "panel buffer filetype")
local panel_lines = vim.api.nvim_buf_get_lines(panel_buf, 0, -1, false)
check(
  panel_lines[1] and panel_lines[1]:find("Cockpit 时间线", 1, true) ~= nil,
  "panel timeline header"
)
local windows_before_close = #vim.api.nvim_list_wins()
vim.cmd("Cockpit resources")
check(panel.current_page() == "resources", "Cockpit resources switches page")
local resource_lines = vim.api.nvim_buf_get_lines(vim.api.nvim_get_current_buf(), 0, -1, false)
check(
  resource_lines[1] and resource_lines[1]:find("Cockpit 资源", 1, true) ~= nil,
  "panel resources header"
)
vim.cmd("Cockpit toggle")
check(not panel.is_open(), "Cockpit toggle closes the panel")
check(#vim.api.nvim_list_wins() < windows_before_close, "panel window should close")
local orphan_panel = false
for _, buf in ipairs(vim.api.nvim_list_bufs()) do
  if vim.api.nvim_buf_is_valid(buf) and vim.bo[buf].filetype == "nvim_cockpit_panel" then
    orphan_panel = true
  end
end
check(not orphan_panel, "panel buffer should be deleted on close")

-- 7. Cleanup leaves no command or module cache behind.
pcall(vim.api.nvim_del_user_command, command_name)
pcall(vim.api.nvim_del_user_command, "Cockpit")
vim.g.loaded_nvim_pilot_cockpit = nil
for name in pairs(package.loaded) do
  if name == namespace or name:sub(1, #namespace + 1) == namespace .. "." then
    package.loaded[name] = nil
  end
end
check(vim.api.nvim_get_commands({})[command_name] == nil, "cleanup removes command")
check(vim.api.nvim_get_commands({})["Cockpit"] == nil, "cleanup removes Cockpit command")
check(package.loaded[namespace] == nil, "cleanup clears module cache")

if #failures > 0 then
  for _, message in ipairs(failures) do
    io.stderr:write("smoke failure: " .. message .. "\n")
  end
  os.exit(1)
end
io.stdout:write("smoke: ok\n")
io.stdout:flush()
