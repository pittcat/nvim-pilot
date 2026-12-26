local uv = vim.uv or vim.loop

local M = {}

local function default_clock()
  return {
    now_ms = function()
      return uv.hrtime() / 1000000
    end,
    after = function(delay_ms, callback)
      local timer = uv.new_timer()
      if not timer then
        error("nvim_cockpit.scheduler: failed to create uv timer", 2)
      end
      timer:start(math.max(0, math.floor(delay_ms)), 0, function()
        if not timer:is_closing() then
          timer:stop()
          timer:close()
        end
        callback()
      end)
      return timer
    end,
    cancel = function(handle)
      if handle and not handle:is_closing() then
        handle:stop()
        handle:close()
      end
    end,
    schedule = function(callback)
      vim.schedule(callback)
    end,
  }
end

local clock = default_clock()
local entries = {}

local function check_clock(candidate)
  if type(candidate) ~= "table" then
    error("nvim_cockpit.scheduler: clock must be a table", 2)
  end
  for _, field in ipairs({ "now_ms", "after", "cancel", "schedule" }) do
    if type(candidate[field]) ~= "function" then
      error(("nvim_cockpit.scheduler: clock.%s must be a function"):format(field), 2)
    end
  end
  return candidate
end

function M.use_clock(candidate)
  M.cancel_all(true)
  clock = candidate ~= nil and check_clock(candidate) or default_clock()
  return clock
end

function M.reset_clock()
  M.cancel_all(true)
  clock = default_clock()
end

local function dispatch(key, entry, callback)
  clock.schedule(function()
    if entries[key] ~= entry then
      return
    end
    entries[key] = nil
    local ok, err = pcall(callback)
    if not ok then
      -- Callback errors must not break unrelated timers or the editor loop.
      local events = package.loaded["nvim_cockpit.events"]
      if events and type(events.emit) == "function" then
        pcall(events.emit, {
          kind = "scheduler.error",
          level = "warn",
          source = "scheduler",
          details = {
            reason_code = require("nvim_cockpit.util").error_kind(err),
            event = "callback",
          },
        })
      end
    end
  end)
end

function M.after(key, delay_ms, callback)
  if type(key) ~= "string" and type(key) ~= "number" then
    error("nvim_cockpit.scheduler.after: key must be a string or number", 2)
  end
  if type(callback) ~= "function" then
    error("nvim_cockpit.scheduler.after: callback must be a function", 2)
  end
  if type(delay_ms) ~= "number" or delay_ms ~= delay_ms or delay_ms < 0 then
    error("nvim_cockpit.scheduler.after: delay_ms must be a number >= 0", 2)
  end
  M.cancel(key)
  local entry = { fired = false, timer = nil }
  entries[key] = entry
  local handle = clock.after(delay_ms, function()
    if entries[key] ~= entry then
      return
    end
    entry.fired = true
    entry.timer = nil
    dispatch(key, entry, callback)
  end)
  entry.timer = handle
  return entry
end

function M.cancel(key)
  local entry = entries[key]
  if not entry then
    return false
  end
  entries[key] = nil
  if entry.timer then
    -- Keep clock.cancel failures out of user-facing paths.
    pcall(clock.cancel, entry.timer)
    entry.timer = nil
  end
  entry.cancelled = true
  return true
end

function M.cancel_all(silent)
  for key, entry in pairs(entries) do
    entries[key] = nil
    if entry.timer then
      if not silent then
        pcall(clock.cancel, entry.timer)
      else
        pcall(clock.cancel, entry.timer)
      end
      entry.timer = nil
    end
    entry.cancelled = true
  end
end

function M.pending(key)
  return entries[key] ~= nil
end

function M.pending_count()
  local count = 0
  for _ in pairs(entries) do
    count = count + 1
  end
  return count
end

function M.now_ms()
  return clock.now_ms()
end

return M
