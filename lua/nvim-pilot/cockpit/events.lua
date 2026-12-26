local uv = vim.uv or vim.loop
local util = require("nvim-pilot.cockpit.util")

local M = {}

local SCHEMA_VERSION = 1
local MAX_QUEUE = 128
local LEVELS = { debug = true, info = true, warn = true, error = true }
local RX_INSTALL_HINT = "RxLua (rx) is not installed; install the declared rxlua 0.0.3-1 dependency "
  .. "(for example `lx sync --lua-version 5.1` in the plugin checkout)"

local DETAIL_KEYS = {
  path = true,
  module = true,
  line = true,
  col = true,
  status = true,
  state = true,
  reason_code = true,
  error_kind = true,
  resource_type = true,
  resource_id = true,
  generation = true,
  previous_generation = true,
  revision = true,
  previous_revision = true,
  run_id = true,
  count = true,
  dropped = true,
  gap = true,
  duration_ms = true,
  action = true,
  watch = true,
  trigger = true,
  callback_kind = true,
  event = true,
  truncated = true,
  expected_failure = true,
  origin = true,
  paths = true,
}

local PATH_KEYS = { path = true }
local PATH_LIST_KEYS = { paths = true }
local IDENTIFIER_KEYS = {
  module = true,
  status = true,
  state = true,
  reason_code = true,
  error_kind = true,
  resource_type = true,
  resource_id = true,
  revision = true,
  previous_revision = true,
  action = true,
  trigger = true,
  callback_kind = true,
  event = true,
  origin = true,
}
local NUMBER_KEYS = {
  line = true,
  col = true,
  generation = true,
  previous_generation = true,
  run_id = true,
  count = true,
  dropped = true,
  gap = true,
  duration_ms = true,
}
local BOOLEAN_KEYS = { watch = true, truncated = true, expected_failure = true }

local M_state = {
  next_seq = 0,
  dispatching = false,
  dispatch_kind = nil,
  skip_subscriber_id = nil,
  queue = {},
  queue_ordered = {},
  queue_dropped = 0,
  subscriber_errors = 0,
  emitted = 0,
  next_subscriber_id = 0,
  subscribers = {},
  subject = nil,
  rx = nil,
  rx_checked = false,
}

local function now_ns()
  return string.format("%.0f", uv.hrtime())
end

local function safe_identifier(value, max_length, allow_upper)
  if type(value) ~= "string" then
    return nil
  end
  local pattern = allow_upper and "^[%w_%.%-]+$" or "^[a-z0-9_%.%-]+$"
  if #value == 0 or #value > max_length or not value:match(pattern) then
    return "<redacted>"
  end
  return value
end

local function safe_relative_path(value)
  if type(value) ~= "string" or value == "" then
    return "<redacted>"
  end
  if value:sub(1, 1) == "/" or value:match("^%a:[/\\]") or value:sub(1, 1) == "~" then
    return "<absolute-path>"
  end
  if value:sub(1, 1) == "/" or value:find("\\", 1, true) then
    return "<redacted>"
  end
  for segment in value:gmatch("[^/]+") do
    if segment == ".." or segment == "." then
      return "<redacted>"
    end
  end
  if not value:match("^[%w_./%-]+$") or #value > 256 then
    return "<redacted>"
  end
  return value
end

local function sanitize_number(value)
  if type(value) ~= "number" or value ~= value or value == math.huge or value == -math.huge then
    return nil
  end
  return value
end

local function sanitize_details(details)
  if type(details) ~= "table" then
    return {}
  end
  local clean = {}
  for key, value in pairs(details) do
    if type(key) == "string" and DETAIL_KEYS[key] then
      if PATH_KEYS[key] then
        clean[key] = safe_relative_path(value)
      elseif PATH_LIST_KEYS[key] then
        if type(value) == "table" then
          local paths = {}
          for index, item in ipairs(value) do
            if index > 50 then
              break
            end
            paths[index] = safe_relative_path(item)
          end
          clean[key] = paths
        end
      elseif NUMBER_KEYS[key] then
        local number = sanitize_number(value)
        if number then
          if key == "line" or key == "col" then
            if number >= 0 and math.floor(number) == number then
              clean[key] = number
            end
          else
            clean[key] = number
          end
        end
      elseif BOOLEAN_KEYS[key] then
        if type(value) == "boolean" then
          clean[key] = value
        end
      elseif IDENTIFIER_KEYS[key] then
        local safe = safe_identifier(value, key == "resource_id" and 64 or 64)
        if safe then
          clean[key] = safe
        end
      end
    end
  end
  return clean
end

local function normalize(fields)
  if type(fields) ~= "table" then
    error("nvim-pilot.cockpit.events.emit: fields must be a table", 3)
  end
  local kind = fields.kind
  if type(kind) ~= "string" or not kind:match("^[%w_%.%-]+$") then
    error("nvim-pilot.cockpit.events.emit: kind must be a non-empty identifier", 3)
  end
  local level = fields.level or "info"
  if type(level) ~= "string" or not LEVELS[level] then
    error("nvim-pilot.cockpit.events.emit: invalid level " .. tostring(level), 3)
  end
  local target = fields.target
  if target ~= nil then
    target = safe_identifier(target, 64, true)
  end
  local source = fields.source or "core"
  source = safe_identifier(source, 64, true) or "core"
  local resource_id = fields.resource_id
  if resource_id ~= nil then
    resource_id = safe_identifier(tostring(resource_id), 64, true)
  end
  local event = {
    schema_version = SCHEMA_VERSION,
    monotonic_ns = now_ns(),
    kind = kind,
    level = level,
    source = source,
    details = sanitize_details(fields.details),
  }
  if target then
    event.target = target
  end
  if type(fields.generation) == "number" then
    event.generation = fields.generation
  end
  if type(fields.run_id) == "number" then
    event.run_id = fields.run_id
  end
  if resource_id then
    event.resource_id = resource_id
  end
  if type(fields.parent_seq) == "number" then
    event.parent_seq = fields.parent_seq
  end
  return event
end

local function ensure_rx()
  if M_state.rx then
    return M_state.rx
  end
  if not M_state.rx_checked then
    M_state.rx_checked = true
    local ok, rx = pcall(require, "rx")
    if ok and type(rx) == "table" and type(rx.Subject) == "table" then
      M_state.rx = rx
    else
      M_state.rx = nil
    end
  end
  return M_state.rx
end

local function ensure_subject()
  local rx = ensure_rx()
  if not rx then
    return nil
  end
  if not M_state.subject then
    M_state.subject = rx.Subject.create()
  end
  return M_state.subject
end

local function prune_disposed()
  local kept = {}
  for _, entry in ipairs(M_state.subscribers) do
    if entry.disposed then
      if entry.subscription then
        pcall(function()
          entry.subscription:unsubscribe()
        end)
        entry.subscription = nil
      end
    else
      kept[#kept + 1] = entry
    end
  end
  M_state.subscribers = kept
end

local function report_subscriber_error(entry, err)
  M_state.subscriber_errors = M_state.subscriber_errors + 1
  if M_state.dispatch_kind == "subscriber.error" then
    return
  end
  local event = normalize({
    kind = "subscriber.error",
    level = "error",
    source = "events",
    details = {
      error_kind = util.error_kind(err),
      callback_kind = "subscriber",
    },
  })
  local queued = { event = event, skip_subscriber_id = entry.id }
  if M_state.dispatching then
    if #M_state.queue_ordered >= MAX_QUEUE then
      M_state.queue_dropped = M_state.queue_dropped + 1
      return
    end
    M_state.queue_ordered[#M_state.queue_ordered + 1] = queued
    M_state.queue[queued] = true
  else
    M.process_entry(queued)
  end
end

local function record_and_notify(item)
  local event = item.event
  M_state.next_seq = M_state.next_seq + 1
  event.seq = M_state.next_seq
  M_state.emitted = M_state.emitted + 1

  local blackbox = require("nvim-pilot.cockpit.blackbox")
  blackbox.record(event)

  local subject = ensure_subject()
  if not subject then
    return
  end
  local previous_skip = M_state.skip_subscriber_id
  local previous_kind = M_state.dispatch_kind
  M_state.skip_subscriber_id = item.skip_subscriber_id
  M_state.dispatch_kind = event.kind
  local ok = pcall(function()
    subject:onNext(event)
  end)
  M_state.skip_subscriber_id = previous_skip
  M_state.dispatch_kind = previous_kind
  if not ok then
    -- RxLua itself should not throw once callbacks are wrapped.
    M_state.subscriber_errors = M_state.subscriber_errors + 1
  end
end

function M.process_entry(item)
  M_state.dispatching = true
  local pending = { item }
  local index = 1
  while index <= #pending do
    record_and_notify(pending[index])
    if #M_state.queue_ordered > 0 then
      for _, queued in ipairs(M_state.queue_ordered) do
        pending[#pending + 1] = queued
      end
      M_state.queue_ordered = {}
      M_state.queue = {}
    end
    index = index + 1
  end
  M_state.dispatching = false
  M_state.dispatch_kind = nil
  M_state.skip_subscriber_id = nil
  prune_disposed()
end

function M.emit(kind_or_fields, extra)
  local fields
  if type(kind_or_fields) == "string" then
    fields = vim.tbl_extend("force", extra or {}, { kind = kind_or_fields })
  else
    fields = kind_or_fields
  end
  local event = normalize(fields)
  if M_state.dispatching then
    if #M_state.queue_ordered >= MAX_QUEUE then
      M_state.queue_dropped = M_state.queue_dropped + 1
      return nil
    end
    local queued = { event = event }
    M_state.queue_ordered[#M_state.queue_ordered + 1] = queued
    M_state.queue[queued] = true
    return nil
  end
  M.process_entry({ event = event })
  return event.seq
end

function M.subscribe(filter, callback)
  if callback == nil and type(filter) == "function" then
    callback = filter
    filter = nil
  end
  if filter ~= nil and type(filter) ~= "function" then
    error("nvim-pilot.cockpit.events.subscribe: filter must be a function or nil", 2)
  end
  if type(callback) ~= "function" then
    error("nvim-pilot.cockpit.events.subscribe: callback must be a function", 2)
  end
  local subject = ensure_subject()
  if not subject then
    return nil, RX_INSTALL_HINT
  end
  M_state.next_subscriber_id = M_state.next_subscriber_id + 1
  local entry = {
    id = M_state.next_subscriber_id,
    disposed = false,
    subscription = nil,
    callback = callback,
    filter = filter,
  }
  local observable = subject
  if filter then
    observable = observable:filter(function(event)
      if entry.disposed then
        return false
      end
      local ok, result = pcall(filter, event)
      if not ok then
        report_subscriber_error(entry, result)
        return false
      end
      return result == true or result ~= false and result ~= nil
    end)
  end
  observable = observable:map(function(event)
    return util.deepcopy(event)
  end)
  local wrapper = function(event)
    if entry.disposed then
      return
    end
    if M_state.skip_subscriber_id == entry.id then
      return
    end
    local ok, err = pcall(entry.callback, event)
    if not ok then
      report_subscriber_error(entry, err)
    end
  end
  local on_error = function(err)
    if not entry.disposed then
      report_subscriber_error(entry, err)
    end
  end
  local ok, subscription = pcall(function()
    return observable:subscribe(wrapper, on_error)
  end)
  if not ok then
    return nil, tostring(subscription)
  end
  entry.subscription = subscription
  M_state.subscribers[#M_state.subscribers + 1] = entry

  local disposed = false
  return function()
    if disposed or entry.disposed then
      return false
    end
    disposed = true
    entry.disposed = true
    if not M_state.dispatching then
      if entry.subscription then
        pcall(function()
          entry.subscription:unsubscribe()
        end)
        entry.subscription = nil
      end
      prune_disposed()
    end
    return true
  end
end

function M.query(opts)
  local blackbox = require("nvim-pilot.cockpit.blackbox")
  return blackbox.query(opts)
end

function M.stats()
  local count = 0
  for _, entry in ipairs(M_state.subscribers) do
    if not entry.disposed then
      count = count + 1
    end
  end
  return {
    seq = M_state.next_seq,
    emitted = M_state.emitted,
    queue_dropped = M_state.queue_dropped,
    subscriber_errors = M_state.subscriber_errors,
    subscribers = count,
    rx_available = ensure_rx() ~= nil,
  }
end

function M.freeze()
  local blackbox = require("nvim-pilot.cockpit.blackbox")
  return blackbox.freeze()
end

function M.resume()
  local blackbox = require("nvim-pilot.cockpit.blackbox")
  local was_frozen = blackbox.is_frozen()
  local ok, gap = blackbox.unfreeze()
  if not ok then
    return false, gap
  end
  if was_frozen then
    M.emit({
      kind = "blackbox.resumed",
      level = gap > 0 and "warn" or "info",
      source = "blackbox",
      details = { gap = gap },
    })
  end
  return true, gap
end

function M.reset()
  for _, entry in ipairs(M_state.subscribers) do
    entry.disposed = true
    if entry.subscription then
      pcall(function()
        entry.subscription:unsubscribe()
      end)
      entry.subscription = nil
    end
  end
  M_state.next_seq = 0
  M_state.dispatching = false
  M_state.dispatch_kind = nil
  M_state.skip_subscriber_id = nil
  M_state.queue = {}
  M_state.queue_ordered = {}
  M_state.queue_dropped = 0
  M_state.subscriber_errors = 0
  M_state.emitted = 0
  M_state.next_subscriber_id = 0
  M_state.subscribers = {}
  M_state.subject = nil
  M_state.rx = nil
  M_state.rx_checked = false
end

-- Test/diagnostic helper: subject and subscriber access without exposing RxLua.
function M._is_rx_available()
  return ensure_rx() ~= nil
end

return M
