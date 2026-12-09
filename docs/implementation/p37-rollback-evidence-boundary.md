# P37 Rollback Evidence Boundary

Four concepts stay separate: valid bytes (content digest passes), valid
transaction history (index carries expected facts), current authoritative
head (pointer names this generation) and detectability with available
evidence. A local `LocalObservedHeadEvidence` high-water mark detects
generation/revision regression (HRV-041, RB-03/04) and incomplete history
at equal generation (RB-06 unit branch). Without an independent trust root
a complete self-consistent store replacement is honestly classified
`COMPLETE_STORE_REPLACEMENT_UNDETECTABLE` (HRV-045, RB-05/RB-07). The
forbidden tokens HOSTILE_ROLLBACK_PROTECTION_VERIFIED,
CRYPTOGRAPHIC_AUTHENTICITY_VERIFIED and PRODUCTION_ANTI_ROLLBACK_VERIFIED
have no producer (RB-10, HRV-048). Evidence: RB-01..RB-12, gate R-16..R-18.
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
