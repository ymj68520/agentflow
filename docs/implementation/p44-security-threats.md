# P44 Security Threats (T32)

Charter: AF-PHASE-P44-EXECUTION@1 §13.2
Machine form: `p44_threat_matrix()` (`src/p44_matrix.rs`), 32 rows mapped to
MSV diagnostics and real tests.

## Coverage mapping

1. Public fixture writer — MSV-001/002, FE-01..04.
2. TEST_ONLY naming as control — MSV-003, strengthened LC-11.
3. Cargo feature re-exposure — MSV-041, FE-05.
4. Re-exported helper escape — MSV-044, FE-11.
5/6. Unprotected V0/V1 snapshot publication — MSV-013/014, GAV-002/001.
7. Commit pointer replacement — MSV-010, MU-10, probes 244/247.
8. Generation overwrite — MSV-016, CAS contract.
9. Genesis proof replacement — MSV-012, O_EXCL + DLV-036.
10. Unknown owner marker — MSV-019, MU-12.
11. Foreign store mutation — MSV-027, MU-13.
12. Wrong lock identity — MSV-028, MU-14 (inode replacement).
13. Stale disk head — MSV-029, MU-15 (HRV-011).
14/15. Cleanup deleting genesis/head — MSV-033/034, DL-01/02.
16. Unknown-file deletion — MSV-035, DL-05.
17. Reader/GC race — MSV-040, DL-04.
18/19. Fixture promotion to genesis/writer — MSV-025/026, PV-03..06/14.
20. Digest as authentication — MSV-030, PV-13.
21. Implicit legacy migration — MSV-031, LC-07/PV-16.
22. Test helper leakage — MSV-005, probe 250.
23. Invalid probe semantic mapping — MSV-052, own-span verifier.
24. Hostile same-UID bypass — MSV-054, explicit non-claim.
25. Production authority overclaim — MSV-055, probe 251, RELEASE_BLOCKED.
26. Power-loss overclaim — MSV-056, probe 252, SIGKILL gate.
27. Symlink cleanup escape — MSV-037, DL-07.
28. Repeated cleanup scope expansion — MSV-038, DL-08.
29. Foreign-run deletion — MSV-036, DL-06.
30. Pure encoder mistaken for mutator — MSV-008, forbidden-token scan.
31. Dependency direction inversion — MSV-007, LC-11.
32. Cross-process fixture confusion — MSV-053, XP-04.

No row is satisfied by an enum existing alone: each names a cargo test, an
external compile probe or an independent child process.
