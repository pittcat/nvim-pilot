# Dependency delivery decision (M0)

2026-12-26. Neovim 0.13.0, Lux 0.55.10, macOS (Darwin 27.3.0), Lua 5.1 profile.

## Decision

- First release adds exactly one runtime dependency: `rxlua` `==0.0.3`
  (resolved by Lux to `rxlua 0.0.3-1`, module `rx`).
- Declared in `lux.toml` `[dependencies]`; `lux.lock` records source
  `https://github.com/bjornbytes/RxLua.git` tag `v0.0.3`, rockspec hash and
  source hash.
- `mini.nvim v0.18.0` remains a Git test dependency only and is never shipped.
- The event adapter loads `rx` lazily; missing RxLua produces an install hint
  while status/health keep working.
- No vendored Lua libraries and no manual edits inside `.lux/`.

## Sync note

The public rxlua rockspec uses the legacy `git://github.com/...` URL, which
Lux's libgit2 fetch could not reach from this machine. Sync succeeded after
supplying a temporary HOME `.gitconfig` that rewrites
`git://github.com/` to `https://github.com/` and routes HTTPS through the local
proxy; the installed tree and lockfile are the unmodified upstream source and
hashes. Consumers can install `rxlua 0.0.3-1` through the generated rockspec
(or equivalent LuaRocks install) without this rewrite.

## Manager trial status

- Lux: `lx add rxlua@0.0.3-1 --lua-version 5.1` + `lx sync --lua-version 5.1`
  succeeded; `require("rx")` in real Neovim headless verified Subject, filter,
  map, subscription and repeated unsubscribe.
- lazy.nvim / vim-plug consumer install experiments: tracked in M5/D01; see
  `REPORT.md` for the recorded commands and outcomes.
