local MiniTest = require("mini.test")
local expect = MiniTest.expect
local health = require("nvim-pilot.cockpit.health")

local function collect(run)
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
  local ok, err = pcall(run)
  vim.health = original
  if not ok then
    error(err, 0)
  end
  return records
end

local T = MiniTest.new_set()

T["version_supported detects Neovim 0.13"] = function()
  expect.equality(
    health.version_supported(function(feature)
      return feature == "nvim-0.13" and 1 or 0
    end),
    true
  )
  expect.equality(
    health.version_supported(function()
      return 0
    end),
    false
  )
end

T["check reports an upgrade error for unsupported versions"] = function()
  local records = collect(function()
    health.check({
      has = function()
        return 0
      end,
    })
  end)
  local has_upgrade_error = false
  for _, item in ipairs(records) do
    if item.kind == "error" and item.message:find("0.13.0", 1, true) then
      has_upgrade_error = true
    end
  end
  expect.equality(has_upgrade_error, true)
end

T["check passes on the current Neovim with no errors"] = function()
  local records = collect(function()
    health.check()
  end)
  local errors = {}
  local saw_ok = false
  for _, item in ipairs(records) do
    if item.kind == "error" then
      errors[#errors + 1] = item.message
    elseif item.kind == "ok" and item.message:find("Neovim >= 0.13.0", 1, true) then
      saw_ok = true
    end
  end
  expect.equality(saw_ok, true)
  expect.equality(errors, {})
end

return T
