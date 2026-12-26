local MiniTest = require("mini.test")
local expect = MiniTest.expect
local namespace = "nvim_cockpit"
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

return T
