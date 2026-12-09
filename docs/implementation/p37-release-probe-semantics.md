# P37 Release Probe Semantics

Twelve new denied probes (157..168) extend the independent release surface:
private retention/reclamation/capacity/rollback modules (E0603),
crate-private eligibility/inventory/report/evidence fields (E0616), and
non-existent guardless-removal/production-durability/hostile-rollback
methods (E0599). The 168 probes compile independently with zero
environment failures; semantic coverage maps every probe to either
PRIVATE_BOUNDARY_COMPILE_VERIFIED, PUBLIC_API_RUNTIME_GUARD_VERIFIED
(backed by an existing runtime test) or ENCAPSULATION_PRIVATE_HELPER.
The forbidden inference COMPILE_PASS => runtime secure remains rejected.
Evidence: release-probe-independent-168.json, semantic-168.json, verify.sh.
INTERNAL_DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze=BLOCKED.
