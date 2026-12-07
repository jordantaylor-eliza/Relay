# 07: PodCrypto via ts-mls

**What to build:** Pod log entries are MLS-encrypted via a `PodCrypto` interface backed by `ts-mls` 2.x (pinned). Each device is one MLS leaf; agents are not members. The sequencer provides the total order of commits per epoch that MLS needs. Replace ts-mls's testing authentication service with one that validates the person→device cert chain against the membership log from ticket 06.

**Blocked by:** 06 (Membership)

**Status:** ready-for-agent

**Spec:** SPEC.md §4, §10 risk 2

- [ ] `ts-mls` is pinned to an exact 2.x version (≥ the fix for GHSA-gwp3-968w-m7gv)
- [ ] All pod entries on disk are ciphertext; conformance still passes with crypto on
- [ ] A device whose cert is not in the membership log cannot be added
- [ ] Regression test: add 2 members, remove 1; the removed member gets an AEAD failure on the next epoch's messages
- [ ] Everything crypto-related goes through `PodCrypto`, so OpenMLS can replace ts-mls later
