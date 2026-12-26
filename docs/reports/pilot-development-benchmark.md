# Pilot development benchmark (scripted oracle)

- Commit: `6f5e4c059b0f18bee0220822c221c6f6a17bd56d`
- Attempts per task/mode: 10
- Tasks: `ui_change`, `async_fault`
- Modes: `native`, `pilot`, `cockpit` (Pilot + managed Cockpit)
- Oracle: `tests/plugin_dev_oracle.py::benchmark_contract_ok`
- Tokens: unavailable (scripted operator, no model API configured)
- Speedup claim condition: cockpit correctness not lower and median
  total time lower than both other modes for both tasks.
- Speedup observed: **false**

## Summary

| Task | Mode | Correct | Attempts | Median ms | P95 ms | Min/Max ms | Median prep ms | Hot ms samples | Median calls | Instances | Cleanup |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ui_change | native | 10/10 | 10 | 42.0 | 45.0 | 41.0/45.0 | 1.0 | [] | 2.0 | 2.0 | True |
| ui_change | pilot | 10/10 | 10 | 309.0 | 315.0 | 306.0/315.0 | 1.0 | [] | 8.0 | 2.0 | True |
| ui_change | cockpit | 10/10 | 10 | 813.5 | 841.0 | 807.0/841.0 | 1.0 | [12, 11, 11, 11, 10, 11, 11, 11, 11, 11] | 9.0 | 2.0 | True |
| async_fault | native | 10/10 | 10 | 42.0 | 43.0 | 40.0/43.0 | 1.0 | [] | 2.0 | 2.0 | True |
| async_fault | pilot | 10/10 | 10 | 309.0 | 314.0 | 304.0/314.0 | 1.0 | [] | 8.0 | 2.0 | True |
| async_fault | cockpit | 10/10 | 10 | 813.5 | 824.0 | 801.0/824.0 | 1.0 | [11, 11, 11, 11, 11, 11, 11, 11, 10, 11] | 9.0 | 2.0 | True |

## Method and limitations

- Each sample uses a fresh fixture copy, isolated `TMPDIR`/`XDG_DATA_HOME`
  and new processes; cleanup is verified before scoring.
- Mode order is rotated per attempt to reduce ordering bias.
- Total time runs from the start of baseline verification through the
  final clean verification, process teardown and directory removal;
  fixture preparation is listed separately and hot iteration time is
  also listed for Cockpit.
- The `async_fault` task injects a broken revision before timing and
  fixes it in the scripted edit; acceptance checks the module contract
  (title, counter label and revision). This measures workflow overhead,
  not human/Agent reasoning time or token cost.
- First failures: none
