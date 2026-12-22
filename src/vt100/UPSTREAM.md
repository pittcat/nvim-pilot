# Vendored vt100 module

This is `vt100` 0.15.2 (MIT, see `LICENSE`), authored by Jesse Luehrs, imported
as an internal module under `src/vt100/` so that publishing nvim-pilot keeps
the local grapheme-cluster patches. Upstream: <https://github.com/doy/vt100-rust>.

Local patches relative to the 0.15.2 registry source:

- `cell.rs` stores cell contents in a `String` instead of a fixed six-char
  array, so ZWJ emoji sequences and other multi-codepoint graphemes are not
  truncated.
- `screen.rs` appends combining/ZWJ/emoji-modifier codepoints to the previous
  cell's grapheme cluster and uses `UnicodeWidthStr` to update cell width,
  matching how Neovim positions the terminal cursor for a grapheme cluster.
- `screen.rs` replaces the deprecated `u8::max_value()` call with `u8::MAX`.

Re-evaluate these patches when upgrading `vt100`; remove them if upstream
supports grapheme-cluster cells. All internal paths were rewritten from
`crate::` to `crate::vt100::` for module inclusion.
