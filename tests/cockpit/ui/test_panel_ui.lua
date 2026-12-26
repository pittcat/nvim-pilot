local MiniTest = require("mini.test")
local expect = MiniTest.expect
local helpers = require("tests.cockpit.helpers.cockpit")

local child = MiniTest.new_child_neovim()
local roots = {}

local function make_root()
  local root = helpers.copy_fixture("demo_panel")
  roots[#roots + 1] = root
  return root
end

local function setup(root)
  return helpers.setup_child(child, root, helpers.setup_opts(root))
end

local function flatten_title(title)
  if type(title) == "string" then
    return title
  end
  if type(title) ~= "table" then
    return ""
  end
  local parts = {}
  for _, item in ipairs(title) do
    if type(item) == "string" then
      parts[#parts + 1] = item
    elseif type(item) == "table" then
      parts[#parts + 1] = flatten_title(item)
    end
  end
  return table.concat(parts)
end

local T = MiniTest.new_set({
  hooks = {
    pre_case = function()
      child.start({ "-u", "tests/cockpit/minimal_init.lua" })
      child.o.laststatus = 0
      child.o.showcmd = false
      child.o.ruler = false
      child.o.number = false
    end,
    post_case = function()
      child.stop()
      expect.equality(child.is_running(), false)
      for _, root in ipairs(roots) do
        vim.fn.delete(root, "rf")
      end
      roots = {}
    end,
  },
})

T["U01 timeline Enter jumps to failing file and line, deleted source shows hint"] = function()
  local root = make_root()
  setup(root)
  child.lua(
    [[__api.replace_and_save("lua/demo_panel/init.lua", 'M.default_title = "Alpha"', 'M.default_title = = "Alpha"')]]
  )
  local initial = child.lua_get('__api.target_status("demo_panel")')
  local failed = child.lua_get(
    ("__api.wait_run_after(%s, %d, 3000)"):format(
      vim.inspect("demo_panel"),
      initial.target.last_run_id
    )
  )
  expect.equality(failed.status, "precheck_failed")
  local run = failed.run
  local error_path = root .. "/" .. run.path
  local canonical_error_path = vim.uv.fs_realpath(error_path)

  child.lua([[
    local main_win
    for _, win in ipairs(vim.api.nvim_list_wins()) do
      local cfg = vim.api.nvim_win_get_config(win)
      if not cfg.relative or cfg.relative == "" then
        main_win = win
        break
      end
    end
    vim.api.nvim_set_current_win(main_win)
    _G.__main_win = main_win
  ]])
  child.cmd("Cockpit timeline")
  local panel_state = child.lua([[
    local buf = vim.api.nvim_get_current_buf()
    local lines = vim.api.nvim_buf_get_lines(buf, 0, -1, false)
    local ns = vim.api.nvim_get_namespaces()["nvim_cockpit_panel"]
    local highlights = ns and vim.api.nvim_buf_get_extmarks(buf, ns, 0, -1, { details = true }) or {}
    local red_lines = {}
    for _, mark in ipairs(highlights) do
      if mark[4] and mark[4].hl_group == "ErrorMsg" then
        red_lines[mark[2] + 1] = true
      end
    end
    return {
      filetype = vim.bo[buf].filetype,
      lines = lines,
      cursor = vim.api.nvim_win_get_cursor(0)[1],
      red_lines = red_lines,
      visible = require("nvim-pilot.cockpit.ui.panel").is_open(),
    }
  ]])
  expect.equality(panel_state.visible, true)
  expect.equality(panel_state.filetype, "nvim_cockpit_panel")
  expect.equality(panel_state.lines[1]:find("Cockpit 时间线", 1, true) ~= nil, true)
  local error_line = nil
  for index, line in ipairs(panel_state.lines) do
    if line:find("reload.precheck_failed", 1, true) then
      error_line = index
    end
  end
  expect.equality(error_line ~= nil, true)
  expect.equality(panel_state.cursor, error_line)
  expect.equality(panel_state.red_lines[error_line], true)
  local screenshot = child.get_screenshot()
  local screen_text = {}
  for _, row in ipairs(screenshot.text) do
    screen_text[#screen_text + 1] = table.concat(row)
  end
  local screen = table.concat(screen_text, "\n")
  expect.equality(
    screen:find("Cockpit", 1, true) ~= nil or screen:find("reload.precheck_failed", 1, true) ~= nil,
    true
  )

  child.type_keys("<CR>")
  local jumped = child.lua([[
    local buf = vim.api.nvim_get_current_buf()
    return {
      current_file = vim.api.nvim_buf_get_name(buf),
      cursor_line = vim.api.nvim_win_get_cursor(0)[1],
      panel_open = require("nvim-pilot.cockpit.ui.panel").is_open(),
      windows = #vim.api.nvim_list_wins(),
      main_valid = vim.api.nvim_win_is_valid(_G.__main_win),
    }
  ]])
  expect.equality(jumped.panel_open, false)
  expect.equality(jumped.current_file, canonical_error_path)
  local line_count = #vim.fn.readfile(error_path)
  expect.equality(run.line >= 1 and run.line <= line_count, true)
  expect.equality(jumped.cursor_line, run.line)

  -- Reopen the timeline, delete the source file and retry the jump.
  child.lua([[
    local main_win = _G.__main_win
    if vim.api.nvim_win_is_valid(main_win) then
      vim.api.nvim_set_current_win(main_win)
    end
    _G.__notifications = {}
    local original_notify = vim.notify
    vim.notify = function(message, level)
      table.insert(_G.__notifications, { message = tostring(message), level = level })
    end
    _G.__restore_notify = function()
      vim.notify = original_notify
    end
  ]])
  child.cmd("Cockpit timeline")
  local buffers_before_retry = child.lua_get("#vim.api.nvim_list_bufs()")
  os.remove(canonical_error_path)
  child.type_keys("<CR>")
  local failed_jump = child.lua(([[
    local panel = require("nvim-pilot.cockpit.ui.panel")
    local out = {
      open = panel.is_open(),
      notifications = _G.__notifications,
      readable = vim.fn.filereadable(%s) == 1,
      windows = #vim.api.nvim_list_wins(),
      buffers_with_name = 0,
    }
    for _, buf in ipairs(vim.api.nvim_list_bufs()) do
      if vim.api.nvim_buf_is_valid(buf) and vim.api.nvim_buf_get_name(buf) == %s then
        out.buffers_with_name = out.buffers_with_name + 1
      end
    end
    return out
  ]]):format(vim.inspect(canonical_error_path), vim.inspect(canonical_error_path)))
  expect.equality(failed_jump.open, true)
  expect.equality(failed_jump.readable, false)
  expect.equality(child.lua_get("#vim.api.nvim_list_bufs()"), buffers_before_retry)
  local found_hint = false
  for _, item in ipairs(failed_jump.notifications) do
    if item.message:find("源文件已失效", 1, true) then
      found_hint = true
    end
  end
  expect.equality(found_hint, true)

  child.type_keys("q")
  local after_close = child.lua([[
    _G.__restore_notify()
    return {
      open = require("nvim-pilot.cockpit.ui.panel").is_open(),
      current_win = vim.api.nvim_get_current_win(),
    }
  ]])
  expect.equality(after_close.open, false)
end

T["U02 50 toggles, small resize and Chinese titles keep focus and no orphan windows"] = function()
  local root = make_root()
  setup(root)
  local baseline = child.lua([[
    local main_win
    for _, win in ipairs(vim.api.nvim_list_wins()) do
      local cfg = vim.api.nvim_win_get_config(win)
      if not cfg.relative or cfg.relative == "" then
        main_win = win
        break
      end
    end
    vim.api.nvim_set_current_win(main_win)
    _G.__main_win = main_win
    return {
      current_win = main_win,
      windows = #vim.api.nvim_list_wins(),
      buffers = #vim.api.nvim_list_bufs(),
    }
  ]])
  local errors = {}
  for round = 1, 50 do
    local ok, err = pcall(function()
      child.cmd("Cockpit toggle")
      local opened = child.lua_get([[
        (function()
          local win = vim.api.nvim_get_current_win()
          local cfg = vim.api.nvim_win_get_config(win)
          return {
            filetype = vim.bo[vim.api.nvim_win_get_buf(win)].filetype,
            title = vim.inspect(cfg.title),
            panel = require("nvim-pilot.cockpit.ui.panel").is_open(),
          }
        end)()
      ]])
      expect.equality(opened.panel, true)
      expect.equality(opened.filetype, "nvim_cockpit_panel")
      expect.equality(
        opened.title:find("Cockpit 时间线", 1, true) ~= nil
          or opened.title:find("Cockpit 资源", 1, true) ~= nil,
        true
      )
      child.type_keys("q")
      local closed = child.lua_get([[
        {
          open = require("nvim-pilot.cockpit.ui.panel").is_open(),
          current_win = vim.api.nvim_get_current_win(),
          windows = #vim.api.nvim_list_wins(),
          buffers = #vim.api.nvim_list_bufs(),
          panel_buffers = (function()
            local count = 0
            for _, buf in ipairs(vim.api.nvim_list_bufs()) do
              if vim.api.nvim_buf_is_valid(buf) and vim.bo[buf].filetype == "nvim_cockpit_panel" then
                count = count + 1
              end
            end
            return count
          end)(),
        }
      ]])
      expect.equality(closed.open, false)
      expect.equality(closed.current_win, baseline.current_win)
      expect.equality(closed.windows, baseline.windows)
      expect.equality(closed.buffers, baseline.buffers)
      expect.equality(closed.panel_buffers, 0)
    end)
    if not ok then
      errors[#errors + 1] = "round " .. round .. ": " .. tostring(err)
      break
    end
  end
  expect.equality(errors, {})

  -- Tab switches pages while open.
  child.cmd("Cockpit timeline")
  child.type_keys("<Tab>")
  local resources_header = child.lua_get("vim.api.nvim_buf_get_lines(0, 0, 1, false)[1]")
  expect.equality(resources_header:find("Cockpit 资源", 1, true) ~= nil, true)
  child.type_keys("<Tab>")
  local timeline_header = child.lua_get("vim.api.nvim_buf_get_lines(0, 0, 1, false)[1]")
  expect.equality(timeline_header:find("Cockpit 时间线", 1, true) ~= nil, true)

  -- Shrink while open; the panel must refit without out-of-bounds errors.
  child.lua("vim.o.columns = 24; vim.o.lines = 8; vim.cmd('doautocmd VimResized')")
  local shrunk = child.lua_get([[
    (function()
      local win = vim.api.nvim_get_current_win()
      local cfg = vim.api.nvim_win_get_config(win)
      return {
        win = win,
        width = cfg.width,
        height = cfg.height,
        row = cfg.row,
        col = cfg.col,
        cols = vim.o.columns,
        lines = vim.o.lines,
        errmsg = vim.v.errmsg,
      }
    end)()
  ]])
  expect.equality(shrunk.width >= 1, true)
  expect.equality(shrunk.height >= 1, true)
  expect.equality(shrunk.row >= 0, true)
  expect.equality(shrunk.col >= 0, true)
  expect.equality(shrunk.row + shrunk.height + 2 <= shrunk.lines, true)
  expect.equality(shrunk.col + shrunk.width + 2 <= shrunk.cols, true)
  expect.equality(shrunk.errmsg, "")
  child.type_keys("q")

  -- Open directly in a tiny terminal and close with q.
  child.cmd("Cockpit resources")
  local tiny = child.lua_get([[
    (function()
      local win = vim.api.nvim_get_current_win()
      local cfg = vim.api.nvim_win_get_config(win)
      return {
        width = cfg.width,
        height = cfg.height,
        row = cfg.row,
        col = cfg.col,
        title = vim.inspect(cfg.title),
        filetype = vim.bo[vim.api.nvim_win_get_buf(win)].filetype,
      }
    end)()
  ]])
  expect.equality(tiny.filetype, "nvim_cockpit_panel")
  expect.equality(tiny.title:find("Cockpit 资源", 1, true) ~= nil, true)
  expect.equality(tiny.width >= 1 and tiny.height >= 1, true)
  expect.equality(tiny.row >= 0 and tiny.col >= 0, true)
  expect.equality(tiny.row + tiny.height + 2 <= 8, true)
  expect.equality(tiny.col + tiny.width + 2 <= 24, true)
  child.type_keys("q")
  child.lua("vim.o.columns = 80; vim.o.lines = 24; vim.cmd('doautocmd VimResized')")
  local final_state = child.lua_get([[
    {
      open = require("nvim-pilot.cockpit.ui.panel").is_open(),
      current_win = vim.api.nvim_get_current_win(),
      windows = #vim.api.nvim_list_wins(),
      buffers = #vim.api.nvim_list_bufs(),
      augment_count = #vim.api.nvim_get_autocmds({ event = "BufWritePost", pattern = "*.lua" }),
    }
  ]])
  expect.equality(final_state.open, false)
  expect.equality(final_state.windows, baseline.windows)
  expect.equality(final_state.buffers, baseline.buffers)
  expect.equality(final_state.augment_count, 1)
end

return T
