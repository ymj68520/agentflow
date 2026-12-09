# P40 V0/V1 Recovery Compatibility

> INTERNAL DRAFT / RELEASE_BLOCKED.

## Compatibility guarantees

- A V0 (`AFP33LS0`) head is reported through the protected V1 boundary as
  `LegacyV0WithoutIndex`; no V1 index handle is minted (LE-14, gate Q-10).
- V0 static classification returns `LOCAL_RECOVERY_COMMITTED` facts without
  reconstructed state (`state_revision = None`).
- A foreign store identity is a `LOCAL_RECOVERY_CORRUPTED` observation with the
  precise `DLV` diagnostic (LE-13, gate Q-13).
- Unsupported versions stay `LOCAL_RECOVERY_UNSUPPORTED_VERSION` with DLV-008;
  no implicit version upgrade exists.
- ACK-lost commits remain queryable history facts, never re-executed.

## Authority boundary

The protected V0 bootstrap is read-only and yields no write capability; V1
commits still require an independent kernel writer guard and disk-head CAS.

## Evidence / blocker

`LOCAL_LEGACY_V0_WITHOUT_INDEX_OBSERVED`; gate Q-10/Q-13/Q-14, LE-10/LE-13/LE-14.
Blocker: V0 remains a legacy frame with no transaction index and no exact-once
claim.
