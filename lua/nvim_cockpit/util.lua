local uv = vim.uv or vim.loop

local M = {}

function M.deepcopy(value, seen)
  if type(value) ~= "table" then
    return value
  end
  seen = seen or {}
  if seen[value] then
    error("cannot copy cyclic table", 2)
  end
  seen[value] = true
  local copy = {}
  for key, item in pairs(value) do
    if type(key) == "string" or type(key) == "number" or type(key) == "boolean" then
      copy[M.deepcopy(key, seen)] = M.deepcopy(item, seen)
    end
  end
  seen[value] = nil
  return copy
end

function M.is_plain_data(value, seen, depth)
  seen = seen or {}
  depth = depth or 0
  if depth > 24 then
    return false
  end
  local kind = type(value)
  if kind == "nil" or kind == "boolean" or kind == "number" or kind == "string" then
    return true
  end
  if kind ~= "table" then
    return false
  end
  if getmetatable(value) ~= nil or seen[value] then
    return false
  end
  seen[value] = true
  local count = 0
  for key, item in pairs(value) do
    count = count + 1
    if count > 1000 then
      seen[value] = nil
      return false
    end
    if type(key) ~= "string" and type(key) ~= "number" then
      seen[value] = nil
      return false
    end
    if not M.is_plain_data(key, seen, depth + 1) or not M.is_plain_data(item, seen, depth + 1) then
      seen[value] = nil
      return false
    end
  end
  seen[value] = nil
  return true
end

function M.normalize_path(path)
  if type(path) ~= "string" or path == "" then
    return nil
  end
  if path:sub(1, 1) == "~" then
    path = vim.fn.expand(path)
  end
  local normalized = vim.fs.normalize(path)
  if vim.fn.has("win32") == 1 then
    normalized = normalized:gsub("\\", "/")
  end
  return normalized
end

function M.is_absolute(path)
  if type(path) ~= "string" then
    return false
  end
  if path:sub(1, 1) == "/" then
    return true
  end
  if vim.fn.has("win32") == 1 and path:match("^%a:/") then
    return true
  end
  return false
end

function M.realpath(path)
  if type(path) ~= "string" or path == "" then
    return nil
  end
  local real = uv.fs_realpath(path)
  if real then
    if vim.fn.has("win32") == 1 then
      real = real:gsub("\\", "/")
    end
    return real
  end
  return nil
end

function M.canonical(path)
  local real = M.realpath(path)
  if real then
    return real
  end
  return M.normalize_path(path)
end

function M.is_under(path, root)
  if type(path) ~= "string" or type(root) ~= "string" then
    return false
  end
  local prefix = root
  if prefix:sub(-1) ~= "/" then
    prefix = prefix .. "/"
  end
  return path == root or path:sub(1, #prefix) == prefix
end

function M.relative_path(path, root)
  if type(path) ~= "string" or type(root) ~= "string" then
    return nil
  end
  local canonical_path = M.canonical(path)
  local canonical_root = M.canonical(root)
  if not canonical_path or not canonical_root then
    return nil
  end
  if not M.is_under(canonical_path, canonical_root) then
    return nil
  end
  if canonical_path == canonical_root then
    return ""
  end
  local prefix = canonical_root
  if prefix:sub(-1) ~= "/" then
    prefix = prefix .. "/"
  end
  return canonical_path:sub(#prefix + 1)
end

-- Truncate a UTF-8 string to at most max_bytes bytes without splitting a
-- multi-byte sequence. The suffix is only appended when it still fits.
function M.utf8_truncate(value, max_bytes, suffix)
  if type(value) ~= "string" then
    return value
  end
  max_bytes = math.max(0, math.floor(max_bytes or 0))
  if #value <= max_bytes then
    return value
  end
  suffix = suffix or ""
  local budget = max_bytes
  if #suffix > 0 then
    if #suffix >= max_bytes then
      return suffix:sub(1, max_bytes)
    end
    budget = max_bytes - #suffix
  else
    suffix = ""
  end
  local cut = 0
  local index = 1
  local length = #value
  while index <= length do
    local byte = value:byte(index)
    local size
    if byte < 0x80 then
      size = 1
    elseif byte >= 0xC2 and byte <= 0xDF then
      size = 2
    elseif byte >= 0xE0 and byte <= 0xEF then
      size = 3
    elseif byte >= 0xF0 and byte <= 0xF4 then
      size = 4
    end
    if not size then
      -- Invalid lead byte; skip it so the result stays valid UTF-8.
      index = index + 1
    else
      if index + size - 1 > length or cut + size > budget then
        break
      end
      local valid = true
      for offset = 1, size - 1 do
        local continuation = value:byte(index + offset)
        if not continuation or continuation < 0x80 or continuation > 0xBF then
          valid = false
          break
        end
      end
      if not valid then
        index = index + 1
      else
        cut = cut + size
        index = index + size
      end
    end
  end
  return value:sub(1, cut) .. suffix
end

function M.utf8_len(value)
  if type(value) ~= "string" then
    return 0
  end
  local count = 0
  local index = 1
  local length = #value
  while index <= length do
    local byte = value:byte(index)
    local size = 1
    if byte >= 0xF0 then
      size = 4
    elseif byte >= 0xE0 then
      size = 3
    elseif byte >= 0xC0 then
      size = 2
    end
    index = index + size
    count = count + 1
  end
  return count
end

-- Display-width truncation for UI lines.
function M.display_truncate(value, max_width)
  if type(value) ~= "string" then
    return ""
  end
  max_width = math.max(0, math.floor(max_width or 0))
  if max_width == 0 then
    return ""
  end
  if vim.fn.strdisplaywidth(value) <= max_width then
    return value
  end
  local width = 0
  local index = 1
  local length = #value
  local out = {}
  local suffix_width = 1
  local budget = math.max(0, max_width - suffix_width)
  local count = 0
  while index <= length do
    local byte = value:byte(index)
    local size = 1
    if byte >= 0xF0 then
      size = 4
    elseif byte >= 0xE0 then
      size = 3
    elseif byte >= 0xC0 then
      size = 2
    end
    local char = value:sub(index, index + size - 1)
    local char_width = vim.fn.strdisplaywidth(char)
    if width + char_width > budget then
      break
    end
    width = width + char_width
    count = count + 1
    out[count] = char
    index = index + size
  end
  if max_width >= 1 then
    out[count + 1] = "…"
  end
  return table.concat(out)
end

function M.read_file(path)
  local fd = uv.fs_open(path, "r", 438)
  if not fd then
    return nil, "unreadable"
  end
  local stat = uv.fs_fstat(fd)
  local data = ""
  if stat and stat.size and stat.size > 0 then
    data = uv.fs_read(fd, stat.size, 0) or ""
  end
  uv.fs_close(fd)
  return data
end

function M.write_file(path, content)
  local dir = vim.fn.fnamemodify(path, ":h")
  local ok, err = pcall(vim.fn.mkdir, dir, "p")
  if not ok then
    return false, tostring(err)
  end
  local fd, open_err = uv.fs_open(path, "w", 420)
  if not fd then
    return false, tostring(open_err)
  end
  local ok_write, write_err = pcall(function()
    uv.fs_write(fd, content, 0)
  end)
  uv.fs_close(fd)
  if not ok_write then
    return false, tostring(write_err)
  end
  return true, nil
end

function M.error_kind(err)
  local message = tostring(err or ""):lower()
  if message:find("syntax error", 1, true) or message:find("unexpected symbol", 1, true) then
    return "syntax_error"
  end
  if message:find("module", 1, true) and message:find("not found", 1, true) then
    return "module_not_found"
  end
  if message:find("attempt to index", 1, true) then
    return "index_error"
  end
  if message:find("attempt to call", 1, true) then
    return "call_error"
  end
  if message:find("attempt to concatenate", 1, true) then
    return "concat_error"
  end
  if message:find("stack overflow", 1, true) or message:find("too many", 1, true) then
    return "stack_error"
  end
  if message:find("loop or previous error", 1, true) then
    return "require_loop"
  end
  return "runtime_error"
end

function M.error_line(err)
  local message = tostring(err or "")
  local line = message:match(":(%d+):")
  if line then
    return tonumber(line)
  end
  return nil
end

function M.error_path(err)
  local message = tostring(err or "")
  local path = message:match("^(.-):%d+:")
  if path then
    return path
  end
  return nil
end

function M.serialize_key(value, seen)
  if type(value) ~= "table" then
    return type(value) .. ":" .. tostring(value)
  end
  seen = seen or {}
  if seen[value] then
    return "<cycle>"
  end
  seen[value] = true
  local parts = {}
  local keys = {}
  for key in pairs(value) do
    keys[#keys + 1] = key
  end
  table.sort(keys, function(a, b)
    return tostring(a) < tostring(b)
  end)
  for _, key in ipairs(keys) do
    local item = value[key]
    if type(item) == "table" then
      parts[#parts + 1] = tostring(key) .. "=" .. M.serialize_key(item, seen)
    else
      parts[#parts + 1] = tostring(key) .. "=" .. type(item) .. ":" .. tostring(item)
    end
  end
  seen[value] = nil
  return "{" .. table.concat(parts, ",") .. "}"
end

return M
