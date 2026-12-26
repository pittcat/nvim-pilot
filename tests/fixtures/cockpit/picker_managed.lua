-- Managed adapter for the real picker-demo plugin used by CP24.
--
-- Adaptation differences recorded for CP24:
-- 1. picker-demo owns its own floating window/buffer/autocmds instead of
--    registering them with the Cockpit scope. The adapter registers a scope
--    "state" resource whose release closes the picker instance captured by
--    this generation.
-- 2. picker-demo keeps module-local state and a fixed augroup name, so the
--    adapter keeps its own runtime table for the business probe and drives
--    picker through its public API instead of relying on TextChangedI.
local M = {}

local runtime = {}

local function picker_lines(win)
  local lines = {}
  if type(win) == "number" and vim.api.nvim_win_is_valid(win) then
    local buf = vim.api.nvim_win_get_buf(win)
    if vim.api.nvim_buf_is_valid(buf) then
      lines = vim.api.nvim_buf_get_lines(buf, 0, -1, false)
    end
  end
  return lines
end

function M.setup(scope, previous_state)
  local picker = require("picker")
  local previous = previous_state or {}
  local state = {
    renderer = "adapter-v1",
    async_state = "pending",
    fetch_count = 0,
    select_count = previous.select_count or 0,
    selected_item = previous.selected_item,
  }
  runtime = {
    scope = scope,
    picker = picker,
    state = state,
    win = nil,
  }
  scope:register("state", "picker-instance", function()
    pcall(picker.close)
  end)
  picker.setup({ items = { "alpha", "beta", "gamma" } })
  local win = picker.open({
    items = { "alpha", "beta", "gamma" },
    on_select = function(item)
      state.select_count = state.select_count + 1
      state.selected_item = item
    end,
    fetch = function(_query, callback)
      state.fetch_count = state.fetch_count + 1
      local function finish()
        state.async_state = "ready"
        callback({ "alpha", "beta", "gamma" })
      end
      if scope:is_active() then
        scope:timer({ timeout = 10 }, finish)
      end
    end,
  })
  runtime.win = win
  picker.set_query("")
end

function M.snapshot()
  local state = runtime.state or {}
  local open = runtime.picker and runtime.picker.state().open or false
  local picker_state = runtime.picker and runtime.picker.state() or {}
  return {
    renderer = state.renderer,
    async_state = state.async_state,
    fetch_count = state.fetch_count,
    select_count = state.select_count,
    selected_item = state.selected_item,
    events = picker_state.filtered,
    selected = picker_state.selected,
    lines = picker_lines(runtime.win),
    open = open,
  }
end

function M.health()
  local state = runtime.state
  return {
    ok = state ~= nil and runtime.picker ~= nil and runtime.picker.state().open == true,
    title = state and state.async_state or nil,
  }
end

function M.teardown()
  if runtime.picker then
    pcall(runtime.picker.close)
  end
  if runtime.state then
    runtime.state.async_state = "torn_down"
  end
  return true
end

return M
