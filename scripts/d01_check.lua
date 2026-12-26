-- D01 consumer check for lazy.nvim and vim-plug without the development tree.
-- Usage:
--   nvim -l scripts/d01_check.lua --lazy-path DIR --plug-path FILE [--json]
local source = debug.getinfo(1, "S").source
if source:sub(1, 1) == "@" then
  source = source:sub(2)
end
local script_path = vim.fn.fnamemodify(source, ":p")
local root = vim.fn.fnamemodify(script_path, ":h:h")
local nvim = vim.v.progpath

local opts = { lazy_path = nil, plug_path = nil }
local argv = {}
for _, value in ipairs(arg or {}) do
  argv[#argv + 1] = value
end
local index = 1
while index <= #argv do
  local value = argv[index]
  if value == "--lazy-path" then
    index = index + 1
    opts.lazy_path = argv[index]
  elseif value == "--plug-path" then
    index = index + 1
    opts.plug_path = argv[index]
  elseif value == "--json" then
    -- always JSON on stdout
  else
    io.stderr:write("d01: unknown argument " .. tostring(value) .. "\n")
    os.exit(2)
  end
  index = index + 1
end
if not opts.lazy_path or not opts.plug_path then
  io.stderr:write("d01: --lazy-path and --plug-path are required\n")
  os.exit(2)
end
opts.lazy_path = vim.fn.fnamemodify(opts.lazy_path, ":p"):gsub("/$", "")
opts.plug_path = vim.fn.fnamemodify(opts.plug_path, ":p")

local function copy_dir(from, to)
  vim.fn.mkdir(to, "p")
  local result = vim.fn.system({ "cp", "-R", from .. "/.", to .. "/" })
  if vim.v.shell_error ~= 0 then
    error("copy failed: " .. tostring(result))
  end
end

local function read(path)
  local handle = io.open(path, "rb")
  if not handle then
    return nil
  end
  local content = handle:read("*a")
  handle:close()
  return content
end

local function write(path, content)
  vim.fn.mkdir(vim.fn.fnamemodify(path, ":h"), "p")
  local handle = assert(io.open(path, "wb"))
  handle:write(content)
  handle:close()
end

local base = vim.fn.tempname()
vim.fn.mkdir(base, "p")
local plugin_source = base .. "/plugin-source"
copy_dir(root .. "/lua", plugin_source .. "/lua")
copy_dir(root .. "/plugin", plugin_source .. "/plugin")
if vim.fn.isdirectory(root .. "/doc") == 1 then
  copy_dir(root .. "/doc", plugin_source .. "/doc")
end

local function make_env(extra)
  local env = {
    HOME = base .. "/home",
    XDG_CONFIG_HOME = base .. "/home/.config",
    XDG_DATA_HOME = base .. "/home/.local/share",
    XDG_STATE_HOME = base .. "/home/.local/state",
    XDG_CACHE_HOME = base .. "/home/.cache",
    PATH = "/usr/bin:/bin",
    LANG = "C.UTF-8",
    TERM = "xterm-256color",
  }
  for _, key in ipairs({ "TMPDIR", "TEMP", "TMP", "SSL_CERT_FILE", "SSL_CERT_DIR" }) do
    if vim.env[key] then
      env[key] = vim.env[key]
    end
  end
  for key, value in pairs(extra or {}) do
    env[key] = value
  end
  return env
end

local function run(cmd, cwd, env, timeout_ms)
  local result =
    vim.system(cmd, { cwd = cwd, env = env, text = true, timeout = timeout_ms or 60000 }):wait()
  return {
    code = result.code,
    stdout = result.stdout or "",
    stderr = result.stderr or "",
  }
end

local function rocks_path()
  return base .. "/home/.local/share/nvim/luarocks"
end

local function rocks_lua_path()
  return rocks_path() .. "/share/lua/5.1/?.lua"
end

local function manager_init(manager, include_plugin, use_rocks)
  local lines = {}
  if use_rocks then
    lines[#lines + 1] = "package.path = "
      .. string.format("%q", rocks_lua_path())
      .. " .. ';' .. package.path"
  end
  if manager == "lazy" then
    lines[#lines + 1] = "vim.opt.rtp:prepend(" .. string.format("%q", opts.lazy_path) .. ")"
    local spec = include_plugin
        and string.format("{ dir = %q, main = 'nvim_cockpit', lazy = false },", plugin_source)
      or ""
    lines[#lines + 1] = ("require('lazy').setup({ %s }, { root = %q, lockfile = %q, local_spec = false, install = { missing = false }, checker = { enabled = false, frequency = 0 }, change_detection = { enabled = false }, rocks = { enabled = false }, pkg = { enabled = false }, git = { timeout = 10 }, performance = { cache = { enabled = false } } })"):format(
      spec,
      base .. "/lazy-root",
      base .. "/lazy-lock.json"
    )
  else
    local plug_rtp = base .. "/plugrtp"
    lines[#lines + 1] = "vim.opt.runtimepath:prepend(" .. string.format("%q", plug_rtp) .. ")"
    lines[#lines + 1] = "vim.fn['plug#begin'](" .. string.format("%q", base .. "/plugged") .. ")"
    if include_plugin then
      lines[#lines + 1] = "vim.fn['plug#']("
        .. string.format("%q", plugin_source)
        .. ", { as = 'nvim-cockpit' })"
    end
    lines[#lines + 1] = "vim.fn['plug#end']()"
  end
  return table.concat(lines, "\n") .. "\n"
end

local missing_script = base .. "/missing-check.lua"
write(
  missing_script,
  [[
local out = {}
local commands = vim.api.nvim_get_commands({})
out.commands = {
  NvimCockpitStatus = commands.NvimCockpitStatus ~= nil,
  Cockpit = commands.Cockpit ~= nil,
}
local ok, cockpit = pcall(require, "nvim_cockpit")
out.module_loaded = ok
if ok then
  local status = cockpit.status()
  out.rx_available = status.dependencies.rxlua.available
  out.rx_hint = status.dependencies.rxlua.hint
  local dispose, err = cockpit.events.subscribe(function() end)
  out.subscribe_ok = dispose ~= nil
  out.subscribe_error = tostring(err)
  local notes = {}
  local original = vim.notify
  vim.notify = function(message)
    notes[#notes + 1] = tostring(message)
  end
  local show_ok, show_err = pcall(cockpit.show)
  vim.notify = original
  out.show_ok = show_ok
  if not show_ok then
    out.show_error = tostring(show_err)
  end
  out.show_message = notes[1]
  pcall(vim.cmd, "checkhealth nvim_cockpit")
  local health_text = ""
  local deadline = vim.uv.hrtime() + 1000 * 1000000
  while vim.uv.hrtime() < deadline do
    health_text = table.concat(vim.api.nvim_buf_get_lines(0, 0, -1, false), "\n")
    if health_text:find("module 'nvim_cockpit' loads", 1, true) ~= nil
      or health_text:find("ERROR", 1, true) ~= nil
      or health_text:find("RxLua (rx)", 1, true) ~= nil
    then
      break
    end
    vim.wait(20)
  end
  out.health_version_ok = health_text:find("Neovim >= 0.13.0 is supported", 1, true) ~= nil
  out.health_rx_warning = health_text:find("RxLua (rx) is not available", 1, true) ~= nil
  out.health_has_error = health_text:find("ERROR", 1, true) ~= nil
end
out.rx_searchpath = package.searchpath("rx", package.path)
out.lux_on_path = tostring(package.path):find(".lux", 1, true) ~= nil
print("D01_RESULT:" .. vim.json.encode(out))
]]
)

local installed_script = base .. "/installed-check.lua"
write(
  installed_script,
  [[
local out = {}
local commands = vim.api.nvim_get_commands({})
out.commands = {
  NvimCockpitStatus = commands.NvimCockpitStatus ~= nil,
  Cockpit = commands.Cockpit ~= nil,
}
local ok, cockpit = pcall(require, "nvim_cockpit")
out.module_loaded = ok
if ok then
  local status = cockpit.status()
  out.rx_available = status.dependencies.rxlua.available
  out.prefix = status.config.prefix
  out.rx_searchpath = package.searchpath("rx", package.path)
  out.plugin_init = vim.api.nvim_get_runtime_file("lua/nvim_cockpit/init.lua", false)[1]
  local received = {}
  local dispose, err = cockpit.events.subscribe(function(event)
    if event.kind == "d01.stream" then
      received[#received + 1] = event.details.count
    end
  end)
  out.subscribe_ok = dispose ~= nil
  out.subscribe_error = err and tostring(err) or nil
  if dispose then
    local emit_ok, emit_err = pcall(cockpit.events.emit, {
      kind = "d01.stream",
      target = "demo_panel",
      details = { count = 42, module = "demo_panel" },
    })
    out.emit_ok = emit_ok
    if not emit_ok then
      out.emit_error = tostring(emit_err)
    end
    local before = #received
    dispose()
    dispose()
    pcall(cockpit.events.emit, { kind = "d01.stream", details = { count = 43 } })
    out.received = received
    out.dispose_repeatable = before == 1 and #received == 1
    out.rx_loaded = package.loaded.rx ~= nil
  end
  local notes = {}
  local original = vim.notify
  vim.notify = function(message)
    notes[#notes + 1] = tostring(message)
  end
  vim.cmd("NvimCockpitStatus")
  vim.notify = original
  out.command_notification = notes[1]
end
out.rx_searchpath_value = out.rx_searchpath
out.lux_on_path = tostring(package.path):find(".lux", 1, true) ~= nil
out.env_path = vim.env.PATH
print("D01_RESULT:" .. vim.json.encode(out))
]]
)

local uninstall_script = base .. "/uninstall-check.lua"
write(
  uninstall_script,
  [[
local commands = vim.api.nvim_get_commands({})
local ok, err = pcall(require, "nvim_cockpit")
print("D01_RESULT:" .. vim.json.encode({
  NvimCockpitStatus = commands.NvimCockpitStatus ~= nil,
  Cockpit = commands.Cockpit ~= nil,
  module_loaded = ok,
  module_error = ok and "" or tostring(err),
}))
]]
)

local function parse_result(stdout)
  for line in stdout:gmatch("[^\r\n]+") do
    local payload = line:match("^D01_RESULT:(.*)$")
    if payload then
      local ok, decoded = pcall(vim.json.decode, payload)
      if ok then
        return decoded
      end
    end
  end
  return nil
end

local function run_nvim(init_path, script_path)
  local args = { nvim, "--headless", "-i", "NONE", "-u", init_path, "-l", script_path }
  local result = run(args, base, make_env())
  local parsed = parse_result(result.stdout)
  return {
    exit_code = result.code,
    stderr = result.stderr,
    stdout = result.stdout,
    result = parsed,
    runner_error = parsed == nil and result.stdout or nil,
  }
end

local function find_line(path, pattern)
  local content = read(path) or ""
  for line in content:gmatch("[^\n]+") do
    if line:find(pattern, 1, true) then
      return line
    end
  end
  return ""
end

local report = {
  protocol = "nvim-cockpit.d01/v1",
  neovim = string.format("%d.%d.%d", vim.version().major, vim.version().minor, vim.version().patch),
  plugin_source = plugin_source,
  managers = {},
}

vim.fn.mkdir(base .. "/home/.config", "p")
vim.fn.mkdir(base .. "/home/.local/share", "p")
vim.fn.mkdir(base .. "/home/.local/state", "p")
vim.fn.mkdir(base .. "/home/.cache", "p")
vim.fn.mkdir(base .. "/plugrtp/autoload", "p")
local plug_copy = base .. "/plugrtp/autoload/plug.vim"
local plug_content = assert(read(opts.plug_path), "missing plug.vim")
write(plug_copy, plug_content)

local install_env = make_env({
  PATH = vim.env.PATH or "/usr/bin:/bin",
  GIT_CONFIG_COUNT = "1",
  GIT_CONFIG_KEY_0 = "url.https://github.com/.insteadOf",
  GIT_CONFIG_VALUE_0 = "git://github.com/",
})
for _, key in ipairs({
  "HTTP_PROXY",
  "HTTPS_PROXY",
  "http_proxy",
  "https_proxy",
  "ALL_PROXY",
  "all_proxy",
  "NO_PROXY",
  "no_proxy",
}) do
  if vim.env[key] and vim.env[key] ~= "" then
    install_env[key] = vim.env[key]
  end
end
local luarocks_result = run({
  "luarocks",
  "--lua-version=5.1",
  "install",
  "--tree",
  rocks_path(),
  "rxlua",
  "0.0.3-1",
}, base, install_env, 120000)
local installed_rx = rocks_path() .. "/share/lua/5.1/rx.lua"
report.rxlua_install = {
  command = string.format(
    "luarocks --lua-version=5.1 install --tree %s rxlua 0.0.3-1",
    rocks_path()
  ),
  exit_code = luarocks_result.code,
  rx_file = installed_rx,
  rx_exists = vim.fn.filereadable(installed_rx) == 1,
  stdout_tail = luarocks_result.stdout:sub(-600),
  stderr_tail = luarocks_result.stderr:sub(-600),
}

for _, manager in ipairs({ "lazy", "vim-plug" }) do
  local entry = {
    manager = manager,
    manager_version = manager == "lazy" and (run(
      { "git", "-C", opts.lazy_path, "rev-parse", "--short", "HEAD" },
      base,
      make_env({ PATH = vim.env.PATH or "/usr/bin:/bin" })
    ).stdout:gsub("%s+$", "")) or ("vim-plug plug.vim sha256:" .. vim.fn
      .sha256(plug_content)
      :sub(1, 12)),
    scenarios = {},
  }
  local scenarios = {
    missing = { include_plugin = true, use_rocks = false, script = missing_script },
    installed = { include_plugin = true, use_rocks = true, script = installed_script },
    uninstall = { include_plugin = false, use_rocks = true, script = uninstall_script },
  }
  for _, name in ipairs({ "missing", "installed", "uninstall" }) do
    local scenario = scenarios[name]
    local init_path = base .. "/init-" .. manager .. "-" .. name .. ".lua"
    write(init_path, manager_init(manager, scenario.include_plugin, scenario.use_rocks))
    entry.scenarios[name] = run_nvim(init_path, scenario.script)
  end
  report.managers[#report.managers + 1] = entry
end

report.cleanup = {
  base = base,
  removed = vim.fn.delete(base, "rf") == 0,
}
local encoded = vim.json.encode(report)
print(encoded)
