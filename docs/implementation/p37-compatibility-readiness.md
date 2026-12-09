# P37 Compatibility Readiness

P37 adds no wire format and changes no P33..P36 byte contracts: the V0
magic AFP33LS0 and V1 magic AFP36LS1 remain distinct, V0 stores stay
readable through the legacy entry and refuse V1 maintenance, and no
implicit migration path exists. The frozen surfaces (14 digest domains,
22 journal events, 13 opcodes, 5 internal decisions, 11 runtime commands)
and the P17 compiler patch (applied=false) are re-asserted by gate 29.
Cargo.lock is byte-identical (no new dependency). Historical oracle
corpora remain byte-identical across the phase.
Evidence: RP-08, gate S-04/S-05, 18-historical-corpus-md5.txt.
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
