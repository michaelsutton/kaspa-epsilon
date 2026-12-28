# Find a live output from a name or account identifier

**A wallet knows a name or its own public identifier. Which output should it read or spend?** Paging by covenant ID finds the population. The wallet may need just one record, or the output authorizing creation of that record.

This is a proposed query and an [offline exercise](../tests/registry.rs). The prototype has no registry RPC, persistent secondary index or production decoder for either example.

## Two applications, two searches

| Application | Exact match | Range containing the key |
| --- | --- | --- |
| [dot.k](https://dotk.name/) | From the [normalized name](https://github.com/supertypo/dotk-core/blob/v0.13.0/src/names.rs), find the deed. A pending claim can occupy the key without providing an active owner. | Find the live gap with `lo < key < hi` for registration. A boundary belongs to neither adjacent open interval. |
| Proposed shared account registry | The wallet derives a stable public identifier `s` locally from the initial controller descriptor. Find the current account carrying `s` under registry covenant `C`. | Before setup, find the free range in `C` containing `s`. The exercise uses inclusive integer bounds. |

For dot.k, check the [partition invariant](https://github.com/supertypo/dotk-core/blob/v0.13.0/src/registry.rs) and [lookup policy](https://github.com/supertypo/dotk-indexer/blob/e00b6401eedcc218d77fbbb983d79a1eb200692c/src/audit/gate.rs). The application can distinguish a held key from an unproven answer. A generic cache cannot infer a free gap from neighboring cached records. A verified live gap can be useful even with partial coverage if the client accepts that deployment's rules for excluding records inside the gap.

In the account proposal, **the identity is the pair `(C, s)`**. The account and free ranges all share `C`. A deposit to the receiving address is a separate output. Ordinary controller rotation moves the account to a new outpoint while preserving `s` and leaving the free ranges untouched. A fresh wallet must be able to repeat the search using surviving state alone. Any controller link must also be checked at the same view.

This is a design exercise alongside [KAA's account discovery question](https://github.com/hmoog/kaa/blob/ae389b3452857166735a1af90613551199e6b118/core/account/docs/open-questions.md#8-finding-an-account-from-its-id). The covenant would have to enforce unique allocation, initialization authority and continuity. The indexer cannot establish those properties. The sketch leaves the scripts, identifier encoding and transaction mass unvalidated. An initial descriptor commitment alone does not specify who may initialize.

## What a client should receive

Try `lookupState(network, covenantId, ruleId, version, lookupKey, view)` with a name key or `s`. Keep seeds, preimages and private descriptors in the wallet. Even public lookups reveal interest to a remote service.

1. An application rule specifies eligible templates and roles, field decoding, key ordering, bounds, sentinels and permitted multiplicity. A guessed field layout can suggest a rule for review. It cannot authorize a wallet action.
2. Return matching records or covering ranges with their outpoints, ledger entries, full openings, roles and view. The client checks current membership and binding with its node, reconstructs the complete lock and repeats the rule. A peer can supply a candidate. Check freshness again before use.
3. Report coverage separately, including unresolved rows and truncated scans. An empty response leaves availability unknown. For a unique key, surface conflicting evidence on duplicate records, overlapping ranges or a record inside a supposedly free range. A stale view makes the current lookup unavailable.
4. Pin both the ledger view and the set of known openings while paging, or invalidate the cursor on change. A late opening can change the answer at the same view. Spends remove all derived references immediately, even during grace. On rollback or restart, rebuild only from live rows with available, verified bytes.

## When to maintain an index

**The rule determines what a match means. Demand determines whether to keep an index.** Start with a bounded scan of [enriched covenant pages](ARCHITECTURE.md#client-and-peer-proposals). Compare it with an ordered index of keys and interval bounds pointing to live rows. Share decoded fields by lock, then check the deployment and role for each outpoint.

Allow operator selection or sustained demand for an approved rule to justify storage. Cap the work per request, concurrent scans and index builds. Charge keys, references, updates and temporary storage to the same proposed UTXO-based budget as the openings. Decay demand and evict optional indexes under pressure. A single request must never install code or create an unbounded index.

## Reproduce the exercise

Run `cargo test --locked --test registry`. It uses real P2SH locks, synthetic one-byte keys and hand-supplied openings. The test scans an immutable view in memory. It exercises lookup semantics independently of script execution and discovery.

| Query for identifier 40 | Expected evidence |
| --- | --- |
| Before setup | Free range [0, 255] |
| Setup spends the range. Only [0, 39] and [41, 255] are decoded | Unknown |
| Account opening arrives at the same ledger view | Account at the first outpoint |
| Controller rotates | Same identifier, new account outpoint, unchanged ranges |
| Rotation rolls back after zero grace | Previous row is live again. Its opening must be learned again. |

The other cases exercise a pending name on a boundary, an identical script in another deployment and contradictory live answers. [Experiment F](WORK.md#acceptance-tests) asks whether maintaining the index earns its cost.
