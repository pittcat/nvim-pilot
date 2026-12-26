local uv = vim.uv or vim.loop
local util = require("nvim-pilot.cockpit.util")
local resources = require("nvim-pilot.cockpit.resources")

local M = {}

local default_timer_factory = function()
  return uv.new_timer()
end
local timer_factory = default_timer_factory

function M.set_timer_factory(fn)
  if fn ~= nil and type(fn) ~= "function" then
    error("nvim-pilot.cockpit.scope.set_timer_factory: expected function or nil", 2)
  end
  timer_factory = fn or default_timer_factory
end

function M.reset_timer_factory()
  timer_factory = default_timer_factory
end

local Scope = {}
Scope.__index = Scope

local function events_module()
  local ok, events = pcall(require, "nvim-pilot.cockpit.events")
  if ok and type(events) == "table" then
    return events
  end
  return nil
end

local function resolve_source(root)
  for level = 3, 24 do
    local info = debug.getinfo(level, "Sl")
    if not info then
      break
    end
    local source = info.source or ""
    if source:sub(1, 1) == "@" then
      local path = vim.fs.normalize(source:sub(2))
      if not util.is_absolute(path) then
        path = vim.fs.normalize(vim.fn.getcwd() .. "/" .. path)
      end
      local relative = util.relative_path(path, root)
      if relative and relative ~= "" then
        return relative .. ":" .. tostring(info.currentline or 0)
      end
    end
  end
  return "unknown:0"
end

local function normalize_id(value)
  if type(value) == "string" then
    return value
  end
  if type(value) == "number" or type(value) == "boolean" then
    return tostring(value)
  end
  return tostring(value)
end

function M.new(target, generation, opts)
  if type(target) ~= "table" or type(target.name) ~= "string" or type(target.root) ~= "string" then
    error("nvim-pilot.cockpit.scope.new: target with name and root is required", 2)
  end
  if type(generation) ~= "number" then
    error("nvim-pilot.cockpit.scope.new: generation must be a number", 2)
  end
  opts = opts or {}
  local self = setmetatable({
    target_name = target.name,
    target = target,
    root = target.root,
    generation = generation,
    active = true,
    frozen = false,
    deactivated = false,
    entries = {},
    keys = {},
    augroups = {},
    scheduled_seq = 0,
    subscription_seq = 0,
    check_current = opts.check_current,
    _last_cleanup_failures = nil,
    _last_cleanup_ok = nil,
  }, Scope)
  return self
end

function Scope:is_active()
  if not self.active or self.frozen or self.deactivated then
    return false
  end
  if self.check_current and not self.check_current(self.generation) then
    return false
  end
  return true
end

function Scope:freeze()
  self.active = false
  self.frozen = true
end

function Scope:_emit_stale(callback_kind)
  local events = events_module()
  if not events then
    return
  end
  events.emit({
    kind = "stale_callback",
    level = "warn",
    target = self.target_name,
    generation = self.generation,
    source = "scope",
    details = {
      callback_kind = callback_kind,
      generation = self.generation,
    },
  })
end

function Scope:_emit_callback_error(callback_kind, err)
  local events = events_module()
  if not events then
    return
  end
  events.emit({
    kind = "callback.error",
    level = "error",
    target = self.target_name,
    generation = self.generation,
    source = "scope",
    details = {
      callback_kind = callback_kind,
      error_kind = util.error_kind(err),
      generation = self.generation,
    },
  })
end

function Scope:_register(resource_type, id, release, source)
  if self.deactivated then
    error("nvim-pilot.cockpit: scope is deactivated", 3)
  end
  if type(resource_type) ~= "string" or resource_type == "" then
    error("nvim-pilot.cockpit: resource type must be a non-empty string", 3)
  end
  if type(release) ~= "function" then
    error("nvim-pilot.cockpit: resource release must be a function", 3)
  end
  local normalized_id = normalize_id(id)
  local entry = {
    type = resource_type,
    id = normalized_id,
    release = release,
    source = source or resolve_source(self.root),
    generation = self.generation,
    released = false,
    scope = self,
  }
  local key = resource_type .. ":" .. normalized_id
  if self.keys[key] then
    error("nvim-pilot.cockpit: duplicate resource " .. key, 3)
  end
  resources.register(self.target_name, self.generation, {
    type = entry.type,
    id = entry.id,
    source = entry.source,
    generation = entry.generation,
  })
  self.keys[key] = entry
  self.entries[#self.entries + 1] = entry
  return entry
end

function Scope:register(resource_type, id, release)
  return self:_register(resource_type, id, release, resolve_source(self.root))
end

function Scope:_release_entry(entry)
  if entry.released then
    return true, nil
  end
  entry.released = true
  local ok, err = pcall(entry.release)
  local failure = nil
  if not ok then
    failure = {
      type = entry.type,
      id = entry.id,
      source = entry.source,
      generation = entry.generation,
      error_kind = util.error_kind(err),
    }
  end
  resources.release(self.target_name, self.generation, entry.type, entry.id, failure)
  return ok, failure
end

function Scope:deactivate()
  if self.deactivated then
    return self._last_cleanup_ok, self._last_cleanup_failures or {}
  end
  self.active = false
  self.frozen = true
  self.deactivated = true
  local failures = {}
  for index = #self.entries, 1, -1 do
    local entry = self.entries[index]
    if not entry.released then
      local ok, failure = self:_release_entry(entry)
      if not ok and failure then
        failures[#failures + 1] = failure
      end
    end
  end
  self._last_cleanup_failures = failures
  self._last_cleanup_ok = #failures == 0
  return self._last_cleanup_ok, failures
end

function Scope:buffer(opts)
  opts = opts or {}
  if type(opts) ~= "table" then
    error("nvim-pilot.cockpit.scope.buffer: opts must be a table", 2)
  end
  local source = resolve_source(self.root)
  local scratch = opts.scratch ~= false
  local buf = vim.api.nvim_create_buf(scratch, true)
  local ok, err = pcall(function()
    vim.bo[buf].buftype = opts.buftype or "nofile"
    vim.bo[buf].bufhidden = opts.bufhidden or "hide"
    vim.bo[buf].swapfile = false
    vim.bo[buf].modifiable = true
    if opts.filetype then
      vim.bo[buf].filetype = opts.filetype
    end
    if opts.lines then
      vim.api.nvim_buf_set_lines(buf, 0, -1, false, opts.lines)
    end
    if opts.modifiable == false or scratch then
      vim.bo[buf].modifiable = false
    end
    if opts.readonly then
      vim.bo[buf].readonly = true
    end
  end)
  if not ok then
    pcall(vim.api.nvim_buf_delete, buf, { force = true })
    error(err, 2)
  end
  local registered, reg_err = pcall(function()
    return self:_register("buffer", buf, function()
      if vim.api.nvim_buf_is_valid(buf) then
        vim.api.nvim_buf_delete(buf, { force = true })
      end
    end, source)
  end)
  if not registered then
    pcall(vim.api.nvim_buf_delete, buf, { force = true })
    error(reg_err, 2)
  end
  return buf
end

function Scope:window(buf, enter, config)
  if type(buf) ~= "number" or not vim.api.nvim_buf_is_valid(buf) then
    error("nvim-pilot.cockpit.scope.window: valid buffer is required", 2)
  end
  if type(config) ~= "table" then
    error("nvim-pilot.cockpit.scope.window: window config table is required", 2)
  end
  local source = resolve_source(self.root)
  local win = vim.api.nvim_open_win(buf, enter ~= false, config)
  local registered, reg_err = pcall(function()
    return self:_register("window", win, function()
      if vim.api.nvim_win_is_valid(win) then
        pcall(vim.api.nvim_win_close, win, true)
      end
    end, source)
  end)
  if not registered then
    if vim.api.nvim_win_is_valid(win) then
      pcall(vim.api.nvim_win_close, win, true)
    end
    error(reg_err, 2)
  end
  return win
end

function Scope:create_augroup(label)
  label = label or "default"
  if type(label) ~= "string" or label == "" then
    error("nvim-pilot.cockpit.scope.augroup: label must be a non-empty string", 2)
  end
  if self.augroups[label] then
    error("nvim-pilot.cockpit.scope.augroup: duplicate augroup '" .. label .. "'", 2)
  end
  local source = resolve_source(self.root)
  local safe_target = self.target_name:gsub("[^%w_]", "_")
  local safe_label = label:gsub("[^%w_]", "_")
  local name = ("nvim_cockpit_%s_%d_%s"):format(safe_target, self.generation, safe_label)
  local id = vim.api.nvim_create_augroup(name, { clear = true })
  local registered, reg_err = pcall(function()
    return self:_register("augroup", name, function()
      pcall(vim.api.nvim_del_augroup_by_id, id)
    end, source)
  end)
  if not registered then
    pcall(vim.api.nvim_del_augroup_by_id, id)
    error(reg_err, 2)
  end
  self.augroups[label] = { id = id, name = name }
  return id, name
end

function Scope:_ensure_default_augroup()
  if self.augroups.default then
    return self.augroups.default.id
  end
  local id = self:create_augroup("default")
  return id
end

function Scope:autocmd(event, opts, fn)
  if type(opts) == "function" then
    fn = opts
    opts = {}
  end
  opts = opts or {}
  if type(opts) ~= "table" then
    error("nvim-pilot.cockpit.scope.autocmd: opts must be a table", 2)
  end
  if type(event) ~= "string" and type(event) ~= "table" then
    error("nvim-pilot.cockpit.scope.autocmd: event must be a string or list", 2)
  end
  if type(fn) ~= "function" then
    error("nvim-pilot.cockpit.scope.autocmd: callback must be a function", 2)
  end
  local group
  if opts.group == nil then
    group = self:_ensure_default_augroup()
  elseif type(opts.group) == "string" then
    if not self.augroups[opts.group] then
      self:create_augroup(opts.group)
    end
    group = self.augroups[opts.group].id
  else
    group = opts.group
  end
  local source = resolve_source(self.root)
  local callback = function(args)
    if not self:is_active() then
      self:_emit_stale("autocmd")
      return
    end
    local ok, err = pcall(fn, args)
    if not ok then
      self:_emit_callback_error("autocmd", err)
    end
  end
  local spec = {
    group = group,
    pattern = opts.pattern,
    buffer = opts.buffer,
    desc = opts.desc or "nvim_cockpit",
    callback = callback,
  }
  local id = vim.api.nvim_create_autocmd(event, spec)
  local registered, reg_err = pcall(function()
    return self:_register("autocmd", id, function()
      pcall(vim.api.nvim_del_autocmd, id)
    end, source)
  end)
  if not registered then
    pcall(vim.api.nvim_del_autocmd, id)
    error(reg_err, 2)
  end
  return id
end

local function mode_list(mode)
  if type(mode) == "table" then
    return table.concat(mode, ",")
  end
  return tostring(mode)
end

function Scope:keymap(mode, lhs, rhs, opts)
  opts = opts or {}
  if type(opts) ~= "table" then
    error("nvim-pilot.cockpit.scope.keymap: opts must be a table", 2)
  end
  if type(lhs) ~= "string" or lhs == "" then
    error("nvim-pilot.cockpit.scope.keymap: lhs must be a non-empty string", 2)
  end
  if type(rhs) ~= "string" and type(rhs) ~= "function" then
    error("nvim-pilot.cockpit.scope.keymap: rhs must be a string or function", 2)
  end
  local buffer = opts.buffer
  if buffer ~= nil then
    if type(buffer) ~= "number" or not vim.api.nvim_buf_is_valid(buffer) then
      error("nvim-pilot.cockpit.scope.keymap: buffer must be valid", 2)
    end
  end
  local source = resolve_source(self.root)
  local map_opts = vim.tbl_extend("force", {
    silent = opts.silent ~= false,
    nowait = opts.nowait ~= false,
    noremap = opts.noremap ~= false,
    desc = opts.desc or "nvim_cockpit",
  }, opts)
  map_opts.buffer = nil
  map_opts.silent = nil
  map_opts.nowait = nil
  map_opts.noremap = nil
  map_opts.desc = nil
  local final_opts = {
    silent = opts.silent ~= false,
    nowait = opts.nowait ~= false,
    noremap = opts.noremap ~= false,
    desc = opts.desc or "nvim_cockpit",
    buffer = buffer,
  }
  local modes = type(mode) == "table" and mode or { mode }
  local mkey = mode_list(mode)
  local keymap_id = ("%s:%s:%s"):format(buffer and tostring(buffer) or "global", mkey, lhs)
  if not self.keys["keymap:" .. keymap_id] then
    local entry_holder = { released = false }
    local release = function()
      if entry_holder.released then
        return
      end
      entry_holder.released = true
      if buffer ~= nil then
        if vim.api.nvim_buf_is_valid(buffer) then
          pcall(vim.keymap.del, modes, lhs, { buffer = buffer })
        end
      else
        pcall(vim.keymap.del, modes, lhs)
      end
    end
    self:_register("keymap", keymap_id, release, source)
    local callback = rhs
    if type(rhs) == "function" then
      callback = function()
        if not self:is_active() then
          self:_emit_stale("keymap")
          return
        end
        local ok, err = pcall(rhs)
        if not ok then
          self:_emit_callback_error("keymap", err)
        end
      end
    end
    local ok, set_err = pcall(function()
      vim.keymap.set(modes, lhs, callback, final_opts)
    end)
    if not ok then
      local registered_entry = self.keys["keymap:" .. keymap_id]
      if registered_entry then
        registered_entry.release = function() end
        self:_release_entry(registered_entry)
      end
      error(set_err, 2)
    end
  else
    error("nvim-pilot.cockpit.scope.keymap: duplicate keymap " .. keymap_id, 2)
  end
  return lhs
end

function Scope:timer(opts, callback)
  if type(opts) == "function" then
    callback = opts
    opts = {}
  end
  opts = opts or {}
  if type(opts) ~= "table" then
    error("nvim-pilot.cockpit.scope.timer: opts must be a table", 2)
  end
  if type(callback) ~= "function" then
    error("nvim-pilot.cockpit.scope.timer: callback must be a function", 2)
  end
  local timeout = opts.timeout or opts.delay or 0
  local interval = opts.interval or 0
  if type(timeout) ~= "number" or timeout < 0 then
    error("nvim-pilot.cockpit.scope.timer: timeout must be >= 0", 2)
  end
  if type(interval) ~= "number" or interval < 0 then
    error("nvim-pilot.cockpit.scope.timer: interval must be >= 0", 2)
  end
  local timer = timer_factory()
  if not timer then
    error("nvim-pilot.cockpit.scope.timer: failed to create timer", 2)
  end
  local source = resolve_source(self.root)
  local closed = false
  local function close_timer()
    if closed then
      return
    end
    closed = true
    if timer and not timer:is_closing() then
      timer:stop()
      timer:close()
    end
  end
  local function guarded()
    if not self:is_active() then
      self:_emit_stale("timer")
      close_timer()
      return
    end
    local ok, err = pcall(callback)
    if not ok then
      self:_emit_callback_error("timer", err)
    end
  end
  timer:start(timeout, interval, function()
    vim.schedule(guarded)
  end)
  local ok, result = pcall(function()
    return self:_register("timer", tostring(timer), function()
      close_timer()
    end, source)
  end)
  if not ok then
    close_timer()
    error(result, 2)
  end
  return timer
end

function Scope:subscribe(filter, callback)
  if callback == nil and type(filter) == "function" then
    callback = filter
    filter = nil
  end
  if type(callback) ~= "function" then
    error("nvim-pilot.cockpit.scope.subscribe: callback must be a function", 2)
  end
  local events = events_module()
  if not events then
    error("nvim-pilot.cockpit.scope.subscribe: events module unavailable", 2)
  end
  local source = resolve_source(self.root)
  local wrapped = function(event)
    if not self:is_active() then
      self:_emit_stale("subscription")
      return
    end
    local ok, err = pcall(callback, event)
    if not ok then
      self:_emit_callback_error("subscription", err)
    end
  end
  local dispose, err = events.subscribe(filter, wrapped)
  if not dispose then
    error(err or "nvim-pilot.cockpit.scope.subscribe: failed to subscribe", 2)
  end
  self.subscription_seq = self.subscription_seq + 1
  local id = "sub_" .. tostring(self.subscription_seq)
  local ok, result = pcall(function()
    return self:_register("subscription", id, function()
      dispose()
    end, source)
  end)
  if not ok then
    pcall(dispose)
    error(result, 2)
  end
  return dispose
end

function Scope:schedule(callback)
  if type(callback) ~= "function" then
    error("nvim-pilot.cockpit.scope.schedule: callback must be a function", 2)
  end
  local source = resolve_source(self.root)
  self.scheduled_seq = self.scheduled_seq + 1
  local id = "scheduled_" .. tostring(self.scheduled_seq)
  local entry
  local cancelled = false
  local release = function()
    cancelled = true
  end
  local ok, registered = pcall(function()
    return self:_register("scheduled", id, release, source)
  end)
  if not ok then
    error(registered, 2)
  end
  entry = registered
  vim.schedule(function()
    if not self:is_active() then
      if not entry.stale_emitted then
        entry.stale_emitted = true
        self:_emit_stale("scheduled")
      end
      if not entry.released then
        self:_release_entry(entry)
      end
      return
    end
    if cancelled or entry.released then
      return
    end
    -- Mark the one-shot scheduled resource complete.
    entry.released = true
    resources.release(self.target_name, self.generation, entry.type, entry.id, nil)
    local cb_ok, err = pcall(callback)
    if not cb_ok then
      self:_emit_callback_error("scheduled", err)
    end
  end)
  return id
end

return M
