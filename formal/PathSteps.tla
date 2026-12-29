---- MODULE PathSteps ----
EXTENDS PathDomain, TLAPS

Past(d,k) == {d.views[i][j] : i \in d.keys, j \in 0..k}
PickView(d,k,r) == CHOOSE x \in Past(d,k) : Auth(x,r)
Selected(d,k,r) == Group(PickView(d,k,r),r)
CONSTANTS D, N
Mismatch(d,j) ==
    \E i \in d.keys :
        LET x == d.views[i][j-1]
            y == d.views[i][j]
            a == d.paths[i][j-1]
        IN x.len < y.len /\ Edge(y) <= Edge(a) /\ ~Extends(y,a)
Failures == {j \in 1..N : Mismatch(D,j)}
\* At a first mismatch use only its predecessor. Once excluded,
\* the same instance supplies agreement at the requested cut N.
K == IF Failures = {} THEN N
     ELSE (CHOOSE j \in Failures : \A l \in Failures : ~(l < j)) - 1
Proof == INSTANCE PathProjection WITH
    Views <- Past(D,K), v <- Available(D,K), Members <- LAMBDA r : Selected(D,K,r)

LEMMA Binding ==
    Proof!Cut(D,K)
<1>1. \A r \in Nat : (\E x \in Past(D,K) : Auth(x,r)) =>
          PickView(D,K,r) \in Past(D,K) /\ Auth(PickView(D,K,r),r)
       BY Zenon DEF PickView
<1>2. \A r \in Nat, x \in Past(D,K) : Proof!Auth(x,r) <=> Auth(x,r)
       BY Zenon DEF Proof!Auth, Auth
<1>3. \A r \in Nat, x \in Past(D,K) : Proof!Group(x,r) = Group(x,r)
       BY Z3 DEF Proof!Group, Group, Proof!Lookup, Lookup, Proof!Keys, Keys,
          Proof!Greatest, Greatest, Proof!Value, Value
<1>4. Proof!Selector BY Zenon, <1>1, <1>2, <1>3 DEF Proof!Selector, Proof!Seen, Selected
<1>5. Available(D,K) = Proof!Available(D,K)
       BY Z3 DEF Available, Proof!Available, Forged, Proof!Forged, AtRound, Proof!AtRound
<1> QED BY Z3, <1>4, <1>5 DEF Proof!Cut, Past

LEMMA Match ==
    ASSUME NEW j
    PROVE ~Mismatch(D,j) <=> (\A i \in D.keys : Proof!Fits(D,i,j))
BY Z3 DEF Mismatch, Proof!Fits, Proof!Edge, Edge, Proof!Source, Source,
          Proof!Extends, Extends, Proof!Prefix, Prefix

LEMMA Earliest ==
    ASSUME N \in Nat, Failures # {}
    PROVE K+1 \in Failures /\ K \in 0..N /\ \A j \in 1..K : ~Mismatch(D,j)
<1>1. Failures \subseteq Nat BY Z3 DEF Failures
<1>2. \E j \in Failures : \A l \in Failures : ~(l < j) BY Zenon, <1>1, Proof!Minimum
<1> DEFINE m == CHOOSE j \in Failures : \A l \in Failures : ~(l < j)
<1>3. m \in Failures /\ \A l \in Failures : ~(l < m) BY Zenon, <1>2 DEF m
<1> QED BY Z3, <1>3 DEF K, m, Failures

THEOREM NoMismatch ==
    Proof!PathExecution(D,N) => Failures = {}
<1>1. SUFFICES ASSUME Proof!PathExecution(D,N), Failures # {} PROVE FALSE BY Zenon
<1>2. K+1 \in Failures /\ K \in 0..N /\ \A j \in 1..K : ~Mismatch(D,j)
       BY Zenon, <1>1, Earliest DEF Proof!PathExecution
<1>3. \A j \in 1..K, i \in D.keys : Proof!Fits(D,i,j) BY Zenon, <1>2, Match
<1>4. K+1 \in 1..N /\ Mismatch(D,K+1) BY Zenon, <1>2 DEF Failures
<1>5. \A i \in D.keys : Proof!Fits(D,i,K+1)
       BY Zenon, <1>1, <1>2, <1>3, <1>4, Binding, Proof!ExtendProjection
<1> QED BY Zenon, <1>4, <1>5, Match

THEOREM PathsRefine ==
    ASSUME Proof!PathExecution(D,N), NEW k \in 0..N
    PROVE Proof!Execution(D,k) /\ \A i \in D.keys : Proof!Aligned(D,i,k)
<1>1. Failures = {} BY Zenon, NoMismatch
<1>2. \A j \in 1..k : ~Mismatch(D,j) BY Z3, <1>1 DEF Failures, Proof!PathExecution
<1>3. \A j \in 1..k, i \in D.keys : Proof!Fits(D,i,j) BY Zenon, <1>2, Match
<1> QED BY Zenon, <1>3, Proof!ProjectPaths

THEOREM PathAgreement ==
    ASSUME Proof!PathExecution(D,N)
    PROVE /\ Proof!Cut(D,N)
          /\ \A r \in Nat : Proof!Same(r)
          /\ \A x,y \in Past(D,N) : Proof!Extends(x,y) \/ Proof!Extends(y,x)
<1>1. K = N BY Z3, NoMismatch DEF K
<1>2. Proof!Cut(D,N) BY Zenon, <1>1, Binding
<1>3. N \in 0..N BY Z3 DEF Proof!PathExecution
<1>4. Proof!Execution(D,N) BY Zenon, <1>3, PathsRefine
<1> QED BY Zenon, <1>1, <1>2, <1>3, <1>4, Proof!PrefixAgreement
====
