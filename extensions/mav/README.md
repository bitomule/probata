# mav runner for Probata

Install this folder as `extensions/mav` with `probata install extensions/mav`.
The extension declares the `mav/flow` capability: a YAML flow of
[mav](https://github.com/bitomule/mav), the Mobile Agent Verifier, is the test
of the rule its mark names. It needs mav 0.37 or later and Python 3 with the
standard library. Run its own tests with `python3 -B extensions/mav/test_mav.py`;
they use a fake mav and need no simulator. In a project with another extension,
tag the rules or features it runs `@mav`, as below.

```gherkin
Feature: Checkout

  @mav
  Scenario: Open checkout from a link
    When a buyer opens a checkout link for an item
    Then the checkout of that item opens
```

```toml
# probata.toml
[runner.mav]
flows = ["flows/**/*.yaml"]
inputs = ["flows/**/*.har"]
timeout = "30min"
```

The flow carries the mark as a YAML comment on its first line: a `#`, then
`spec: checkout/open-checkout-from-a-link`.

```yaml
name: checkout_link
steps:
  - network.mock:
      file: mocks/checkout.har
      strict: true
  - open: {}
  - openURL: { url: "app://checkout?item=1" }
  - wait: { id: checkout_screen, timeout: 10s }
```

## Settings

- `flows` (required): globs of the flows this runner runs. A marked file
  outside them is refused.
- `command`: the mav program and its arguments, `["mav"]` by default.
- `build`: a command that builds the app once for the batch. Without it, the
  first flow builds the app and every later flow runs with `--skip-build`.
- `network`: `"mocked"` (default) refuses a flow without a `network.mock`
  step; `"any"` lets such a flow run, with its requests unchecked.

## Resolve

Resolve runs `mav flow lint` on each flow and refuses the batch if one fails.
It declares as task inputs the HAR files and included flows each flow names,
resolved from the file that names them as mav does, and `.mav/config.yaml`.
The host requires each one in the runner's `inputs` (the descriptor already
selects `.mav/config.yaml`), so a change to a mock leaves the run of the flows
pending. Nothing runs on a simulator during resolve.

## Run

One task runs the whole batch from the project root, one flow at a time:

```sh
mav run <flow> --record-mocks=none --junit <report> [--skip-build]
```

`MAV_RECORD_MOCKS=none` is also set, so no mock is ever recorded again. A flow
passes only when:

- mav exits 0 and its JUnit report has no failure;
- no step was skipped (`skipped=` on mav's result);
- no request went without a mock (`mock_unmatched=` and the run's
  `network-mock.jsonl`);
- no request reached a server (`reached_server` in `network-mock.jsonl`), and
  that log exists unless `network` is `any`.

A failure code about the app (`wait_timeout`, `selector_not_found`,
`assert_count_failed`, `network_mock_unmatched` and similar) is a failure of
the check. Any other code (`open_failed` for a build, install or launch,
`sim_*`, `target_command_*`, `network_mock_redirector_unavailable` and the
other network mock setup codes, `flow_invalid`), an exit other than 0 or 1,
or a missing report is an error: nothing is recorded.

The screenshots of each run (`failure.png`, `steps/*.png`) are copied to
`.probata/runs/media/mav/<flow>/<run>/` and returned as artifacts. The run
folder stays in `.mav/runs/`.
