local MiniTest = require("mini.test")
local expect = MiniTest.expect
local namespace = "nvim-pilot.cockpit"
local config = require(namespace .. ".config")

local T = MiniTest.new_set()

T["defaults are complete"] = function()
  expect.equality(config.defaults.enabled, true)
  expect.equality(config.defaults.prefix, namespace)
end

T["validate(nil) returns an empty table"] = function()
  expect.equality(config.validate(nil), {})
end

T["resolve returns an independent copy of defaults"] = function()
  local resolved = config.resolve(nil)
  expect.equality(resolved.enabled, true)
  expect.equality(resolved.prefix, namespace)
  resolved.enabled = false
  expect.equality(config.defaults.enabled, true)
end

T["resolve merges overrides"] = function()
  local resolved = config.resolve({ enabled = false, prefix = "custom" })
  expect.equality(resolved.enabled, false)
  expect.equality(resolved.prefix, "custom")
  expect.equality(config.defaults.enabled, true)
  expect.equality(config.defaults.prefix, namespace)
end

T["rejects non-table options"] = function()
  expect.error(function()
    config.resolve("bad")
  end, "expected a table")
end

T["rejects unknown options"] = function()
  expect.error(function()
    config.resolve({ unknown_option = true })
  end, "unknown option")
end

T["rejects wrong value types"] = function()
  expect.error(function()
    config.resolve({ enabled = "yes" })
  end, "must be boolean")
  expect.error(function()
    config.resolve({ prefix = 42 })
  end, "must be string")
end

T["defaults include reactive, blackbox and scheduler settings"] = function()
  expect.equality(type(config.defaults.targets), "table")
  expect.equality(next(config.defaults.targets), nil)
  expect.equality(config.defaults.reload.debounce_ms, 200)
  expect.equality(config.defaults.blackbox.enabled, true)
  expect.equality(config.defaults.blackbox.capacity, 5000)
  expect.equality(config.defaults.blackbox.max_bytes, 2097152)
  expect.equality(config.defaults.blackbox.max_event_bytes, 4096)
end

T["resolve normalizes target defaults and copies module lists"] = function()
  local root = vim.fn.tempname()
  vim.fn.mkdir(root, "p")
  local resolved = config.resolve({
    targets = {
      demo_panel = {
        root = root,
        entry = "demo_panel",
        modules = { "demo_panel", "demo_panel.ui" },
      },
    },
    reload = { debounce_ms = 50 },
    blackbox = { capacity = 10, max_bytes = 512, max_event_bytes = 1024 },
  })
  local target = resolved.targets.demo_panel
  expect.equality(target.mode, "managed")
  expect.equality(target.watch, false)
  expect.equality(target.modules[2], "demo_panel.ui")
  expect.equality(resolved.reload.debounce_ms, 50)
  expect.equality(resolved.blackbox.capacity, 10)
  expect.equality(resolved.blackbox.max_event_bytes, 512)
  resolved.targets.demo_panel.modules[1] = "changed"
  expect.equality(config.defaults.targets, {})
  vim.fn.delete(root, "rf")
end

T["rejects invalid target and section options"] = function()
  local root = vim.fn.tempname()
  vim.fn.mkdir(root, "p")
  local function target(overrides)
    local value = {
      root = root,
      entry = "demo_panel",
      modules = { "demo_panel" },
    }
    for key, item in pairs(overrides or {}) do
      value[key] = item
    end
    return { targets = { demo_panel = value } }
  end
  expect.error(function()
    config.resolve(target({ root = "relative/path" }))
  end, "must be an absolute path")
  expect.error(function()
    config.resolve(target({ modules = {} }))
  end, "at least one module")
  expect.error(function()
    config.resolve(target({ modules = { "demo_panel", "demo_panel" } }))
  end, "duplicate module")
  expect.error(function()
    config.resolve(target({ entry = "other" }))
  end, "list the entry module")
  expect.error(function()
    config.resolve(target({ mode = "compat" }))
  end, "managed")
  expect.error(function()
    config.resolve(target({ watch = "yes" }))
  end, "must be boolean")
  expect.error(function()
    config.resolve(target({ extra = true }))
  end, "unknown option")
  expect.error(function()
    config.resolve({ reload = { debounce_ms = -1 } })
  end, "integer >= 0")
  expect.error(function()
    config.resolve({ reload = { other = 1 } })
  end, "unknown option")
  expect.error(function()
    config.resolve({ blackbox = { capacity = 0 } })
  end, "integer >= 1")
  expect.error(function()
    config.resolve({ blackbox = { enabled = "yes" } })
  end, "must be boolean")
  vim.fn.delete(root, "rf")
end

return T
