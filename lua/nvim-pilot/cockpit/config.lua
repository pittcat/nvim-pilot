local util = require("nvim-pilot.cockpit.util")

local M = {}

M.defaults = {
  enabled = true,
  prefix = "nvim-pilot.cockpit",
  targets = {},
  reload = {
    debounce_ms = 200,
  },
  blackbox = {
    enabled = true,
    capacity = 5000,
    max_bytes = 2097152,
    max_event_bytes = 4096,
  },
}

local function fail(message)
  error("nvim-pilot.cockpit.setup: " .. message, 3)
end

local function expect_type(value, expected, label)
  if type(value) ~= expected then
    fail(("option %q must be %s, got %s"):format(label, expected, type(value)))
  end
end

local function validate_known_keys(tbl, allowed, prefix)
  for key in pairs(tbl) do
    if allowed[key] == nil then
      fail(
        ("unknown option %q"):format(prefix and (prefix .. "." .. tostring(key)) or tostring(key))
      )
    end
  end
end

local function validate_number(value, label, minimum)
  expect_type(value, "number", label)
  if value ~= value or value == math.huge or value == -math.huge then
    fail(("option %q must be a finite number"):format(label))
  end
  if value < minimum or math.floor(value) ~= value then
    fail(("option %q must be an integer >= %d"):format(label, minimum))
  end
end

local target_keys = {
  root = true,
  entry = true,
  modules = true,
  mode = true,
  watch = true,
}
local target_modes = { managed = true, observe = true }

local function validate_target(name, target)
  if type(name) ~= "string" or not name:match("^[%w_%-]+$") then
    fail(("target name %q must match [A-Za-z0-9_-]+"):format(tostring(name)))
  end
  expect_type(target, "table", "targets." .. name)
  validate_known_keys(target, target_keys, "targets." .. name)
  if type(target.root) ~= "string" or target.root == "" then
    fail(("option %q must be a non-empty string"):format("targets." .. name .. ".root"))
  end
  local root = util.normalize_path(target.root)
  if not root or not util.is_absolute(root) then
    fail(("option %q must be an absolute path"):format("targets." .. name .. ".root"))
  end
  if type(target.entry) ~= "string" or target.entry == "" then
    fail(("option %q must be a non-empty string"):format("targets." .. name .. ".entry"))
  end
  if not target.entry:match("^[%w_%.]+$") then
    fail(("option %q must be a Lua module name"):format("targets." .. name .. ".entry"))
  end
  if type(target.modules) ~= "table" then
    fail(("option %q must be a list of module names"):format("targets." .. name .. ".modules"))
  end
  local seen = {}
  local module_count = 0
  for key, module in pairs(target.modules) do
    if type(key) ~= "number" then
      fail(("option %q must be a list of module names"):format("targets." .. name .. ".modules"))
    end
    if type(module) ~= "string" or not module:match("^[%w_%.]+$") then
      fail(("option %q contains an invalid module name"):format("targets." .. name .. ".modules"))
    end
    if seen[module] then
      fail(
        ("option %q contains duplicate module %q"):format("targets." .. name .. ".modules", module)
      )
    end
    seen[module] = true
    module_count = module_count + 1
  end
  if module_count == 0 then
    fail(("option %q must contain at least one module"):format("targets." .. name .. ".modules"))
  end
  if not seen[target.entry] then
    fail(
      ("option %q must list the entry module %q"):format(
        "targets." .. name .. ".modules",
        target.entry
      )
    )
  end
  if target.mode ~= nil then
    expect_type(target.mode, "string", "targets." .. name .. ".mode")
    if not target_modes[target.mode] then
      fail(("option %q must be 'managed' or 'observe'"):format("targets." .. name .. ".mode"))
    end
  end
  if target.watch ~= nil then
    expect_type(target.watch, "boolean", "targets." .. name .. ".watch")
  end
end

function M.validate(opts)
  if opts == nil then
    return {}
  end
  if type(opts) ~= "table" then
    fail(("expected a table, got %s"):format(type(opts)))
  end
  validate_known_keys(
    opts,
    { enabled = true, prefix = true, targets = true, reload = true, blackbox = true }
  )

  if opts.enabled ~= nil then
    expect_type(opts.enabled, "boolean", "enabled")
  end
  if opts.prefix ~= nil then
    expect_type(opts.prefix, "string", "prefix")
    if opts.prefix == "" then
      fail('option "prefix" must not be empty')
    end
  end
  if opts.targets ~= nil then
    expect_type(opts.targets, "table", "targets")
    for name, target in pairs(opts.targets) do
      validate_target(name, target)
    end
  end
  if opts.reload ~= nil then
    expect_type(opts.reload, "table", "reload")
    validate_known_keys(opts.reload, { debounce_ms = true }, "reload")
    if opts.reload.debounce_ms ~= nil then
      validate_number(opts.reload.debounce_ms, "reload.debounce_ms", 0)
    end
  end
  if opts.blackbox ~= nil then
    expect_type(opts.blackbox, "table", "blackbox")
    validate_known_keys(
      opts.blackbox,
      { enabled = true, capacity = true, max_bytes = true, max_event_bytes = true },
      "blackbox"
    )
    if opts.blackbox.enabled ~= nil then
      expect_type(opts.blackbox.enabled, "boolean", "blackbox.enabled")
    end
    if opts.blackbox.capacity ~= nil then
      validate_number(opts.blackbox.capacity, "blackbox.capacity", 1)
    end
    if opts.blackbox.max_bytes ~= nil then
      validate_number(opts.blackbox.max_bytes, "blackbox.max_bytes", 1)
    end
    if opts.blackbox.max_event_bytes ~= nil then
      validate_number(opts.blackbox.max_event_bytes, "blackbox.max_event_bytes", 1)
    end
  end
  return opts
end

local function copy_array(list)
  local out = {}
  for index, value in ipairs(list) do
    out[index] = value
  end
  return out
end

local function normalize_targets(targets)
  local out = {}
  for name, target in pairs(targets) do
    out[name] = {
      root = util.normalize_path(target.root),
      entry = target.entry,
      modules = copy_array(target.modules),
      mode = target.mode or "managed",
      watch = target.watch == true,
    }
  end
  return out
end

function M.resolve(opts)
  local validated = M.validate(opts)
  local resolved = vim.deepcopy(M.defaults)
  if validated.enabled ~= nil then
    resolved.enabled = validated.enabled
  end
  if validated.prefix ~= nil then
    resolved.prefix = validated.prefix
  end
  if validated.targets ~= nil then
    resolved.targets = normalize_targets(validated.targets)
  end
  if validated.reload ~= nil and validated.reload.debounce_ms ~= nil then
    resolved.reload.debounce_ms = validated.reload.debounce_ms
  end
  if validated.blackbox ~= nil then
    for key in pairs(M.defaults.blackbox) do
      if validated.blackbox[key] ~= nil then
        resolved.blackbox[key] = validated.blackbox[key]
      end
    end
  end
  if resolved.blackbox.max_event_bytes > resolved.blackbox.max_bytes then
    resolved.blackbox.max_event_bytes = resolved.blackbox.max_bytes
  end
  return resolved
end

return M
