-- Shared plugin-manager verification library for generated projects.
-- Loaded by scripts/verify.lua; has no third-party dependencies beyond Neovim
-- and the explicitly supplied plugin managers / dependencies.

local uv = vim.uv or vim.loop
local JNULL = vim.NIL or false
local IS_WINDOWS = vim.fn.has("win32") == 1 or vim.fn.has("win64") == 1

local M = {}

M.SCHEMA_VERSION = "nvim-forge.verify/v1"
M.EVIDENCE_SCHEMA_VERSION = "nvim-forge.verify-evidence/v1"
M.STAGES = {
  plugin = {
    "prepare",
    "install",
    "startup",
    "first_use",
    "config",
    "feature",
    "health",
    "uninstall",
    "post_uninstall",
    "cleanup",
  },
  library = {
    "prepare",
    "install",
    "startup",
    "feature",
    "uninstall",
    "post_uninstall",
    "cleanup",
  },
}
M.FEATURE_STAGES = {
  plugin = { "first_use", "config", "feature", "health" },
  library = { "feature" },
}
M.VALID_STATUS = { passed = true, failed = true, blocked = true, skipped = true }
M.DEFAULT_TIMEOUT_SECONDS = 180
M.MORPH_REMOTE_URL = "https://github.com/jrop/morph.nvim.git"
M.MORPH_TAG = "v0.2.4"

local COUNTER = 0
local function next_counter()
  COUNTER = COUNTER + 1
  return COUNTER
end

function M.now_ms()
  return math.floor(uv.hrtime() / 1000000)
end

function M.trim(value)
  return (tostring(value or ""):gsub("^%s+", ""):gsub("%s+$", ""))
end

function M.has_control(value)
  for index = 1, #value do
    local byte = value:byte(index)
    if byte == 0 or byte == 10 or byte == 13 then
      return true
    end
    if byte < 32 and byte ~= 9 then
      return true
    end
  end
  return false
end

function M.lua_quote(value)
  local text = tostring(value)
  text = text:gsub("\\", "\\\\")
  text = text:gsub('"', '\\"')
  text = text:gsub("\n", "\\n")
  text = text:gsub("\r", "\\r")
  text = text:gsub("\t", "\\t")
  return '"' .. text .. '"'
end

function M.to_lua(value, indent)
  indent = indent or ""
  local kind = type(value)
  if value == JNULL then
    return "nil"
  elseif kind == "nil" then
    return "nil"
  elseif kind == "boolean" then
    return value and "true" or "false"
  elseif kind == "number" then
    if value ~= value or value == math.huge or value == -math.huge then
      error("cannot serialize non-finite number")
    end
    return tostring(value)
  elseif kind == "string" then
    return M.lua_quote(value)
  elseif kind == "table" then
    local count = 0
    local keys = {}
    for key in pairs(value) do
      count = count + 1
      keys[#keys + 1] = key
    end
    if count == 0 then
      return "{}"
    end
    local is_array = true
    for index = 1, count do
      if value[index] == nil then
        is_array = false
        break
      end
    end
    if is_array and count == #value then
      local parts = {}
      for index = 1, count do
        parts[index] = M.to_lua(value[index], indent .. "  ")
      end
      return "{ " .. table.concat(parts, ", ") .. " }"
    end
    table.sort(keys, function(a, b)
      return tostring(a) < tostring(b)
    end)
    local parts = {}
    local child_indent = indent .. "  "
    for _, key in ipairs(keys) do
      local key_text
      if type(key) == "string" and key:match("^[A-Za-z_][A-Za-z0-9_]*$") then
        key_text = key
      else
        key_text = "[" .. M.to_lua(key, child_indent) .. "]"
      end
      parts[#parts + 1] = child_indent .. key_text .. " = " .. M.to_lua(value[key], child_indent)
    end
    return "{\n" .. table.concat(parts, ",\n") .. "\n" .. indent .. "}"
  end
  error("cannot serialize value of type " .. kind)
end

function M.exists(path)
  return uv.fs_lstat(path) ~= nil
end

function M.lstat_type(path)
  local stat = uv.fs_lstat(path)
  return stat and stat.type or nil
end

function M.stat_type(path)
  local stat = uv.fs_stat(path)
  return stat and stat.type or nil
end

function M.is_file(path)
  return M.stat_type(path) == "file"
end

function M.is_dir(path)
  return M.stat_type(path) == "directory"
end

function M.realpath(path)
  if not path then
    return nil
  end
  return uv.fs_realpath(path)
end

function M.normalize(path)
  return vim.fs.normalize(path)
end

function M.mkdirp(path)
  local ok, err = pcall(vim.fn.mkdir, path, "p")
  if not ok then
    return false, tostring(err)
  end
  return true, nil
end

function M.fs_read(path)
  local handle = io.open(path, "rb")
  if not handle then
    return nil
  end
  local content = handle:read("*a")
  handle:close()
  return content
end

function M.fs_write(path, content)
  local ok, err = M.mkdirp(vim.fn.fnamemodify(path, ":h"))
  if not ok then
    return false, err
  end
  local handle, open_err = io.open(path, "wb")
  if not handle then
    return false, tostring(open_err)
  end
  handle:write(content)
  handle:close()
  return true, nil
end

function M.list_dir(path)
  local entries = {}
  local handle = uv.fs_scandir(path)
  if not handle then
    return entries
  end
  while true do
    local name, kind = uv.fs_scandir_next(handle)
    if not name then
      break
    end
    entries[#entries + 1] = { name = name, type = kind }
  end
  table.sort(entries, function(a, b)
    return a.name < b.name
  end)
  return entries
end

function M.path_inside(child, parent)
  if not child or not parent then
    return false
  end
  child = M.normalize(child):gsub("/+$", "")
  parent = M.normalize(parent):gsub("/+$", "")
  if child == parent then
    return true
  end
  return child:sub(1, #parent + 1) == parent .. "/"
end

function M.copy_tree(source, destination)
  local source_type = M.lstat_type(source)
  if source_type == "link" then
    return false, "refusing to copy symlink: " .. source
  elseif source_type == "directory" then
    local ok, err = M.mkdirp(destination)
    if not ok then
      return false, err
    end
    for _, entry in ipairs(M.list_dir(source)) do
      local child_ok, child_err =
        M.copy_tree(source .. "/" .. entry.name, destination .. "/" .. entry.name)
      if not child_ok then
        return false, child_err
      end
    end
    return true, nil
  elseif source_type == "file" then
    local content = M.fs_read(source)
    if content == nil then
      return false, "cannot read file: " .. source
    end
    return M.fs_write(destination, content)
  end
  return false, "unsupported file type while copying: " .. source
end

function M.tree_digest(root, skip_names)
  skip_names = skip_names or {}
  local lines = {}
  local function walk(path, rel)
    local kind = M.lstat_type(path)
    if kind == "link" then
      local target = uv.fs_readlink(path) or ""
      lines[#lines + 1] = "L " .. rel .. " " .. target
      return true
    elseif kind == "directory" then
      lines[#lines + 1] = "D " .. rel
      for _, entry in ipairs(M.list_dir(path)) do
        if not skip_names[entry.name] then
          local ok =
            walk(path .. "/" .. entry.name, rel == "" and entry.name or (rel .. "/" .. entry.name))
          if not ok then
            return false
          end
        end
      end
      return true
    elseif kind == "file" then
      local content = M.fs_read(path)
      if content == nil then
        return false
      end
      lines[#lines + 1] = "F " .. rel .. " " .. vim.fn.sha256(content)
      return true
    end
    return true
  end
  if not walk(root, "") then
    return nil
  end
  return vim.fn.sha256(table.concat(lines, "\n"))
end

function M.file_url(path)
  local resolved = M.realpath(path) or M.normalize(vim.fn.fnamemodify(path, ":p"))
  resolved = resolved:gsub("\\", "/")
  if IS_WINDOWS then
    if resolved:match("^%a:") then
      resolved = "/" .. resolved
    elseif resolved:sub(1, 2) ~= "//" then
      resolved = "/" .. resolved
    end
  end
  resolved = resolved:gsub("%%", "%%25")
  resolved = resolved:gsub(" ", "%%20")
  resolved = resolved:gsub("#", "%%23")
  resolved = resolved:gsub("%?", "%%3F")
  return "file://" .. resolved
end

function M.tail(text, limit)
  limit = limit or 1200
  text = tostring(text or "")
  if #text <= limit then
    return text
  end
  return text:sub(#text - limit + 1)
end

function M.has_dotdot_component(raw)
  if raw == ".." then
    return true
  end
  for part in raw:gmatch("[^/\\]+") do
    if part == ".." then
      return true
    end
  end
  return raw:match("^[./\\]*%.%.[/\\]") ~= nil
end

function M.clean_path_arg(raw, label)
  if type(raw) ~= "string" or raw == "" then
    return nil, {
      code = "usage_error",
      message = label .. " must not be empty",
    }
  end
  if M.has_control(raw) then
    return nil,
      {
        code = "usage_error",
        message = label .. " must not contain control characters or newlines",
      }
  end
  if M.has_dotdot_component(raw) then
    return nil,
      {
        code = "path_traversal",
        message = label .. " must not contain path traversal ('..'): " .. raw,
        hint = "Pass an explicit absolute path without '..' components.",
      }
  end
  local expanded = vim.fn.expand(raw)
  local absolute = vim.fn.fnamemodify(expanded, ":p")
  absolute = M.normalize(absolute):gsub("/+$", "")
  if absolute == "" then
    absolute = "/"
  end
  local resolved = M.realpath(absolute)
  return {
    raw = raw,
    absolute = absolute,
    resolved = resolved,
  }, nil
end

function M.validate_remote_url(repo)
  if type(repo) ~= "string" or repo == "" then
    return nil,
      {
        code = "usage_error",
        message = "--repo must be a non-empty HTTPS repository URL",
      }
  end
  if M.has_control(repo) or repo:find(" ", 1, true) then
    return nil,
      {
        code = "usage_error",
        message = "--repo must not contain whitespace or control characters",
      }
  end
  if repo:find("@", 1, true) then
    return nil,
      {
        code = "usage_error",
        message = "--repo must not contain credentials or userinfo ('@')",
        hint = "Use a credential-free HTTPS URL; provide credentials through your Git credential helper if needed.",
      }
  end
  if not repo:match("^https://[^/]+/.") then
    return nil,
      {
        code = "usage_error",
        message = "--repo must be an explicit trusted HTTPS URL (https://host/owner/repo)",
      }
  end
  local host = repo:match("^https://([^/]+)/")
  if not host or host == "" or host:find(":", 1, true) and not host:match(":%d+$") then
    return nil, {
      code = "usage_error",
      message = "--repo has an invalid host",
    }
  end
  if repo:find("[?#]") then
    return nil,
      {
        code = "usage_error",
        message = "--repo must not contain query or fragment components",
      }
  end
  local path_part = repo:gsub("^https://[^/]+", "")
  if M.has_dotdot_component(path_part) then
    return nil,
      {
        code = "path_traversal",
        message = "--repo path must not contain '..' components",
      }
  end
  return repo, nil
end

function M.validate_commit(commit)
  if type(commit) ~= "string" then
    return nil,
      {
        code = "usage_error",
        message = "--commit must be a full 40-character hexadecimal Git commit",
      }
  end
  local lowered = commit:lower()
  if not lowered:match("^[0-9a-f]+$") or #lowered ~= 40 then
    return nil,
      {
        code = "usage_error",
        message = "--commit must be a full 40-character hexadecimal Git commit",
      }
  end
  return lowered, nil
end

function M.validate_manager_path(manager, raw)
  local cleaned, err = M.clean_path_arg(raw, manager == "lazy" and "--lazy-path" or "--plug-path")
  if not cleaned then
    if err.code == "path_traversal" or err.code == "usage_error" then
      return nil,
        {
          code = "manager_path_missing",
          message = err.message,
          hint = err.hint,
          kind = "blocked",
        }
    end
    return nil, err
  end
  local path = cleaned.resolved or cleaned.absolute
  if manager == "lazy" then
    if not M.exists(path) then
      return nil,
        {
          code = "manager_path_missing",
          message = "--lazy-path does not exist: " .. raw,
          hint = "Clone https://github.com/folke/lazy.nvim.git, pin a commit, and pass its directory via --lazy-path.",
          kind = "blocked",
        }
    end
    if not M.is_dir(path) then
      return nil,
        {
          code = "manager_path_missing",
          message = "--lazy-path must be the lazy.nvim repository directory: " .. raw,
          hint = "Pass the directory containing lua/lazy/init.lua via --lazy-path.",
          kind = "blocked",
        }
    end
    if not M.is_file(path .. "/lua/lazy/init.lua") then
      return nil,
        {
          code = "manager_path_invalid",
          message = "--lazy-path does not contain lua/lazy/init.lua: " .. raw,
          hint = "Pass the lazy.nvim repository checkout directory, not a plugin installation root.",
          kind = "blocked",
        }
    end
    return path, nil
  end
  if manager == "vim-plug" then
    if not M.exists(path) then
      return nil,
        {
          code = "manager_path_missing",
          message = "--plug-path does not exist: " .. raw,
          hint = "Download plug.vim from https://github.com/junegunn/vim-plug and pass its file path via --plug-path.",
          kind = "blocked",
        }
    end
    if not M.is_file(path) then
      return nil,
        {
          code = "manager_path_missing",
          message = "--plug-path must point to the plug.vim file: " .. raw,
          hint = "Pass the path to plug.vim (for example <checkout>/plug.vim or <dir>/autoload/plug.vim).",
          kind = "blocked",
        }
    end
    if vim.fn.fnamemodify(path, ":t") ~= "plug.vim" then
      return nil,
        {
          code = "manager_path_invalid",
          message = "--plug-path must point to a file named plug.vim: " .. raw,
          hint = "Pass the vim-plug script file itself.",
          kind = "blocked",
        }
    end
    local content = M.fs_read(path) or ""
    if not content:find("vim-plug", 1, true) then
      return nil,
        {
          code = "manager_path_invalid",
          message = "--plug-path does not look like vim-plug's plug.vim: " .. raw,
          kind = "blocked",
        }
    end
    return path, nil
  end
  return nil,
    {
      code = "usage_error",
      message = "unsupported manager: " .. tostring(manager),
    }
end

function M.validate_morph_path(raw)
  local cleaned, err = M.clean_path_arg(raw, "--morph-path")
  if not cleaned then
    return nil,
      {
        code = "morph_invalid",
        message = err.message,
        hint = err.hint
          or "Pass --morph-path pointing to a morph.nvim v0.2.4 checkout (lua/morph.lua).",
        kind = "blocked",
      }
  end
  local path = cleaned.resolved or cleaned.absolute
  if not M.exists(path) or not M.is_dir(path) then
    return nil,
      {
        code = "morph_invalid",
        message = "--morph-path must be an existing directory: " .. raw,
        hint = "Use a local morph.nvim v0.2.4 checkout containing lua/morph.lua (or a Lux src tree containing morph.lua).",
        kind = "blocked",
      }
  end
  if M.is_file(path .. "/lua/morph.lua") or M.is_file(path .. "/lua/morph/init.lua") then
    return { path = path, direct = true, needs_stage = false }, nil
  end
  if M.is_file(path .. "/morph.lua") then
    return { path = path, direct = true, needs_stage = true }, nil
  end
  return nil,
    {
      code = "morph_invalid",
      message = "--morph-path does not contain morph.nvim: " .. raw,
      hint = "The directory must contain lua/morph.lua (checkout root) or morph.lua (Lux src tree).",
      kind = "blocked",
    }
end

function M.parse_args(argv)
  local opts = {
    manager = "all",
    source = "local",
    json = false,
    gate = false,
    reports = {},
    timeout_seconds = M.DEFAULT_TIMEOUT_SECONDS,
  }
  local index = 1
  local function take_value(flag)
    index = index + 1
    local value = argv[index]
    if value == nil then
      return nil, flag .. " requires a value"
    end
    return value, nil
  end
  while index <= #argv do
    local token = argv[index]
    local function store(name, value)
      opts[name] = value
    end
    if token == "--manager" then
      local value, err = take_value(token)
      if err then
        return nil, err
      end
      opts.manager = value
    elseif token:match("^%-%-manager=") then
      opts.manager = token:sub(#"--manager=" + 1)
    elseif token == "--source" then
      local value, err = take_value(token)
      if err then
        return nil, err
      end
      opts.source = value
    elseif token:match("^%-%-source=") then
      opts.source = token:sub(#"--source=" + 1)
    elseif token == "--lazy-path" then
      local value, err = take_value(token)
      if err then
        return nil, err
      end
      opts.lazy_path = value
    elseif token:match("^%-%-lazy%-path=") then
      opts.lazy_path = token:sub(#"--lazy-path=" + 1)
    elseif token == "--plug-path" then
      local value, err = take_value(token)
      if err then
        return nil, err
      end
      opts.plug_path = value
    elseif token:match("^%-%-plug%-path=") then
      opts.plug_path = token:sub(#"--plug-path=" + 1)
    elseif token == "--morph-path" then
      local value, err = take_value(token)
      if err then
        return nil, err
      end
      opts.morph_path = value
    elseif token:match("^%-%-morph%-path=") then
      opts.morph_path = token:sub(#"--morph-path=" + 1)
    elseif token == "--repo" then
      local value, err = take_value(token)
      if err then
        return nil, err
      end
      opts.repo = value
    elseif token:match("^%-%-repo=") then
      opts.repo = token:sub(#"--repo=" + 1)
    elseif token == "--commit" then
      local value, err = take_value(token)
      if err then
        return nil, err
      end
      opts.commit = value
    elseif token:match("^%-%-commit=") then
      opts.commit = token:sub(#"--commit=" + 1)
    elseif token == "--expected-commit" then
      local value, err = take_value(token)
      if err then
        return nil, err
      end
      opts.expected_commit_raw = value
    elseif token:match("^%-%-expected%-commit=") then
      opts.expected_commit_raw = token:sub(#"--expected-commit=" + 1)
    elseif token == "--timeout" then
      local value, err = take_value(token)
      if err then
        return nil, err
      end
      local parsed = tonumber(value)
      if not parsed or parsed <= 0 then
        return nil, "--timeout must be a positive number of seconds"
      end
      opts.timeout_seconds = parsed
    elseif token:match("^%-%-timeout=") then
      local value = token:sub(#"--timeout=" + 1)
      local parsed = tonumber(value)
      if not parsed or parsed <= 0 then
        return nil, "--timeout must be a positive number of seconds"
      end
      opts.timeout_seconds = parsed
    elseif token == "--json" then
      opts.json = true
    elseif token == "--gate" then
      opts.gate = true
    elseif token == "--report" then
      local value, err = take_value(token)
      if err then
        return nil, err
      end
      opts.reports[#opts.reports + 1] = value
    elseif token:match("^%-%-report=") then
      opts.reports[#opts.reports + 1] = token:sub(#"--report=" + 1)
    elseif token == "--" then
    -- ignore separator
    else
      return nil, "unknown argument: " .. tostring(token)
    end
    index = index + 1
  end
  if opts.gate then
    if opts.reports[1] == nil then
      return nil, "--gate requires at least one --report PATH"
    end
    local expected_raw = opts.expected_commit_raw or opts.commit
    if expected_raw == nil then
      return nil, "--gate requires --expected-commit SHA"
    end
    local commit, err = M.validate_commit(expected_raw)
    if err then
      return nil, err.message
    end
    opts.expected_commit = commit
    return opts, nil
  end
  if opts.manager ~= "lazy" and opts.manager ~= "vim-plug" and opts.manager ~= "all" then
    return nil, "unsupported manager: " .. tostring(opts.manager) .. " (use lazy, vim-plug or all)"
  end
  if opts.source ~= "local" and opts.source ~= "git" and opts.source ~= "remote" then
    return nil, "unsupported source: " .. tostring(opts.source) .. " (use local, git or remote)"
  end
  if opts.source == "remote" then
    if opts.repo == nil or opts.commit == nil then
      return nil, "--source remote requires both --repo and --commit"
    end
    local _, repo_err = M.validate_remote_url(opts.repo)
    if repo_err then
      return nil, repo_err.message
    end
    local _, commit_err = M.validate_commit(opts.commit)
    if commit_err then
      return nil, commit_err.message
    end
    opts.commit = opts.commit:lower()
  elseif opts.repo ~= nil or opts.commit ~= nil then
    return nil, "--repo and --commit are only valid with --source remote"
  end
  if opts.lazy_path ~= nil then
    local _, err = M.clean_path_arg(opts.lazy_path, "--lazy-path")
    if err then
      return nil, err.message
    end
  end
  if opts.plug_path ~= nil then
    local _, err = M.clean_path_arg(opts.plug_path, "--plug-path")
    if err then
      return nil, err.message
    end
  end
  if opts.morph_path ~= nil then
    local _, err = M.clean_path_arg(opts.morph_path, "--morph-path")
    if err then
      return nil, err.message
    end
  end
  return opts, nil
end

function M.selected_managers(manager)
  if manager == "all" then
    return { "lazy", "vim-plug" }
  end
  return { manager }
end

function M.isolated_env(combo)
  local env = {}
  local passthrough = {
    "PATH",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "NO_COLOR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "COMSPEC",
    "PATHEXT",
    "GIT_SSL_CAINFO",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
  }
  for _, key in ipairs(passthrough) do
    local value = os.getenv(key)
    if value ~= nil and value ~= "" then
      env[key] = value
    end
  end
  env.HOME = combo.home
  env.USERPROFILE = combo.home
  env.XDG_CONFIG_HOME = combo.xdg_config_home
  env.XDG_DATA_HOME = combo.xdg_data_home
  env.XDG_STATE_HOME = combo.xdg_state_home
  env.XDG_CACHE_HOME = combo.xdg_cache_home
  env.XDG_RUNTIME_DIR = combo.runtime_dir
  env.TMPDIR = combo.tmpdir
  env.TEMP = combo.tmpdir
  env.TMP = combo.tmpdir
  env.GIT_TERMINAL_PROMPT = "0"
  env.GIT_CONFIG_NOSYSTEM = "1"
  env.GIT_CONFIG_GLOBAL = combo.gitconfig
  env.GIT_ASKPASS = ""
  env.NVIM_FORGE_VERIFY = "1"
  env.NO_COLOR = "1"
  if IS_WINDOWS then
    env.LOCALAPPDATA = combo.home .. "/AppData/Local"
    env.APPDATA = combo.home .. "/AppData/Roaming"
  end
  return env
end

function M.create_combo(label)
  local pid = vim.fn.getpid()
  local tmp_base = os.getenv("TMPDIR") or os.getenv("TEMP") or os.getenv("TMP") or "/tmp"
  tmp_base = M.normalize(tmp_base)
  local ok_mkdir, mkdir_err = M.mkdirp(tmp_base)
  if not ok_mkdir then
    return nil, "cannot create temporary base directory: " .. tostring(mkdir_err)
  end
  local base_real = M.realpath(tmp_base) or tmp_base
  local safe_label = tostring(label or "verify"):gsub("[^A-Za-z0-9_.-]", "_")
  local root
  local counter = next_counter()
  for attempt = 1, 100 do
    local name = string.format(
      "nvim-forge-verify-%s-%d-%d-%d-%d",
      safe_label,
      pid,
      os.time(),
      counter,
      attempt
    )
    local candidate = base_real .. "/" .. name
    if not M.exists(candidate) then
      local ok, err = M.mkdirp(candidate)
      if not ok then
        return nil, "cannot create isolated directory: " .. tostring(err)
      end
      root = M.realpath(candidate) or candidate
      break
    end
  end
  if not root then
    return nil, "cannot allocate a temporary verification directory"
  end
  local home = root .. "/home"
  local dirs = {
    home = home,
    xdg_config_home = home .. "/.config",
    xdg_data_home = home .. "/.local/share",
    xdg_state_home = home .. "/.local/state",
    xdg_cache_home = home .. "/.cache",
    runtime_dir = root .. "/run",
    tmpdir = root .. "/tmp",
    logs = root .. "/logs",
    manager = root .. "/manager",
    mirror = root .. "/mirror",
    deps = root .. "/deps",
    config = root .. "/config",
    artifacts = root .. "/artifacts",
  }
  for _, dir in pairs(dirs) do
    local ok, err = M.mkdirp(dir)
    if not ok then
      return nil, "cannot create isolated directory " .. dir .. ": " .. tostring(err)
    end
  end
  local gitconfig = root .. "/gitconfig-empty"
  local ok_gitconfig, gitconfig_err = M.fs_write(gitconfig, "")
  if not ok_gitconfig then
    return nil, "cannot write isolated git config: " .. tostring(gitconfig_err)
  end
  local combo = {
    label = safe_label,
    root = root,
    base = base_real,
    home = dirs.home,
    xdg_config_home = dirs.xdg_config_home,
    xdg_data_home = dirs.xdg_data_home,
    xdg_state_home = dirs.xdg_state_home,
    xdg_cache_home = dirs.xdg_cache_home,
    runtime_dir = dirs.runtime_dir,
    tmpdir = dirs.tmpdir,
    logs = dirs.logs,
    manager_base = dirs.manager,
    mirror = dirs.mirror,
    deps = dirs.deps,
    config = dirs.config,
    artifacts = dirs.artifacts,
    gitconfig = gitconfig,
    init_error = root .. "/init-error.txt",
    lazy_lock = root .. "/config/lazy-lock.json",
    nvim_config = home .. "/.config/nvim",
  }
  combo.lazy_root = combo.manager_base .. "/lazy"
  combo.plug_home = combo.manager_base .. "/plugged"
  combo.plug_rtp = combo.config .. "/plugrtp"
  combo.env = M.isolated_env(combo)
  for _, dir in ipairs({
    combo.lazy_root,
    combo.plug_home,
    combo.plug_rtp .. "/autoload",
    combo.nvim_config,
  }) do
    local ok, err = M.mkdirp(dir)
    if not ok then
      return nil, "cannot prepare isolated manager directory " .. dir .. ": " .. tostring(err)
    end
  end
  return combo, nil
end

function M.kill_process(pid)
  if not pid then
    return
  end
  if IS_WINDOWS then
    pcall(function()
      uv.spawn("taskkill", {
        args = { "/F", "/T", "/PID", tostring(pid) },
        stdio = { nil, nil, nil },
      }, function() end)
    end)
    return
  end
  pcall(function()
    uv.kill(-pid, "sigkill")
  end)
  pcall(function()
    uv.kill(pid, "sigkill")
  end)
end

function M.run(cmd, opts)
  opts = opts or {}
  local started = M.now_ms()
  local logs_dir = opts.logs_dir
  if not logs_dir then
    return {
      ok = false,
      returncode = 127,
      failure_kind = "missing_logs_dir",
      stdout = "",
      stderr = "internal: logs_dir is required",
      duration_ms = 0,
      timed_out = false,
    }
  end
  local counter = next_counter()
  local tag = tostring(opts.tag or "cmd")
  tag = tag:gsub("[^A-Za-z0-9_.-]", "_") .. "-" .. counter
  local out_path = logs_dir .. "/" .. tag .. ".stdout"
  local err_path = logs_dir .. "/" .. tag .. ".stderr"
  local null_path = IS_WINDOWS and "NUL" or "/dev/null"
  local out_fd = uv.fs_open(out_path, "w", 384)
  local err_fd = uv.fs_open(err_path, "w", 384)
  local in_fd = uv.fs_open(null_path, "r", 384)
  if not out_fd or not err_fd or not in_fd then
    if out_fd then
      pcall(uv.fs_close, out_fd)
    end
    if err_fd then
      pcall(uv.fs_close, err_fd)
    end
    if in_fd then
      pcall(uv.fs_close, in_fd)
    end
    return {
      ok = false,
      returncode = 127,
      failure_kind = "log_open_failed",
      stdout = "",
      stderr = "cannot open child output log files",
      duration_ms = 0,
      timed_out = false,
    }
  end
  local args = {}
  for index = 2, #cmd do
    args[#args + 1] = tostring(cmd[index])
  end
  local timeout_ms = opts.timeout_ms or 60000
  local env_list = {}
  if opts.env then
    for key, value in pairs(opts.env) do
      env_list[#env_list + 1] = tostring(key) .. "=" .. tostring(value)
    end
  end
  local done = false
  local exit_code = nil
  local exit_signal = nil
  local handle, spawn_err = uv.spawn(tostring(cmd[1]), {
    args = args,
    cwd = opts.cwd,
    env = #env_list > 0 and env_list or nil,
    stdio = { in_fd, out_fd, err_fd },
    detached = not IS_WINDOWS,
    hide = IS_WINDOWS,
  }, function(code, signal)
    exit_code = code
    exit_signal = signal
    done = true
  end)
  pcall(uv.fs_close, in_fd)
  pcall(uv.fs_close, out_fd)
  pcall(uv.fs_close, err_fd)
  if not handle then
    local stdout = M.fs_read(out_path) or ""
    local stderr = M.fs_read(err_path) or ""
    return {
      ok = false,
      returncode = 127,
      failure_kind = "spawn_failed",
      failure = tostring(spawn_err),
      stdout = stdout,
      stderr = M.trim(stderr .. " " .. tostring(spawn_err)),
      duration_ms = M.now_ms() - started,
      timed_out = false,
    }
  end
  local pid = handle:get_pid()
  local timed_out = false
  if not done then
    vim.wait(timeout_ms, function()
      return done
    end, 10)
  end
  if not done then
    timed_out = true
    M.kill_process(pid)
    vim.wait(2000, function()
      return done
    end, 10)
  end
  if not done then
    pcall(handle.kill, handle, "sigkill")
    vim.wait(1000, function()
      return done
    end, 10)
  end
  pcall(function()
    handle:close()
  end)
  local stdout = M.fs_read(out_path) or ""
  local stderr = M.fs_read(err_path) or ""
  local returncode = exit_code
  if returncode == nil then
    returncode = -1
  end
  local duration_ms = M.now_ms() - started
  if timed_out then
    local marker = string.format("command timed out after %.1fs", timeout_ms / 1000)
    stderr = (stderr ~= "" and (stderr .. "\n" .. marker)) or marker
  end
  return {
    ok = (not timed_out) and returncode == 0,
    returncode = returncode,
    signal = exit_signal or JNULL,
    stdout = stdout,
    stderr = stderr,
    timed_out = timed_out,
    duration_ms = duration_ms,
    failure_kind = timed_out and "timeout" or nil,
    failure = spawn_err and tostring(spawn_err) or nil,
  }
end

function M.safe_remove_combo(combo)
  if not combo or not combo.root then
    return { ok = true, removed = true, reason = JNULL, residual = {} }
  end
  local root = combo.root
  local kind = M.lstat_type(root)
  if kind == nil then
    return { ok = true, removed = true, reason = JNULL, residual = {} }
  end
  if kind ~= "directory" then
    return {
      ok = false,
      removed = false,
      reason = "refusing to remove non-directory root: " .. tostring(kind),
      residual = { root },
    }
  end
  local real = M.realpath(root)
  if not real or real ~= root then
    return {
      ok = false,
      removed = false,
      reason = "refusing to remove root whose real path changed",
      residual = { root },
    }
  end
  local parent = vim.fn.fnamemodify(root, ":h")
  local parent_real = M.realpath(parent)
  local base_name = vim.fn.fnamemodify(root, ":t")
  if not base_name:match("^nvim%-forge%-verify%-") then
    return {
      ok = false,
      removed = false,
      reason = "refusing to remove unexpected temporary root name: " .. base_name,
      residual = { root },
    }
  end
  if not parent_real or parent_real ~= combo.base then
    return {
      ok = false,
      removed = false,
      reason = "refusing to remove root outside the recorded temporary base",
      residual = { root },
    }
  end
  local stat = uv.fs_stat(root)
  if stat and uv.os_get_passwd then
    local passwd = uv.os_get_passwd()
    if passwd and passwd.uid and stat.uid and passwd.uid ~= stat.uid then
      return {
        ok = false,
        removed = false,
        reason = "refusing to remove temporary root owned by another user",
        residual = { root },
      }
    end
  end
  pcall(vim.fn.delete, root, "rf")
  if M.exists(root) then
    local residual = {}
    for _, entry in ipairs(M.list_dir(root)) do
      residual[#residual + 1] = root .. "/" .. entry.name
    end
    return {
      ok = false,
      removed = false,
      reason = "temporary root still exists after cleanup",
      residual = residual,
    }
  end
  return { ok = true, removed = true, reason = JNULL, residual = {} }
end

function M.manager_version(manager, path, combo)
  if not path or not M.exists(path) then
    return "unavailable"
  end
  local git_dir = manager == "lazy" and path or vim.fn.fnamemodify(path, ":h")
  if M.is_file(path) then
    local content = M.fs_read(path) or ""
    local result = M.run({ "git", "-C", git_dir, "rev-parse", "HEAD" }, {
      cwd = combo.tmpdir,
      env = combo.env,
      logs_dir = combo.logs,
      timeout_ms = 15000,
      tag = manager .. "-version",
    })
    if result.ok then
      local sha = M.trim(result.stdout)
      if sha:match("^[0-9a-fA-F]+$") then
        return sha:lower()
      end
    end
    return "sha256:" .. vim.fn.sha256(content):sub(1, 16)
  end
  local result = M.run({ "git", "-C", path, "rev-parse", "HEAD" }, {
    cwd = combo.tmpdir,
    env = combo.env,
    logs_dir = combo.logs,
    timeout_ms = 15000,
    tag = manager .. "-version",
  })
  if result.ok then
    local sha = M.trim(result.stdout)
    if sha:match("^[0-9a-fA-F]+$") then
      return sha:lower()
    end
  end
  local init = M.fs_read(path .. "/lua/lazy/init.lua") or ""
  return "sha256:" .. vim.fn.sha256(init):sub(1, 16)
end

function M.lazy_target_spec(ctx, state)
  local spec = { name = "verify-target" }
  if state.source == "local" then
    spec.dir = state.target_dir
  else
    spec.url = state.target_url
    spec.commit = state.commit
  end
  if ctx.kind == "plugin" then
    spec.lazy = true
    spec.main = ctx.namespace
    spec.cmd = ctx.command_name
    spec.opts = ctx.options or {}
  else
    spec.lazy = false
    spec.main = ctx.namespace
  end
  if ctx.template == "tui" and state.morph then
    if state.morph.source == "local" then
      spec.dependencies = { { name = "morph.nvim", dir = state.morph.dir } }
    else
      spec.dependencies = { { M.MORPH_REMOTE_URL, name = "morph.nvim", tag = M.MORPH_TAG } }
    end
  end
  return spec
end

function M.vim_plug_target_declaration(ctx, state)
  local lines = {}
  if ctx.template == "tui" and state.morph then
    if state.morph.source == "local" then
      lines[#lines + 1] =
        string.format('  vim.fn["plug#"](%s, { as = "morph.nvim" })', M.lua_quote(state.morph.dir))
    else
      lines[#lines + 1] = string.format(
        '  vim.fn["plug#"](%s, { as = "morph.nvim", tag = %s })',
        M.lua_quote(M.MORPH_REMOTE_URL),
        M.lua_quote(M.MORPH_TAG)
      )
    end
  end
  local repo = state.source == "local" and state.target_dir or state.target_url
  if state.source == "local" then
    lines[#lines + 1] =
      string.format('  vim.fn["plug#"](%s, { as = "verify-target" })', M.lua_quote(repo))
  else
    lines[#lines + 1] = string.format(
      '  vim.fn["plug#"](%s, { as = "verify-target", commit = %s })',
      M.lua_quote(repo),
      M.lua_quote(state.commit)
    )
  end
  return table.concat(lines, "\n")
end

function M.write_init(path, manager, combo, ctx, state)
  local lines = {}
  lines[#lines + 1] = "local ok, err = xpcall(function()"
  if manager == "lazy" then
    lines[#lines + 1] = "  vim.opt.rtp:prepend(" .. M.lua_quote(ctx.lazy_path) .. ")"
    local specs = {}
    specs[#specs + 1] = {
      name = "verify-sentinel",
      url = M.file_url(combo.sentinel_git),
      lazy = false,
    }
    if state.with_target then
      specs[#specs + 1] = M.lazy_target_spec(ctx, state)
    end
    local specs_lua = M.to_lua(specs, "  ")
    local options = {
      root = combo.lazy_root,
      lockfile = combo.lazy_lock,
      local_spec = false,
      install = { missing = false },
      checker = { enabled = false, frequency = 0 },
      change_detection = { enabled = false },
      rocks = { enabled = false },
      pkg = { enabled = false, cache = combo.xdg_state_home .. "/lazy/pkg-cache.lua" },
      git = { filter = false, timeout = math.max(ctx.timeout_ms / 1000, 10) },
      performance = { cache = { enabled = false } },
    }
    lines[#lines + 1] = '  require("lazy").setup('
      .. specs_lua
      .. ", "
      .. M.to_lua(options, "  ")
      .. ")"
  else
    lines[#lines + 1] = "  vim.opt.runtimepath:prepend(" .. M.lua_quote(combo.plug_rtp) .. ")"
    lines[#lines + 1] = '  vim.fn["plug#begin"](' .. M.lua_quote(combo.plug_home) .. ")"
    lines[#lines + 1] = string.format(
      '  vim.fn["plug#"](%s, { as = "verify-sentinel" })',
      M.lua_quote(M.file_url(combo.sentinel_git))
    )
    local declare_target = state.with_target
      and not (state.phase == "install" and state.source == "local")
    if declare_target then
      lines[#lines + 1] = M.vim_plug_target_declaration(ctx, state)
    elseif
      state.phase == "install"
      and state.source == "local"
      and ctx.template == "tui"
      and state.morph
      and state.morph.source == "remote"
    then
      lines[#lines + 1] = string.format(
        '  vim.fn["plug#"](%s, { as = "morph.nvim", tag = %s })',
        M.lua_quote(M.MORPH_REMOTE_URL),
        M.lua_quote(M.MORPH_TAG)
      )
    end
    lines[#lines + 1] = '  vim.fn["plug#end"]()'
    if state.with_target and state.phase == "run" and ctx.kind == "plugin" then
      lines[#lines + 1] = string.format(
        "  require(%s).setup(%s)",
        M.lua_quote(ctx.namespace),
        M.to_lua(ctx.options or {}, "  ")
      )
    end
  end
  lines[#lines + 1] = "end, debug.traceback)"
  lines[#lines + 1] = "if not ok then"
  lines[#lines + 1] = "  local f = io.open(" .. M.lua_quote(combo.init_error) .. ', "w")'
  lines[#lines + 1] = "  if f then f:write(tostring(err)); f:close() end"
  lines[#lines + 1] = "end"
  return M.fs_write(path, table.concat(lines, "\n") .. "\n")
end

function M.write_configs(combo, manager, ctx, state)
  local base = {
    source = state.source,
    target_dir = state.target_dir,
    target_url = state.target_url,
    commit = state.commit,
    morph = state.morph,
  }
  local install_state = {
    source = base.source,
    target_dir = base.target_dir,
    target_url = base.target_url,
    commit = base.commit,
    morph = base.morph,
    with_target = true,
    phase = "install",
  }
  local run_state = {
    source = base.source,
    target_dir = base.target_dir,
    target_url = base.target_url,
    commit = base.commit,
    morph = base.morph,
    with_target = true,
    phase = "run",
  }
  local uninstall_state = {
    source = base.source,
    target_dir = base.target_dir,
    target_url = base.target_url,
    commit = base.commit,
    morph = base.morph,
    with_target = false,
    phase = "uninstall",
  }
  local paths = {
    install = combo.config .. "/init-install.lua",
    run = combo.config .. "/init-run.lua",
    uninstall = combo.config .. "/init-uninstall.lua",
  }
  for _, item in ipairs({
    { path = paths.install, state = install_state },
    { path = paths.run, state = run_state },
    { path = paths.uninstall, state = uninstall_state },
  }) do
    local ok, err = M.write_init(item.path, manager, combo, ctx, item.state)
    if not ok then
      return nil, err
    end
  end
  combo.install_init = paths.install
  combo.run_init = paths.run
  combo.uninstall_init = paths.uninstall
  return paths, nil
end

function M.clear_init_error(combo)
  pcall(vim.fn.delete, combo.init_error, "rf")
end

function M.read_init_error(combo)
  local content = M.fs_read(combo.init_error)
  if content == nil or content == "" then
    return nil
  end
  return content
end

function M.probe_source(kind, report_path, init_error_path, namespace, command_name)
  local lines = {
    "local uv = vim.uv or vim.loop",
    "local report_path = " .. M.lua_quote(report_path),
    "local init_error_path = " .. M.lua_quote(init_error_path),
    "local namespace = " .. M.lua_quote(namespace),
    "local command_name = " .. M.lua_quote(command_name),
    "local probe_kind = " .. M.lua_quote(kind),
    "local function read_all(path) local f = io.open(path, 'r'); if not f then return nil end; local s = f:read('*a'); f:close(); return s end",
    "local function write_report(payload) local f = io.open(report_path, 'w'); if f then f:write(vim.json.encode(payload)); f:close() end end",
    "local function main()",
    "  local init_error = read_all(init_error_path)",
    "  local commands = vim.api.nvim_get_commands({})",
    "  local report = {",
    "    kind = probe_kind,",
    "    has_init_error = init_error ~= nil and init_error ~= '',",
    "    init_error_text = init_error or '',",
    "    command_name = command_name,",
    "    command_exists = commands[command_name] ~= nil,",
    "    module_loaded = package.loaded[namespace] ~= nil,",
    "    errmsg = vim.v.errmsg or '',",
    "    version = string.format('%d.%d.%d', vim.version().major, vim.version().minor, vim.version().patch),",
    "    rtp = vim.opt.runtimepath:get(),",
    "  }",
    "  if probe_kind == 'post_uninstall' then",
    "    local ok_load, loaded = pcall(require, namespace)",
    "    report.module_loaded = ok_load",
    "    report.module_load_error = ok_load and '' or tostring(loaded)",
    "    report.runtime_file_count = #vim.api.nvim_get_runtime_file('lua/' .. namespace .. '/init.lua', false)",
    "    local sentinel_ok, sentinel = pcall(require, 'verify_sentinel')",
    "    report.sentinel_ok = sentinel_ok and type(sentinel) == 'table' and sentinel.value == 'sentinel-ok'",
    "    report.sentinel_value = (sentinel_ok and type(sentinel) == 'table' and tostring(sentinel.value)) or ''",
    "    report.sentinel_error = sentinel_ok and '' or tostring(sentinel)",
    "  end",
    "  write_report(report)",
    "  return true",
    "end",
    "local ok, err = xpcall(main, function(e) return tostring(e) .. '\\n' .. debug.traceback('', 2) end)",
    "if not ok then write_report({ runner_error = tostring(err) }); vim.cmd('cquit 1') else vim.cmd('cquit 0') end",
  }
  return table.concat(lines, "\n") .. "\n"
end

function M.feature_driver_source()
  local lines = {
    "local uv = vim.uv or vim.loop",
    "local context_path = assert(os.getenv('NVIM_FORGE_VERIFY_CONTEXT'))",
    "local feature_path = assert(os.getenv('NVIM_FORGE_VERIFY_FEATURE_SCRIPT'))",
    "local report_path = assert(os.getenv('NVIM_FORGE_VERIFY_FEATURE_REPORT'))",
    "local report = { stages = {}, error = vim.NIL }",
    "local function read_all(path) local f = io.open(path, 'r'); if not f then return nil end; local s = f:read('*a'); f:close(); return s end",
    "local function write_report() local f = io.open(report_path, 'w'); if f then f:write(vim.json.encode(report)); f:close() end end",
    "local function checkhealth(namespace)",
    "  vim.cmd('checkhealth ' .. namespace)",
    "  local bufnr = vim.api.nvim_get_current_buf()",
    "  local deadline = uv.hrtime() + 5000000000",
    "  local text = ''",
    "  while uv.hrtime() < deadline do",
    "    local lines_now = vim.api.nvim_buf_get_lines(bufnr, 0, -1, false)",
    "    text = table.concat(lines_now, '\\n')",
    '    if text:find("module \'" .. namespace .. "\' loads", 1, true) ~= nil then break end',
    "    if text:find('ERROR', 1, true) ~= nil then break end",
    "    vim.wait(25, function() return false end)",
    "  end",
    "  local errors, warnings = {}, {}",
    "  for line in text:gmatch('[^\\r\\n]+') do",
    "    if line:find('ERROR', 1, true) ~= nil or line:find('✗', 1, true) ~= nil then",
    "      errors[#errors + 1] = line",
    "    elseif line:find('WARNING', 1, true) ~= nil or line:find('⚠', 1, true) ~= nil then",
    "      warnings[#warnings + 1] = line",
    "    end",
    "  end",
    '  return { text = text, module_ok = text:find("module \'" .. namespace .. "\' loads", 1, true) ~= nil, errors = errors, warnings = warnings }',
    "end",
    "local function main()",
    "  local raw = assert(read_all(context_path), 'verification context is missing')",
    "  local ctx = vim.json.decode(raw)",
    "  ctx.state = {}",
    "  ctx.helpers = {}",
    "  ctx.helpers.read_file = read_all",
    "  ctx.helpers.checkhealth = checkhealth",
    "  ctx.helpers.module_source = function(root, namespace, fn)",
    "    local info = debug.getinfo(fn, 'S')",
    "    local source_path = info and info.source or ''",
    "    if source_path:sub(1, 1) == '@' then source_path = source_path:sub(2) end",
    "    local resolved = uv.fs_realpath(source_path) or vim.fs.normalize(source_path)",
    "    local root_real = uv.fs_realpath(root) or vim.fs.normalize(root)",
    "    local expected = vim.fs.joinpath(root_real, 'lua', namespace, 'init.lua')",
    "    return resolved, expected",
    "  end",
    "  local chunk, load_err = loadfile(feature_path)",
    "  if not chunk then error('cannot load feature script: ' .. tostring(load_err)) end",
    "  local feature_ok, feature = pcall(chunk)",
    "  if not feature_ok then error('feature script error: ' .. tostring(feature)) end",
    "  if type(feature) ~= 'table' or type(feature.stages) ~= 'table' then error('invalid feature script') end",
    "  local all_ok = true",
    "  for index, stage in ipairs(feature.stages) do",
    "    local started = uv.hrtime()",
    "    local ok, ret = xpcall(function() return stage.run(ctx) end, function(e) return tostring(e) end)",
    "    local duration = math.floor((uv.hrtime() - started) / 1000000)",
    "    if ok then",
    "      report.stages[#report.stages + 1] = { name = stage.name, status = 'passed', duration_ms = duration, evidence = ret ~= nil and ret or vim.empty_dict() }",
    "    else",
    "      all_ok = false",
    "      report.stages[#report.stages + 1] = { name = stage.name, status = 'failed', duration_ms = duration, reason = tostring(ret), evidence = vim.empty_dict() }",
    "      for rest = index + 1, #feature.stages do",
    "        report.stages[#report.stages + 1] = { name = feature.stages[rest].name, status = 'skipped', duration_ms = 0, reason = 'previous stage failed: ' .. tostring(stage.name), evidence = vim.empty_dict() }",
    "      end",
    "      break",
    "    end",
    "    write_report()",
    "  end",
    "  if feature.cleanup then pcall(feature.cleanup, ctx) end",
    "  write_report()",
    "  return all_ok",
    "end",
    "local ok, ret = xpcall(main, function(e) return tostring(e) .. '\\n' .. debug.traceback('', 2) end)",
    "if not ok then",
    "  report.error = tostring(ret)",
    "  write_report()",
    "  vim.cmd('cquit 1')",
    "elseif ret == false then",
    "  vim.cmd('cquit 1')",
    "else",
    "  vim.cmd('cquit 0')",
    "end",
  }
  return table.concat(lines, "\n") .. "\n"
end

function M.append_stage(result, name, status, duration_ms, reason, message, details)
  local entry = {
    name = name,
    status = status,
    duration_ms = math.max(0, math.floor(duration_ms or 0)),
    reason = reason or JNULL,
    message = message or "",
    details = details or vim.empty_dict(),
  }
  result.stages[#result.stages + 1] = entry
  return entry
end

function M.add_diag(result, level, code, message, hint)
  result.diagnostics[#result.diagnostics + 1] = {
    level = level,
    code = code,
    message = message,
    hint = hint or JNULL,
  }
end

function M.find_stage(result, name)
  for _, stage in ipairs(result.stages) do
    if stage.name == name then
      return stage
    end
  end
  return nil
end

function M.stage_names(ctx)
  if ctx.kind == "library" then
    return M.STAGES.library
  end
  return M.STAGES.plugin
end

function M.feature_stage_names(ctx)
  if ctx.kind == "library" then
    return M.FEATURE_STAGES.library
  end
  return M.FEATURE_STAGES.plugin
end

function M.compute_status(result, ctx)
  local any_failed = false
  local any_blocked = false
  local any_skipped = false
  local all_passed = true
  for _, name in ipairs(M.stage_names(ctx)) do
    local stage = M.find_stage(result, name)
    if not stage or stage.status == "failed" then
      any_failed = true
      all_passed = false
    elseif stage.status == "blocked" then
      any_blocked = true
      all_passed = false
    elseif stage.status == "skipped" then
      any_skipped = true
      all_passed = false
    end
  end
  if result.cleanup and result.cleanup.status == "failed" then
    any_failed = true
    all_passed = false
  end
  if any_failed then
    return "failed"
  end
  if any_blocked then
    return "blocked"
  end
  if any_skipped or not all_passed then
    return "failed"
  end
  if result.cleanup and result.cleanup.status ~= "passed" then
    return "failed"
  end
  return "passed"
end

function M.new_manager_result(manager, opts)
  return {
    manager = manager,
    manager_version = "unavailable",
    source = opts.source,
    commit = JNULL,
    expected_commit = JNULL,
    status = "failed",
    duration_ms = 0,
    stages = {},
    diagnostics = {},
    cleanup = {
      status = "skipped",
      reason = "not started",
      temp_root_removed = JNULL,
      managed_dir_removed = JNULL,
      residual = {},
    },
  }
end

function M.verify_manager(global_ctx, manager, opts)
  local started = M.now_ms()
  local result = M.new_manager_result(manager, opts)
  local stage_names = M.stage_names(global_ctx)
  local feature_names = M.feature_stage_names(global_ctx)
  local stop_reason = nil
  local combo = nil
  local snapshot_before = nil
  local source_state = nil
  local morph_state = nil
  local target_root = nil
  local target_root_real = nil
  local managed_dir = nil
  local manager_root = nil
  local mirror_dir = nil
  local candidate_commit = nil
  local expected_commit = nil
  local actual_commit = JNULL
  local cleanup_failure_reason = nil
  local managed_dir_removed = JNULL
  local install_ok = false
  local timeout_ms = math.floor(opts.timeout_seconds * 1000)
  local nvim_bin = vim.v.progpath

  local function finalize()
    local fill_reason = stop_reason or "not executed because a previous required stage did not pass"
    for _, name in ipairs(stage_names) do
      if name ~= "cleanup" and not M.find_stage(result, name) then
        M.append_stage(result, name, "skipped", 0, fill_reason, "skipped", vim.empty_dict())
      end
    end
    local cleanup_started = M.now_ms()
    if combo then
      local cleanup_result = M.safe_remove_combo(combo)
      local cleanup_status = "passed"
      local cleanup_reason = JNULL
      local residual = cleanup_result.residual or {}
      if cleanup_failure_reason then
        cleanup_status = "failed"
        cleanup_reason = cleanup_failure_reason
      end
      if not cleanup_result.ok then
        cleanup_status = "failed"
        local reason_text = tostring(cleanup_result.reason)
        if cleanup_reason ~= JNULL then
          reason_text = tostring(cleanup_reason) .. "; " .. reason_text
        end
        cleanup_reason = reason_text
      end
      result.cleanup = {
        status = cleanup_status,
        reason = cleanup_reason,
        temp_root_removed = cleanup_result.removed,
        managed_dir_removed = managed_dir_removed,
        residual = residual,
      }
      if cleanup_status == "passed" then
        M.append_stage(
          result,
          "cleanup",
          "passed",
          M.now_ms() - cleanup_started,
          JNULL,
          "temporary verification environment removed",
          { temp_root_removed = true }
        )
      else
        M.append_stage(
          result,
          "cleanup",
          "failed",
          M.now_ms() - cleanup_started,
          tostring(cleanup_reason),
          "cleanup failed: " .. tostring(cleanup_reason),
          { temp_root_removed = cleanup_result.removed, residual = residual }
        )
        M.add_diag(
          result,
          "error",
          "cleanup_failed",
          "cleanup failed: " .. tostring(cleanup_reason),
          "Check filesystem permissions on the temporary verification root; never reuse or batch-delete user directories."
        )
      end
    else
      local reason = stop_reason or "no isolated environment created"
      result.cleanup = {
        status = "skipped",
        reason = reason,
        temp_root_removed = JNULL,
        managed_dir_removed = JNULL,
        residual = {},
      }
      M.append_stage(result, "cleanup", "skipped", 0, reason, "skipped", vim.empty_dict())
    end
    for _, name in ipairs(stage_names) do
      if not M.find_stage(result, name) then
        M.append_stage(
          result,
          name,
          "skipped",
          0,
          "not reported by verification pipeline",
          "skipped",
          vim.empty_dict()
        )
      end
    end
    result.status = M.compute_status(result, global_ctx)
    result.duration_ms = M.now_ms() - started
    return result
  end

  local function fail_stage(name, stage_started, status, code, reason, hint, details)
    M.append_stage(result, name, status, M.now_ms() - stage_started, reason, reason, details)
    M.add_diag(result, status == "blocked" and "warning" or "error", code, reason, hint)
    stop_reason = reason
  end

  -- prepare ---------------------------------------------------------------
  local prepare_started = M.now_ms()
  local manager_raw = manager == "lazy" and opts.lazy_path or opts.plug_path
  local manager_path, path_err
  if manager_raw == nil then
    if manager == "lazy" then
      path_err = {
        code = "manager_path_missing",
        message = "--lazy-path is required for lazy.nvim verification",
        hint = "Clone https://github.com/folke/lazy.nvim.git, pin a commit, and pass its checkout directory via --lazy-path.",
        kind = "blocked",
      }
    else
      path_err = {
        code = "manager_path_missing",
        message = "--plug-path is required for vim-plug verification",
        hint = "Download plug.vim from https://github.com/junegunn/vim-plug and pass its file path via --plug-path.",
        kind = "blocked",
      }
    end
  else
    manager_path, path_err = M.validate_manager_path(manager, manager_raw)
  end
  if not manager_path then
    local status = path_err.kind == "blocked" and "blocked" or "failed"
    fail_stage(
      "prepare",
      prepare_started,
      status,
      path_err.code,
      path_err.message,
      path_err.hint,
      {}
    )
    return finalize()
  end
  if manager == "lazy" then
    global_ctx.lazy_path = manager_path
  end
  if global_ctx.template == "tui" then
    if opts.morph_path ~= nil then
      local morph_info, morph_err = M.validate_morph_path(opts.morph_path)
      if not morph_info then
        fail_stage(
          "prepare",
          prepare_started,
          "blocked",
          morph_err.code,
          morph_err.message,
          morph_err.hint,
          {}
        )
        return finalize()
      end
      morph_state = morph_info
    else
      morph_state = { source = "remote" }
    end
  end

  local combo_err
  combo, combo_err = M.create_combo(global_ctx.template .. "-" .. manager)
  if not combo then
    fail_stage(
      "prepare",
      prepare_started,
      "failed",
      "prepare_failed",
      "cannot create isolated verification environment: " .. tostring(combo_err),
      "Check temporary directory permissions and free space.",
      {}
    )
    return finalize()
  end
  result.manager_version = M.manager_version(manager, manager_path, combo)

  local git_check = M.run({ "git", "--version" }, {
    cwd = combo.tmpdir,
    env = combo.env,
    logs_dir = combo.logs,
    timeout_ms = 15000,
    tag = "git-version",
  })
  if not git_check.ok then
    fail_stage(
      "prepare",
      prepare_started,
      "blocked",
      "git_missing",
      "git executable is required for plugin-manager verification",
      "Install Git and ensure it is available on PATH (or set NVIM_FORGE_GIT).",
      {}
    )
    return finalize()
  end

  local ok_sentinel, sentinel_err = M.create_sentinel(combo)
  if not ok_sentinel then
    fail_stage(
      "prepare",
      prepare_started,
      "failed",
      "prepare_failed",
      "cannot prepare sentinel dependency: " .. tostring(sentinel_err),
      "Check Git availability and temporary directory permissions.",
      {}
    )
    return finalize()
  end

  if manager == "vim-plug" then
    local dest = combo.plug_rtp .. "/autoload/plug.vim"
    local content = M.fs_read(manager_path)
    if not content or not M.fs_write(dest, content) then
      fail_stage(
        "prepare",
        prepare_started,
        "failed",
        "prepare_failed",
        "cannot stage plug.vim into the isolated runtime",
        "Check read permissions for --plug-path and temporary directory permissions.",
        {}
      )
      return finalize()
    end
  end

  if morph_state and morph_state.source ~= "remote" then
    if morph_state.needs_stage then
      local staged_root = combo.deps .. "/morph.nvim"
      local staged_lua = staged_root .. "/lua"
      local ok, copy_err = M.copy_tree(morph_state.path, staged_lua)
      if not ok then
        fail_stage(
          "prepare",
          prepare_started,
          "blocked",
          "morph_invalid",
          "cannot stage local morph.nvim dependency: " .. tostring(copy_err),
          "Pass --morph-path pointing to a readable morph.nvim v0.2.4 tree.",
          {}
        )
        return finalize()
      end
      morph_state = { source = "local", dir = staged_root }
      if
        not M.is_file(staged_root .. "/lua/morph.lua")
        and not M.is_file(staged_root .. "/lua/morph/init.lua")
      then
        fail_stage(
          "prepare",
          prepare_started,
          "blocked",
          "morph_invalid",
          "staged morph.nvim dependency does not contain lua/morph.lua",
          "Use a morph.nvim v0.2.4 checkout containing lua/morph.lua.",
          {}
        )
        return finalize()
      end
    elseif
      not M.is_file(morph_state.path .. "/lua/morph.lua")
      and not M.is_file(morph_state.path .. "/lua/morph/init.lua")
    then
      fail_stage(
        "prepare",
        prepare_started,
        "blocked",
        "morph_invalid",
        "--morph-path does not contain lua/morph.lua",
        "Use a morph.nvim v0.2.4 checkout containing lua/morph.lua.",
        {}
      )
      return finalize()
    else
      morph_state = { source = "local", dir = morph_state.path }
    end
  end

  local git_available = git_check.ok
  local dirty = false
  if opts.source == "git" and git_available then
    local rev = M.run({ "git", "-C", global_ctx.project_root, "rev-parse", "--verify", "HEAD" }, {
      cwd = combo.tmpdir,
      env = combo.env,
      logs_dir = combo.logs,
      timeout_ms = 15000,
      tag = "git-head",
    })
    if not rev.ok then
      fail_stage(
        "prepare",
        prepare_started,
        "blocked",
        "git_repository_missing",
        "Git source verification requires a committed HEAD in the project repository",
        "Commit the project changes or use --source local to verify the working tree.",
        {}
      )
      return finalize()
    end
    candidate_commit = M.trim(rev.stdout):lower()
    if not candidate_commit:match("^[0-9a-f]+$") then
      fail_stage(
        "prepare",
        prepare_started,
        "blocked",
        "git_repository_missing",
        "could not determine the project's committed HEAD",
        "Ensure the project is a Git repository with at least one commit.",
        {}
      )
      return finalize()
    end
    expected_commit = candidate_commit
    result.expected_commit = expected_commit
    local status_run = M.run({ "git", "-C", global_ctx.project_root, "status", "--porcelain" }, {
      cwd = combo.tmpdir,
      env = combo.env,
      logs_dir = combo.logs,
      timeout_ms = 15000,
      tag = "git-status",
    })
    if status_run.ok and M.trim(status_run.stdout) ~= "" then
      dirty = true
      M.add_diag(
        result,
        "warning",
        "uncommitted_changes_ignored",
        "Uncommitted working tree changes are ignored; Git verification installs committed HEAD "
          .. expected_commit
          .. " only.",
        "Commit the changes before verifying them through the git source."
      )
    end
  elseif opts.source == "remote" then
    expected_commit = opts.commit
    result.expected_commit = expected_commit
  end

  snapshot_before = M.tree_digest(global_ctx.project_root, { [".git"] = true, [".lux"] = true })
  if snapshot_before == nil then
    fail_stage(
      "prepare",
      prepare_started,
      "failed",
      "snapshot_failed",
      "cannot snapshot the project tree before verification",
      "Check file permissions in the project directory.",
      {}
    )
    return finalize()
  end

  if manager == "lazy" then
    manager_root = combo.lazy_root
  else
    manager_root = combo.plug_home
  end
  if opts.source == "local" then
    target_root = global_ctx.project_root
    target_root_real = M.realpath(target_root) or target_root
  else
    managed_dir = manager_root .. "/verify-target"
    target_root = managed_dir
  end
  source_state = {
    source = opts.source,
    target_dir = opts.source == "local" and target_root_real or nil,
    target_url = nil,
    commit = expected_commit,
    morph = morph_state,
  }
  M.append_stage(
    result,
    "prepare",
    "passed",
    M.now_ms() - prepare_started,
    JNULL,
    "verification inputs and isolated environment prepared",
    {
      source = opts.source,
      template = global_ctx.template,
      kind = global_ctx.kind,
      candidate_commit = candidate_commit or JNULL,
      dirty = dirty,
      morph = morph_state and morph_state.source or "none",
      manager_version = result.manager_version,
    }
  )

  -- install ---------------------------------------------------------------
  local install_started = M.now_ms()
  if not stop_reason then
    if opts.source == "git" then
      mirror_dir = combo.mirror .. "/target.git"
      local clone = M.run({
        "git",
        "clone",
        "--bare",
        "--quiet",
        "--no-hardlinks",
        global_ctx.project_root,
        mirror_dir,
      }, {
        cwd = combo.tmpdir,
        env = combo.env,
        logs_dir = combo.logs,
        timeout_ms = timeout_ms,
        tag = "git-mirror",
      })
      if clone.timed_out or not clone.ok or not M.is_dir(mirror_dir) then
        local detail = clone.timed_out and "timed out" or M.tail(clone.stderr or clone.stdout, 500)
        fail_stage(
          "install",
          install_started,
          "failed",
          clone.timed_out and "process_timeout" or "install_failed",
          "failed to create the temporary read-only Git mirror: " .. detail,
          "Ensure the project is a valid Git repository; verification never mounts the working tree.",
          { stderr_tail = M.tail(clone.stderr, 800), stdout_tail = M.tail(clone.stdout, 800) }
        )
      else
        local update_ref = M.run(
          { "git", "-C", mirror_dir, "update-ref", "refs/heads/verify-candidate", expected_commit },
          {
            cwd = combo.tmpdir,
            env = combo.env,
            logs_dir = combo.logs,
            timeout_ms = 15000,
            tag = "git-mirror-ref",
          }
        )
        local sym = M.run(
          { "git", "-C", mirror_dir, "symbolic-ref", "HEAD", "refs/heads/verify-candidate" },
          {
            cwd = combo.tmpdir,
            env = combo.env,
            logs_dir = combo.logs,
            timeout_ms = 15000,
            tag = "git-mirror-head",
          }
        )
        if not update_ref.ok or not sym.ok then
          fail_stage(
            "install",
            install_started,
            "failed",
            "install_failed",
            "failed to pin the temporary Git mirror to the candidate commit",
            "Ensure the committed HEAD is reachable in the repository.",
            { stderr_tail = M.tail(update_ref.stderr .. sym.stderr, 800) }
          )
        else
          source_state.target_url = M.file_url(mirror_dir)
        end
      end
    elseif opts.source == "remote" then
      source_state.target_url = opts.repo
    end
  end

  if not stop_reason then
    local ok_configs, config_err = M.write_configs(combo, manager, global_ctx, source_state)
    if not ok_configs then
      fail_stage(
        "install",
        install_started,
        "failed",
        "install_failed",
        "cannot write isolated manager configuration: " .. tostring(config_err),
        "Check temporary directory permissions.",
        {}
      )
    end
  end

  if not stop_reason then
    local install_cmd
    if manager == "lazy" then
      install_cmd = {
        nvim_bin,
        "--headless",
        "-u",
        combo.install_init,
        "-i",
        "NONE",
        "--cmd",
        "set noswapfile",
        "-c",
        "Lazy! install",
        "-c",
        "qa!",
      }
    else
      install_cmd = {
        nvim_bin,
        "--headless",
        "-u",
        combo.install_init,
        "-i",
        "NONE",
        "--cmd",
        "set noswapfile",
        "-c",
        "PlugInstall --sync",
        "-c",
        "qa!",
      }
    end
    M.clear_init_error(combo)
    local install_run = M.run(install_cmd, {
      cwd = combo.tmpdir,
      env = combo.env,
      logs_dir = combo.logs,
      timeout_ms = timeout_ms,
      tag = "manager-install",
    })
    local install_problem = nil
    local install_code = "install_failed"
    local install_hint =
      "Inspect the manager output and the explicitly supplied manager files/repository."
    if install_run.timed_out then
      install_problem =
        string.format("plugin manager installation timed out after %.1fs", opts.timeout_seconds)
      install_code = "process_timeout"
      install_hint =
        "Increase --timeout or check whether the manager or remote repository is hanging."
    elseif install_run.failure_kind then
      install_problem = "failed to launch plugin manager: "
        .. tostring(install_run.failure or install_run.stderr)
    elseif opts.source == "local" then
      local copied = M.lstat_type(manager_root .. "/verify-target")
      if copied ~= nil then
        install_problem =
          "local source must reference the working tree only, but the manager created a managed copy under its root"
        install_code = "path_escape"
        install_hint =
          "Do not copy or symlink the local plugin into the manager root; use the documented dir/Plug local path."
      end
    else
      local kind = M.lstat_type(managed_dir)
      if kind == nil then
        install_problem = "plugin manager did not create the managed plugin directory"
        install_hint =
          "Check the manager clone/checkout error output and that --commit exists in the repository."
      elseif kind ~= "directory" then
        install_problem = "managed plugin path is not a directory (possible symlink escape)"
        install_code = "path_escape"
      else
        local real_managed = M.realpath(managed_dir)
        local real_root = M.realpath(manager_root)
        if not real_managed or not real_root or not M.path_inside(real_managed, real_root) then
          install_problem = "managed plugin directory escapes the dedicated manager root"
          install_code = "path_escape"
        elseif
          M.path_inside(real_managed, global_ctx.project_root)
          or (mirror_dir and M.path_inside(real_managed, M.realpath(mirror_dir) or mirror_dir))
        then
          install_problem =
            "managed plugin directory is not independent from the source repository or mirror"
          install_code = "path_escape"
        elseif not M.exists(managed_dir .. "/.git") then
          install_problem = "managed plugin directory has no Git metadata"
          install_hint =
            "The manager must install the committed repository, not a working-directory copy."
        else
          local head = M.run({ "git", "-C", managed_dir, "rev-parse", "HEAD" }, {
            cwd = combo.tmpdir,
            env = combo.env,
            logs_dir = combo.logs,
            timeout_ms = 15000,
            tag = "managed-head",
          })
          if not head.ok then
            install_problem = "cannot resolve the managed plugin commit"
          else
            actual_commit = M.trim(head.stdout):lower()
            result.commit = actual_commit
            if actual_commit ~= expected_commit then
              install_problem = string.format(
                "installed commit %s does not match expected commit %s",
                actual_commit,
                expected_commit
              )
              install_code = "commit_mismatch"
              install_hint =
                "Verify --repo and --commit; remote installs must check out the exact requested commit."
            end
          end
        end
      end
    end
    if not install_problem then
      local sentinel_dir = manager_root .. "/verify-sentinel"
      local sentinel_kind = M.lstat_type(sentinel_dir)
      if sentinel_kind ~= "directory" then
        install_problem = "sentinel dependency was not installed into the manager root"
        install_code = "install_failed"
      else
        local real_sentinel = M.realpath(sentinel_dir)
        local real_root = M.realpath(manager_root)
        if not real_sentinel or not real_root or not M.path_inside(real_sentinel, real_root) then
          install_problem = "sentinel dependency escapes the dedicated manager root"
          install_code = "path_escape"
        elseif not M.is_file(sentinel_dir .. "/lua/verify_sentinel/init.lua") then
          install_problem = "sentinel dependency is incomplete in the managed root"
          install_code = "install_failed"
        end
      end
    end
    if not install_problem then
      local root_real = M.realpath(target_root) or target_root
      target_root_real = root_real
      local module_rel = "lua/" .. global_ctx.namespace .. "/init.lua"
      local module_path = target_root .. "/" .. module_rel
      if M.lstat_type(module_path) ~= "file" then
        if M.lstat_type(module_path) == "link" then
          install_problem = "module entry is a symlink escape: " .. module_rel
          install_code = "path_escape"
        else
          install_problem = "module entry is missing in the installed copy: " .. module_rel
          install_code = "missing_module"
          install_hint = "Commit the module entry file " .. module_rel .. " and retry."
        end
      elseif not M.path_inside(M.realpath(module_path) or module_path, root_real) then
        install_problem = "module entry resolves outside the expected plugin root: " .. module_rel
        install_code = "path_escape"
      end
      if not install_problem and global_ctx.kind == "plugin" then
        local entry_rel = "plugin/" .. global_ctx.namespace .. ".lua"
        local entry_path = target_root .. "/" .. entry_rel
        if M.lstat_type(entry_path) ~= "file" then
          if M.lstat_type(entry_path) == "link" then
            install_problem = "plugin entry is a symlink escape: " .. entry_rel
            install_code = "path_escape"
          else
            install_problem = "plugin entry is missing in the installed copy: " .. entry_rel
            install_code = "missing_entry"
            install_hint = "Commit the plugin entry file " .. entry_rel .. " and retry."
          end
        elseif not M.path_inside(M.realpath(entry_path) or entry_path, root_real) then
          install_problem = "plugin entry resolves outside the expected plugin root: " .. entry_rel
          install_code = "path_escape"
        end
      end
    end
    if not install_problem and global_ctx.template == "tui" then
      if morph_state and morph_state.source == "local" then
        local morph_root = morph_state.dir
        if
          not M.is_file(morph_root .. "/lua/morph.lua")
          and not M.is_file(morph_root .. "/lua/morph/init.lua")
        then
          install_problem = "local morph.nvim dependency is missing lua/morph.lua"
          install_code = "morph_invalid"
          install_hint = "Pass --morph-path pointing to a morph.nvim v0.2.4 checkout."
        end
      else
        local morph_dir = manager_root .. "/morph.nvim"
        if
          M.lstat_type(morph_dir) ~= "directory" or not M.is_file(morph_dir .. "/lua/morph.lua")
        then
          install_problem = "morph.nvim v0.2.4 dependency was not installed"
          install_code = "morph_invalid"
          install_hint =
            "Provide --morph-path with a local morph.nvim v0.2.4 copy or allow network access to install the pinned dependency."
        else
          local tags = M.run({ "git", "-C", morph_dir, "tag", "--points-at", "HEAD" }, {
            cwd = combo.tmpdir,
            env = combo.env,
            logs_dir = combo.logs,
            timeout_ms = 15000,
            tag = "morph-tag",
          })
          if tags.ok and not M.trim(tags.stdout):find(M.MORPH_TAG, 1, true) then
            install_problem = "morph.nvim dependency is not pinned to " .. M.MORPH_TAG
            install_code = "morph_invalid"
            install_hint = "Pin morph.nvim to tag " .. M.MORPH_TAG .. " in the manager declaration."
          end
        end
      end
    end
    if install_problem then
      fail_stage(
        "install",
        install_started,
        "failed",
        install_code,
        install_problem,
        install_hint,
        {
          stdout_tail = M.tail(install_run.stdout, 800),
          stderr_tail = M.tail(install_run.stderr, 800),
          actual_commit = actual_commit,
          expected_commit = expected_commit or JNULL,
        }
      )
    else
      install_ok = true
      M.append_stage(
        result,
        "install",
        "passed",
        M.now_ms() - install_started,
        JNULL,
        "plugin manager installed the declared source",
        {
          actual_commit = actual_commit,
          expected_commit = expected_commit or JNULL,
          managed_root_independent = opts.source ~= "local",
          source = opts.source,
          morph = morph_state and morph_state.source or "none",
        }
      )
    end
  end

  -- startup ---------------------------------------------------------------
  if not stop_reason and install_ok then
    local startup_started = M.now_ms()
    local probe_path = combo.artifacts .. "/startup-probe.lua"
    local report_path = combo.artifacts .. "/startup-report.json"
    local ok_probe, probe_err = M.fs_write(
      probe_path,
      M.probe_source(
        "startup",
        report_path,
        combo.init_error,
        global_ctx.namespace,
        global_ctx.command_name
      )
    )
    if not ok_probe then
      fail_stage(
        "startup",
        startup_started,
        "failed",
        "startup_failed",
        "cannot write startup probe: " .. tostring(probe_err),
        "Check temporary directory permissions.",
        {}
      )
    else
      M.clear_init_error(combo)
      local startup_run = M.run({
        nvim_bin,
        "--headless",
        "-u",
        combo.run_init,
        "-i",
        "NONE",
        "--cmd",
        "set noswapfile",
        "-l",
        probe_path,
      }, {
        cwd = combo.tmpdir,
        env = combo.env,
        logs_dir = combo.logs,
        timeout_ms = timeout_ms,
        tag = "startup-probe",
      })
      local startup_report = nil
      local raw_report = M.fs_read(report_path)
      if raw_report then
        local ok_decode, decoded = pcall(vim.json.decode, raw_report)
        if ok_decode and type(decoded) == "table" then
          startup_report = decoded
        end
      end
      local startup_problem = nil
      local startup_code = "startup_failed"
      local startup_hint = "Inspect the startup probe output and the plugin's init/config code."
      if startup_run.timed_out then
        startup_problem =
          string.format("fresh process startup timed out after %.1fs", opts.timeout_seconds)
        startup_code = "process_timeout"
        startup_hint = "Increase --timeout or check whether plugin startup hangs."
      elseif startup_run.failure_kind then
        startup_problem = "failed to launch Neovim for startup check: "
          .. tostring(startup_run.failure or startup_run.stderr)
      elseif not startup_report then
        startup_problem = "startup probe did not produce a valid report"
          .. (
            startup_run.returncode ~= 0 and (" (exit " .. tostring(startup_run.returncode) .. ")")
            or ""
          )
        startup_hint = "Inspect stderr for configuration or plugin startup errors."
      elseif startup_report.runner_error then
        startup_problem = "startup probe error: " .. tostring(startup_report.runner_error)
      elseif startup_report.has_init_error then
        startup_problem = "plugin configuration failed during startup: "
          .. M.tail(startup_report.init_error_text, 600)
        startup_code = "config_error"
        startup_hint = "Fix the plugin setup/configuration error reported by Neovim at startup."
      elseif global_ctx.kind == "plugin" and not startup_report.command_exists then
        startup_problem = "command :"
          .. global_ctx.command_name
          .. " is not registered after startup"
        startup_code = "startup_command_missing"
        startup_hint = "Ensure plugin/"
          .. global_ctx.namespace
          .. ".lua registers :"
          .. global_ctx.command_name
          .. " and the manager loads the plugin entry."
      elseif global_ctx.kind == "library" and startup_report.command_exists then
        startup_problem = "library template unexpectedly registered command :"
          .. global_ctx.command_name
        startup_code = "startup_unexpected_command"
        startup_hint = "Library templates must not include plugin/ command entries."
      elseif
        (manager == "lazy" or global_ctx.kind == "library") and startup_report.module_loaded
      then
        startup_problem = "module was required before first use at startup"
        startup_code = "startup_eager_load"
        startup_hint =
          "Do not require the module before first use; lazy.nvim loading must be verified through the declared command/opts."
      end
      if not startup_problem and startup_report and type(startup_report.rtp) == "table" then
        local parent_home = global_ctx.parent_home
        if parent_home and parent_home ~= "" then
          local forbidden = {
            vim.fs.normalize(parent_home .. "/.local/share/nvim/site"),
            vim.fs.normalize(parent_home .. "/.config/nvim"),
          }
          for _, entry in ipairs(startup_report.rtp) do
            for _, prefix in ipairs(forbidden) do
              if M.path_inside(vim.fs.normalize(entry), prefix) then
                startup_problem = "runtimepath leaked inherited user configuration: "
                  .. tostring(entry)
                startup_code = "rtp_isolation"
                startup_hint =
                  "Start from an isolated HOME/XDG environment without inherited runtimepath entries."
                break
              end
            end
            if startup_problem then
              break
            end
          end
        end
      end
      if startup_problem then
        fail_stage(
          "startup",
          startup_started,
          "failed",
          startup_code,
          startup_problem,
          startup_hint,
          {
            stdout_tail = M.tail(startup_run.stdout, 800),
            stderr_tail = M.tail(startup_run.stderr, 800),
            report = startup_report or vim.empty_dict(),
          }
        )
      else
        M.append_stage(
          result,
          "startup",
          "passed",
          M.now_ms() - startup_started,
          JNULL,
          "fresh process started with the isolated manager configuration",
          {
            nvim_version = startup_report.version,
            command_exists = startup_report.command_exists,
            module_loaded = startup_report.module_loaded,
            rtp_entries = type(startup_report.rtp) == "table" and #startup_report.rtp or 0,
          }
        )
      end
    end
  end

  -- feature assertions ----------------------------------------------------
  if not stop_reason and install_ok then
    local feature_path = (target_root_real or target_root) .. "/scripts/verify/feature.lua"
    local feature_rel = "scripts/verify/feature.lua"
    local feature_kind = M.lstat_type(feature_path)
    local first_feature_stage = feature_names[1]
    if feature_kind ~= "file" then
      local reason
      if feature_kind == "link" then
        reason = "feature assertion script is a symlink escape: " .. feature_rel
      else
        reason = "feature assertion script is missing in the installed copy: " .. feature_rel
      end
      fail_stage(
        first_feature_stage,
        M.now_ms(),
        "failed",
        feature_kind == "link" and "path_escape" or "feature_script_missing",
        reason,
        "Keep scripts/verify/feature.lua in the repository and installed copy; run `nvim-forge init` to restore missing verification scripts.",
        {}
      )
    else
      local driver_path = combo.config .. "/feature-driver.lua"
      local context_path = combo.config .. "/feature-context.json"
      local feature_report_path = combo.artifacts .. "/feature-report.json"
      local ok_driver, driver_err = M.fs_write(driver_path, M.feature_driver_source())
      local context = {
        template = global_ctx.template,
        namespace = global_ctx.namespace,
        project_name = global_ctx.project_name,
        command_name = global_ctx.command_name,
        command = global_ctx.kind == "plugin" and global_ctx.command_name or JNULL,
        version = global_ctx.version,
        kind = global_ctx.kind,
        options = global_ctx.options or vim.empty_dict(),
        target_root = target_root_real or target_root,
        manager = manager,
        source = opts.source,
        commit = result.commit,
        morph = morph_state and morph_state.source or JNULL,
        expected_commit = expected_commit or JNULL,
        parent_home = global_ctx.parent_home or JNULL,
      }
      local ok_context, context_err
      if ok_driver then
        ok_context, context_err = M.fs_write(context_path, vim.json.encode(context))
      else
        ok_context, context_err = false, driver_err
      end
      local feature_started = M.now_ms()
      if not ok_context then
        fail_stage(
          first_feature_stage,
          feature_started,
          "failed",
          "feature_failed",
          "cannot prepare feature assertion driver: " .. tostring(context_err),
          "Check temporary directory permissions.",
          {}
        )
      else
        pcall(vim.fn.delete, feature_report_path, "rf")
        M.clear_init_error(combo)
        local feature_env = {}
        for key, value in pairs(combo.env) do
          feature_env[key] = value
        end
        feature_env.NVIM_FORGE_VERIFY_CONTEXT = context_path
        feature_env.NVIM_FORGE_VERIFY_FEATURE_SCRIPT = feature_path
        feature_env.NVIM_FORGE_VERIFY_FEATURE_REPORT = feature_report_path
        local feature_run = M.run({
          nvim_bin,
          "--headless",
          "-u",
          combo.run_init,
          "-i",
          "NONE",
          "--cmd",
          "set noswapfile",
          "-l",
          driver_path,
        }, {
          cwd = combo.tmpdir,
          env = feature_env,
          logs_dir = combo.logs,
          timeout_ms = timeout_ms,
          tag = "feature-assertions",
        })
        local feature_report = nil
        local feature_report_error = nil
        local raw_feature_report = M.fs_read(feature_report_path)
        if raw_feature_report then
          local ok_decode, decoded = pcall(vim.json.decode, raw_feature_report)
          if ok_decode and type(decoded) == "table" and type(decoded.stages) == "table" then
            feature_report = decoded
          else
            feature_report_error = "feature report is not valid JSON"
          end
        else
          feature_report_error = "feature report file was not created"
        end
        local init_error_text = M.read_init_error(combo)
        if init_error_text then
          local first_started = feature_started
          local reason = "plugin configuration failed in the feature process: "
            .. M.tail(init_error_text, 600)
          M.append_stage(
            result,
            first_feature_stage,
            "failed",
            M.now_ms() - first_started,
            reason,
            reason,
            {}
          )
          M.add_diag(
            result,
            "error",
            "config_error",
            reason,
            "Fix the plugin setup/configuration error reported during the fresh process run."
          )
          stop_reason = stop_reason or reason
        else
          local reported = {}
          if feature_report then
            for _, item in ipairs(feature_report.stages) do
              if type(item) == "table" and type(item.name) == "string" then
                reported[item.name] = item
              end
            end
          end
          local failed_stage = nil
          for _, name in ipairs(feature_names) do
            if failed_stage then
              M.append_stage(
                result,
                name,
                "skipped",
                0,
                "previous stage failed: " .. failed_stage,
                "skipped",
                vim.empty_dict()
              )
            else
              local item = reported[name]
              if item then
                local status = item.status
                if status == "passed" then
                  M.append_stage(
                    result,
                    name,
                    "passed",
                    item.duration_ms or 0,
                    JNULL,
                    "",
                    type(item.evidence) == "table" and item.evidence or vim.empty_dict()
                  )
                elseif status == "failed" then
                  local reason = tostring(item.reason or (name .. " assertion failed"))
                  if #reason > 2000 then
                    reason = reason:sub(1, 2000) .. "..."
                  end
                  M.append_stage(
                    result,
                    name,
                    "failed",
                    item.duration_ms or 0,
                    reason,
                    reason,
                    type(item.evidence) == "table" and item.evidence or vim.empty_dict()
                  )
                  M.add_diag(
                    result,
                    "error",
                    "stage_" .. name .. "_failed",
                    reason,
                    "Update the verified plugin behavior or scripts/verify/feature.lua assertions."
                  )
                  failed_stage = name
                  stop_reason = stop_reason or reason
                elseif status == "skipped" then
                  local reason = tostring(item.reason or "previous stage failed")
                  M.append_stage(result, name, "skipped", 0, reason, "skipped", vim.empty_dict())
                  failed_stage = name
                  stop_reason = stop_reason or reason
                else
                  local reason = "feature stage "
                    .. name
                    .. " reported invalid status: "
                    .. tostring(status)
                  M.append_stage(result, name, "failed", 0, reason, reason, vim.empty_dict())
                  M.add_diag(
                    result,
                    "error",
                    "feature_report_invalid",
                    reason,
                    "Fix scripts/verify/feature.lua or the verification driver."
                  )
                  failed_stage = name
                  stop_reason = stop_reason or reason
                end
              else
                local reason
                local code = "stage_" .. name .. "_failed"
                if feature_run.timed_out then
                  reason = string.format(
                    "feature process timed out after %.1fs during stage %s",
                    opts.timeout_seconds,
                    name
                  )
                  code = "process_timeout"
                elseif feature_run.failure_kind then
                  reason = "failed to launch Neovim for feature assertions: "
                    .. tostring(feature_run.failure or feature_run.stderr)
                elseif feature_report == nil then
                  reason = (feature_report_error or "feature runner failed")
                    .. (
                      (feature_run.returncode ~= 0)
                        and (" (exit " .. tostring(feature_run.returncode) .. ")")
                      or ""
                    )
                elseif feature_report.error ~= nil and feature_report.error ~= JNULL then
                  reason = "feature runner error: " .. tostring(feature_report.error)
                elseif feature_run.returncode ~= 0 then
                  reason = "feature runner exited with code "
                    .. tostring(feature_run.returncode)
                    .. " without reporting required stage "
                    .. name
                else
                  reason = "required stage " .. name .. " is missing from the feature report"
                  code = "feature_report_incomplete"
                end
                if #reason > 2000 then
                  reason = reason:sub(1, 2000) .. "..."
                end
                M.append_stage(
                  result,
                  name,
                  "failed",
                  feature_run.duration_ms or 0,
                  reason,
                  reason,
                  {
                    stdout_tail = M.tail(feature_run.stdout, 800),
                    stderr_tail = M.tail(feature_run.stderr, 800),
                  }
                )
                M.add_diag(
                  result,
                  "error",
                  code,
                  reason,
                  "Inspect scripts/verify/feature.lua and the plugin's first-use behavior; logs are on stderr of the verification run."
                )
                failed_stage = name
                stop_reason = stop_reason or reason
              end
            end
          end
          if
            not failed_stage
            and (
              feature_run.timed_out
              or feature_run.returncode ~= 0
              or (feature_report and feature_report.error ~= nil and feature_report.error ~= JNULL)
            )
          then
            local last_name = feature_names[#feature_names]
            local reason
            if feature_run.timed_out then
              reason = "feature process did not exit after all assertions (timed out)"
            elseif feature_run.returncode ~= 0 then
              reason = "feature process exited with code "
                .. tostring(feature_run.returncode)
                .. " after assertions"
            else
              reason = "feature runner reported an error after assertions: "
                .. tostring(feature_report.error)
            end
            local last_stage = M.find_stage(result, last_name)
            if last_stage and last_stage.status == "passed" then
              last_stage.status = "failed"
              last_stage.reason = reason
              last_stage.message = reason
            end
            M.add_diag(
              result,
              "error",
              feature_run.timed_out and "process_timeout" or "stage_feature_failed",
              reason,
              "Ensure the feature assertions and cleanup finish cleanly and let Neovim exit."
            )
            stop_reason = stop_reason or reason
          end
        end
      end
    end
  end

  -- uninstall -------------------------------------------------------------
  if not stop_reason and install_ok then
    local uninstall_started = M.now_ms()
    local digest_now = M.tree_digest(global_ctx.project_root, { [".git"] = true, [".lux"] = true })
    if digest_now ~= snapshot_before then
      fail_stage(
        "uninstall",
        uninstall_started,
        "failed",
        "source_modified",
        "project working tree changed during verification",
        "Verification must never modify the project; inspect plugin code or manager configuration for writes.",
        {}
      )
    elseif opts.source == "local" then
      local copied = M.lstat_type(manager_root .. "/verify-target")
      if copied ~= nil then
        managed_dir_removed = false
        cleanup_failure_reason = "local source unexpectedly created a managed copy"
        fail_stage(
          "uninstall",
          uninstall_started,
          "failed",
          "cleanup_failed",
          "local source unexpectedly created a managed copy under the manager root",
          "Local verification must only reference the working tree.",
          {}
        )
      else
        managed_dir_removed = JNULL
        M.append_stage(
          result,
          "uninstall",
          "passed",
          M.now_ms() - uninstall_started,
          JNULL,
          "local working-tree reference removed without manager cleanup",
          {
            mode = "reference_only",
            source_unchanged = true,
            original_intact = true,
          }
        )
      end
    else
      local managed_type = M.lstat_type(managed_dir)
      if managed_type == "directory" then
        local real_managed = M.realpath(managed_dir)
        local real_root = M.realpath(manager_root)
        if
          not real_managed
          or not real_root
          or not M.path_inside(real_managed, real_root)
          or M.path_inside(real_managed, global_ctx.project_root)
          or (mirror_dir and M.path_inside(real_managed, M.realpath(mirror_dir) or mirror_dir))
        then
          managed_dir_removed = false
          cleanup_failure_reason = "refusing manager cleanup for unsafe managed path"
          fail_stage(
            "uninstall",
            uninstall_started,
            "failed",
            "path_escape",
            "refusing manager cleanup for unsafe managed path",
            "Managed plugin directories must stay inside the dedicated temporary manager root.",
            {}
          )
        else
          M.clear_init_error(combo)
          local clean_cmd
          if manager == "lazy" then
            clean_cmd = {
              nvim_bin,
              "--headless",
              "-u",
              combo.uninstall_init,
              "-i",
              "NONE",
              "--cmd",
              "set noswapfile",
              "-c",
              "Lazy! clean",
              "-c",
              "qa!",
            }
          else
            clean_cmd = {
              nvim_bin,
              "--headless",
              "-u",
              combo.uninstall_init,
              "-i",
              "NONE",
              "--cmd",
              "set noswapfile",
              "-c",
              "PlugClean!",
              "-c",
              "qa!",
            }
          end
          local clean_run = M.run(clean_cmd, {
            cwd = combo.tmpdir,
            env = combo.env,
            logs_dir = combo.logs,
            timeout_ms = timeout_ms,
            tag = "manager-clean",
          })
          local still_exists = M.lstat_type(managed_dir) ~= nil
          managed_dir_removed = not still_exists
          local sentinel_dir = manager_root .. "/verify-sentinel"
          local sentinel_present = M.is_file(sentinel_dir .. "/lua/verify_sentinel/init.lua")
          local clean_problem = nil
          local clean_code = "cleanup_failed"
          if clean_run.timed_out then
            clean_problem =
              string.format("manager cleanup timed out after %.1fs", opts.timeout_seconds)
            clean_code = "process_timeout"
          elseif clean_run.failure_kind then
            clean_problem = "failed to launch manager cleanup: "
              .. tostring(clean_run.failure or clean_run.stderr)
          elseif still_exists then
            clean_problem = "manager cleanup did not remove the managed plugin directory"
          elseif not sentinel_present then
            clean_problem = "manager cleanup removed the sentinel dependency"
          end
          local digest_after =
            M.tree_digest(global_ctx.project_root, { [".git"] = true, [".lux"] = true })
          if not clean_problem and digest_after ~= snapshot_before then
            clean_problem = "project working tree changed during manager cleanup"
            clean_code = "source_modified"
          end
          local init_error_after = M.read_init_error(combo)
          if not clean_problem and init_error_after then
            clean_problem = "uninstall configuration failed during manager cleanup: "
              .. M.tail(init_error_after, 600)
            clean_code = "config_error"
          end
          if clean_problem then
            cleanup_failure_reason = clean_problem
            fail_stage(
              "uninstall",
              uninstall_started,
              "failed",
              clean_code,
              clean_problem,
              "Inspect managed-root permissions and manager cleanup output; only this run's temporary root may be cleaned.",
              {
                stdout_tail = M.tail(clean_run.stdout, 800),
                stderr_tail = M.tail(clean_run.stderr, 800),
                managed_dir_removed = managed_dir_removed,
                sentinel_present = sentinel_present,
                actual_commit = actual_commit,
              }
            )
          else
            M.append_stage(
              result,
              "uninstall",
              "passed",
              M.now_ms() - uninstall_started,
              JNULL,
              "declarations removed and manager cleanup removed only the managed copy",
              {
                mode = "manager_clean",
                manager_command = manager == "lazy" and "Lazy! clean" or "PlugClean!",
                managed_dir_removed = true,
                sentinel_preserved = true,
                actual_commit = actual_commit,
                source_unchanged = true,
              }
            )
          end
        end
      else
        managed_dir_removed = false
        cleanup_failure_reason = "managed plugin directory disappeared before cleanup"
        fail_stage(
          "uninstall",
          uninstall_started,
          "failed",
          "cleanup_failed",
          "managed plugin directory is missing before cleanup",
          "The manager installation must exist before uninstall verification.",
          {}
        )
      end
    end
  end

  -- post-uninstall reverse check -----------------------------------------
  if not stop_reason and install_ok then
    local post_started = M.now_ms()
    local probe_path = combo.artifacts .. "/post-probe.lua"
    local report_path = combo.artifacts .. "/post-report.json"
    local ok_probe, probe_err = M.fs_write(
      probe_path,
      M.probe_source(
        "post_uninstall",
        report_path,
        combo.init_error,
        global_ctx.namespace,
        global_ctx.command_name
      )
    )
    if not ok_probe then
      fail_stage(
        "post_uninstall",
        post_started,
        "failed",
        "post_uninstall_failed",
        "cannot write post-uninstall probe: " .. tostring(probe_err),
        "Check temporary directory permissions.",
        {}
      )
    else
      M.clear_init_error(combo)
      local post_run = M.run({
        nvim_bin,
        "--headless",
        "-u",
        combo.uninstall_init,
        "-i",
        "NONE",
        "--cmd",
        "set noswapfile",
        "-l",
        probe_path,
      }, {
        cwd = combo.tmpdir,
        env = combo.env,
        logs_dir = combo.logs,
        timeout_ms = timeout_ms,
        tag = "post-uninstall",
      })
      local post_report = nil
      local raw_post_report = M.fs_read(report_path)
      if raw_post_report then
        local ok_decode, decoded = pcall(vim.json.decode, raw_post_report)
        if ok_decode and type(decoded) == "table" then
          post_report = decoded
        end
      end
      local post_problem = nil
      local post_code = "post_uninstall_failed"
      local post_hint =
        "Check that removing the declaration also removes the command/module from a fresh process."
      if post_run.timed_out then
        post_problem =
          string.format("post-uninstall process timed out after %.1fs", opts.timeout_seconds)
        post_code = "process_timeout"
      elseif post_run.failure_kind then
        post_problem = "failed to launch Neovim for post-uninstall check: "
          .. tostring(post_run.failure or post_run.stderr)
      elseif not post_report then
        post_problem = "post-uninstall probe did not produce a valid report"
        post_hint = "Inspect stderr for uninstall configuration or startup errors."
      elseif post_report.runner_error then
        post_problem = "post-uninstall probe error: " .. tostring(post_report.runner_error)
      elseif post_report.has_init_error then
        post_problem = "uninstall configuration failed during startup: "
          .. M.tail(post_report.init_error_text, 600)
        post_code = "config_error"
      elseif global_ctx.kind == "plugin" and post_report.command_exists then
        post_problem = "command :" .. global_ctx.command_name .. " still exists after uninstall"
      elseif global_ctx.kind == "library" and post_report.command_exists then
        post_problem = "unexpected command :"
          .. global_ctx.command_name
          .. " exists after uninstall"
      elseif post_report.module_loaded then
        post_problem = "module '" .. global_ctx.namespace .. "' is still loadable after uninstall"
      elseif (post_report.runtime_file_count or 0) ~= 0 then
        post_problem = "module runtime file still resolves after uninstall"
      elseif not post_report.sentinel_ok then
        post_problem = "sentinel dependency was not preserved after uninstall: "
          .. M.tail(post_report.sentinel_error or post_report.sentinel_value or "missing", 400)
      else
        local digest_after =
          M.tree_digest(global_ctx.project_root, { [".git"] = true, [".lux"] = true })
        if digest_after ~= snapshot_before then
          post_problem = "project working tree changed during verification"
          post_code = "source_modified"
        end
      end
      if post_problem then
        fail_stage("post_uninstall", post_started, "failed", post_code, post_problem, post_hint, {
          stdout_tail = M.tail(post_run.stdout, 800),
          stderr_tail = M.tail(post_run.stderr, 800),
          report = post_report or vim.empty_dict(),
        })
      else
        M.append_stage(
          result,
          "post_uninstall",
          "passed",
          M.now_ms() - post_started,
          JNULL,
          "fresh process confirmed command/module removal and sentinel preservation",
          {
            command_removed = not post_report.command_exists,
            module_unloadable = not post_report.module_loaded,
            sentinel_preserved = post_report.sentinel_ok,
            runtime_file_count = post_report.runtime_file_count or 0,
          }
        )
      end
    end
  end

  return finalize()
end

function M.create_sentinel(combo)
  local source_dir = combo.deps .. "/sentinel-src"
  local module_path = source_dir .. "/lua/verify_sentinel/init.lua"
  local ok_write, write_err = M.fs_write(module_path, 'return { value = "sentinel-ok" }\n')
  if not ok_write then
    return nil, "cannot write sentinel dependency: " .. tostring(write_err)
  end
  local commands = {
    { "git", "init", "-q", source_dir },
    { "git", "-C", source_dir, "add", "-A" },
    {
      "git",
      "-C",
      source_dir,
      "-c",
      "user.name=nvim-forge verify",
      "-c",
      "user.email=verify@example.invalid",
      "commit",
      "-qm",
      "verify sentinel",
    },
  }
  for _, cmd in ipairs(commands) do
    local result = M.run(cmd, {
      cwd = combo.tmpdir,
      env = combo.env,
      logs_dir = combo.logs,
      timeout_ms = 30000,
      tag = "sentinel-setup",
    })
    if not result.ok then
      return nil,
        "sentinel repository setup failed: " .. M.tail(result.stderr or result.stdout, 500)
    end
  end
  combo.sentinel_git = combo.mirror .. "/sentinel.git"
  local clone = M.run(
    { "git", "clone", "--bare", "--quiet", "--no-hardlinks", source_dir, combo.sentinel_git },
    {
      cwd = combo.tmpdir,
      env = combo.env,
      logs_dir = combo.logs,
      timeout_ms = 30000,
      tag = "sentinel-mirror",
    }
  )
  if not clone.ok or not M.is_dir(combo.sentinel_git) then
    return nil, "sentinel mirror setup failed: " .. M.tail(clone.stderr or clone.stdout, 500)
  end
  return true, nil
end

function M.run_verification(ctx, opts)
  local started = M.now_ms()
  ctx.timeout_ms = math.floor(opts.timeout_seconds * 1000)
  local manager_results = {}
  for _, manager in ipairs(M.selected_managers(opts.manager)) do
    manager_results[#manager_results + 1] = M.verify_manager(ctx, manager, opts)
  end
  local top_diagnostics = {}
  for _, manager_result in ipairs(manager_results) do
    for _, item in ipairs(manager_result.diagnostics) do
      top_diagnostics[#top_diagnostics + 1] = {
        level = item.level,
        code = item.code,
        message = "[" .. manager_result.manager .. "] " .. item.message,
        hint = item.hint,
      }
    end
  end
  local cleanup = {
    status = "skipped",
    reason = JNULL,
    residual = {},
    temp_root_removed = JNULL,
    managed_dir_removed = JNULL,
  }
  local cleanup_failed = false
  local cleanup_passed = false
  local cleanup_reasons = {}
  local any_temp_known = false
  local all_temp_removed = true
  local any_managed_known = false
  local all_managed_removed = true
  for _, manager_result in ipairs(manager_results) do
    local status = manager_result.cleanup.status
    if status == "failed" then
      cleanup_failed = true
      if manager_result.cleanup.reason ~= JNULL then
        cleanup_reasons[#cleanup_reasons + 1] = "["
          .. manager_result.manager
          .. "] "
          .. tostring(manager_result.cleanup.reason)
      end
    elseif status == "passed" then
      cleanup_passed = true
    elseif manager_result.cleanup.reason ~= JNULL then
      cleanup_reasons[#cleanup_reasons + 1] = "["
        .. manager_result.manager
        .. "] "
        .. tostring(manager_result.cleanup.reason)
    end
    if type(manager_result.cleanup.temp_root_removed) == "boolean" then
      any_temp_known = true
      if not manager_result.cleanup.temp_root_removed then
        all_temp_removed = false
      end
    end
    if type(manager_result.cleanup.managed_dir_removed) == "boolean" then
      any_managed_known = true
      if not manager_result.cleanup.managed_dir_removed then
        all_managed_removed = false
      end
    end
    for _, residual in ipairs(manager_result.cleanup.residual or {}) do
      cleanup.residual[#cleanup.residual + 1] = residual
    end
  end
  if any_temp_known then
    cleanup.temp_root_removed = all_temp_removed
  end
  if any_managed_known then
    cleanup.managed_dir_removed = all_managed_removed
  end
  if cleanup_failed then
    cleanup.status = "failed"
    cleanup.reason = table.concat(cleanup_reasons, "; ")
  elseif cleanup_passed then
    cleanup.status = "passed"
  else
    cleanup.status = "skipped"
    cleanup.reason = table.concat(cleanup_reasons, "; ")
    if cleanup.reason == "" then
      cleanup.reason = JNULL
    end
  end
  local has_failed = false
  local has_blocked = false
  for _, manager_result in ipairs(manager_results) do
    if manager_result.status == "failed" then
      has_failed = true
    elseif manager_result.status == "blocked" then
      has_blocked = true
    elseif manager_result.status ~= "passed" then
      has_failed = true
    end
  end
  local status = "passed"
  if has_failed then
    status = "failed"
  elseif has_blocked then
    status = "blocked"
  end
  local version = vim.version()
  local neovim_version = string.format("%d.%d.%d", version.major, version.minor, version.patch)
  if version.prerelease and version.prerelease ~= "" then
    neovim_version = neovim_version .. "-" .. version.prerelease
  end
  return {
    schema_version = M.SCHEMA_VERSION,
    template = ctx.template,
    namespace = ctx.namespace,
    project_name = ctx.project_name,
    neovim_version = neovim_version,
    source = opts.source,
    requested_manager = opts.manager,
    manager = opts.manager,
    status = status,
    duration_ms = M.now_ms() - started,
    managers = manager_results,
    diagnostics = top_diagnostics,
    cleanup = cleanup,
  }
end

function M.exit_code_for_report(report)
  if not report or type(report) ~= "table" or type(report.managers) ~= "table" then
    return 1
  end
  local has_failed = false
  local has_blocked = false
  for _, manager_result in ipairs(report.managers) do
    if manager_result.status == "failed" then
      has_failed = true
    elseif manager_result.status == "blocked" or manager_result.status == "skipped" then
      has_blocked = true
    elseif manager_result.status ~= "passed" then
      has_failed = true
    end
    if manager_result.cleanup and manager_result.cleanup.status == "failed" then
      has_failed = true
    end
  end
  if report.cleanup and report.cleanup.status == "failed" then
    has_failed = true
  end
  if has_failed then
    return 4
  end
  if has_blocked then
    return 3
  end
  if report.status == "passed" then
    return 0
  end
  if report.status == "blocked" then
    return 3
  end
  return 4
end

function M.evaluate_release_evidence(reports, expected_commit)
  local problems = {}
  local manager_summary = {}
  local seen = {}
  local template_seen = nil
  local required_plugin = M.STAGES.plugin
  local required_library = M.STAGES.library
  local function add_problem(text)
    problems[#problems + 1] = text
  end
  for index, entry in ipairs(reports) do
    local report = entry.report
    if not report then
      add_problem(
        "report " .. tostring(index) .. " is invalid: " .. tostring(entry.error or "not valid JSON")
      )
    else
      if report.schema_version ~= M.SCHEMA_VERSION then
        add_problem("report " .. tostring(index) .. " has unsupported schema_version")
      end
      if report.source ~= "git" then
        add_problem(
          "report " .. tostring(index) .. " source is " .. tostring(report.source) .. ", not git"
        )
      end
      if report.status ~= "passed" then
        add_problem("report " .. tostring(index) .. " status is " .. tostring(report.status))
      end
      if report.cleanup and report.cleanup.status ~= "passed" then
        add_problem(
          "report " .. tostring(index) .. " cleanup status is " .. tostring(report.cleanup.status)
        )
      end
      if template_seen == nil then
        template_seen = report.template
      elseif template_seen ~= report.template then
        add_problem(
          "reports disagree on template: "
            .. tostring(template_seen)
            .. " vs "
            .. tostring(report.template)
        )
      end
      local required_stages = report.template == "library" and required_library or required_plugin
      local managers = type(report.managers) == "table" and report.managers or {}
      for _, manager_result in ipairs(managers) do
        local name = tostring(manager_result.manager or "unknown")
        if name ~= "lazy" and name ~= "vim-plug" then
          add_problem("report " .. tostring(index) .. " contains unknown manager " .. name)
        elseif seen[name] then
          add_problem("duplicate manager result for " .. name)
        else
          seen[name] = true
          local raw_commit = manager_result.commit
          local commit = ""
          if raw_commit ~= nil and raw_commit ~= JNULL then
            commit = tostring(raw_commit):lower()
          end
          if commit ~= expected_commit then
            add_problem(
              "manager "
                .. name
                .. " commit "
                .. (commit == "" and "(missing)" or commit)
                .. " does not match expected candidate commit "
                .. expected_commit
            )
          end
          if manager_result.source ~= "git" then
            add_problem(
              "manager " .. name .. " source is " .. tostring(manager_result.source) .. ", not git"
            )
          end
          if manager_result.status ~= "passed" then
            add_problem("manager " .. name .. " status is " .. tostring(manager_result.status))
          end
          if not manager_result.cleanup or manager_result.cleanup.status ~= "passed" then
            add_problem(
              "manager "
                .. name
                .. " cleanup status is "
                .. tostring(manager_result.cleanup and manager_result.cleanup.status or "missing")
            )
          end
          local stages = {}
          for _, stage in ipairs(manager_result.stages or {}) do
            if type(stage) == "table" and type(stage.name) == "string" then
              stages[stage.name] = stage
            end
          end
          for _, stage_name in ipairs(required_stages) do
            local stage = stages[stage_name]
            if not stage then
              add_problem("manager " .. name .. " is missing required stage " .. stage_name)
            elseif stage.status ~= "passed" then
              add_problem(
                "manager "
                  .. name
                  .. " stage "
                  .. stage_name
                  .. " status is "
                  .. tostring(stage.status)
              )
            end
          end
          manager_summary[#manager_summary + 1] = {
            manager = name,
            commit = commit,
            status = manager_result.status,
            cleanup = manager_result.cleanup and manager_result.cleanup.status or JNULL,
            source = manager_result.source,
          }
        end
      end
    end
  end
  for _, required_name in ipairs({ "lazy", "vim-plug" }) do
    if not seen[required_name] then
      add_problem("missing manager result for " .. required_name)
    end
  end
  table.sort(manager_summary, function(a, b)
    return a.manager < b.manager
  end)
  return {
    schema_version = M.EVIDENCE_SCHEMA_VERSION,
    status = #problems == 0 and "passed" or "failed",
    expected_commit = expected_commit,
    template = template_seen or JNULL,
    managers = manager_summary,
    problems = problems,
  }
end

return M
