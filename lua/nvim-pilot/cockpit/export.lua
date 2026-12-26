local uv = vim.uv or vim.loop

local M = {}

local function timestamp()
  return os.date("%Y%m%d-%H%M%S")
end

local function ensure_dir(dir)
  local ok, err = pcall(vim.fn.mkdir, dir, "p")
  if not ok then
    return false, tostring(err)
  end
  pcall(uv.fs_chmod, dir, 448) -- 0700, best effort
  return true, nil
end

local function open_new(path, mode)
  local fd, err = uv.fs_open(path, "wx", mode)
  if fd then
    return fd, nil
  end
  return nil, err
end

function M.export(events, opts)
  opts = opts or {}
  local dir = opts.dir
  if not dir or dir == "" then
    local state = vim.fn.stdpath("state")
    if type(state) ~= "string" or state == "" then
      return nil, "state_dir_unavailable"
    end
    dir = state .. "/nvim-cockpit/exports"
  end
  local ok_dir, dir_err = ensure_dir(dir)
  if not ok_dir then
    return nil, "export_dir_failed: " .. tostring(dir_err)
  end

  local payload = {}
  for index, event in ipairs(events or {}) do
    local ok, encoded = pcall(vim.json.encode, event)
    if not ok then
      return nil, "encode_failed"
    end
    payload[index] = encoded
  end
  local text = #payload > 0 and (table.concat(payload, "\n") .. "\n") or ""

  local path
  local fd
  local last_err
  for attempt = 1, 100 do
    local suffix = attempt == 1 and "" or ("-" .. attempt)
    path = ("%s/cockpit-%s-%d-%d%s.jsonl"):format(
      dir,
      timestamp(),
      vim.fn.getpid(),
      uv.hrtime() % 1000000,
      suffix
    )
    fd, last_err = open_new(path, 384) -- 0600
    if fd then
      break
    end
  end
  if not fd then
    return nil, "open_failed: " .. tostring(last_err)
  end

  local ok_write, write_err = pcall(function()
    if #text > 0 then
      local written = 0
      while written < #text do
        local chunk = uv.fs_write(fd, text:sub(written + 1), written)
        if not chunk or chunk <= 0 then
          error("short write")
        end
        written = written + chunk
      end
    end
    pcall(uv.fs_fchmod, fd, 384)
  end)
  pcall(uv.fs_close, fd)
  if not ok_write then
    pcall(uv.fs_unlink, path)
    return nil, "write_failed: " .. tostring(write_err)
  end
  pcall(uv.fs_chmod, path, 384)
  return path
end

return M
