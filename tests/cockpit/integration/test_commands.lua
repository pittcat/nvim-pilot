local MiniTest = require("mini.test")
local expect = MiniTest.expect
local helpers = require("tests.cockpit.helpers.cockpit")

local child = MiniTest.new_child_neovim()
local roots = {}

local function make_root()
  local root = helpers.copy_fixture("demo_panel")
  roots[#roots + 1] = root
  return root
end

local T = MiniTest.new_set({
  hooks = {
    pre_case = function()
      child.start({ "-u", "tests/cockpit/minimal_init.lua" })
    end,
    post_case = function()
      child.stop()
      expect.equality(child.is_running(), false)
      for _, root in ipairs(roots) do
        vim.fn.delete(root, "rf")
      end
      roots = {}
    end,
  },
})

T["plugin entry registers commands lazily and Cockpit dispatches subcommands"] = function()
  local root = make_root()
  local commands = child.lua_get(
    "({ NvimCockpitStatus = vim.api.nvim_get_commands({}).NvimCockpitStatus ~= nil, Cockpit = vim.api.nvim_get_commands({}).Cockpit ~= nil })"
  )
  expect.equality(commands.NvimCockpitStatus, true)
  expect.equality(commands.Cockpit, true)
  expect.equality(child.lua_get("package.loaded['nvim-pilot.cockpit'] == nil"), true)

  helpers.setup_child(child, root, helpers.setup_opts(root))
  local state_dir = vim.fn.tempname()
  roots[#roots + 1] = state_dir
  child.lua(([[
      _G.__notifications = {}
      local original = vim.notify
      vim.notify = function(message, level)
        table.insert(_G.__notifications, { message = tostring(message), level = level })
      end
      _G.__restore_notify = function()
        vim.notify = original
      end
      vim.env.XDG_STATE_HOME = %q
    ]]):format(state_dir))
  local initial = child.lua_get('__api.target_status("demo_panel")')
  local old_run = initial.target.last_run_id

  child.cmd("Cockpit reload demo_panel")
  local reload_notification = child.lua_get("_G.__notifications[#_G.__notifications]")
  expect.equality(
    reload_notification.message:find("Cockpit reload demo_panel", 1, true) ~= nil,
    true
  )
  expect.equality(
    reload_notification.message:find("run " .. tostring(old_run + 1), 1, true) ~= nil,
    true
  )
  expect.equality(reload_notification.message:find("ok", 1, true) ~= nil, true)
  expect.equality(
    child.lua_get('__api.target_status("demo_panel").target.last_run_id'),
    old_run + 1
  )

  child.cmd("Cockpit watch demo_panel off")
  local watch_off = child.lua_get("_G.__notifications[#_G.__notifications]")
  expect.equality(watch_off.message:find("watch demo_panel: off", 1, true) ~= nil, true)
  expect.equality(child.lua_get('__api.target_status("demo_panel").target.watch_enabled'), false)
  child.cmd("Cockpit watch demo_panel on")
  expect.equality(child.lua_get('__api.target_status("demo_panel").target.watch_enabled'), true)

  child.cmd("Cockpit freeze")
  expect.equality(child.lua_get("require('nvim-pilot.cockpit.blackbox').is_frozen()"), true)
  child.cmd("Cockpit resume")
  local resume_notification = child.lua_get("_G.__notifications[#_G.__notifications]")
  expect.equality(resume_notification.message:find("resumed", 1, true) ~= nil, true)
  expect.equality(child.lua_get("require('nvim-pilot.cockpit.blackbox').is_frozen()"), false)

  child.cmd("Cockpit export")
  local export_notification = child.lua_get("_G.__notifications[#_G.__notifications]")
  expect.equality(export_notification.message:find("Cockpit export: ", 1, true) ~= nil, true)
  local export_path = export_notification.message:gsub("^Cockpit export: ", "")
  expect.equality(vim.uv.fs_stat(export_path) ~= nil, true)
  expect.equality(export_path:find(state_dir, 1, true), 1)

  child.cmd("Cockpit bogus")
  local bogus = child.lua_get("_G.__notifications[#_G.__notifications]")
  expect.equality(bogus.message:find("unknown subcommand", 1, true) ~= nil, true)
  expect.equality(bogus.level, vim.log.levels.ERROR)

  child.cmd("Cockpit reload missing")
  local missing = child.lua_get("_G.__notifications[#_G.__notifications]")
  expect.equality(missing.message:find("rejected: unknown_target", 1, true) ~= nil, true)

  child.cmd("Cockpit watch demo_panel maybe")
  local bad_watch = child.lua_get("_G.__notifications[#_G.__notifications]")
  expect.equality(bad_watch.message:find("usage: :Cockpit watch", 1, true) ~= nil, true)
end

T["Cockpit toggles panel pages, status command and health show targets and failures"] = function()
  local root = make_root()
  helpers.setup_child(child, root, helpers.setup_opts(root))
  local baseline = child.lua_get("({ #vim.api.nvim_list_wins(), #vim.api.nvim_list_bufs() })")

  child.cmd("Cockpit timeline")
  local opened = child.lua_get([[
    {
      open = require("nvim-pilot.cockpit.ui.panel").is_open(),
      page = require("nvim-pilot.cockpit.ui.panel").current_page(),
      ft = vim.bo[vim.api.nvim_get_current_buf()].filetype,
      header = vim.api.nvim_buf_get_lines(0, 0, 1, false)[1],
    }
  ]])
  expect.equality(opened.open, true)
  expect.equality(opened.page, "timeline")
  expect.equality(opened.ft, "nvim_cockpit_panel")
  expect.equality(opened.header:find("Cockpit 时间线", 1, true) ~= nil, true)

  child.cmd("Cockpit toggle")
  expect.equality(child.lua_get("require('nvim-pilot.cockpit.ui.panel').is_open()"), false)
  expect.equality(child.lua_get("#vim.api.nvim_list_wins()"), baseline[1])
  expect.equality(child.lua_get("#vim.api.nvim_list_bufs()"), baseline[2])

  child.cmd("Cockpit resources")
  local resources_page = child.lua_get([[
    {
      open = require("nvim-pilot.cockpit.ui.panel").is_open(),
      page = require("nvim-pilot.cockpit.ui.panel").current_page(),
      header = vim.api.nvim_buf_get_lines(0, 0, 1, false)[1],
      lines = vim.api.nvim_buf_get_lines(0, 0, -1, false),
    }
  ]])
  expect.equality(resources_page.open, true)
  expect.equality(resources_page.page, "resources")
  expect.equality(resources_page.header:find("Cockpit 资源", 1, true) ~= nil, true)
  expect.equality(
    table.concat(resources_page.lines, "\n"):find("目标 demo_panel", 1, true) ~= nil,
    true
  )
  child.cmd("Cockpit toggle")

  child.lua([[
    _G.__notifications = {}
    vim.notify = function(message, level)
      table.insert(_G.__notifications, { message = tostring(message), level = level })
    end
  ]])
  child.cmd("NvimCockpitStatus")
  local status_notification = child.lua_get("_G.__notifications[#_G.__notifications].message")
  expect.equality(status_notification:find("nvim-cockpit", 1, true) ~= nil, true)
  expect.equality(status_notification:find("target demo_panel", 1, true) ~= nil, true)
  expect.equality(status_notification:find("rxlua: available", 1, true) ~= nil, true)
  expect.equality(status_notification:find("prefix:", 1, true) ~= nil, true)

  child.cmd("checkhealth nvim-pilot.cockpit")
  local health_lines = child.api.nvim_buf_get_lines(0, 0, -1, false)
  local health_text = table.concat(health_lines, "\n")
  expect.equality(health_text:find("Neovim >= 0.13.0 is supported", 1, true) ~= nil, true)
  expect.equality(health_text:find("RxLua (rx) is available", 1, true) ~= nil, true)
  expect.equality(health_text:find("target demo_panel", 1, true) ~= nil, true)
  expect.equality(health_text:find("ERROR", 1, true), nil)

  local before_failure = child.lua_get('__api.target_status("demo_panel").target.last_run_id')
  child.lua(
    [[__api.replace_and_save("lua/demo_panel/init.lua", 'M.default_title = "Alpha"', 'M.default_title = = "Alpha"')]]
  )
  local failed = child.lua_get(
    ("__api.wait_run_after(%s, %d, 3000)"):format(vim.inspect("demo_panel"), before_failure)
  )
  expect.equality(failed.status, "precheck_failed")
  child.cmd("checkhealth nvim-pilot.cockpit")
  health_text = table.concat(child.api.nvim_buf_get_lines(0, 0, -1, false), "\n")
  expect.equality(health_text:find("latest failure precheck_failed", 1, true) ~= nil, true)
  expect.equality(health_text:find("ERROR", 1, true), nil)

  child.cmd("NvimCockpitStatus")
  status_notification = child.lua_get("_G.__notifications[#_G.__notifications].message")
  expect.equality(
    status_notification:find("recent failure: demo_panel precheck_failed", 1, true) ~= nil,
    true
  )
end

return T
