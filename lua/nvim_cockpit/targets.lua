local uv = vim.uv or vim.loop
local util = require("nvim_cockpit.util")

local M = {}

M._state = {
  targets = {},
  order = {},
  module_owner = {},
}

local function file_kind(path)
  local stat = uv.fs_stat(path)
  if not stat then
    return nil
  end
  return stat.type
end

local function module_rel_candidates(module)
  local path = module:gsub("%.", "/")
  return {
    "lua/" .. path .. ".lua",
    "lua/" .. path .. "/init.lua",
  }
end

function M.module_candidates(root, module)
  local out = {}
  for _, rel in ipairs(module_rel_candidates(module)) do
    out[#out + 1] = {
      rel = rel,
      abs = root .. "/" .. rel,
    }
  end
  return out
end

local function contains_module(dir, module)
  local candidates = M.module_candidates(dir, module)
  local matches = {}
  for _, candidate in ipairs(candidates) do
    local kind = file_kind(candidate.abs)
    if kind == "file" or kind == "link" then
      local canonical = util.canonical(candidate.abs)
      matches[#matches + 1] = { abs = canonical or candidate.abs, rel = candidate.rel }
    end
  end
  return matches
end

local function find_shadow(module, target_root, own_file)
  -- runtimepath modules
  for _, entry in ipairs(vim.opt.runtimepath:get()) do
    if type(entry) == "string" and entry ~= "" then
      for _, candidate in ipairs(M.module_candidates(entry, module)) do
        local kind = file_kind(candidate.abs)
        if kind == "file" or kind == "link" then
          local canonical = util.canonical(candidate.abs) or vim.fs.normalize(candidate.abs)
          if canonical ~= own_file and not util.is_under(canonical, target_root) then
            return canonical
          end
        end
      end
    end
  end
  -- explicit package.path entries
  local module_path = module:gsub("%.", "/")
  for template in tostring(package.path or ""):gmatch("[^;]+") do
    local candidate = template:gsub("%?", module_path)
    local kind = file_kind(candidate)
    if kind == "file" or kind == "link" then
      local canonical = util.canonical(candidate) or vim.fs.normalize(candidate)
      if canonical ~= own_file and not util.is_under(canonical, target_root) then
        return canonical
      end
    end
  end
  return nil
end

local function prepare_target(name, raw, options)
  local root_input = util.normalize_path(raw.root)
  if vim.fn.isdirectory(root_input) ~= 1 then
    error(
      ("nvim_cockpit.setup: target %q root directory does not exist: %s"):format(
        name,
        tostring(root_input)
      ),
      0
    )
  end
  local real_root = util.canonical(root_input)
  local target = {
    name = name,
    root = real_root,
    root_input = root_input,
    entry = raw.entry,
    modules = {},
    module_files = {},
    module_order = {},
    mode = raw.mode or "managed",
    watch = raw.watch == true,
    watch_enabled = raw.mode ~= "observe" and raw.watch == true,
    auto_reload_disabled = false,
    state = raw.mode == "observe" and "observe" or "inactive",
    revision = nil,
    generation = 0,
    generation_counter = 0,
    instance = nil,
    running_run_id = nil,
    pending_paths = {},
    pending_followup = {},
    last_failure = nil,
    cache_owned = {},
    listener = nil,
  }
  local seen = {}
  local previous_owned = options.previous_owned or {}
  for _, module in ipairs(raw.modules) do
    if not seen[module] then
      seen[module] = true
      local matches = contains_module(real_root, module)
      if #matches == 0 then
        error(
          ("nvim_cockpit.setup: target %q module %q has no file under %s/lua"):format(
            name,
            module,
            real_root
          ),
          0
        )
      end
      if #matches > 1 then
        error(
          ("nvim_cockpit.setup: target %q module %q is ambiguous (both .lua and /init.lua exist)"):format(
            name,
            module
          ),
          0
        )
      end
      local match = matches[1]
      if not util.is_under(match.abs, real_root) then
        error(
          ("nvim_cockpit.setup: target %q module %q escapes the target root"):format(
            name,
            module
          ),
          0
        )
      end
      if type(package.preload[module]) ~= "nil" then
        error(
          ("nvim_cockpit.setup: target %q module %q is shadowed by package.preload"):format(
            name,
            module
          ),
          0
        )
      end
      if package.loaded[module] ~= nil and not previous_owned[module] then
        error(
          ("nvim_cockpit.setup: target %q module %q is already loaded outside nvim-cockpit"):format(
            name,
            module
          ),
          0
        )
      end
      local shadow = find_shadow(module, real_root, match.abs)
      if shadow then
        error(
          ("nvim_cockpit.setup: target %q module %q is shadowed by %s"):format(
            name,
            module,
            shadow
          ),
          0
        )
      end
      target.modules[#target.modules + 1] = module
      target.module_files[module] = {
        abs = match.abs,
        rel = match.rel,
      }
      target.module_order[#target.module_order + 1] = module
    end
  end
  return target
end

-- Prepare target definitions without touching live state. Raises on invalid
-- roots, missing/ambiguous module files, duplicate module ownership, preload
-- or runtimepath/package.path shadowing, or preloaded external modules.
function M.prepare(config, options)
  options = options or {}
  local targets = {}
  local order = {}
  local module_owner = {}
  local names = {}
  for name in pairs(config.targets or {}) do
    names[#names + 1] = name
  end
  table.sort(names)
  for _, name in ipairs(names) do
    local target = prepare_target(name, config.targets[name], options)
    for _, module in ipairs(target.modules) do
      if module_owner[module] then
        error(
          ("nvim_cockpit.setup: module %q is assigned to both targets %q and %q"):format(
            module,
            module_owner[module],
            name
          ),
          0
        )
      end
      module_owner[module] = name
    end
    targets[name] = target
    order[#order + 1] = name
  end
  return {
    targets = targets,
    order = order,
    module_owner = module_owner,
  }
end

function M.install_prepared(prepared)
  M._state = {
    targets = prepared.targets,
    order = prepared.order,
    module_owner = prepared.module_owner,
  }
end

function M.get(name)
  return M._state.targets[name]
end

function M.all()
  return M._state.targets
end

function M.order()
  return M._state.order
end

function M.names()
  return vim.deepcopy(M._state.order)
end

function M.owned_modules()
  local owned = {}
  for name, target in pairs(M._state.targets) do
    local _ = name
    for module, flag in pairs(target.cache_owned or {}) do
      if flag then
        owned[module] = true
      end
    end
  end
  return owned
end

function M.reset()
  M._state = {
    targets = {},
    order = {},
    module_owner = {},
  }
end

function M.lua_path_pattern(target)
  return table.concat({
    target.root .. "/lua/?.lua",
    target.root .. "/lua/?/init.lua",
  }, ";")
end

function M.is_module_path(target, file_path)
  if not target or type(file_path) ~= "string" then
    return nil
  end
  local canonical = util.canonical(file_path)
  if not canonical then
    return nil
  end
  for module, info in pairs(target.module_files) do
    if info.abs == canonical then
      return module, info.rel
    end
  end
  return nil
end

function M.relative_path(target, file_path)
  local rel = util.relative_path(file_path, target.root)
  if rel and rel ~= "" then
    return rel
  end
  return nil
end

function M.check_conflicts(target)
  for _, module in ipairs(target.modules) do
    if package.preload[module] ~= nil then
      return "preload_conflict", module
    end
    if package.loaded[module] ~= nil and not target.cache_owned[module] then
      return "loaded_conflict", module
    end
    local info = target.module_files[module]
    if not info then
      return "missing_module", module
    end
    local kind = file_kind(info.abs)
    if kind ~= "file" and kind ~= "link" then
      return "missing_file", module
    end
    local canonical = util.canonical(info.abs)
    if not canonical or not util.is_under(canonical, target.root) then
      return "symlink_escape", module
    end
    if canonical ~= info.abs then
      -- The recorded module file now resolves outside its prepared location.
      local matches = contains_module(target.root, module)
      if #matches ~= 1 or matches[1].abs ~= canonical then
        return "symlink_escape", module
      end
    end
    local shadow = find_shadow(module, target.root, info.abs)
    if shadow then
      return "shadowed", module
    end
  end
  return nil, nil
end

function M.root_exists(target)
  return target ~= nil and vim.fn.isdirectory(target.root) == 1
end

return M
