# P42 genesis vs transaction receipts

## Distinct identity domains (INV-P42-07)

Two different receipt types prove two different facts and are never
interchangeable:

| | `LocalGenesisReceipt` | `DurableTransactionReceipt` |
| --- | --- | --- |
| proves | the local store-creation event | an ordinary protected business commit |
| generation | always 1 | 2..N |
| identity slot | genesis request identity | business transaction identity |
| produced by | genesis publication / lineage replay | P36 guarded commit via the handoff |
| index effect | empty genesis index | registers a business index entry |

`GenesisHandoffReceipt` bundles one business receipt with the unchanged lineage
so the domains stay explicit; release probes 223/224 prove the genesis receipt
cannot be externally constructed or rebuilt through its crate-private
`recovered` constructor.

## Forbidden inferences (§10.4), each tested

1. `GENESIS_ACK_OBSERVED => FIRST_BUSINESS_TRANSACTION_APPLIED` — false:
   after a genesis the live handle's index size is zero (`rc01`, GHV-043).
2. `GENESIS_COMPLETE => PROVIDER_APPLIED` — false: every evidence label stays
   `LOCAL_*`; there is no provider surface (`rc04`).
3. `TRANSACTION_COMMITTED => NEW_GENESIS_ISSUED` — false: the business receipt
   advances to generation 2 while the genesis replay still returns generation 1
   with the same identity (`rc02`, GHV-020).
4. `GENESIS_REPLAY => PERMIT_RECONSUMED` — false: repeated lineage replay leaves
   the business index size unchanged (`rc03`, GHV-031).
5. `GENESIS_ACK_UNKNOWN => NOT_APPLIED / DUPLICATE_GENESIS` — false: the
   ACK-unknown-but-durable state resolves by idempotent replay with no duplicate
   genesis (`rc06`, `pg09`, GHV-044).

## Conflict separation

A different genesis material is a GHV lineage conflict (`GHV-015`), whereas a
business identity/material conflict is a DTI code emitted by the P36 index
layer; `rc05` asserts both families are reachable and never conflated. A
business idempotent replay returns `IDEMPOTENT_REPLAY_EXISTING_COMMIT` with no
new generation and no duplicate fact (`ho09`, `gl11`, GHV-030).
