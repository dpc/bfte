---- MODULE ScheduleStability ----
EXTENDS RoundAncestry
CONSTANTS Delay, InitialSnapshot, Absent, Effects(_)

\* Position 0 is the shared anchor. Use empty effects for a virtual
\* root; for a pinned genesis include its actual round-zero effects.
Source(x,i) == IF i = 0 THEN 0 ELSE Round(x.chain[i])
Edge(x) == IF x.len = 0 THEN Base ELSE Source(x,x.len) + 1
Increasing(x) ==
    /\ Base \in Nat /\ x.len \in Nat
    /\ \A i \in 1..x.len : Source(x,i) \in Nat /\ Base <= Source(x,i)
    /\ \A i,j \in 1..x.len : i < j => Source(x,i) < Source(x,j)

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
    /\ \A k \in Nat :
          /\ x.index[-1][k] = IF k = 0 THEN InitialSnapshot ELSE Absent
          /\ \A i \in Nat :
                x.index[i][k] =
                  IF i > x.len THEN x.index[x.len][k]
                  ELSE IF k \in DOMAIN x.writes[i] THEN x.writes[i][k]
                  ELSE x.index[i-1][k]

Auth(x,r) == r \in Nat /\ r < x.frontier + Delay
Extends(x,y) == Prefix(x.chain,x.len,y.chain,y.len)
Value(x,k) == x.index[x.len][k]
Keys(x,r) == {k \in 0..r : Value(x,k) # Absent}
Greatest(S,k) == k \in S /\ \A j \in S : j <= k
Lookup(x,r) == Value(x,CHOOSE k : Greatest(Keys(x,r),k))

LEMMA Extra ==
    ASSUME NEW x, NEW y, Applied(x), Applied(y), Extends(x,y),
           NEW i \in 0..y.len, i > x.len
    PROVE x.frontier <= Source(y,i)
<1>1. Increasing(x) /\ Increasing(y) /\ x.frontier \in Nat /\ x.frontier <= Edge(x)
      BY Zenon DEF Applied
<1>2. i \in 1..y.len /\ (x.len > 0 => x.len \in 1..y.len)
      BY Z3, <1>1 DEF Increasing
<1>3. Source(x,x.len) = Source(y,x.len)
      BY Z3, <1>1 DEF Increasing, Extends, Prefix, Source
<1> QED BY Z3, <1>1, <1>2, <1>3 DEF Increasing, Edge

LEMMA Matching ==
    ASSUME NEW x, NEW y, Applied(x), Applied(y), Extends(x,y),
           NEW r, Auth(x,r), Auth(y,r), NEW k \in 0..r, NEW i \in 0..y.len
    PROVE IF i <= x.len THEN
              (k \in DOMAIN x.writes[i] \/ k \in DOMAIN y.writes[i]) =>
                  x.writes[i] = y.writes[i]
          ELSE k \notin DOMAIN y.writes[i]
<1>1. Source(y,i) \in Nat /\ x.frontier \in Nat /\ y.frontier \in Nat /\ Delay \in Nat
      BY Z3 DEF Applied, Increasing, Source
<1>2. i <= x.len => i \in 0..x.len /\ Source(x,i) = Source(y,i) /\ x.chain[i] = y.chain[i]
      BY Z3 DEF Extends, Prefix, Source, Applied, Increasing
<1>3. i > x.len => x.frontier <= Source(y,i)
      BY Zenon, Extra
<1> QED BY Z3, <1>1, <1>2, <1>3 DEF Auth, Applied, Increasing

\* The ghost index starts before the anchor and stutters past the tip.
LEMMA IndexStep ==
    ASSUME NEW x, Applied(x), NEW i \in Nat, NEW k \in Nat
    PROVE x.index[i][k] =
            IF i > x.len THEN x.index[i-1][k]
            ELSE IF k \in DOMAIN x.writes[i] THEN x.writes[i][k]
            ELSE x.index[i-1][k]
<1>1. x.len \in Nat BY Zenon DEF Applied, Increasing
<1>2. i > x.len => x.index[i-1][k] = x.index[x.len][k]
      BY Z3, <1>1 DEF Applied
<1> QED BY Z3, <1>1, <1>2 DEF Applied

THEOREM StableIndex ==
    ASSUME NEW x, NEW y, Applied(x), Applied(y), Extends(x,y),
           NEW r, Auth(x,r), Auth(y,r), NEW k \in 0..r
    PROVE Value(x,k) = Value(y,k)
<1> DEFINE Diff == {i \in 0..y.len : x.index[i][k] # y.index[i][k]}
<1>1. x.len \in Nat /\ y.len \in Nat /\ x.len <= y.len /\ k \in Nat
      BY Z3 DEF Applied, Increasing, Extends, Prefix, Auth
<1>2. x.index[-1][k] = y.index[-1][k] BY Z3, <1>1 DEF Applied
<1>3. Diff \subseteq Nat BY Z3, <1>1 DEF Diff
<1>4. Diff = {}
  <2>1. SUFFICES ASSUME Diff # {} PROVE FALSE BY Zenon
  <2>2. PICK i \in Diff : \A j \in Diff : ~(j < i) BY Zenon, Minimum, <1>3, <2>1
  <2>3. i \in Nat /\ i \in 0..y.len BY Zenon, <1>3, <2>2 DEF Diff
  <2>4. x.index[i-1][k] = y.index[i-1][k]
        BY Z3, <1>1, <1>2, <2>2, <2>3 DEF Diff
  <2>5. IF i <= x.len THEN
            (k \in DOMAIN x.writes[i] \/ k \in DOMAIN y.writes[i]) =>
                x.writes[i] = y.writes[i]
        ELSE k \notin DOMAIN y.writes[i]
        BY Zenon, <2>3, Matching
  <2> QED BY Z3, <1>1, <2>2, <2>3, <2>4, <2>5, IndexStep DEF Diff
<1> QED BY Z3, <1>1, <1>4 DEF Value, Applied, Diff

LEMMA Present ==
    ASSUME NEW x, Applied(x)
    PROVE Value(x,0) = InitialSnapshot
<1> DEFINE Missing == {i \in 0..x.len : x.index[i][0] # InitialSnapshot}
<1>1. x.len \in Nat /\ Delay \in Nat /\ Delay > 0 BY Zenon DEF Applied, Increasing
<1>2. \A i \in 0..x.len : Source(x,i) \in Nat BY Z3, <1>1 DEF Applied, Increasing, Source
<1>3. \A i \in 0..x.len : 0 \notin DOMAIN x.writes[i] BY Z3, <1>1, <1>2 DEF Applied
<1>4. Missing \subseteq Nat BY Z3, <1>1 DEF Missing
<1>5. Missing = {}
  <2>1. SUFFICES ASSUME Missing # {} PROVE FALSE BY Zenon
  <2>2. PICK i \in Missing : \A j \in Missing : ~(j < i) BY Zenon, Minimum, <1>4, <2>1
  <2> QED BY Z3, <1>1, <1>3, <2>2 DEF Missing, Applied
<1> QED BY Z3, <1>1, <1>5 DEF Missing, Value

LEMMA LookupKey ==
    ASSUME NEW x, Applied(x), NEW r \in Nat
    PROVE Greatest(Keys(x,r),CHOOSE k : Greatest(Keys(x,r),k))
<1> DEFINE Gaps == {r-k : k \in Keys(x,r)}
<1>1. 0 \in Keys(x,r) BY Z3, Present DEF Keys, Applied
<1>2. Gaps \subseteq Nat /\ Gaps # {} BY Z3, <1>1 DEF Gaps, Keys
<1>3. PICK g \in Gaps : \A j \in Gaps : ~(j < g) BY Zenon, <1>2, Minimum
<1>4. PICK k \in Keys(x,r) : g = r-k BY Zenon, <1>3 DEF Gaps
<1>5. \A j \in Keys(x,r) : ~(r-j < g) BY Zenon, <1>3 DEF Gaps
<1>6. Greatest(Keys(x,r),k) BY Z3, <1>4, <1>5 DEF Keys, Greatest
<1> QED BY Zenon, <1>6

LEMMA Forward ==
    ASSUME NEW x, NEW y, Applied(x), Applied(y), Extends(x,y),
           NEW r, Auth(x,r), Auth(y,r)
    PROVE Lookup(x,r) = Lookup(y,r)
<1>1. \A k \in 0..r : Value(x,k) = Value(y,k) BY Zenon, StableIndex
<1>2. Keys(x,r) = Keys(y,r) BY Zenon, <1>1 DEF Keys
<1>3. (CHOOSE k : Greatest(Keys(x,r),k)) \in 0..r
      BY Zenon, LookupKey DEF Greatest, Keys, Auth
<1> QED BY Zenon, <1>1, <1>2, <1>3 DEF Lookup

THEOREM StableLookup ==
    ASSUME NEW x, NEW y, Applied(x), Applied(y), Extends(x,y) \/ Extends(y,x),
           NEW r, Auth(x,r), Auth(y,r)
    PROVE Lookup(x,r) = Lookup(y,r)
BY Zenon, Forward

\* Only the witness outputs need certification under a common schedule
\* through h. In particular h may be r-1.
THEOREM CertifiedLookup ==
    ASSUME NEW h, Evidence(h), NEW x, NEW y, Applied(x), Applied(y),
           Output(h,x.chain,x.len), Output(h,y.chain,y.len),
           NEW r, Auth(x,r), Auth(y,r)
    PROVE Lookup(x,r) = Lookup(y,r)
BY Zenon, Agreement, StableLookup DEF Extends

====
