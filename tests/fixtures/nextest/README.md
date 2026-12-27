# nextest libtest-json fixtures

Captured from `cargo-nextest 0.9.140` (`NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1`)
using throwaway crates outside this repository. They pin the parser behavior
in `tests/accept_cockpit.py::parse_nextest_libtest_output` and its self-test.

- `pass.jsonl`: one passing selected test.
- `failed.jsonl`: one failing selected test with captured panic text.
- `ignored.jsonl`: one ignored selected test (started-only test event with
  suite summary `ignored: 1` and no tests to run).
- `no_match.jsonl`: empty stdout for a filterset matching zero tests.
- `no_summary.jsonl`: truncated stream with started events and no suite
  summary event.
- `corrupt.jsonl`: malformed JSON line after a valid suite start event.

`cargo nextest` requires at least `0.9.140`; the runner records the actual
version in every report shard (`cargo_nextest_version`). Any malformed line,
unknown event, missing suite summary, or count mismatch fails the sample.
