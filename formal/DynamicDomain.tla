---- MODULE DynamicDomain ----
EXTENDS RoundDomain
CONSTANTS Delay, InitialSnapshot, Absent, Effects(_)

\* Position 0 is the shared anchor. Use empty effects for a virtual
\* root; for a pinned genesis include its actual round-zero effects.
Source(x,i) == IF i = 0 THEN 0 ELSE Round(x.chain[i])
Edge(x) == IF x.len = 0 THEN Base ELSE Source(x,x.len) + 1
Increasing(x) ==
    /\ Base \in Nat /\ x.len \in Nat
    /\ \A i \in 1..x.len : Source(x,i) \in Nat /\ Base <= Source(x,i)
    /\ \A i,j \in 1..x.len : i < j => Source(x,i) < Source(x,j)

Indexed(x) ==
    /\ \A k \in Nat :
          /\ x.index[-1][k] = IF k = 0 THEN InitialSnapshot ELSE Absent
          /\ \A i \in Nat :
                x.index[i][k] =
                  IF i > x.len THEN x.index[x.len][k]
                  ELSE IF k \in DOMAIN x.writes[i] THEN x.writes[i][k]
                  ELSE x.index[i-1][k]

\* Effects is the deterministic net activation-key map of a completed
\* block (its ID binds the whole prefix). An unfinished block may issue
\* arbitrary delayed writes. Values are resolved, ordered full snapshots.
Applied(x) ==
    /\ Increasing(x) /\ x.chain[0] = Root
    /\ Delay \in Nat /\ Delay > 0 /\ InitialSnapshot # Absent
    /\ x.frontier \in Nat /\ x.frontier <= Edge(x)
    /\ \A i \in 0..x.len :
          /\ Source(x,i) < x.frontier => x.writes[i] = Effects(x.chain[i])
          /\ \A k \in DOMAIN x.writes[i] : k \in Nat /\ Source(x,i) + Delay <= k
    /\ Indexed(x)

Auth(x,r) == r \in Nat /\ r < x.frontier + Delay
Extends(x,y) == Prefix(x.chain,x.len,y.chain,y.len)
Value(x,k) == x.index[x.len][k]
Keys(x,r) == {k \in 0..r : Value(x,k) # Absent}
Greatest(S,k) == k \in S /\ \A j \in S : j <= k
Lookup(x,r) == Value(x,CHOOSE k \in Keys(x,r) : Greatest(Keys(x,r),k))

\* One observer's finite trace, starting at the anchor (possibly with
\* unprocessed genesis). Even an atomic import plus application must
\* authenticate a new tip against the OLD exclusive horizon.
Horizon(x) == x.frontier + Delay
Advance(x,y) ==
    /\ Extends(x,y) /\ x.frontier <= y.frontier
    /\ x.len < y.len => Auth(x,Source(y,y.len))

Trace(t,n) ==
    /\ n \in Nat /\ t[0].len = 0
    /\ \A i \in 0..n : Applied(t[i])
    /\ \A i \in 1..n : Advance(t[i-1],t[i])

\* Exclude position zero: a trusted anchor is not a live round.
Below(x,r) == \A j \in 1..x.len : Source(x,j) \in Base..(r-1)

First(t,i,r) == Auth(t[i],r) /\ \A j \in 0..(i-1) : ~Auth(t[j],r)

CONSTANTS Views, Signers(_)

\* Views includes historical states, not just the last state of each
\* observer. Members is a selector, not an agreement premise: any one
\* authenticated observation suffices, independently for each round.
Group(x,r) == Signers(Lookup(x,r))
Seen(r) == \E x \in Views : Auth(x,r)
Selector == \A r \in Nat : Seen(r) =>
                \E x \in Views : Auth(x,r) /\ Members(r) = Group(x,r)
Same(r) == \A x,y \in Views :
              Auth(x,r) /\ Auth(y,r) => Lookup(x,r) = Lookup(y,r)
Through(h) == h \in Int /\ \A r \in Base..h : Seen(r) /\ Same(r)

\* The historical verifier may differ for each certificate, including
\* imported proofs and skipped rounds. Only honest votes need support.
LocalQC(r,b) == \E x \in Views : Auth(x,r) /\ Certified(Group(x,r),v,b)
LocalSupport(b) ==
    LET a == Parent(b) IN
    /\ a = Root \/ (a \in Real /\ Round(a) \in Base..(Round(b)-1)
                    /\ LocalQC(Round(a),a))
    /\ \A r \in Base..(Round(b)-1) :
          a = Root \/ Round(a) < r => LocalQC(r,Dummy(r))
LocalRules(x,r) ==
    /\ Committee(Group(x,r),Faults(r))
    /\ SingleChoice(Group(x,r),Faults(r),v,AtRound(r))
    /\ Exclusive(Group(x,r),Faults(r),v,Dummy(r),Final(r))
    /\ \A i \in Group(x,r) \ Faults(r), b \in AtRound(r) :
          <<i,b>> \in v => LocalSupport(b)

LocalOutput(x) ==
    /\ x.len \in Nat /\ x.chain[0] = Root
    /\ \A j \in 1..x.len :
          LET b == x.chain[j] IN
          b \in Real /\ Parent(b) = x.chain[j-1] /\ LocalQC(Round(b),b)
    /\ x.len = 0 \/ LocalQC(Source(x,x.len),Final(Source(x,x.len)))

====
