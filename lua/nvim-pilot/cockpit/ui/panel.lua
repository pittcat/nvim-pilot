local uv = vim.uv or vim.loop
local util = require("nvim-pilot.cockpit.util")
local events = require("nvim-pilot.cockpit.events")
local resources = require("nvim-pilot.cockpit.resources")
local targets_mod = require("nvim-pilot.cockpit.targets")
local jump = require("nvim-pilot.cockpit.ui.jump")

local M = {}

local REFRESH_MS = 50
local PAGES = { timeline = true, resources = true }

local state = {
  visible = false,
  closing = false,
  page = "timeline",
  filter_failures = false,
  win = nil,
  buf = nil,
  augroup = nil,
  original_win = nil,
  events_dispose = nil,
  refresh_timer = nil,
  refresh_pending = false,
  lines = {},
  line_highlights = {},
  line_items = {},
  selected_key = nil,
  render_count = 0,
  open_count = 0,
  close_count = 0,
  refresh_count = 0,
  ignored_self = 0,
  subscription_failed = false,
  namespace = vim.api.nvim_create_namespace("nvim_cockpit_panel"),
}

local function page_title(page)
  if page == "resources" then
    return "Cockpit 资源"
  end
  return "Cockpit 时间线"
end

local function layout_for(page)
  local cols = math.max(1, tonumber(vim.o.columns) or 80)
  local lines = math.max(1, tonumber(vim.o.lines) or 24)
  local max_w = math.max(1, cols - 4)
  local max_h = math.max(1, lines - 4)
  local target_w = math.max(10, math.min(64, cols - 8))
  local target_h = math.max(4, math.min(14, lines - 6))
  local width = math.max(1, math.min(target_w, max_w))
  local height = math.max(1, math.min(target_h, max_h))
  width = math.max(1, math.min(width, math.max(1, cols - 2)))
  height = math.max(1, math.min(height, math.max(1, lines - 2)))
  local spare_w = math.max(0, cols - width - 2)
  local spare_h = math.max(0, lines - height - 2)
  return {
    relative = "editor",
    row = math.floor(spare_h / 2),
    col = math.floor(spare_w / 2),
    width = width,
    height = height,
    border = "single",
    style = "minimal",
    title = page_title(page),
  }
end

local function fit_window()
  if not state.visible or not state.win or not vim.api.nvim_win_is_valid(state.win) then
    return
  end
  local config = layout_for(state.page)
  pcall(vim.api.nvim_win_set_config, state.win, config)
end

local function selected_item()
  if not state.buf or not vim.api.nvim_buf_is_valid(state.buf) then
    return nil
  end
  if not state.win or not vim.api.nvim_win_is_valid(state.win) then
    return nil
  end
  local row = vim.api.nvim_win_get_cursor(state.win)[1]
  return state.line_items[row]
end

local function remember_selection()
  local item = selected_item()
  if item and item.key then
    state.selected_key = item.key
  end
end

local function cancel_refresh_timer()
  if state.refresh_timer then
    local timer = state.refresh_timer
    state.refresh_timer = nil
    state.refresh_pending = false
    if timer and not timer:is_closing() then
      pcall(function()
        timer:stop()
        timer:close()
      end)
    end
  end
end

local function schedule_refresh()
  if not state.visible or state.refresh_pending then
    return
  end
  state.refresh_pending = true
  state.refresh_count = state.refresh_count + 1
  local timer = uv.new_timer()
  if not timer then
    state.refresh_pending = false
    return
  end
  state.refresh_timer = timer
  timer:start(REFRESH_MS, 0, function()
    vim.schedule(function()
      if state.refresh_timer == timer then
        state.refresh_timer = nil
        state.refresh_pending = false
      end
      if not timer:is_closing() then
        timer:stop()
        timer:close()
      end
      if state.visible and state.win and vim.api.nvim_win_is_valid(state.win) then
        M._render()
      end
    end)
  end)
end

local function event_filter(event)
  if event.source == "ui.panel" or (event.details and event.details.origin == "ui.panel") then
    state.ignored_self = state.ignored_self + 1
    return false
  end
  return true
end

local function subscribe_events()
  if state.events_dispose or state.subscription_failed then
    return
  end
  local dispose, err = events.subscribe(event_filter, function()
    if not state.visible then
      return
    end
    schedule_refresh()
  end)
  if dispose then
    state.events_dispose = dispose
  else
    state.subscription_failed = true
    local _ = err
  end
end

local function format_event_line(event)
  local parts = {
    ("#%d"):format(event.seq or 0),
    string.upper(tostring(event.level or "info")),
    tostring(event.kind or "unknown"),
  }
  if event.target then
    parts[#parts + 1] = tostring(event.target)
  end
  local details = event.details or {}
  if details.path then
    local location = tostring(details.path)
    if details.line then
      location = location .. ":" .. tostring(details.line)
    end
    parts[#parts + 1] = location
  elseif details.module then
    parts[#parts + 1] = tostring(details.module)
  end
  return table.concat(parts, " ")
end

local function collect_timeline_items()
  local stats = events.stats()
  local after_seq = math.max(0, (stats.seq or 0) - 200)
  local opts = { after_seq = after_seq, limit = 200 }
  if state.filter_failures then
    opts.level = "error"
  end
  local page = events.query(opts)
  return page.events or {}
end

local function parse_source_location(source)
  if type(source) ~= "string" then
    return nil, nil
  end
  local path, line = source:match("^(.+):(%d+)$")
  if not path then
    return source, 1
  end
  return path, tonumber(line) or 1
end

local function render_timeline(usable_width)
  local lines, groups, items = {}, {}, {}
  local header = state.filter_failures and "Cockpit 时间线 · 过滤: 仅失败"
    or "Cockpit 时间线 · 过滤: 全部"
  lines[#lines + 1] = util.display_truncate(header, usable_width)
  groups[#lines] = "Title"
  for _, event in ipairs(collect_timeline_items()) do
    local line = format_event_line(event)
    lines[#lines + 1] = util.display_truncate(line, usable_width)
    if event.level == "error" then
      groups[#lines] = "ErrorMsg"
    elseif event.level == "warn" then
      groups[#lines] = "WarningMsg"
    elseif event.level == "debug" then
      groups[#lines] = "Comment"
    end
    items[#lines] = {
      key = "event:" .. tostring(event.seq),
      kind = "event",
      event = event,
      jumpable = (event.target ~= nil and event.details and event.details.path ~= nil),
    }
  end
  if #lines == 1 then
    lines[#lines + 1] = util.display_truncate("（暂无事件）", usable_width)
    groups[#lines] = "Comment"
  end
  return lines, groups, items
end

local function render_resources(usable_width)
  local lines, groups, items = {}, {}, {}
  local function add(text, group, item)
    lines[#lines + 1] = util.display_truncate(text, usable_width)
    groups[#lines] = group
    items[#lines] = item
  end
  add("Cockpit 资源", "Title", nil)
  local names = targets_mod.names()
  if #names == 0 then
    add("（没有受管目标）", "Comment", nil)
    return lines, groups, items
  end
  for _, name in ipairs(names) do
    local snapshot = resources.snapshot(name)
    local current = snapshot.current_generation or 0
    add(
      ("目标 %s  代次=%s  资源=%d"):format(name, tostring(current), snapshot.total or 0),
      "Title",
      nil
    )
    if snapshot.old_generation_active then
      local olds = {}
      for _, gen in ipairs(snapshot.old_generations or {}) do
        olds[#olds + 1] = tostring(gen)
      end
      add("警告: 旧代次仍活跃 " .. table.concat(olds, ","), "WarningMsg", nil)
    end
    for _, entry in ipairs(snapshot.active or {}) do
      local text = ("  [%s] %s  %s  g%s"):format(
        tostring(entry.type),
        tostring(entry.id),
        tostring(entry.source),
        tostring(entry.generation)
      )
      local path, line = parse_source_location(entry.source)
      add(text, nil, {
        key = ("resource:%s:%s:%s:%s"):format(
          tostring(entry.target or name),
          tostring(entry.type),
          tostring(entry.id),
          tostring(entry.generation)
        ),
        kind = "resource",
        target = entry.target or name,
        path = path,
        line = line,
        jumpable = path ~= nil,
      })
    end
    for index, failure in ipairs(snapshot.failures or {}) do
      local text = ("  [清理失败] %s %s  %s"):format(
        tostring(failure.type),
        tostring(failure.id),
        tostring(failure.source)
      )
      local path, line = parse_source_location(failure.source)
      add(text, "ErrorMsg", {
        key = ("failure:%s:%s:%s:%d"):format(
          name,
          tostring(failure.id),
          tostring(failure.source),
          index
        ),
        kind = "resource",
        target = name,
        path = path,
        line = line,
        jumpable = path ~= nil,
      })
    end
    local unmanaged = snapshot.unmanaged or {}
    add(
      ("  未受管: 窗口=%s 缓冲=%s 自动命令=%s"):format(
        tostring(unmanaged.unmanaged_windows or 0),
        tostring(unmanaged.unmanaged_buffers or 0),
        tostring(unmanaged.unmanaged_autocmds or 0)
      ),
      "Comment",
      nil
    )
  end
  return lines, groups, items
end

function M._render()
  if not state.visible or not state.buf or not vim.api.nvim_buf_is_valid(state.buf) then
    return
  end
  fit_window()
  remember_selection()
  local config = layout_for(state.page)
  local usable_width = math.max(1, config.width)
  local lines, groups, items
  if state.page == "resources" then
    lines, groups, items = render_resources(usable_width)
  else
    lines, groups, items = render_timeline(usable_width)
  end
  state.lines = lines
  state.line_highlights = groups
  state.line_items = {}
  vim.bo[state.buf].modifiable = true
  vim.api.nvim_buf_set_lines(state.buf, 0, -1, false, lines)
  vim.api.nvim_buf_clear_namespace(state.buf, state.namespace, 0, -1)
  for index = 1, #lines do
    local group = groups[index]
    if group then
      pcall(vim.api.nvim_buf_add_highlight, state.buf, state.namespace, group, index - 1, 0, -1)
    end
  end
  vim.bo[state.buf].modifiable = false
  local cursor_line = nil
  local last_item_line = nil
  local matching_item_line = nil
  for index = 1, #lines do
    local item = items[index]
    if item then
      state.line_items[index] = item
      last_item_line = index
      if state.selected_key and item.key == state.selected_key then
        matching_item_line = index
      end
    end
  end
  cursor_line = matching_item_line or last_item_line or 1
  cursor_line = math.max(1, math.min(#lines, cursor_line))
  if state.win and vim.api.nvim_win_is_valid(state.win) then
    pcall(vim.api.nvim_win_set_cursor, state.win, { cursor_line, 0 })
  end
  state.render_count = state.render_count + 1
end

local function jump_to(item)
  if not item then
    vim.notify("Cockpit: 当前行没有可跳转的条目", vim.log.levels.WARN)
    return
  end
  if not item.jumpable then
    vim.notify("Cockpit: 该条目没有可跳转的源位置", vim.log.levels.WARN)
    return
  end
  local location = {
    target = item.target or (item.event and item.event.target),
    path = item.path or (item.event and item.event.details and item.event.details.path),
    line = item.line or (item.event and item.event.details and item.event.details.line) or 1,
  }
  local validated, reason = jump.validate_location(location)
  if not validated then
    if reason == "source_unavailable" then
      vim.notify(
        ("Cockpit: 源文件已失效: %s"):format(tostring(location.path)),
        vim.log.levels.WARN
      )
    else
      vim.notify(
        ("Cockpit: 无法跳转到 %s (%s)"):format(tostring(location.path), tostring(reason)),
        vim.log.levels.WARN
      )
    end
    return
  end
  M.close()
  local current = vim.api.nvim_get_current_win()
  local cur_config = vim.api.nvim_win_is_valid(current) and vim.api.nvim_win_get_config(current)
  if cur_config and cur_config.relative and cur_config.relative ~= "" then
    for _, win in ipairs(vim.api.nvim_list_wins()) do
      local cfg = vim.api.nvim_win_get_config(win)
      if not cfg.relative or cfg.relative == "" then
        pcall(vim.api.nvim_set_current_win, win)
        break
      end
    end
  end
  local ok, result = jump.jump(location)
  if not ok then
    vim.notify(("Cockpit: 跳转失败: %s"):format(tostring(result)), vim.log.levels.WARN)
  end
end

local function set_panel_keymaps(buf)
  local function map(lhs, rhs)
    vim.keymap.set("n", lhs, rhs, {
      buffer = buf,
      silent = true,
      nowait = true,
      noremap = true,
    })
  end
  map("<Tab>", function()
    state.page = state.page == "timeline" and "resources" or "timeline"
    state.selected_key = nil
    M._render()
  end)
  map("<CR>", function()
    local item = selected_item()
    jump_to(item)
  end)
  map("q", function()
    M.close()
  end)
  map("<Esc>", function()
    M.close()
  end)
  map("f", function()
    if state.page == "timeline" then
      state.filter_failures = not state.filter_failures
      state.selected_key = nil
      M._render()
    end
  end)
end

local function restore_focus(original_win)
  if original_win and vim.api.nvim_win_is_valid(original_win) then
    pcall(vim.api.nvim_set_current_win, original_win)
    return
  end
  for _, win in ipairs(vim.api.nvim_list_wins()) do
    local cfg = vim.api.nvim_win_get_config(win)
    if not cfg.relative or cfg.relative == "" then
      pcall(vim.api.nvim_set_current_win, win)
      return
    end
  end
end

function M.open(page)
  if page ~= nil and not PAGES[page] then
    error("nvim-pilot.cockpit panel: unsupported page " .. tostring(page), 2)
  end
  if state.visible then
    if page and page ~= state.page then
      state.page = page
      state.selected_key = nil
      M._render()
    end
    return state.win
  end
  state.page = page or state.page or "timeline"
  if not PAGES[state.page] then
    state.page = "timeline"
  end
  local current_win = vim.api.nvim_get_current_win()
  state.original_win = current_win
  local buf = vim.api.nvim_create_buf(false, true)
  local config = layout_for(state.page)
  local win = vim.api.nvim_open_win(buf, true, config)
  state.buf = buf
  state.win = win
  state.visible = true
  state.closing = false
  state.refresh_pending = false
  state.selected_key = nil
  state.lines = {}
  state.line_highlights = {}
  state.line_items = {}

  vim.bo[buf].buftype = "nofile"
  vim.bo[buf].bufhidden = "wipe"
  vim.bo[buf].swapfile = false
  vim.bo[buf].filetype = "nvim_cockpit_panel"
  vim.wo[win].cursorline = true
  vim.wo[win].number = false
  vim.wo[win].relativenumber = false
  vim.wo[win].wrap = false
  vim.wo[win].foldcolumn = "0"
  vim.wo[win].signcolumn = "no"

  set_panel_keymaps(buf)

  local group = vim.api.nvim_create_augroup("nvim_cockpit_panel", { clear = true })
  state.augroup = group
  vim.api.nvim_create_autocmd("VimResized", {
    group = group,
    callback = function()
      if state.visible then
        fit_window()
        M._render()
      end
    end,
  })
  vim.api.nvim_create_autocmd("WinClosed", {
    group = group,
    pattern = tostring(win),
    callback = function()
      if state.closing then
        return
      end
      vim.schedule(function()
        if state.visible and not state.closing and not vim.api.nvim_win_is_valid(win) then
          M._cleanup_external()
        end
      end)
    end,
  })

  subscribe_events()
  state.open_count = state.open_count + 1
  M._render()
  return win
end

function M.toggle()
  if state.visible then
    M.close()
    return nil
  end
  return M.open(state.page or "timeline")
end

local function cleanup_state_without_win(win, buf, original)
  state.visible = false
  state.win = nil
  state.buf = nil
  state.original_win = nil
  state.line_items = {}
  state.lines = {}
  state.line_highlights = {}
  state.selected_key = nil
  if state.events_dispose then
    local dispose = state.events_dispose
    state.events_dispose = nil
    pcall(dispose)
  end
  cancel_refresh_timer()
  if state.augroup then
    local group = state.augroup
    state.augroup = nil
    pcall(vim.api.nvim_del_augroup_by_id, group)
  end
  if win and vim.api.nvim_win_is_valid(win) then
    pcall(vim.api.nvim_win_close, win, true)
  end
  if buf and vim.api.nvim_buf_is_valid(buf) then
    pcall(vim.api.nvim_buf_delete, buf, { force = true })
  end
  restore_focus(original)
  state.close_count = state.close_count + 1
end

function M.close()
  if not state.visible then
    return false
  end
  state.closing = true
  local win, buf, original = state.win, state.buf, state.original_win
  cleanup_state_without_win(win, buf, original)
  state.closing = false
  return true
end

function M._cleanup_external()
  if not state.visible then
    return
  end
  state.closing = true
  local win, buf, original = state.win, state.buf, state.original_win
  cleanup_state_without_win(win, buf, original)
  state.closing = false
end

function M.is_open()
  return state.visible == true
end

function M.current_page()
  return state.page
end

function M.stats()
  return {
    visible = state.visible,
    page = state.page,
    filter_failures = state.filter_failures,
    render_count = state.render_count,
    open_count = state.open_count,
    close_count = state.close_count,
    refresh_count = state.refresh_count,
    ignored_self = state.ignored_self,
    subscription_failed = state.subscription_failed,
    item_count = #state.lines,
  }
end

function M._reset()
  pcall(M.close)
  state.filter_failures = false
  state.page = "timeline"
  state.render_count = 0
  state.open_count = 0
  state.close_count = 0
  state.refresh_count = 0
  state.ignored_self = 0
  state.subscription_failed = false
  state.selected_key = nil
end

return M
