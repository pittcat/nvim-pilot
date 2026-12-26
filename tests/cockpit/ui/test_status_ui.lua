local MiniTest = require("mini.test")
local expect = MiniTest.expect

local namespace = "nvim-pilot.cockpit"
local command_name = "NvimCockpitStatus"
local project_name = "nvim-cockpit"

local child = MiniTest.new_child_neovim()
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
    end,
  },
})

T["status buffer reacts to keys and matches the reference screen"] = function()
  local status = require(namespace).status()
  child.cmd("enew")
  child.api.nvim_buf_set_lines(0, 0, -1, false, {
    project_name .. " status",
    "version: " .. status.version,
    "prefix: " .. status.config.prefix,
    "enabled: " .. tostring(status.config.enabled),
    "press <CR> to run :" .. command_name,
  })
  child.bo.modifiable = false
  child.bo.readonly = true
  child.lua(([[
    _G.__forge_notifications = {}
    vim.notify = function(message)
      table.insert(_G.__forge_notifications, message)
    end
    vim.keymap.set("n", "<CR>", function()
      require(%q).show()
    end, { buffer = 0, silent = true, nowait = true })
  ]]):format(namespace))

  -- Real key operation updates the cursor in the status buffer.
  child.type_keys("G")
  expect.equality(child.api.nvim_win_get_cursor(0)[1], 5)

  -- Pressing <CR> triggers the plugin's real show() path through the keymap.
  child.type_keys("<CR>")
  local notifications = child.lua_get("_G.__forge_notifications")
  expect.equality(#notifications, 1)
  expect.equality(notifications[1]:find(project_name, 1, true) ~= nil, true)
  expect.equality(notifications[1]:find("prefix:", 1, true) ~= nil, true)
  expect.equality(child.api.nvim_win_get_cursor(0)[1], 5)

  -- Structured screen assertion plus an explicit reference screenshot compare.
  local screenshot = child.get_screenshot()
  expect.equality(table.concat(screenshot.text[1]):find(project_name, 1, true) ~= nil, true)
  expect.equality(table.concat(screenshot.text[5]):find(command_name, 1, true) ~= nil, true)

  local ref_path = "tests/cockpit/screenshots/status_ui.txt"
  local update = vim.env.NVIM_FORGE_UPDATE_SCREENSHOTS == "1"
    or vim.g.nvim_forge_update_screenshots == true
  if not update then
    local handle = io.open(ref_path, "r")
    if not handle then
      error(
        "missing reference screenshot "
          .. ref_path
          .. "; regenerate explicitly with NVIM_FORGE_UPDATE_SCREENSHOTS=1"
      )
    end
    handle:close()
  end
  expect.reference_screenshot(screenshot, ref_path, { ignore_attr = true, force = update })
end

return T
