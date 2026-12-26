local M = {}

local root = nil

local function find_demo_window()
  for _, win in ipairs(vim.api.nvim_list_wins()) do
    local buf = vim.api.nvim_win_get_buf(win)
    if vim.api.nvim_buf_is_valid(buf) and vim.bo[buf].filetype == "demo_panel" then
      return win, buf
    end
  end
  return nil, nil
end

local function write_content(rel, content)
  local path = rel
  if path:sub(1, 1) ~= "/" then
    path = root .. "/" .. path
  end
  local original_tab = vim.api.nvim_get_current_tabpage()
  local original_win = vim.api.nvim_get_current_win()
  vim.cmd("noautocmd tabnew")
  vim.cmd("noautocmd edit " .. vim.fn.fnameescape(path))
  local lines = vim.split(content, "\n", { plain = true })
  if #lines > 0 and lines[#lines] == "" then
    table.remove(lines)
  end
  vim.api.nvim_buf_set_lines(0, 0, -1, false, lines)
  vim.cmd("silent write")
  local buf = vim.api.nvim_get_current_buf()
  vim.cmd("noautocmd tabclose!")
  if vim.api.nvim_buf_is_valid(buf) then
    pcall(vim.api.nvim_buf_delete, buf, { force = true })
  end
  if vim.api.nvim_tabpage_is_valid(original_tab) then
    pcall(vim.api.nvim_set_current_tabpage, original_tab)
  end
  if vim.api.nvim_win_is_valid(original_win) then
    pcall(vim.api.nvim_set_current_win, original_win)
  end
  return path
end

function M.install(test_root)
  root = test_root
  __api = {
    root = test_root,
    read_lines = function(rel)
      return vim.fn.readfile(root .. "/" .. rel)
    end,
    write_via_buffer = function(rel, content)
      return write_content(rel, content)
    end,
    replace_and_save = function(rel, search, replacement, all)
      local path = root .. "/" .. rel
      local lines = vim.fn.readfile(path)
      local content = table.concat(lines, "\n") .. "\n"
      local found = false
      if all then
        local parts = {}
        local position = 1
        while true do
          local start_idx, end_idx = content:find(search, position, true)
          if not start_idx then
            parts[#parts + 1] = content:sub(position)
            break
          end
          found = true
          parts[#parts + 1] = content:sub(position, start_idx - 1)
          parts[#parts + 1] = replacement
          position = end_idx + 1
        end
        content = table.concat(parts)
      else
        local start_idx, end_idx = content:find(search, 1, true)
        if start_idx then
          found = true
          content = content:sub(1, start_idx - 1) .. replacement .. content:sub(end_idx + 1)
        end
      end
      if not found then
        error("pattern not found in " .. rel .. ": " .. tostring(search))
      end
      write_content(rel, content)
      return true
    end,
    write_abs_and_save = function(path, content)
      return write_content(path, content)
    end,
    append_and_save = function(rel, extra)
      local path = rel
      if path:sub(1, 1) ~= "/" then
        path = root .. "/" .. rel
      end
      local lines = vim.fn.readfile(path)
      local content = table.concat(lines, "\n") .. "\n" .. extra
      write_content(path, content)
      return true
    end,
    replace_line_and_save = function(rel, search, replacement)
      local path = root .. "/" .. rel
      local lines = vim.fn.readfile(path)
      local found = false
      for index, line in ipairs(lines) do
        if line:find(search, 1, true) then
          lines[index] = replacement or line:gsub(search, line)
          found = true
          break
        end
      end
      if not found then
        error("line not found in " .. rel .. ": " .. tostring(search))
      end
      write_content(rel, table.concat(lines, "\n") .. "\n")
      return true
    end,
    modify_lines_and_save = function(rel, edits)
      local path = root .. "/" .. rel
      local lines = vim.fn.readfile(path)
      for _, edit in ipairs(edits) do
        local found = false
        for index, line in ipairs(lines) do
          if line:find(edit.search, 1, true) then
            lines[index] = line:gsub(vim.pesc(edit.search), edit.replacement, 1)
            found = true
            break
          end
        end
        if not found then
          error("line not found in " .. rel .. ": " .. tostring(edit.search))
        end
      end
      write_content(rel, table.concat(lines, "\n") .. "\n")
      return true
    end,
    demo_state = function()
      local win, buf = find_demo_window()
      if not win then
        return nil
      end
      local module_ok, module = pcall(require, "demo_panel")
      return {
        win = win,
        buf = buf,
        lines = vim.api.nvim_buf_get_lines(buf, 0, -1, false),
        snapshot = module_ok
            and type(module) == "table"
            and type(module.snapshot) == "function"
            and module.snapshot()
          or nil,
      }
    end,
    press_enter = function()
      local win, buf = find_demo_window()
      if not win then
        error("no demo_panel window focused/available")
      end
      vim.api.nvim_set_current_win(win)
      vim.api.nvim_feedkeys(vim.api.nvim_replace_termcodes("<CR>", true, false, true), "x", false)
      return vim.api.nvim_buf_get_lines(buf, 0, -1, false)
    end,
    target_status = function(name)
      local cockpit = require("nvim-pilot.cockpit")
      local status = cockpit.status()
      local target = status.targets[name or "demo_panel"]
      local run = nil
      if target and target.last_run_id then
        run = require("nvim-pilot.cockpit.runs").get(target.last_run_id)
      end
      return { target = target, run = run, status = status }
    end,
    wait_run_after = function(name, previous_run_id, timeout_ms)
      local cockpit = require("nvim-pilot.cockpit")
      local runs = require("nvim-pilot.cockpit.runs")
      local deadline = vim.uv.hrtime() + (timeout_ms or 3000) * 1000000
      local last = nil
      while vim.uv.hrtime() < deadline do
        local status = cockpit.status()
        local target = status.targets[name]
        last = target and target.last_run_id and runs.get(target.last_run_id) or nil
        if
          target
          and target.last_run_id
          and target.last_run_id > (previous_run_id or 0)
          and (target.state == "active")
        then
          if last and last.status ~= "running" then
            return { status = last.status, run = last, target = target, snapshot = status }
          end
        end
        if
          last
          and last.found
          and last.status ~= "running"
          and (last.status == "precheck_failed" or last.status == "restart_required" or last.status == "recovered")
          and (target.last_run_id or 0) > (previous_run_id or 0)
        then
          return { status = last.status, run = last, target = target, snapshot = status }
        end
        vim.wait(10)
      end
      return { status = "timeout", run = last, target = nil }
    end,
    flush_jobs = function(ms)
      vim.wait(ms or 50)
      return true
    end,
    install_fake_clock = function()
      local clock = {
        time = 0,
        timers = {},
        scheduled = {},
        next_id = 0,
      }
      clock.now_ms = function()
        return clock.time
      end
      clock.after = function(delay, callback)
        clock.next_id = clock.next_id + 1
        local handle = {
          id = clock.next_id,
          due = clock.time + delay,
          callback = callback,
        }
        clock.timers[#clock.timers + 1] = handle
        return handle
      end
      clock.cancel = function(handle)
        if not handle then
          return
        end
        handle.cancelled = true
        for index = #clock.timers, 1, -1 do
          if clock.timers[index] == handle then
            table.remove(clock.timers, index)
          end
        end
      end
      clock.schedule = function(callback)
        clock.scheduled[#clock.scheduled + 1] = callback
      end
      clock.advance = function(ms)
        local target = clock.time + ms
        while true do
          local next_timer
          for _, timer in ipairs(clock.timers) do
            if timer.due <= target and (not next_timer or timer.due < next_timer.due) then
              next_timer = timer
            end
          end
          if not next_timer then
            break
          end
          for index = #clock.timers, 1, -1 do
            if clock.timers[index] == next_timer then
              table.remove(clock.timers, index)
            end
          end
          clock.time = next_timer.due
          if not next_timer.cancelled then
            next_timer.callback()
          end
        end
        clock.time = target
      end
      clock.flush = function()
        local guard = 0
        while #clock.scheduled > 0 do
          guard = guard + 1
          if guard > 1000 then
            error("fake clock scheduled callback loop")
          end
          local job = table.remove(clock.scheduled, 1)
          job()
        end
      end
      clock.pending_timers = function()
        return #clock.timers
      end
      __fake_clock = clock
      require("nvim-pilot.cockpit.scheduler").use_clock(clock)
      return true
    end,
    clock_advance = function(ms)
      __fake_clock.advance(ms)
      return __fake_clock.pending_timers()
    end,
    clock_flush = function()
      __fake_clock.flush()
      return true
    end,
    clock_pending = function()
      return __fake_clock.pending_timers()
    end,
    counts = function()
      local _, demo_buf = find_demo_window()
      local keymaps = 0
      if demo_buf then
        keymaps = #vim.api.nvim_buf_get_keymap(demo_buf, "n")
      end
      return {
        windows = #vim.api.nvim_list_wins(),
        buffers = #vim.api.nvim_list_bufs(),
        autocmds = #vim.api.nvim_get_autocmds({}),
        demo_keymaps = keymaps,
      }
    end,
  }
  return __api
end

return M
