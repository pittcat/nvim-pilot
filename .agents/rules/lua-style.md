# Lua style and compatibility — nvim-cockpit

## Runtime compatibility

- Code runs inside Neovim's LuaJIT 2.1, which implements the Lua 5.1 language
  and ABI. Avoid Lua 5.2+ only syntax/stdlib: no `//`, no bitwise operators
  (`& | ~ << >>`), no `goto`-dependent control flow, no `table.unpack`
  (use `unpack` if needed), no `utf8` stdlib assumptions.
- Use `vim.uv` (not deprecated `vim.loop`) for libuv access. Target
  Neovim >= 0.10.0.
- Do not depend on `nvim-forge`, Python or uv at plugin runtime.

## Formatting and structure

- 2-space indentation, double quotes preferred, max line width 100 (StyLua
  config in `stylua.toml`). `stylua --check .` / `selene .` are optional but
  should pass when installed.
- Declare locals with `local`; return a module table (`return M`). No accidental
  globals (Selene is configured for Lua 5.1 with `vim` any).
- Use `snake_case` for functions/variables; keep public API names stable and
  documented.

## Validation and errors

- Validate user-facing arguments early and raise with `error(message, 2/3)` so
  callers see a clear, actionable message (e.g. unknown option, wrong type).
- Never silently accept unknown options or coerce wrong types.
- Keep configuration tables copy-safe: return/copy tables when exposing state
  (`vim.deepcopy`) so callers cannot mutate internals accidentally.
- Commands should report user-visible failures via `vim.notify` or clear errors,
  not by crashing the entire editor session.
