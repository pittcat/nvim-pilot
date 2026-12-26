local MiniTest = require("mini.test")
local expect = MiniTest.expect

local namespace = "nvim-pilot.cockpit"
local command_name = "NvimCockpitStatus"
local project_name = "nvim-cockpit"

local child = MiniTest.new_child_neovim()
local T = MiniTest.new_set({
  hooks = {
    pre_case = function()
      child.start({ "-u", "tests/cockpit/minimal_init.lua" })
    end,
    post_case = function()
      child.stop()
      expect.equality(child.is_running(), false)
    end,
  },
})

T["command lazily requires the module and notifies status"] = function()
  local command_check = ("vim.api.nvim_get_commands({})[%q] ~= nil"):format(command_name)
  expect.equality(child.lua_get(command_check), true)
  expect.equality(child.lua_get(("package.loaded[%q] == nil"):format(namespace)), true)
  child.lua([[
    _G.__forge_notifications = {}
    vim.notify = function(message, level)
      table.insert(_G.__forge_notifications, { message = message, level = level })
    end
  ]])
  child.cmd(command_name)
  expect.equality(child.lua_get(("package.loaded[%q] ~= nil"):format(namespace)), true)
  local notifications = child.lua_get("_G.__forge_notifications")
  expect.equality(#notifications, 1)
  expect.equality(notifications[1].message:find(project_name, 1, true) ~= nil, true)
  expect.equality(notifications[1].message:find("prefix:", 1, true) ~= nil, true)
end

T["setup validates options and is idempotent"] = function()
  local bad_type = child.lua_get(([[
    (function()
      local plugin = require(%q)
      local ok, err = pcall(plugin.setup, "bad")
      return { ok = ok, err = tostring(err) }
    end)()
  ]]):format(namespace))
  expect.equality(bad_type.ok, false)
  expect.equality(bad_type.err:find("expected a table", 1, true) ~= nil, true)

  local bad_key = child.lua_get(([[
    (function()
      local plugin = require(%q)
      local ok, err = pcall(plugin.setup, { unknown_option = true })
      return { ok = ok, err = tostring(err) }
    end)()
  ]]):format(namespace))
  expect.equality(bad_key.ok, false)
  expect.equality(bad_key.err:find("unknown option", 1, true) ~= nil, true)

  local merged = child.lua_get(([[
    (function()
      local plugin = require(%q)
      local first = plugin.setup({ enabled = false, prefix = "custom" })
      local second = plugin.setup({ enabled = false, prefix = "custom" })
      local snapshot = plugin.status()
      plugin.setup(nil)
      return { first = first, second = second, snapshot = snapshot }
    end)()
  ]]):format(namespace))
  expect.equality(merged.first.enabled, false)
  expect.equality(merged.second.prefix, "custom")
  expect.equality(merged.snapshot.config.enabled, false)
  expect.equality(merged.snapshot.name, project_name)
end

T["checkhealth reports module and runtime status without errors"] = function()
  child.cmd("checkhealth " .. namespace)
  local lines = child.api.nvim_buf_get_lines(0, 0, -1, false)
  local text = table.concat(lines, "\n")
  expect.equality(text:find("module '" .. namespace .. "' loads", 1, true) ~= nil, true)
  expect.equality(text:find("vim.uv is available", 1, true) ~= nil, true)
  expect.equality(text:find("ERROR", 1, true), nil)
end

return T
