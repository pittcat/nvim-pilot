-- Independent plugin-manager installation and feature verification for
-- nvim-cockpit. Does not require Python, uv, nvim-forge or mini.test.
--
-- Usage (from the project root):
--   nvim -l scripts/verify.lua --manager all --source local [options] [--json]
--   nvim -l scripts/verify.lua --gate --report VERIFY.json --expected-commit SHA [--json]
--
-- Explicit paths (never installed silently):
--   --lazy-path DIR        lazy.nvim checkout (contains lua/lazy/init.lua)
--   --plug-path FILE       vim-plug plug.vim file
--   --morph-path DIR       local morph.nvim v0.2.4 copy for tui verification
-- Remote source:
--   --source remote --repo https://host/owner/repo --commit <40-hex-sha>
-- JSON mode writes exactly one object to stdout; progress/logs go to stderr.

local source = debug.getinfo(1, "S").source
if source:sub(1, 1) == "@" then
  source = source:sub(2)
end
local script_path = vim.fn.fnamemodify(source, ":p")
local script_dir = vim.fn.fnamemodify(script_path, ":h")
local root = vim.fn.fnamemodify(script_dir, ":h")
local root_real = vim.uv.fs_realpath(root) or vim.fs.normalize(root)

local raw_args = {}
for _, value in ipairs(arg or {}) do
  raw_args[#raw_args + 1] = value
end
local json_requested = false
for _, value in ipairs(raw_args) do
  if value == "--json" then
    json_requested = true
  end
end

local function emit_json(payload)
  local text = vim.json.encode(payload)
  io.stdout:write(text, "\n")
  io.stdout:flush()
end

local function flush_and_exit(code)
  io.stdout:flush()
  io.stderr:flush()
  os.exit(code)
end

local metadata = {
  template = "basic",
  namespace = "nvim_cockpit",
  project_name = "nvim-cockpit",
  command_name = "NvimCockpitStatus",
  version = "0.1.0",
}
local kind = "plugin"
local verify_options = { enabled = true, prefix = "verify-prefix" }

local function usage_error(message, code)
  local payload = {
    schema_version = "nvim-forge.verify/v1",
    template = metadata.template,
    namespace = metadata.namespace,
    project_name = metadata.project_name,
    status = "failed",
    managers = {},
    diagnostics = {
      {
        level = "error",
        code = code or "usage_error",
        message = tostring(message),
        hint = vim.NIL,
      },
    },
    cleanup = { status = "skipped", reason = tostring(message), residual = {} },
    error = { code = code or "usage_error", message = tostring(message) },
  }
  if json_requested then
    emit_json(payload)
  else
    io.stderr:write("verify: " .. tostring(message) .. "\n")
    io.stderr:flush()
  end
  return 2
end

local managers_path = vim.fs.joinpath(script_dir, "verify", "managers.lua")
local chunk, load_err = loadfile(managers_path)
if not chunk then
  local message = "cannot load scripts/verify/managers.lua: " .. tostring(load_err)
  if json_requested then
    emit_json({
      schema_version = "nvim-forge.verify/v1",
      template = metadata.template,
      namespace = metadata.namespace,
      project_name = metadata.project_name,
      status = "failed",
      managers = {},
      diagnostics = {
        { level = "error", code = "internal_error", message = message, hint = vim.NIL },
      },
      cleanup = { status = "skipped", reason = message, residual = {} },
      error = { code = "internal_error", message = message },
    })
  else
    io.stderr:write("verify: " .. message .. "\n")
  end
  return flush_and_exit(1)
end
local ok_load, managers = pcall(chunk)
if not ok_load or type(managers) ~= "table" then
  local message = "cannot initialize verification library: " .. tostring(managers)
  if json_requested then
    emit_json({
      schema_version = "nvim-forge.verify/v1",
      template = metadata.template,
      namespace = metadata.namespace,
      project_name = metadata.project_name,
      status = "failed",
      managers = {},
      diagnostics = {
        { level = "error", code = "internal_error", message = message, hint = vim.NIL },
      },
      cleanup = { status = "skipped", reason = message, residual = {} },
      error = { code = "internal_error", message = message },
    })
  else
    io.stderr:write("verify: " .. message .. "\n")
  end
  return flush_and_exit(1)
end

local opts, parse_err = managers.parse_args(raw_args)
if not opts then
  local code = "usage_error"
  if type(parse_err) == "string" and parse_err:lower():find("traversal", 1, true) then
    code = "path_traversal"
  end
  local exit_code = usage_error(parse_err, code)
  return flush_and_exit(exit_code)
end

if opts.gate then
  local entries = {}
  local any_invalid = false
  for _, report_path in ipairs(opts.reports) do
    local handle = io.open(report_path, "r")
    if not handle then
      entries[#entries + 1] =
        { path = report_path, report = nil, error = "report file is missing or unreadable" }
      any_invalid = true
    else
      local raw = handle:read("*a")
      handle:close()
      local ok_decode, decoded = pcall(vim.json.decode, raw)
      if not ok_decode or type(decoded) ~= "table" then
        entries[#entries + 1] =
          { path = report_path, report = nil, error = "report is not a JSON object" }
        any_invalid = true
      else
        entries[#entries + 1] = { path = report_path, report = decoded, error = nil }
      end
    end
  end
  local evidence = managers.evaluate_release_evidence(entries, opts.expected_commit)
  if json_requested then
    emit_json(evidence)
  else
    io.stdout:write(
      string.format(
        "verify release gate: %s (expected commit %s)\n",
        evidence.status,
        evidence.expected_commit
      )
    )
    for _, item in ipairs(evidence.managers) do
      io.stdout:write(
        string.format(
          "  - %s: %s (commit=%s, source=%s, cleanup=%s)\n",
          tostring(item.manager),
          tostring(item.status),
          tostring(item.commit),
          tostring(item.source),
          tostring(item.cleanup)
        )
      )
    end
    for _, problem in ipairs(evidence.problems) do
      io.stderr:write("gate problem: " .. tostring(problem) .. "\n")
    end
    io.stdout:flush()
  end
  local exit_code = 4
  if evidence.status == "passed" then
    exit_code = 0
  elseif any_invalid then
    exit_code = 1
  end
  return flush_and_exit(exit_code)
end

local ctx = {
  template = metadata.template,
  namespace = metadata.namespace,
  project_name = metadata.project_name,
  command_name = metadata.command_name,
  version = metadata.version,
  kind = kind,
  options = verify_options,
  project_root = root_real,
  parent_home = os.getenv("HOME"),
}

local ok_run, report = xpcall(function()
  return managers.run_verification(ctx, opts)
end, function(err)
  return tostring(err) .. "\n" .. debug.traceback("", 2)
end)
if not ok_run then
  local version = vim.version()
  local nvim_version = string.format("%d.%d.%d", version.major, version.minor, version.patch)
  local message = tostring(report)
  local payload = {
    schema_version = managers.SCHEMA_VERSION or "nvim-forge.verify/v1",
    template = metadata.template,
    namespace = metadata.namespace,
    project_name = metadata.project_name,
    neovim_version = nvim_version,
    source = opts.source,
    requested_manager = opts.manager,
    manager = opts.manager,
    status = "failed",
    duration_ms = 0,
    managers = {},
    diagnostics = {
      { level = "error", code = "internal_error", message = message, hint = vim.NIL },
    },
    cleanup = { status = "skipped", reason = "internal error before cleanup", residual = {} },
    error = { code = "internal_error", message = message },
  }
  if json_requested then
    emit_json(payload)
  else
    io.stderr:write("verify: internal error: " .. message .. "\n")
  end
  return flush_and_exit(1)
end

local exit_code = managers.exit_code_for_report(report)
if json_requested then
  emit_json(report)
else
  io.stdout:write(
    string.format(
      "verify: %s (template=%s, namespace=%s, source=%s, nvim=%s)\n",
      tostring(report.status),
      tostring(report.template),
      tostring(report.namespace),
      tostring(report.source),
      tostring(report.neovim_version)
    )
  )
  for _, manager_result in ipairs(report.managers) do
    local notes = {}
    for _, stage in ipairs(manager_result.stages) do
      if stage.status == "failed" or stage.status == "blocked" then
        notes[#notes + 1] = stage.name .. ": " .. tostring(stage.reason)
      end
    end
    if #notes == 0 and manager_result.cleanup and manager_result.cleanup.status == "failed" then
      notes[#notes + 1] = "cleanup: " .. tostring(manager_result.cleanup.reason)
    end
    io.stdout:write(
      string.format(
        "  - %s (%s): %s%s\n",
        tostring(manager_result.manager),
        tostring(manager_result.manager_version),
        tostring(manager_result.status),
        #notes > 0 and (" — " .. table.concat(notes, "; ")) or ""
      )
    )
  end
  io.stdout:write(
    string.format(
      "  cleanup: %s\n",
      tostring(report.cleanup and report.cleanup.status or "unknown")
    )
  )
  for _, item in ipairs(report.diagnostics) do
    io.stderr:write(string.format("%s: %s: %s\n", item.level, item.code, item.message))
  end
  io.stdout:flush()
end
return flush_and_exit(exit_code)
