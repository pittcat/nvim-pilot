local MiniTest = require("mini.test")
local expect = MiniTest.expect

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

local function write_boot_module(root, name)
  vim.fn.mkdir(root .. "/lua/" .. name, "p")
  local handle = assert(io.open(root .. "/lua/" .. name .. "/init.lua", "w"))
  handle:write("local M = {}\nfunction M.snapshot() return { title = 'Boot' } end\nreturn M\n")
  handle:close()
end

T["boot leaves cockpit and rx unloaded until explicitly enabled"] = function()
  local state = child.lua_get([[
    (function()
      local commands = vim.api.nvim_get_commands({})
      return {
        guard = vim.g.loaded_nvim_pilot_cockpit,
        cockpit_loaded = package.loaded["nvim-pilot.cockpit"] ~= nil,
        rx_loaded = package.loaded["rx"] ~= nil,
        has_cockpit = commands.Cockpit ~= nil,
        has_status = commands.NvimCockpitStatus ~= nil,
      }
    end)()
  ]])
  expect.equality(state.guard, 1)
  expect.equality(state.cockpit_loaded, false)
  expect.equality(state.rx_loaded, false)
  expect.equality(state.has_cockpit, true)
  expect.equality(state.has_status, true)

  local health = child.lua_get([[
    (function()
      local records = {}
      local original = vim.health
      local function record(kind)
        return function(message)
          records[#records + 1] = { kind = kind, message = tostring(message) }
        end
      end
      vim.health = {
        start = record("start"),
        ok = record("ok"),
        warn = record("warn"),
        error = record("error"),
        info = record("info"),
      }
      local ok, err = pcall(function()
        require("nvim-pilot.health").check()
      end)
      vim.health = original
      local errors = {}
      local cockpit_info = false
      for _, item in ipairs(records) do
        if item.kind == "error" then
          errors[#errors + 1] = item.message
        elseif item.kind == "info" and item.message:find("cockpit not loaded", 1, true) then
          cockpit_info = true
        end
      end
      return {
        ok = ok,
        err = tostring(err),
        errors = errors,
        cockpit_info = cockpit_info,
        cockpit_loaded = package.loaded["nvim-pilot.cockpit"] ~= nil,
        rx_loaded = package.loaded["rx"] ~= nil,
      }
    end)()
  ]])
  expect.equality(health.ok, true, health.err)
  expect.equality(health.errors, {})
  expect.equality(health.cockpit_info, true)
  expect.equality(health.cockpit_loaded, false)
  expect.equality(health.rx_loaded, false)
end

T["plugin entry stays disabled on Neovim older than 0.13"] = function()
  local result = child.lua_get([[
    (function()
      pcall(vim.api.nvim_del_user_command, "Cockpit")
      pcall(vim.api.nvim_del_user_command, "NvimCockpitStatus")
      vim.g.loaded_nvim_pilot_cockpit = nil
      local original_has = vim.fn.has
      vim.fn.has = function(feature)
        if feature == "nvim-0.13" then
          return 0
        end
        return original_has(feature)
      end
      dofile("plugin/nvim_pilot_cockpit.lua")
      local commands = vim.api.nvim_get_commands({})
      local state = {
        guard = vim.g.loaded_nvim_pilot_cockpit,
        has_cockpit = commands.Cockpit ~= nil,
        has_status = commands.NvimCockpitStatus ~= nil,
        cockpit_loaded = package.loaded["nvim-pilot.cockpit"] ~= nil,
        rx_loaded = package.loaded["rx"] ~= nil,
      }
      -- Core Pilot setup must stay usable even when Cockpit refuses to enable.
      local notifications = {}
      local original_notify = vim.notify
      vim.notify = function(message)
        notifications[#notifications + 1] = tostring(message)
      end
      vim.env.NVIM_PILOT_DISABLE = "1"
      local ok_setup = pcall(function()
        require("nvim-pilot").setup({ cockpit = {} })
      end)
      vim.env.NVIM_PILOT_DISABLE = nil
      vim.notify = original_notify
      vim.fn.has = original_has
      state.ok_setup = ok_setup
      state.notifications = notifications
      state.cockpit_initialized = package.loaded["nvim-pilot.cockpit"] ~= nil
        and require("nvim-pilot.cockpit")._initialized
      state.core_loaded = package.loaded["nvim-pilot"] ~= nil
      return state
    end)()
  ]])
  expect.equality(result.guard, 1)
  expect.equality(result.has_cockpit, false)
  expect.equality(result.has_status, false)
  expect.equality(result.cockpit_loaded, false)
  expect.equality(result.rx_loaded, false)
  expect.equality(result.ok_setup, true)
  expect.equality(result.core_loaded, true)
  expect.equality(result.cockpit_initialized, false)
  local saw_reason = false
  for _, message in ipairs(result.notifications) do
    if message:find("0.13", 1, true) then
      saw_reason = true
    end
  end
  expect.equality(saw_reason, true)
end

T["explicit enable, repeated setup and shutdown release resources"] = function()
  local result = child.lua_get([[
    (function()
      local pilot = require("nvim-pilot")
      local root = vim.fn.tempname()
      vim.fn.mkdir(root .. "/lua/demo_boot", "p")
      local handle = assert(io.open(root .. "/lua/demo_boot/init.lua", "w"))
      handle:write("local M = {}\nfunction M.snapshot() return { title = 'Boot' } end\nreturn M\n")
      handle:close()
      local opts = {
        targets = {
          demo_boot = {
            root = root,
            entry = "demo_boot",
            modules = { "demo_boot" },
            mode = "managed",
            watch = true,
          },
        },
        reload = { debounce_ms = 10 },
      }
      local function watchers()
        return #vim.api.nvim_get_autocmds({ event = "BufWritePost", pattern = "*.lua" })
      end
      local ok_setup = pcall(pilot.setup, { cockpit = opts })
      local cockpit = require("nvim-pilot.cockpit")
      local scheduler = require("nvim-pilot.cockpit.scheduler")
      local resources = require("nvim-pilot.cockpit.resources")
      local after_first = {
        ok = ok_setup,
        enabled = cockpit.config.enabled,
        rx_loaded = package.loaded["rx"] ~= nil,
        watchers = watchers(),
      }
      local config2 = cockpit.setup(opts)
      local after_repeat = {
        watchers = watchers(),
        targets = vim.tbl_count(config2.targets or {}),
      }
      vim.wait(500, function()
        return cockpit.runs.count() >= 1
      end, 10)
      local runs_after = cockpit.runs.count()
      cockpit.shutdown()
      cockpit.shutdown()
      local after_shutdown = {
        watchers = watchers(),
        resources = resources.snapshot("demo_boot").total,
        pending = scheduler.pending_count(),
        shutdown = cockpit.status().shutdown,
        runs = cockpit.runs.count(),
      }
      local config3 = cockpit.setup(opts)
      local after_reenable = {
        watchers = watchers(),
        targets = vim.tbl_count(config3.targets or {}),
        shutdown = cockpit.status().shutdown,
      }
      cockpit.shutdown()
      local final_state = {
        watchers = watchers(),
        resources = resources.snapshot("demo_boot").total,
        pending = scheduler.pending_count(),
      }
      vim.fn.delete(root, "rf")
      return {
        after_first = after_first,
        after_repeat = after_repeat,
        runs_after = runs_after,
        after_shutdown = after_shutdown,
        after_reenable = after_reenable,
        final_state = final_state,
      }
    end)()
  ]])
  expect.equality(result.after_first.ok, true)
  expect.equality(result.after_first.enabled, true)
  expect.equality(result.after_first.rx_loaded, true)
  expect.equality(result.after_first.watchers, 1)
  expect.equality(result.after_repeat.watchers, 1)
  expect.equality(result.after_repeat.targets, 1)
  expect.equality(result.runs_after >= 1, true)
  expect.equality(result.after_shutdown.watchers, 0)
  expect.equality(result.after_shutdown.resources, 0)
  expect.equality(result.after_shutdown.pending, 0)
  expect.equality(result.after_shutdown.shutdown, true)
  expect.equality(result.after_reenable.watchers, 1)
  expect.equality(result.after_reenable.targets, 1)
  expect.equality(result.after_reenable.shutdown, false)
  expect.equality(result.final_state.watchers, 0)
  expect.equality(result.final_state.resources, 0)
  expect.equality(result.final_state.pending, 0)
end

T["missing rx refuses managed targets while core setup stays usable"] = function()
  local result = child.lua_get([[
    (function()
      local searchers = package.loaders or package.searchers
      local filtered = {}
      for _, searcher in ipairs(searchers) do
        filtered[#filtered + 1] = function(name)
          if name == "rx" then
            return "\n\tnohit rx (hidden by boot test)"
          end
          return searcher(name)
        end
      end
      if package.loaders then
        package.loaders = filtered
      else
        package.searchers = filtered
      end
      package.loaded.rx = nil
      local root = vim.fn.tempname()
      vim.fn.mkdir(root .. "/lua/demo_boot", "p")
      local handle = assert(io.open(root .. "/lua/demo_boot/init.lua", "w"))
      handle:write("return { snapshot = function() return {} end }\n")
      handle:close()
      local cockpit = require("nvim-pilot.cockpit")
      local notifications = {}
      local original_notify = vim.notify
      vim.notify = function(message)
        notifications[#notifications + 1] = tostring(message)
      end
      local opts = {
        targets = {
          demo_boot = {
            root = root,
            entry = "demo_boot",
            modules = { "demo_boot" },
            mode = "managed",
            watch = true,
          },
        },
      }
      local ok_setup, err = pcall(cockpit.setup, opts)
      local initialized_after_failure = cockpit._initialized
      vim.env.NVIM_PILOT_DISABLE = "1"
      local ok_core = pcall(function()
        require("nvim-pilot").setup({ cockpit = opts })
      end)
      vim.env.NVIM_PILOT_DISABLE = nil
      local core_loaded = package.loaded["nvim-pilot"] ~= nil
      local cockpit_initialized = cockpit._initialized
      vim.notify = original_notify
      if package.loaders then
        package.loaders = searchers
      else
        package.searchers = searchers
      end
      vim.fn.delete(root, "rf")
      return {
        ok_setup = ok_setup,
        err = tostring(err),
        initialized_after_failure = initialized_after_failure,
        ok_core = ok_core,
        core_loaded = core_loaded,
        cockpit_initialized = cockpit_initialized,
        notifications = notifications,
      }
    end)()
  ]])
  expect.equality(result.ok_setup, false)
  expect.equality(result.err:find("rxlua", 1, true) ~= nil, true)
  expect.equality(result.initialized_after_failure, false)
  expect.equality(result.ok_core, true)
  expect.equality(result.core_loaded, true)
  expect.equality(result.cockpit_initialized, false)
  local saw_reason = false
  for _, message in ipairs(result.notifications) do
    if message:find("rxlua", 1, true) then
      saw_reason = true
    end
  end
  expect.equality(saw_reason, true)
end

T["invalid targets and legacy plugin conflicts keep previous state and core"] = function()
  local result = child.lua_get([[
    (function()
      local root = vim.fn.tempname()
      vim.fn.mkdir(root .. "/lua/demo_boot", "p")
      local handle = assert(io.open(root .. "/lua/demo_boot/init.lua", "w"))
      handle:write("local M = {}\nfunction M.snapshot() return { title = 'Boot' } end\nreturn M\n")
      handle:close()
      local cockpit = require("nvim-pilot.cockpit")
      local valid = {
        targets = {
          demo_boot = {
            root = root,
            entry = "demo_boot",
            modules = { "demo_boot" },
            mode = "managed",
            watch = true,
          },
        },
        reload = { debounce_ms = 10 },
      }
      cockpit.setup(valid)
      local before = {
        config = vim.deepcopy(cockpit.config),
        watchers = #vim.api.nvim_get_autocmds({ event = "BufWritePost", pattern = "*.lua" }),
      }
      local invalid = {
        targets = {
          broken = {
            root = root .. "/missing-root",
            entry = "broken",
            modules = { "broken" },
            mode = "managed",
          },
        },
      }
      local ok_invalid, invalid_err = pcall(cockpit.setup, invalid)
      local after_invalid = {
        config = vim.deepcopy(cockpit.config),
        watchers = #vim.api.nvim_get_autocmds({ event = "BufWritePost", pattern = "*.lua" }),
      }

      vim.g.loaded_nvim_cockpit = 1
      local notifications = {}
      local original_notify = vim.notify
      vim.notify = function(message)
        notifications[#notifications + 1] = tostring(message)
      end
      local ok_legacy, legacy_err = pcall(cockpit.setup, valid)
      vim.env.NVIM_PILOT_DISABLE = "1"
      local ok_core = pcall(function()
        require("nvim-pilot").setup({ cockpit = valid })
      end)
      vim.env.NVIM_PILOT_DISABLE = nil
      vim.notify = original_notify
      vim.g.loaded_nvim_cockpit = nil
      local after_legacy = {
        config = vim.deepcopy(cockpit.config),
        watchers = #vim.api.nvim_get_autocmds({ event = "BufWritePost", pattern = "*.lua" }),
        core_loaded = package.loaded["nvim-pilot"] ~= nil,
      }
      cockpit.shutdown()
      local final_watchers = #vim.api.nvim_get_autocmds({ event = "BufWritePost", pattern = "*.lua" })
      vim.fn.delete(root, "rf")
      return {
        before = before,
        ok_invalid = ok_invalid,
        invalid_err = tostring(invalid_err),
        after_invalid = after_invalid,
        ok_legacy = ok_legacy,
        legacy_err = tostring(legacy_err),
        ok_core = ok_core,
        notifications = notifications,
        after_legacy = after_legacy,
        final_watchers = final_watchers,
      }
    end)()
  ]])
  expect.equality(result.ok_invalid, false)
  expect.equality(result.invalid_err:find("root directory does not exist", 1, true) ~= nil, true)
  expect.equality(result.after_invalid.config, result.before.config)
  expect.equality(result.after_invalid.watchers, result.before.watchers)
  expect.equality(result.ok_legacy, false)
  expect.equality(result.legacy_err:find("legacy nvim-cockpit", 1, true) ~= nil, true)
  expect.equality(result.ok_core, true)
  expect.equality(result.after_legacy.config, result.before.config)
  expect.equality(result.after_legacy.watchers, result.before.watchers)
  expect.equality(result.after_legacy.core_loaded, true)
  expect.equality(result.final_watchers, 0)
  local saw_conflict = false
  for _, message in ipairs(result.notifications) do
    if message:find("legacy nvim-cockpit", 1, true) then
      saw_conflict = true
    end
  end
  expect.equality(saw_conflict, true)
end

T["legacy plugin load blocks registering duplicate commands"] = function()
  child.stop()
  child.start({
    "--cmd",
    "let g:loaded_nvim_cockpit = 1",
    "-u",
    "tests/cockpit/minimal_init.lua",
  })
  local state = child.lua_get([[
    (function()
      local commands = vim.api.nvim_get_commands({})
      return {
        has_cockpit = commands.Cockpit ~= nil,
        has_status = commands.NvimCockpitStatus ~= nil,
        cockpit_loaded = package.loaded["nvim-pilot.cockpit"] ~= nil,
        rx_loaded = package.loaded["rx"] ~= nil,
        new_guard = vim.g.loaded_nvim_pilot_cockpit,
      }
    end)()
  ]])
  expect.equality(state.has_cockpit, false)
  expect.equality(state.has_status, false)
  expect.equality(state.cockpit_loaded, false)
  expect.equality(state.rx_loaded, false)
  expect.equality(state.new_guard, 1)
end

return T
