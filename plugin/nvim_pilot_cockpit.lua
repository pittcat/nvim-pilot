if vim.g.loaded_nvim_pilot_cockpit == 1 then
  return
end
vim.g.loaded_nvim_pilot_cockpit = 1

-- Embedded Cockpit requires Neovim >= 0.13; older versions keep the core plugin
-- untouched and never register Cockpit commands.
if vim.fn.has("nvim-0.13") ~= 1 then
  return
end

-- A legacy standalone nvim-cockpit plugin owns the same :Cockpit command.
-- Leave its commands alone and ask the user to disable it.
if vim.g.loaded_nvim_cockpit == 1 then
  vim.notify(
    "nvim-pilot.cockpit: legacy nvim-cockpit plugin is loaded; disable it to use the embedded Cockpit",
    vim.log.levels.WARN
  )
  return
end

local function notify_error(message)
  vim.notify("Cockpit: " .. message, vim.log.levels.ERROR)
end

local function plugin()
  return require("nvim-pilot.cockpit")
end

vim.api.nvim_create_user_command("NvimCockpitStatus", function()
  plugin().show()
end, {
  desc = "Show nvim-cockpit status",
})

local subcommands = {
  "reload",
  "watch",
  "toggle",
  "timeline",
  "resources",
  "freeze",
  "resume",
  "export",
}

vim.api.nvim_create_user_command("Cockpit", function(args)
  local fargs = args.fargs
  local action = fargs[1]
  if action == nil then
    notify_error("usage: :Cockpit reload|watch|toggle|timeline|resources|freeze|resume|export")
    return
  end
  local ok, err = pcall(function()
    local cockpit = plugin()
    if action == "reload" then
      local name = fargs[2]
      if not name then
        notify_error("usage: :Cockpit reload <target>")
        return
      end
      local run_id, result = cockpit.reload(name)
      if not run_id then
        notify_error(("reload %s rejected: %s"):format(name, tostring(result)))
        return
      end
      local status = type(result) == "table" and result.status or "unknown"
      vim.notify(
        ("Cockpit reload %s: run %s (%s)"):format(name, tostring(run_id), tostring(status)),
        vim.log.levels.INFO
      )
    elseif action == "watch" then
      local name, state = fargs[2], fargs[3]
      if not name or (state ~= "on" and state ~= "off") then
        notify_error("usage: :Cockpit watch <target> on|off")
        return
      end
      local changed, reason = cockpit.watch(name, state)
      if not changed then
        notify_error(("watch %s %s rejected: %s"):format(name, state, tostring(reason)))
        return
      end
      vim.notify(("Cockpit watch %s: %s"):format(name, state), vim.log.levels.INFO)
    elseif action == "toggle" then
      cockpit.toggle()
    elseif action == "timeline" then
      cockpit.open("timeline")
    elseif action == "resources" then
      cockpit.open("resources")
    elseif action == "freeze" then
      cockpit.freeze()
      vim.notify("Cockpit blackbox frozen", vim.log.levels.INFO)
    elseif action == "resume" then
      local resumed, gap = cockpit.resume()
      if not resumed then
        notify_error("resume failed: " .. tostring(gap))
        return
      end
      vim.notify(
        ("Cockpit blackbox resumed (gap %s events)"):format(tostring(gap or 0)),
        vim.log.levels.INFO
      )
    elseif action == "export" then
      local path, export_err = cockpit.export()
      if not path then
        notify_error("export failed: " .. tostring(export_err))
        return
      end
      vim.notify("Cockpit export: " .. path, vim.log.levels.INFO)
    else
      notify_error("unknown subcommand: " .. tostring(action))
    end
  end)
  if not ok then
    notify_error(tostring(err))
  end
end, {
  nargs = "+",
  desc = "Control nvim-cockpit",
  complete = function(arg_lead, cmdline)
    local parts = vim.split(cmdline, "%s+", { trimempty = true })
    if #parts <= 2 then
      local matches = {}
      for _, name in ipairs(subcommands) do
        if name:sub(1, #arg_lead) == arg_lead then
          matches[#matches + 1] = name
        end
      end
      return matches
    end
    local op = parts[2]
    if op == "reload" or op == "watch" then
      local matches = {}
      local ok_names, names = pcall(function()
        return require("nvim-pilot.cockpit.targets").names()
      end)
      if ok_names and type(names) == "table" then
        for _, name in ipairs(names) do
          if name:sub(1, #arg_lead) == arg_lead then
            matches[#matches + 1] = name
          end
        end
      end
      if op == "watch" and #parts == 3 then
        for _, state in ipairs({ "on", "off" }) do
          if state:sub(1, #arg_lead) == arg_lead then
            matches[#matches + 1] = state
          end
        end
      end
      return matches
    end
    return {}
  end,
})
