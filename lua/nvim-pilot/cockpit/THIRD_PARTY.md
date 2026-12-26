# Third-party notices

nvim-cockpit is distributed under the MIT license (see `LICENSE` if present in
the distribution; repository code is authored for this project).

## Runtime dependency

- **rxlua 0.0.3-1** — Reactive Extensions for Lua.
  - Upstream: https://github.com/bjornbytes/RxLua (tag `v0.0.3`)
  - License: MIT
  - Declared in `lux.toml` as `rxlua = "==0.0.3"`, locked in `lux.lock`
    (source `https://github.com/bjornbytes/RxLua.git` tag `v0.0.3`).
  - Not vendored into this repository; consumers install it through the
    generated rockspec or the documented package-manager step.

## Test-only dependency

- **mini.nvim v0.18.0** — `mini.test` runner.
  - Upstream: https://github.com/echasnovski/mini.nvim
  - License: MIT
  - Declared in `[test_dependencies]`, never part of the runtime rockspec.

## Reading references (not dependencies, no code copied)

- **lume** (commit `98847e7812cf28d3d64b289b03fad71dc704547d`, MIT) and
  **lurker** (commit `03d1373911f586c1c6d5d557527b5d510190fd94`, MIT):
  studied for hot-reload boundaries only; see `docs/notes/lume-lurker-study.md`.
