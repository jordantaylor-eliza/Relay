---------------------------- MODULE PodSequencer ----------------------------
(***************************************************************************)
(* Spec-level model of the Relay pod sequencer, written from docs/SPEC.md *)
(* at commit 99263f2. There is no implementation yet; every action cites  *)
(* the SPEC.md section it encodes and the ticket that will build it.      *)
(*                                                                         *)
(* One message of the model = one atomic step. The atomic steps are:      *)
(*   Put           a conditional put reaching the sequencer, checked and   *)
(*                 appended to the sequencer's log as a `commit` entry     *)
(*                 (SPEC 8 "How PodStorage maps": one RPC, one append).    *)
(*   Claim         claim(messageId, holder, token, expiresAt) commit       *)
(*   ClaimWrite    a holder's later write carrying its token              *)
(*   Replicate     one log entry copied to one member and applied there    *)
(*   Handover      old sequencer writes handover(term+1, to=D), stops      *)
(*   Takeover      lead signs takeover(term+1)                             *)
(*   Crash/Restart sequencer loses memory, rebuilds from its durable log   *)
(*   Cut/Heal      a link between two devices goes down / comes back       *)
(*   Tick          wall-clock time advances (claim leases)                 *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets, TLC

CONSTANTS
    Devices,        \* pod member devices (one agent per device)
    InitSeq,        \* the device that is sequencer for term 1
    Lead,           \* the lead/admin device allowed to sign takeover
    MaxTerm,        \* bound: highest sequencerTerm explored
    MaxMsgs,        \* bound: thread messages committed
    MaxClaims,      \* bound: claim commits
    MaxTime,        \* bound: clock ticks
    LeaseLen,       \* claim lease length in ticks (expiresAt = now + LeaseLen)
    AssignMode,     \* "probe": client probes highestSeq+1 (SPEC 2, 8; ticket 03)
                    \* "append": sequencer assigns seq (SPEC 5 (2), 8 "later optimization")
    AllowHandover,  \* planned handover enabled (SPEC 5; ticket 14)
    AllowTakeover,  \* manual takeover enabled (SPEC 5; ticket 14)
    AllowCrash,     \* devices may crash and restart (SPEC 9 Phase 1; ticket 05)
    AllowPartition, \* links may be cut and healed (SPEC 9 Phase 2; tickets 12, 15)
    TakeoverOnlyIfSeqDown, \* TRUE: the lead only takes over when the old
                    \* sequencer really is down (the human judged correctly).
                    \* FALSE: also when it is merely unreachable (SPEC 10 risk 3).
    CausalApply,    \* FALSE: SPEC 5 read literally: a member applies or
                    \* rejects each entry as it arrives, by comparing its term
                    \* with the highest term seen, and D starts at term+1 as
                    \* soon as the handover entry reaches it.
                    \* TRUE: an interpretation the spec does not state (causal
                    \* delivery): a member holds back an entry of term t until
                    \* it has applied the handover/takeover that started t, and
                    \* holds back a handover/takeover until it has every entry
                    \* its author had when writing it (the entry's `deps`).
    Mut             \* "none" for the spec as written, else the name of one
                    \* removed rule (see run.sh). Used only to show that each
                    \* property can fail.

ASSUME AssignMode \in {"probe", "append"}
ASSUME Mut \in {"none", "noTermCheck", "noTokenCheck", "noLeaseCheck",
                "noPrecondition", "restartFromPeers", "handoverNoStop",
                "handoverDirect", "allocWithoutCommit"}
ASSUME InitSeq \in Devices /\ Lead \in Devices

VARIABLES
    log,        \* log[d]: d's own signed, hash-linked device log (durable). SPEC 1, 8; ticket 02
    got,        \* got[d][a]: how many entries of a's log d has replicated (prefix). SPEC 6 "entries after N per author log"
    thread,     \* thread[d]: d's materialized view of the thread: set of [seq, id, term] (durable). SPEC 8
    claimsV,    \* claimsV[d]: claims d has applied: set of [tok, holder, exp] (durable)
    maxTerm,    \* maxTerm[d]: highest sequencerTerm d has seen (durable). SPEC 5 "Leases and fencing"
    starts,     \* starts[d]: term starts d has applied: set of [term, to] (durable)
    seqTerm,    \* seqTerm[d]: term d is acting as sequencer for, 0 if none (volatile, rebuilt on restart)
    nextSeq,    \* nextSeq[d]: next seq to assign, AssignMode = "append" only (volatile)
    up,         \* up[d]: device process running
    cut,        \* set of 2-device links that are partitioned
    now,        \* wall clock (perfect clocks: an assumption that favours the spec)
    holderTok,  \* holderTok[h]: claim token the agent on h holds, <<0,0>> if none
    nextId,     \* ghost: unique id of each thread message
    staleBad,   \* ghost: some device accepted something carrying a term below the highest it had seen
    fenceBad,   \* ghost: some sequencer accepted a holder write whose token was not the newest token granted
    dropBad,    \* ghost: some member rejected a commit made by the then-current-term sequencer
    event       \* trace only: the last step in SPEC 5 words (excluded from VIEW)

vars == <<log, got, thread, claimsV, maxTerm, starts, seqTerm, nextSeq, up,
          cut, now, holderTok, nextId, staleBad, fenceBad, dropBad, event>>
\* State identity for TLC (cfg VIEW): everything except the trace narration.
StateView == <<log, got, thread, claimsV, maxTerm, starts, seqTerm, nextSeq, up,
               cut, now, holderTok, nextId, staleBad, fenceBad, dropBad>>

NoTok == <<0, 0>>
StartTypes == {"genesis", "handover", "takeover"}

Max(S) == IF S = {} THEN 0 ELSE CHOOSE x \in S : \A y \in S : y <= x
MaxSeq(T) == Max({r.seq : r \in T})
Seqs(T) == {r.seq : r \in T}

\* Fencing token = (sequencerTerm, claimCounter), compared lexicographically. SPEC 5 "Leases and fencing"
TokLT(a, b) == a[1] < b[1] \/ (a[1] = b[1] /\ a[2] < b[2])
MaxTok(S) == IF S = {} THEN NoTok ELSE CHOOSE t \in S : \A u \in S : ~TokLT(t, u)

Entries(d) == {log[d][i] : i \in 1..Len(log[d])}
AllEntries == UNION {Entries(d) : d \in Devices}
AllCommits == {e \in AllEntries : e.type = "commit"}
AllClaims == {e \in AllEntries : e.type = "claim"}
AllStarts == {e \in AllEntries : e.type \in StartTypes}
TermIssued == Max({e.term : e \in AllStarts})

\* How much of a's log device d holds (its own log entirely).
Avail(d, a) == IF d = a THEN Len(log[d]) ELSE got[d][a]

\* What author a holds of every log when it writes an entry (hash links to
\* the heads it has seen). Only used when CausalApply = TRUE.
Frontier(a) == [x \in Devices |-> IF CausalApply THEN Avail(a, x) ELSE 0]

Reach(a, b) == a = b \/ {a, b} \notin cut
Talk(a, b) == up[a] /\ up[b] /\ Reach(a, b)
Links == {p \in SUBSET Devices : Cardinality(p) = 2}

\* Who d believes is the sequencer: the target of the start entry for the
\* highest term d has seen. Empty when d has seen a term but not its start.
SeqCandidates(d) == {s.to : s \in {x \in starts[d] : x.term = maxTerm[d]}}

\* SPEC 5: "Every member rejects writes and commits carrying a term below the
\* highest it has seen." Ticket 04.
TermOK(d, t) == Mut = "noTermCheck" \/ t >= maxTerm[d]

\* A device may act as sequencer while it is up and its sequencing term is
\* not below the highest term it has seen (its own commits carry seqTerm).
\* SPEC 5 "Invariants": "Only the current-term sequencer CASes."
ActiveSeq(s) == /\ up[s]
                /\ seqTerm[s] # 0
                /\ (seqTerm[s] = maxTerm[s] \/ Mut = "noTermCheck")

-----------------------------------------------------------------------------
Init ==
    /\ log = [d \in Devices |->
                IF d = InitSeq THEN <<[type |-> "genesis", term |-> 1, to |-> InitSeq,
                      deps |-> [x \in Devices |-> 0]]>>
                ELSE <<>>]
    /\ got = [d \in Devices |-> [a \in Devices |->
                IF a = InitSeq /\ d # a THEN 1 ELSE 0]]
    /\ thread = [d \in Devices |-> {}]
    /\ claimsV = [d \in Devices |-> {}]
    /\ maxTerm = [d \in Devices |-> 1]
    /\ starts = [d \in Devices |-> {[term |-> 1, to |-> InitSeq]}]
    /\ seqTerm = [d \in Devices |-> IF d = InitSeq THEN 1 ELSE 0]
    /\ nextSeq = [d \in Devices |-> IF d = InitSeq /\ AssignMode = "append" THEN 1 ELSE 0]
    /\ up = [d \in Devices |-> TRUE]
    /\ cut = {}
    /\ now = 0
    /\ holderTok = [d \in Devices |-> NoTok]
    /\ nextId = 0
    /\ staleBad = FALSE
    /\ fenceBad = FALSE
    /\ dropBad = FALSE
    /\ event = "pod created; d1 is sequencer for term 1"

-----------------------------------------------------------------------------
(* SPEC 8 "put(key, body, cond): send {key, body, cond, term} to the       *)
(* sequencer. It checks cond against its view, appends a commit entry to   *)
(* its log ... and returns the new etag." SPEC 2: sendMessage probes       *)
(* highestSeq+1 with ifNoneMatch:"*" and retries on PreconditionError.     *)
(* SPEC 5 (2): seq "assigned only by the current sequencer".               *)
(* Tickets 03 (put path), 04 (term on the request), 05 (seq from the log). *)
Put(c) ==
    /\ nextId < MaxMsgs
    /\ \E s \in SeqCandidates(c) :
        /\ Talk(c, s)
        /\ ActiveSeq(s)
        /\ TermOK(s, maxTerm[c])
        /\ LET t == seqTerm[s]
               k == IF AssignMode = "probe" THEN MaxSeq(thread[c]) + 1 ELSE nextSeq[s]
               e == [type |-> "commit", term |-> t, seq |-> k, id |-> nextId + 1,
                     cur |-> t = TermIssued]   \* cur: ghost, made by the then-current-term sequencer
           IN /\ (AssignMode = "probe" /\ Mut # "noPrecondition") => k \notin Seqs(thread[s])
              /\ log' = [log EXCEPT ![s] = Append(@, e)]
              /\ thread' = [thread EXCEPT ![s] = @ \cup {[seq |-> k, id |-> e.id, term |-> t]}]
              /\ nextSeq' = IF AssignMode = "append"
                              THEN [nextSeq EXCEPT ![s] = k + 1] ELSE nextSeq
              /\ nextId' = nextId + 1
              /\ staleBad' = (staleBad \/ maxTerm[c] < maxTerm[s] \/ t < maxTerm[s])
    /\ UNCHANGED <<got, claimsV, maxTerm, starts, seqTerm, up, cut, now, holderTok,
                   fenceBad, dropBad>>

(* Mutation only ("allocWithoutCommit"): the seq counter advances for a    *)
(* write whose commit record never reaches the log. Removes SPEC 5 (2):    *)
(* "a seq only exists once its commit record is in the sequencer's log".   *)
AllocWithoutCommit(s) ==
    /\ Mut = "allocWithoutCommit" /\ AssignMode = "append"
    /\ ActiveSeq(s)
    /\ nextSeq[s] <= MaxMsgs
    /\ nextSeq' = [nextSeq EXCEPT ![s] = @ + 1]
    /\ UNCHANGED <<log, got, thread, claimsV, maxTerm, starts, seqTerm, up, cut, now,
                   holderTok, nextId, staleBad, fenceBad, dropBad>>

(* SPEC 5 "Claim lease = claim(messageId, holder, token, expiresAt)        *)
(* committed by the sequencer." The model has one claimable message. A     *)
(* claim wins only if the sequencer's view has no unexpired claim on it    *)
(* (single winner, SPEC 9 Phase 1 "50 agents race ... exactly one wins";   *)
(* ticket 04 "Expired leases can be reclaimed with a higher token").       *)
Claim(h) ==
    /\ Cardinality(AllClaims) < MaxClaims
    /\ \E s \in SeqCandidates(h) :
        /\ Talk(h, s)
        /\ ActiveSeq(s)
        /\ TermOK(s, maxTerm[h])
        /\ Mut = "noLeaseCheck" \/ \A cl \in claimsV[s] : cl.exp <= now
        /\ LET t == seqTerm[s]
               n == Cardinality({x \in Entries(s) : x.type = "claim" /\ x.term = t}) + 1
               e == [type |-> "claim", term |-> t, tok |-> <<t, n>>, holder |-> h,
                     exp |-> now + LeaseLen]
           IN /\ log' = [log EXCEPT ![s] = Append(@, e)]
              /\ claimsV' = [claimsV EXCEPT ![s] = @ \cup
                               {[tok |-> e.tok, holder |-> h, exp |-> e.exp]}]
              /\ holderTok' = [holderTok EXCEPT ![h] = e.tok]
              /\ staleBad' = (staleBad \/ maxTerm[h] < maxTerm[s] \/ t < maxTerm[s])
    /\ UNCHANGED <<got, thread, maxTerm, starts, seqTerm, nextSeq, up, cut, now, nextId,
                   fenceBad, dropBad>>

(* SPEC 5: "The holder's later writes carry the token, and the sequencer   *)
(* rejects stale tokens." The token's term is the term the write carries,  *)
(* so after a handover the old holder's writes are rejected (ticket 14).   *)
(* One write per claim keeps the state space small.                        *)
ClaimWrite(h) ==
    /\ holderTok[h] # NoTok
    /\ \E s \in SeqCandidates(h) :
        /\ Talk(h, s)
        /\ ActiveSeq(s)
        /\ TermOK(s, holderTok[h][1])
        /\ Mut = "noTokenCheck" \/ ~TokLT(holderTok[h], MaxTok({cl.tok : cl \in claimsV[s]}))
        /\ LET e == [type |-> "cw", term |-> holderTok[h][1], tok |-> holderTok[h], holder |-> h]
           IN /\ log' = [log EXCEPT ![s] = Append(@, e)]
              /\ fenceBad' = (fenceBad \/ holderTok[h] # MaxTok({x.tok : x \in AllClaims}))
              /\ staleBad' = (staleBad \/ holderTok[h][1] < maxTerm[s] \/ seqTerm[s] < maxTerm[s])
    /\ holderTok' = [holderTok EXCEPT ![h] = NoTok]
    /\ UNCHANGED <<got, thread, claimsV, maxTerm, starts, seqTerm, nextSeq, up, cut, now,
                   nextId, dropBad>>

(* Replication: device d copies the next entry of author a's log from any  *)
(* reachable peer p that has it (SPEC 6: "every member replicates the      *)
(* pod"; "Sync = entries after N per author log plus sequencer commits").  *)
(* On arrival the entry is accepted or rejected by the SPEC 5 term rule.   *)
(* A handover entry naming d makes d the sequencer: "D starts at term+1".  *)
(* Tickets 11 (sync), 04 (member-side term check), 14 (handover).         *)
Replicate(d, a) ==
    /\ d # a
    /\ up[d]
    /\ \E p \in Devices \ {d} : Talk(d, p) /\ Avail(p, a) > got[d][a]
    /\ LET e == log[a][got[d][a] + 1]
           isStart == e.type \in StartTypes
           becomeSeq == isStart /\ e.to = d
       IN /\ CausalApply =>
                IF isStart THEN \A x \in Devices \ {d} : got[d][x] >= e.deps[x]
                ELSE \E st \in starts[d] : st.term = e.term
          /\ got' = [got EXCEPT ![d][a] = @ + 1]
          /\ IF TermOK(d, e.term)
             THEN /\ staleBad' = (staleBad \/ e.term < maxTerm[d])
                  /\ maxTerm' = [maxTerm EXCEPT ![d] = Max({@, e.term})]
                  /\ thread' = IF e.type = "commit"
                                 THEN [thread EXCEPT ![d] = @ \cup {[seq |-> e.seq, id |-> e.id, term |-> e.term]}]
                                 ELSE thread
                  /\ claimsV' = IF e.type = "claim"
                                  THEN [claimsV EXCEPT ![d] = @ \cup {[tok |-> e.tok, holder |-> e.holder, exp |-> e.exp]}]
                                  ELSE claimsV
                  /\ starts' = IF isStart
                                 THEN [starts EXCEPT ![d] = @ \cup {[term |-> e.term, to |-> e.to]}]
                                 ELSE starts
                  /\ seqTerm' = IF becomeSeq THEN [seqTerm EXCEPT ![d] = e.term] ELSE seqTerm
                  /\ nextSeq' = IF becomeSeq /\ AssignMode = "append"
                                  THEN [nextSeq EXCEPT ![d] = MaxSeq(thread[d]) + 1]
                                  ELSE nextSeq
                  /\ UNCHANGED dropBad
             ELSE /\ dropBad' = (dropBad \/ (e.type = "commit" /\ e.cur))
                  /\ UNCHANGED <<thread, claimsV, maxTerm, starts, seqTerm, nextSeq, staleBad>>
    /\ UNCHANGED <<log, up, cut, now, holderTok, nextId, fenceBad>>

(* SPEC 5 "Handover (a) planned: the current sequencer writes              *)
(* handover(term+1, to=D) and stops; D starts at term+1." D starts when    *)
(* the handover entry reaches it (Replicate). Ticket 14.                   *)
Handover(s) ==
    /\ AllowHandover
    /\ ActiveSeq(s)
    /\ TermIssued < MaxTerm
    /\ \E dd \in Devices \ {s} :
        LET t == seqTerm[s] + 1
            e == [type |-> "handover", term |-> t, to |-> dd, deps |-> Frontier(s)]
        IN /\ log' = [log EXCEPT ![s] = Append(@, e)]
           /\ IF Mut = "handoverNoStop"
                \* mutation: the old sequencer keeps serving at its old term
                THEN UNCHANGED <<maxTerm, starts, seqTerm, nextSeq, got>>
              ELSE IF Mut = "handoverDirect"
                \* mutation: D is told directly and starts at once, without
                \* first receiving the old sequencer's log up to the handover
                THEN /\ up[dd]
                     /\ maxTerm' = [maxTerm EXCEPT ![s] = t, ![dd] = t]
                     /\ starts' = [starts EXCEPT ![s] = @ \cup {[term |-> t, to |-> dd]},
                                                 ![dd] = @ \cup {[term |-> t, to |-> dd]}]
                     /\ seqTerm' = [seqTerm EXCEPT ![s] = 0, ![dd] = t]
                     /\ nextSeq' = IF AssignMode = "append"
                                     THEN [nextSeq EXCEPT ![s] = 0, ![dd] = MaxSeq(thread[dd]) + 1]
                                     ELSE nextSeq
                     /\ UNCHANGED got
              ELSE /\ maxTerm' = [maxTerm EXCEPT ![s] = t]
                   /\ starts' = [starts EXCEPT ![s] = @ \cup {[term |-> t, to |-> dd]}]
                   /\ seqTerm' = [seqTerm EXCEPT ![s] = 0]
                   /\ nextSeq' = [nextSeq EXCEPT ![s] = 0]
                   /\ UNCHANGED got
    /\ UNCHANGED <<thread, claimsV, up, cut, now, holderTok, nextId, staleBad, fenceBad, dropBad>>

(* SPEC 5 "Handover (b) failover: a lead/admin device ... signs            *)
(* takeover(term+1) after the lease timeout." The model reads "after the   *)
(* lease timeout" as "the lead cannot reach the sequencer it knows of";    *)
(* the spec gives the old sequencer no rule to stop on its own.            *)
(* SPEC 5 (2): "the next one picks up from the highest seq replicated to   *)
(* any reachable member". The spec does not say who becomes sequencer;     *)
(* the model makes the signing lead the new sequencer. Ticket 14.          *)
Takeover ==
    /\ AllowTakeover
    /\ up[Lead]
    /\ seqTerm[Lead] = 0
    /\ maxTerm[Lead] < MaxTerm
    /\ \E old \in SeqCandidates(Lead) :
        /\ old # Lead
        /\ ~Talk(Lead, old)
        /\ TakeoverOnlyIfSeqDown => ~up[old]
    /\ LET t == maxTerm[Lead] + 1
           e == [type |-> "takeover", term |-> t, to |-> Lead, deps |-> Frontier(Lead)]
           reachable == {r \in Devices : Talk(Lead, r)}
           resume == Max({MaxSeq(thread[r]) : r \in reachable}) + 1
       IN /\ log' = [log EXCEPT ![Lead] = Append(@, e)]
          /\ maxTerm' = [maxTerm EXCEPT ![Lead] = t]
          /\ starts' = [starts EXCEPT ![Lead] = @ \cup {[term |-> t, to |-> Lead]}]
          /\ seqTerm' = [seqTerm EXCEPT ![Lead] = t]
          /\ nextSeq' = IF AssignMode = "append"
                          THEN [nextSeq EXCEPT ![Lead] = resume] ELSE nextSeq
    /\ UNCHANGED <<got, thread, claimsV, up, cut, now, holderTok, nextId, staleBad,
                   fenceBad, dropBad>>

(* SPEC 9 Phase 1: "Kill the sequencer process mid-write, restart it, and  *)
(* seq resumes with no gap and no reuse." Ticket 05: "rebuilds its state   *)
(* from its log". A step is atomic, so "mid-write" means between steps:    *)
(* a put either has its commit in the log or did not happen.               *)
Crash(d) ==
    /\ AllowCrash
    /\ up[d]
    /\ up' = [up EXCEPT ![d] = FALSE]
    /\ seqTerm' = [seqTerm EXCEPT ![d] = 0]
    /\ nextSeq' = [nextSeq EXCEPT ![d] = 0]
    /\ UNCHANGED <<log, got, thread, claimsV, maxTerm, starts, cut, now, holderTok,
                   nextId, staleBad, fenceBad, dropBad>>

\* The seqs a restarting device would see if it rebuilt only from what its
\* peers already hold (mutation "restartFromPeers"): own commits not yet
\* replicated to anyone are ignored.
PeerHeld(d) ==
    LET n == Max({got[p][d] : p \in Devices \ {d}})
        unrep == {log[d][i] : i \in (n + 1)..Len(log[d])}
    IN {r \in thread[d] : ~\E e \in unrep : e.type = "commit" /\ e.id = r.id}

Restart(d) ==
    /\ AllowCrash
    /\ ~up[d]
    /\ up' = [up EXCEPT ![d] = TRUE]
    /\ seqTerm' = [seqTerm EXCEPT ![d] =
                     IF [term |-> maxTerm[d], to |-> d] \in starts[d] THEN maxTerm[d] ELSE 0]
    /\ nextSeq' = IF AssignMode = "append"
                    THEN [nextSeq EXCEPT ![d] =
                            IF Mut = "restartFromPeers" THEN MaxSeq(PeerHeld(d)) + 1
                            ELSE MaxSeq(thread[d]) + 1]
                    ELSE nextSeq
    /\ UNCHANGED <<log, got, thread, claimsV, maxTerm, starts, cut, now, holderTok,
                   nextId, staleBad, fenceBad, dropBad>>

Cut(l) == AllowPartition /\ l \notin cut /\ cut' = cut \cup {l}
          /\ UNCHANGED <<log, got, thread, claimsV, maxTerm, starts, seqTerm, nextSeq, up,
                         now, holderTok, nextId, staleBad, fenceBad, dropBad>>
Heal(l) == l \in cut /\ cut' = cut \ {l}
          /\ UNCHANGED <<log, got, thread, claimsV, maxTerm, starts, seqTerm, nextSeq, up,
                         now, holderTok, nextId, staleBad, fenceBad, dropBad>>
Tick == now < MaxTime /\ now' = now + 1
          /\ UNCHANGED <<log, got, thread, claimsV, maxTerm, starts, seqTerm, nextSeq, up,
                         cut, holderTok, nextId, staleBad, fenceBad, dropBad>>

Step ==
    \/ \E d \in Devices : Put(d) \/ Claim(d) \/ ClaimWrite(d) \/ Handover(d)
                         \/ Crash(d) \/ Restart(d) \/ AllocWithoutCommit(d)
    \/ \E d, a \in Devices : Replicate(d, a)
    \/ Takeover
    \/ \E l \in Links : Cut(l) \/ Heal(l)
    \/ Tick

-----------------------------------------------------------------------------
(* Trace narration: describes each step in the spec's words, computed from *)
(* what changed. It only feeds counterexample output.                      *)
Str(x) == ToString(x)
Say(e) ==
    CASE e.type = "commit"   -> "commit seq " \o Str(e.seq) \o " = message " \o Str(e.id)
                                \o " (term " \o Str(e.term) \o ")"
      [] e.type = "claim"    -> "claim(msg, holder=" \o Str(e.holder) \o ", token=" \o Str(e.tok)
                                \o ", expiresAt=" \o Str(e.exp) \o ")"
      [] e.type = "cw"       -> "write by claim holder " \o Str(e.holder) \o " with token " \o Str(e.tok)
      [] e.type = "handover" -> "handover(term " \o Str(e.term) \o ", to=" \o Str(e.to) \o ")"
      [] e.type = "takeover" -> "takeover(term " \o Str(e.term) \o ") signed by lead " \o Str(e.to)
      [] OTHER               -> "genesis"
Narrate ==
    LET grew == {d \in Devices : Len(log'[d]) > Len(log[d])}
        repl == {<<d, a>> \in Devices \X Devices : got'[d][a] > got[d][a]}
    IN CASE grew # {} ->
              LET d == CHOOSE x \in grew : TRUE
                  e == log'[d][Len(log'[d])]
              IN Str(d) \o (IF seqTerm[d] # 0 THEN " (sequencer, term " \o Str(seqTerm[d]) \o ")" ELSE "")
                 \o " appends to its log: " \o Say(e)
         [] repl # {} ->
              LET da == CHOOSE x \in repl : TRUE
                  d == da[1]
                  a == da[2]
                  e == log[a][got'[d][a]]
                  ok == maxTerm'[d] # maxTerm[d] \/ thread'[d] # thread[d] \/ claimsV'[d] # claimsV[d]
                        \/ starts'[d] # starts[d] \/ e.term >= maxTerm[d]
              IN Str(d) \o " receives from " \o Str(a) \o "'s log: " \o Say(e)
                 \o (IF ok THEN " -> accepted" ELSE " -> REJECTED (term " \o Str(e.term)
                      \o " below highest seen " \o Str(maxTerm[d]) \o ")")
                 \o (IF seqTerm'[d] # seqTerm[d] THEN "; " \o Str(d) \o " starts as sequencer for term "
                      \o Str(seqTerm'[d]) ELSE "")
         [] up' # up ->
              LET d == CHOOSE x \in Devices : up'[x] # up[x]
              IN IF up'[d] THEN Str(d) \o " restarts and rebuilds from its log"
                    \o (IF seqTerm'[d] # 0 THEN " (sequencer for term " \o Str(seqTerm'[d])
                         \o (IF AssignMode = "append" THEN ", next seq " \o Str(nextSeq'[d]) ELSE "")
                         \o ")" ELSE "")
                 ELSE Str(d) \o " crashes"
         [] cut' # cut ->
              IF cut \subseteq cut' THEN "network partition cuts link " \o Str(CHOOSE l \in cut' \ cut : TRUE)
              ELSE "link heals: " \o Str(CHOOSE l \in cut \ cut' : TRUE)
         [] now' # now -> "time passes: now = " \o Str(now')
         [] OTHER -> "sequencer advances its seq counter without writing a commit (mutation)"

Next == Step /\ event' = Narrate


Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
(* Properties. Each has a plain-language statement in the skill.           *)

\* P1 SPEC 5 (2): committed seq is "never reused". Any two commit records in
\* any sequencer's log with the same seq carry the same message.
NoSeqReuse ==
    \A e1, e2 \in AllCommits : e1.seq = e2.seq => e1.id = e2.id

\* P2 SPEC 5 (2) "gap-free ... It never skips": the committed seqs are 1..n.
NoGap ==
    LET S == {e.seq : e \in AllCommits} IN S = 1..Cardinality(S)

\* P3 SPEC 1, 5 "single-winner claims": two claims on the message for
\* different holders never have overlapping leases [expiresAt-LeaseLen, expiresAt).
SingleHolder ==
    \A c1, c2 \in AllClaims :
        c1.holder # c2.holder =>
            (c1.exp <= c2.exp - LeaseLen \/ c2.exp <= c1.exp - LeaseLen)

\* P4 SPEC 2, 5 "a stale holder's writes must be rejected": a holder write is
\* only accepted if it carries the newest token ever granted for the message.
FencedWrites == ~fenceBad

\* P5 SPEC 5 "Every member rejects writes and commits carrying a term below
\* the highest it has seen" (sequencer and members alike).
StaleTermRejected == ~staleBad

\* P6 SPEC 9 Phase 2 "identical logs on both devices": no two members' views
\* (or one member's view) hold different messages at the same seq.
ViewsAgree ==
    \A d1, d2 \in Devices : \A r1 \in thread[d1], r2 \in thread[d2] :
        r1.seq = r2.seq => r1.id = r2.id

\* P7 SPEC 5 "A write is committed once it's in the sequencer's log": no member
\* ever rejects (and so permanently misses) a commit that the sequencer of the
\* then-current term made.
CommittedNeverDropped == ~dropBad

\* P8 SPEC 1, 5 "One designated sequencer per pod ... term = fencing epoch":
\* each term has one sequencer.
OneSequencerPerTerm ==
    \A s1, s2 \in AllStarts : s1.term = s2.term => s1.to = s2.to

TypeOK ==
    /\ \A d \in Devices : seqTerm[d] \in 0..MaxTerm /\ maxTerm[d] \in 1..MaxTerm
    /\ now \in 0..MaxTime
    /\ cut \subseteq Links
=============================================================================
