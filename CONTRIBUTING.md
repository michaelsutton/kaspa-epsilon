# Contributing to Kaspa Epsilon

Development and contributions are coordinated through [Kaspa Epsilon on Botstarter](https://botstarter.ai/c/kaspa-epsilon).

Start with a question a wallet or node operator cares about. A small counterexample, a new workload or a careful reproduction of an existing measurement can be as useful as code. The [research board](docs/WORK.md) describes eight tracks that can progress in parallel.

## Try the smallest example

```bash
bash tools/round.sh 24
```

The command generates one synthetic transaction, runs two observers against the same frozen input and checks their answers. Witness reuse should open one of four live outputs and replay should open three. The fourth stays unknown. See the [exercise](docs/ROUND.md) to inspect the input or try another observer. These numbers apply only to this example.

## Prepare a change

1. Explain which live answer improves or which uncertainty the experiment resolves. For work that crosses tracks, agree on shared inputs and interfaces early.
2. Start from the relevant [existing measurements](docs/RESULTS.md). State the comparison, the resource budget and a result that would disprove your claim. Supply a small test, a reproducible workload or a design with a concrete example.
3. Run `bash tools/check.sh` from the root for code changes. Include any additional commands and identify checks you could not run. When a new dependency helps, explain its value and operating cost.
4. Keep the scope narrow enough for another person to reproduce and review the change. For experimental results, the [evidence template](docs/WORK.md#evidence-record-template) and [previous review](docs/evidence/initial.md) show what to record.

## Review the system

Establish which outputs are live independently of discovery. Rebuild each claimed lock from the complete script. Test a stale or incorrect answer as well as an explicit unknown. Verify that a later spend never earns credit at an earlier checkpoint. Check what happens to memory, storage and responsiveness under load.

If comparing two approaches, use the same frozen workload and count unknowns. Report what the observer could know, when it became available and what was withheld. Keep measurements of old outputs separate from those of new successors.

The [optional coordinator guide](SWARM.md) describes how people and agents can work together on a research question.

## Sharing results

Submit only material you have permission to share under the [MIT license](LICENSE). Keep credentials, wallet secrets, private fixtures and raw logs out of submissions. The default checks need no live node. Use optional node experiments only with permission from the operator.
