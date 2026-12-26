-- Shared Lux dependency path discovery for nvim-cockpit.
-- Loaded by tests/minimal_init.lua and scripts/dev.lua in native and Forge runs.
-- Only the selected Lua profile (default .lux/5.1) and explicitly allowed
-- dependency groups are exposed; project install snapshots and build
-- dependencies are never added to the search path.
local M = {}

M.DEFAULT_PROFILE = "5.1"
M.PROFILES = {
  ["5.1"] = true,
  ["5.2"] = true,
  ["5.3"] = true,
  ["5.4"] = true,
  ["5.5"] = true,
  jit = true,
  jit52 = true,
}

local function is_dir(path)
  return vim.fn.isdirectory(path) == 1
end

local function list_names(path)
  local names = vim.fn.readdir(path)
  table.sort(names)
  return names
end

local function project_package(root)
  local file = io.open(vim.fs.joinpath(root, "lux.toml"), "r")
  if not file then
    return nil
  end
  local package = nil
  for line in file:lines() do
    local name = line:match('^%s*package%s*=%s*"([^"]+)"')
    if name then
      package = name
      break
    end
  end
  file:close()
  return package
end

local function add_entry(entry, package, lua_patterns, c_patterns)
  if not is_dir(entry) then
    return
  end
  local name = vim.fn.fnamemodify(entry, ":t")
  if package and name:find("-" .. package .. "@", 1, true) then
    return
  end
  local src = vim.fs.joinpath(entry, "src")
  if is_dir(src) then
    lua_patterns[#lua_patterns + 1] = src .. "/?.lua"
    lua_patterns[#lua_patterns + 1] = src .. "/?/init.lua"
  end
  local lib = vim.fs.joinpath(entry, "lib")
  if is_dir(lib) then
    c_patterns[#c_patterns + 1] = lib .. "/?.so"
    c_patterns[#c_patterns + 1] = lib .. "/?.dll"
  end
end

local function add_entries(base, package, lua_patterns, c_patterns)
  if not is_dir(base) then
    return
  end
  for _, name in ipairs(list_names(base)) do
    add_entry(vim.fs.joinpath(base, name), package, lua_patterns, c_patterns)
  end
end

local function add_group(group_dir, profile, package, lua_patterns, c_patterns)
  if not is_dir(group_dir) then
    return
  end
  -- Lux may nest dependency groups under a profile directory
  -- (test_dependencies/5.1/<pkg>) or place packages directly
  -- (test_dependencies/<pkg>). Select only the requested profile.
  local profile_dir = vim.fs.joinpath(group_dir, profile)
  if is_dir(profile_dir) then
    add_entries(profile_dir, package, lua_patterns, c_patterns)
    return
  end
  for _, name in ipairs(list_names(group_dir)) do
    if not M.PROFILES[name] then
      add_entry(vim.fs.joinpath(group_dir, name), package, lua_patterns, c_patterns)
    end
  end
end

function M.discover(root, opts)
  opts = opts or {}
  local profile = opts.profile or M.DEFAULT_PROFILE
  if not M.PROFILES[profile] then
    return { lua = {}, c = {}, profile = profile, available = false, reason = "invalid profile" }
  end
  local include_test = opts.include_test_deps ~= false
  local package = project_package(root)
  local lua_patterns = {}
  local c_patterns = {}
  local lux_root = vim.fs.joinpath(root, ".lux")
  local profile_dir = vim.fs.joinpath(lux_root, profile)
  if not is_dir(profile_dir) then
    local others = {}
    if is_dir(lux_root) then
      for _, name in ipairs(list_names(lux_root)) do
        if M.PROFILES[name] and is_dir(vim.fs.joinpath(lux_root, name)) then
          others[#others + 1] = name
        end
      end
    end
    local lock_file = io.open(vim.fs.joinpath(root, "lux.lock"), "r")
    local has_lock = lock_file ~= nil
    if lock_file then
      lock_file:close()
    end
    if #others > 0 or has_lock then
      local reason
      if #others > 0 then
        reason = "target profile "
          .. profile
          .. " is missing; other profiles installed: "
          .. table.concat(others, ", ")
          .. "; run `lx sync --lua-version "
          .. profile
          .. "`"
      else
        reason = "target profile "
          .. profile
          .. " is missing; run `lx sync --lua-version "
          .. profile
          .. "`"
      end
      return {
        lua = {},
        c = {},
        profile = profile,
        include_test_deps = include_test,
        available = false,
        root = root,
        reason = reason,
      }
    end
  end
  if is_dir(profile_dir) then
    for _, name in ipairs(list_names(profile_dir)) do
      if name ~= "test_dependencies" and name ~= "build_dependencies" then
        add_entry(vim.fs.joinpath(profile_dir, name), package, lua_patterns, c_patterns)
      end
    end
    if include_test then
      add_group(
        vim.fs.joinpath(profile_dir, "test_dependencies"),
        profile,
        package,
        lua_patterns,
        c_patterns
      )
    end
  end
  return {
    lua = lua_patterns,
    c = c_patterns,
    profile = profile,
    include_test_deps = include_test,
    available = #lua_patterns > 0,
    root = root,
  }
end

function M.apply(root, opts)
  local discovered = M.discover(root, opts)
  local lua_patterns = {
    vim.fs.joinpath(root, "lua", "?.lua"),
    vim.fs.joinpath(root, "lua", "?", "init.lua"),
  }
  for _, pattern in ipairs(discovered.lua) do
    lua_patterns[#lua_patterns + 1] = pattern
  end
  local vimruntime = vim.env.VIMRUNTIME or vim.fn.expand("$VIMRUNTIME")
  if vimruntime ~= "" then
    local vim_lua = vim.fs.joinpath(vimruntime, "lua")
    if is_dir(vim_lua) then
      lua_patterns[#lua_patterns + 1] = vim_lua .. "/?.lua"
      lua_patterns[#lua_patterns + 1] = vim_lua .. "/?/init.lua"
    end
  end
  -- Keep Neovim's compiled-in/system entries but drop any user HOME entries.
  local home = vim.env.HOME or vim.env.USERPROFILE or ""
  for entry in tostring(package.path or ""):gmatch("[^;]+") do
    local skip = false
    if home ~= "" and entry:find(home, 1, true) then
      skip = true
    end
    if entry:sub(1, 1) == "~" then
      skip = true
    end
    if not skip then
      local duplicate = false
      for _, existing in ipairs(lua_patterns) do
        if existing == entry then
          duplicate = true
          break
        end
      end
      if not duplicate then
        lua_patterns[#lua_patterns + 1] = entry
      end
    end
  end
  local c_patterns = {}
  for _, pattern in ipairs(discovered.c) do
    c_patterns[#c_patterns + 1] = pattern
  end
  local lua_path = table.concat(lua_patterns, ";")
  local c_path = table.concat(c_patterns, ";")
  package.path = lua_path
  package.cpath = c_path ~= "" and (c_path .. ";" .. package.cpath) or package.cpath
  vim.env.LUA_PATH = lua_path
  if c_path ~= "" then
    vim.env.LUA_CPATH = c_path .. ";" .. tostring(vim.env.LUA_CPATH or "")
  end
  return discovered
end

return M
