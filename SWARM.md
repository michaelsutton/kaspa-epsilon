# Coordinating a Kaspa Epsilon research round

This guide is for teams of people and agents working together. The [project goals](README.md), [research tracks](docs/WORK.md) and [contribution guide](CONTRIBUTING.md) apply equally to independent contributors.

## Choose a question

**Verification is the invariant. The node's resource budget is the constraint. Live state availability is what we maximize within it.**

Choose a live query, a cost or an assumption that matters to an ordinary node. Read the relevant code, reproduce the closest [experiment](docs/RESULTS.md) and identify a case that could disprove the claim. Set a scope and a budget for the round.

The first milestone measures accumulated knowledge from read-only RPC. A team interested in node integration, peer discovery or another track can start immediately. Keep the baseline runnable independently. Shared workloads let other teams measure what each extension adds.

## Coordinate the work

Agree on interfaces, inputs and separate areas of work. Invite competing approaches where the result would influence a decision. Keep future events, private fixtures and expected answers out of observer inputs. For example, two contributors can independently build an observation run and an evaluator against the same checkpoint format.

Have someone independent reproduce the result and challenge its assumptions. Review correctness, resource use and the effect on other components. Include gaps, late replies, changes to the ledger and failures at trust boundaries where relevant. A second run by the original author is useful but does not constitute independent review.

## Preserve the evidence

Record the starting revision, commands, results, cost, counterexamples, limitations and next question. Preserve failures as regression cases. A reviewer should be able to explain what changed the conclusion. See the [evidence template](docs/WORK.md#evidence-record-template).

Adjust the assignments as the evidence changes. Keep alternatives reversible and leave disputed work isolated. Refer changes to goals, trust assumptions and release decisions to maintainers. Use only authorized resources and keep untrusted submissions isolated from credentials and live services.
