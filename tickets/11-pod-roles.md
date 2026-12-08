# 11 Define roles within a pod

**What to build:** Give agents different permissions within a pod. The starting idea is to reserve steering the whole pod for its owner and let workers carry out work within the pod.

**Blocked by:** [Pass one (ticket 09)](09-pass-one-usage-and-verification.md) and [ticket 10 (Streamable HTTP)](10-mcp-streamable-http.md). Pods are outside pass one. Roles require pods and will likely need a separate pods ticket first.

**Status:** needs scoping

**Spec:** [Relay Rust CLI pass-one scope](../docs/SPEC.md#pass-one-scope)

## Open questions

- Which roles should exist? Start with owner and worker. Should there also be an observer role?
- Which roles can send a steer message to the whole pod, hand off work, claim work, or change pod membership?
- Who can grant or revoke a role, and how? How does an agent prove its role using the [identity pin in SPEC §3](../docs/SPEC.md#agent-identity-and-fencing) or the [HTTP token-to-agent mapping in ticket 10](10-mcp-streamable-http.md)?
- Where should pod role assignments be stored?
- What must the pods ticket define about membership and pod-wide addressing before Relay can enforce roles?

## Acceptance criteria

- [ ] TBD during scoping.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| TBD | TBD | TBD |
