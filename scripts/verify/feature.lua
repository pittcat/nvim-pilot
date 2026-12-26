-- Generated feature assertions for nvim-cockpit.
-- Update these assertions when changing the plugin's user-visible behavior.
local namespace = "nvim_cockpit"
local project_name = "nvim-cockpit"
local command_name = "NvimCockpitStatus"

local function check(condition, message)
  if not condition then
    error(message, 0)
  end
end

local M = {}

M.stages = {
  {
    name = "first_use",
    run = function(ctx)
      local notifications = {}
      local original_notify = vim.notify
      local ok, err = pcall(function()
        vim.notify = function(message, level)
          notifications[#notifications + 1] = { message = tostring(message), level = level }
        end
        vim.cmd(command_name)
      end)
      vim.notify = original_notify
      check(ok, "first-use command :" .. command_name .. " failed: " .. tostring(err))
      local plugin = require(namespace)
      check(type(plugin) == "table", "module '" .. namespace .. "' did not return a table")
      check(package.loaded[namespace] ~= nil, "command did not load module '" .. namespace .. "'")
      check(#notifications >= 1, "command did not notify status")
      ctx.state.notifications = notifications
      return {
        command = command_name,
        notification_count = #notifications,
        module_loaded = true,
      }
    end,
  },
  {
    name = "config",
    run = function(ctx)
      local plugin = require(namespace)
      local status = plugin.status()
      check(
        status.config.prefix == ctx.options.prefix,
        "configured prefix was not applied: expected "
          .. tostring(ctx.options.prefix)
          .. ", got "
          .. tostring(status.config.prefix)
      )
      check(status.config.enabled == ctx.options.enabled, "configured enabled flag was not applied")
      check(ctx.options.prefix ~= namespace, "verification config must override the default prefix")
      local actual, expected = ctx.helpers.module_source(ctx.target_root, namespace, plugin.setup)
      check(
        actual == expected,
        "module source mismatch (same-name file shadowed the plugin?): expected "
          .. expected
          .. ", got "
          .. actual
      )
      return {
        prefix = status.config.prefix,
        enabled = status.config.enabled,
        module_source = actual,
      }
    end,
  },
  {
    name = "feature",
    run = function(ctx)
      local notifications = ctx.state.notifications or {}
      check(#notifications > 0, "no status notification was captured")
      local expected_prefix = "prefix: " .. tostring(ctx.options.prefix)
      local found = false
      for _, item in ipairs(notifications) do
        if
          item.message:find(project_name, 1, true) ~= nil
          and item.message:find(expected_prefix, 1, true) ~= nil
        then
          found = true
          ctx.state.notification = item.message
          break
        end
      end
      check(
        found,
        "status notification must include project name and custom prefix; got: "
          .. vim.inspect(notifications)
      )
      return {
        project_name = project_name,
        prefix = ctx.options.prefix,
        notification = ctx.state.notification,
      }
    end,
  },
  {
    name = "health",
    run = function(ctx)
      local health = ctx.helpers.checkhealth(namespace)
      check(health.module_ok, "checkhealth did not report module success: " .. vim.inspect(health))
      check(
        #health.errors == 0,
        "checkhealth reported errors: " .. table.concat(health.errors, " | ")
      )
      return {
        module_ok = true,
        warnings = health.warnings,
        errors = health.errors,
      }
    end,
  },
}

function M.cleanup(ctx)
  pcall(function()
    require(namespace).close()
  end)
end

return M
