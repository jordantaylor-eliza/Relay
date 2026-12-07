#!/usr/bin/env bash
# Model-check the Relay pod sequencer design (docs/SPEC.md section 5) with TLC.
#
#   ./run.sh              run every check in the table below
#   ./run.sh base         run only checks whose id starts with "base" (any prefix works)
#   ./run.sh --list       print the table
#   ./run.sh --adhoc PASS "NoGap" "DEV=3 MaxMsgs=3"   one exploratory check, not in the table
#
# Each check runs TLC on PodSequencer.tla with a generated config and compares
# the outcome with the expected one. Exit code 0 means every check matched its
# expectation. Logs and counterexample traces go to out/<id>.log.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
cd "$here"

# ---------------------------------------------------------------------------
# Defaults for every check. A check overrides any of these with KEY=VALUE.
# DEV=2 means {d1, d2}; DEV=3 means {d1, d2, d3}. d1 is sequencer for term 1,
# d2 is the lead/admin device.
DEFAULTS="DEV=2 MaxTerm=2 MaxMsgs=2 MaxClaims=0 MaxTime=0 LeaseLen=1 AssignMode=probe \
AllowHandover=TRUE AllowTakeover=FALSE AllowCrash=TRUE AllowPartition=TRUE \
TakeoverOnlyIfSeqDown=TRUE CausalApply=TRUE Mut=none"

SEQ_INV="NoSeqReuse NoGap ViewsAgree CommittedNeverDropped OneSequencerPerTerm StaleTermRejected"
CLAIM_INV="SingleHolder FencedWrites StaleTermRejected OneSequencerPerTerm"

# ---------------------------------------------------------------------------
# id | expect | invariants | overrides
#
# base-*   : the spec plus the one interpretation it needs (CausalApply), no
#            takeover. Every property is expected to PASS. base-literal-2dev
#            shows the literal reading is enough for a 2-device pod.
# asis-*   : the spec as written (takeover on, literal term rule): the
#            properties that still PASS there.
# finding-*: the spec as written. These FAIL today; each is a finding about
#            docs/SPEC.md, reported in the skill. Do not "fix" them by
#            weakening the model.
# mut-*    : one spec rule removed from a base config. Each must FAIL; this
#            shows the property can fail and which rule guards it.
CHECKS=$(cat <<EOF
base-seq-probe       |PASS|$SEQ_INV        |DEV=3 MaxTerm=3 MaxMsgs=3
base-seq-append      |PASS|$SEQ_INV        |DEV=3 MaxTerm=3 MaxMsgs=3 AssignMode=append
base-claims          |PASS|$CLAIM_INV      |DEV=2 MaxTerm=3 MaxMsgs=0 MaxClaims=3 MaxTime=3
base-literal-2dev    |PASS|$SEQ_INV        |DEV=2 MaxTerm=3 MaxMsgs=3 CausalApply=FALSE
asis-gap-probe       |PASS|NoGap StaleTermRejected|DEV=2 MaxTerm=3 MaxMsgs=3 AllowTakeover=TRUE CausalApply=FALSE
asis-gap-append      |PASS|NoGap StaleTermRejected|DEV=2 MaxTerm=3 MaxMsgs=3 AllowTakeover=TRUE CausalApply=FALSE AssignMode=append
asis-claims-term     |PASS|StaleTermRejected|DEV=2 MaxTerm=3 MaxMsgs=0 MaxClaims=2 MaxTime=2 AllowTakeover=TRUE CausalApply=FALSE
finding-takeover-reuse|FAIL|NoSeqReuse     |AllowTakeover=TRUE AllowHandover=FALSE
finding-takeover-views|FAIL|ViewsAgree     |AllowTakeover=TRUE AllowHandover=FALSE
finding-takeover-drop|FAIL|CommittedNeverDropped|AllowTakeover=TRUE AllowHandover=FALSE
finding-takeover-split|FAIL|FencedWrites   |AllowTakeover=TRUE AllowHandover=FALSE MaxMsgs=0 MaxClaims=2 MaxTime=1
finding-takeover-2claims|FAIL|SingleHolder |AllowTakeover=TRUE AllowHandover=FALSE MaxMsgs=0 MaxClaims=2 MaxTime=1
finding-partition-split|FAIL|FencedWrites  |AllowTakeover=TRUE AllowHandover=FALSE AllowCrash=FALSE TakeoverOnlyIfSeqDown=FALSE MaxMsgs=0 MaxClaims=2 MaxTime=1
finding-term-collision|FAIL|OneSequencerPerTerm|DEV=3 AllowTakeover=TRUE MaxMsgs=0
finding-late-commit  |FAIL|CommittedNeverDropped|DEV=3 CausalApply=FALSE
finding-handover-chain|FAIL|NoSeqReuse     |DEV=3 MaxTerm=3 CausalApply=FALSE
mut-noPrecondition   |FAIL|NoSeqReuse      |DEV=3 MaxTerm=3 Mut=noPrecondition
mut-restartFromPeers |FAIL|NoSeqReuse      |DEV=3 MaxTerm=3 AssignMode=append Mut=restartFromPeers
mut-allocWithoutCommit|FAIL|NoGap          |DEV=3 MaxTerm=3 AssignMode=append Mut=allocWithoutCommit
mut-handoverNoStop   |FAIL|OneSequencerPerTerm|DEV=3 MaxTerm=3 Mut=handoverNoStop
mut-handoverNoStop-views|FAIL|ViewsAgree   |DEV=3 MaxTerm=3 Mut=handoverNoStop
mut-handoverDirect   |FAIL|CommittedNeverDropped|DEV=3 MaxTerm=3 Mut=handoverDirect
mut-noTermCheck      |FAIL|StaleTermRejected|DEV=2 MaxTerm=3 MaxMsgs=0 MaxClaims=3 MaxTime=3 Mut=noTermCheck
mut-noTokenCheck     |FAIL|FencedWrites    |DEV=2 MaxTerm=3 MaxMsgs=0 MaxClaims=3 MaxTime=3 Mut=noTokenCheck
mut-noLeaseCheck     |FAIL|SingleHolder    |DEV=2 MaxTerm=3 MaxMsgs=0 MaxClaims=3 MaxTime=3 Mut=noLeaseCheck
EOF
)

if [[ "${1:-}" == "--list" ]]; then
  echo "$CHECKS" | sed 's/ *|/ |/g'
  exit 0
fi
if [[ "${1:-}" == "--adhoc" ]]; then
  # ./run.sh --adhoc PASS|FAIL "Invariant ..." "KEY=VALUE ..."  (one exploratory check)
  CHECKS="adhoc|${2:?expect}|${3:?invariants}|${4:-}"
  set -- ""
fi
filter="${1:-}"

# ---------------------------------------------------------------------------
# Tools
find_java() {
  if [[ -n "${JAVA:-}" ]]; then echo "$JAVA"; return; fi
  for j in /opt/homebrew/opt/openjdk/bin/java /usr/local/opt/openjdk/bin/java; do
    [[ -x "$j" ]] && { echo "$j"; return; }
  done
  if java -version >/dev/null 2>&1; then echo java; return; fi
  echo "no working java found; install with: brew install openjdk (or set JAVA=/path/to/java)" >&2
  exit 2
}
JAVA_BIN="$(find_java)"
[[ -f tools/tla2tools.jar ]] || ./fetch-tla2tools.sh
./fetch-tla2tools.sh >/dev/null

mkdir -p out
rm -rf out/states

get() {  # $1 = key, $2 = overrides; the last KEY=VALUE for the key wins
  local pair val=""
  for pair in $DEFAULTS $2; do
    [[ "${pair%%=*}" == "$1" ]] && val="${pair#*=}"
  done
  echo "$val"
}

cfg_for() {  # $1 = invariants, $2 = overrides -> config on stdout
  echo "CONSTANTS"
  echo "  d1 = d1"
  echo "  d2 = d2"
  echo "  d3 = d3"
  if [[ "$(get DEV "$2")" == 3 ]]; then echo "  Devices = {d1, d2, d3}"; else echo "  Devices = {d1, d2}"; fi
  echo "  InitSeq = d1"
  echo "  Lead = d2"
  local k
  for k in MaxTerm MaxMsgs MaxClaims MaxTime LeaseLen AllowHandover AllowTakeover \
           AllowCrash AllowPartition TakeoverOnlyIfSeqDown CausalApply; do
    echo "  $k = $(get $k "$2")"
  done
  echo "  AssignMode = \"$(get AssignMode "$2")\""
  echo "  Mut = \"$(get Mut "$2")\""
  echo "SPECIFICATION Spec"
  echo "VIEW StateView"
  echo "INVARIANTS TypeOK $1"
}

printf '%-26s %-6s %-6s %-6s %12s %7s  %s\n' CHECK EXPECT GOT OK STATES SECS INVARIANTS
fail=0
while IFS='|' read -r id expect invs overrides; do
  id="$(echo "$id" | xargs)"; expect="$(echo "$expect" | xargs)"
  invs="$(echo "$invs" | xargs)"; overrides="$(echo "$overrides" | xargs)"
  [[ -z "$id" ]] && continue
  [[ -n "$filter" && "$id" != "$filter"* ]] && continue
  cfg_for "$invs" "$overrides" > "out/$id.cfg"
  start=$(date +%s)
  set +e
  "$JAVA_BIN" -XX:+UseParallelGC -cp tools/tla2tools.jar tlc2.TLC \
    -config "out/$id.cfg" -workers auto -deadlock -difftrace \
    -metadir "out/states/$id" PodSequencer.tla > "out/$id.log" 2>&1
  set -e
  secs=$(( $(date +%s) - start ))
  states=$(grep -Eo '[0-9,]+ distinct states found' "out/$id.log" | tail -1 | cut -d' ' -f1 || true)
  if grep -q "No error has been found" "out/$id.log"; then got=PASS; shown="$invs"
  elif v=$(grep -Eo 'Invariant [A-Za-z]+ is violated' "out/$id.log" | head -1 || true); [[ -n "$v" ]]; then
    got=FAIL; shown="$(echo "$v" | awk '{print $2}') violated -> out/$id.trace"
    # Counterexample in the spec's words: one line per step.
    grep -E '^/\\ event = ' "out/$id.log" | sed -E 's/^\/\\ event = "(.*)"$/\1/' | nl -w2 -s'. ' > "out/$id.trace"
  else got=ERROR; shown="see out/$id.log"; fi
  if [[ "$got" == "$expect" ]]; then ok=yes; else ok=NO; fail=1; fi
  printf '%-26s %-6s %-6s %-6s %12s %7s  %s\n' "$id" "$expect" "$got" "$ok" "${states:-?}" "$secs" "$shown"
done <<< "$CHECKS"

if [[ $fail -ne 0 ]]; then
  echo
  echo "Some checks did not match their expected outcome. See the skill"
  echo ".claude/skills/verify-pod-sequencer/SKILL.md, section 'Reading a result'."
  exit 1
fi
echo
echo "All checks matched their expected outcome."
