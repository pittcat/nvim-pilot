-- Fictional managed test plugin shipped with nvim-cockpit.
-- Top-level code only defines functions and data; resources are created in setup.
local M = {}

M.default_title = "Alpha"
M.items = { "One", "Two", "Three" }

-- Module-local data table (not an editor resource).
local runtime = {
  scope = nil,
  state = nil,
  buf = nil,
  win = nil,
  render = nil,
}

local function copy_list(list)
  local out = {}
  for index, value in ipairs(list) do
    out[index] = value
  end
  return out
end

local function render(rt)
  local scope = rt.scope
  local state = rt.state
  if not scope or not state or not rt.buf or not vim.api.nvim_buf_is_valid(rt.buf) then
    return
  end
  local lines = {
    "Title: " .. tostring(state.title),
    "Items:",
  }
  for index, label in ipairs(state.items) do
    local marker = index == state.selected and ">" or " "
    lines[#lines + 1] = marker .. " " .. label
  end
  lines[#lines + 1] = "Enter: " .. tostring(state.counter)
  lines[#lines + 1] = "Async: " .. tostring(state.async or "idle")
  vim.api.nvim_buf_set_option(rt.buf, "modifiable", true)
  vim.api.nvim_buf_set_lines(rt.buf, 0, -1, false, lines)
  vim.api.nvim_buf_set_option(rt.buf, "modifiable", false)
end

local function press()
  local rt = runtime
  if not rt.state or not rt.scope or not rt.scope:is_active() then
    return
  end
  rt.state.counter = rt.state.counter + 1
  local ok, ui = pcall(require, "demo_panel.ui")
  if ok and type(ui) == "table" and type(ui.format_counter) == "function" then
    local label = ui.format_counter(rt.state.counter)
    if rt.buf and vim.api.nvim_buf_is_valid(rt.buf) then
      local lines = vim.api.nvim_buf_get_lines(rt.buf, 0, -1, false)
      for index, line in ipairs(lines) do
        if line:match("^Enter:") or line:match("^Clicks:") then
          lines[index] = label
          break
        end
      end
      vim.api.nvim_buf_set_option(rt.buf, "modifiable", true)
      vim.api.nvim_buf_set_lines(rt.buf, 0, -1, false, lines)
      vim.api.nvim_buf_set_option(rt.buf, "modifiable", false)
    end
  else
    render(rt)
  end
end

function M.setup(scope, previous_state)
  local state = {
    title = M.default_title,
    items = copy_list(M.items),
    selected = #M.items,
    counter = 0,
    async = "idle",
  }
  if type(previous_state) == "table" then
    if type(previous_state.selected) == "number" then
      state.selected = math.max(1, math.min(#state.items, previous_state.selected))
    end
    if type(previous_state.counter) == "number" then
      state.counter = previous_state.counter
    end
  end

  runtime.scope = scope
  runtime.state = state
  runtime.buf = scope:buffer({
    scratch = true,
    filetype = "demo_panel",
    bufhidden = "hide",
  })
  runtime.render = function()
    render(runtime)
  end
  local width = math.min(32, math.max(12, (vim.o.columns or 80) - 4))
  runtime.win = scope:window(runtime.buf, true, {
    relative = "editor",
    row = 1,
    col = 1,
    width = width,
    height = 8,
    style = "minimal",
    border = "single",
    title = "demo_panel",
  })
  scope:keymap("n", "<CR>", press, {
    buffer = runtime.buf,
    nowait = true,
    silent = true,
  })
  state.ticks = 0
  render(runtime)
end

function M.snapshot()
  local state = runtime.state
  if type(state) ~= "table" then
    return nil
  end
  return {
    title = state.title,
    items = copy_list(state.items),
    selected = state.selected,
    counter = state.counter,
    async = state.async,
  }
end

function M.health()
  local state = runtime.state
  return {
    ok = type(state) == "table" and type(runtime.scope) == "table",
    title = state and state.title or nil,
  }
end

function M.teardown()
  if runtime.state then
    runtime.state.async = "torn_down"
  end
  return true
end

-- Delayed-use helper: only press() requires demo_panel.ui; tests can also use
-- these helpers to queue an old-generation callback before a reload.
function M.queue_async(label)
  local rt = runtime
  if not rt.scope then
    return false
  end
  rt.scope:schedule(function()
    if rt.state then
      rt.state.async = label or "async"
      if rt.render then
        rt.render()
      end
    end
  end)
  return true
end

function M.queue_timer(label)
  local rt = runtime
  if not rt.scope then
    return false
  end
  rt.scope:timer({ timeout = 1 }, function()
    if rt.state then
      rt.state.async = label or "timer"
      if rt.render then
        rt.render()
      end
    end
  end)
  return true
end

function M.title()
  return runtime.state and runtime.state.title or nil
end

return M
