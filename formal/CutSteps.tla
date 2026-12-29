---- MODULE CutSteps ----
EXTENDS CutDomain, CheckSteps, SignSteps, DynamicAgreement

LEMMA Shorten ==
    ASSUME NEW d, NEW n, Execution(d,n), NEW k \in 0..n
    PROVE Execution(d,k)
<1>1. k \in Nat /\ 0..k \subseteq 0..n /\ 1..k \subseteq 1..n BY Z3 DEF Execution
<1> QED BY Zenon, <1>1 DEF Execution

LEMMA KeepSigned ==
    ASSUME NEW d, NEW n, Execution(d,n), NEW i \in d.keys, NEW j \in 0..n
    PROVE d.sign[i][j].book.signed \subseteq d.sign[i][n].book.signed
<1> DEFINE s(k) == d.sign[i][k].book.signed
           Lost == {k \in j..n : ~(s(j) \subseteq s(k))}
<1>1. n \in Nat /\ Lost \subseteq Nat BY Z3 DEF Execution, Lost
<1>2. SUFFICES ASSUME Lost # {} PROVE FALSE BY Z3, <1>1 DEF Lost, s
<1>3. PICK k \in Lost : \A l \in Lost : ~(l < k)
       BY Zenon, Minimum, <1>1, <1>2
<1>4. k \in 1..n /\ s(j) \subseteq s(k-1) BY Z3, <1>1, <1>3 DEF Lost
<1>5. s(k-1) \subseteq s(k)
       BY Zenon, <1>4 DEF s, Execution, Observer, CachedSign, CachedBook
<1> QED BY Zenon, <1>3, <1>4, <1>5 DEF Lost

LEMMA KeepFacts ==
    ASSUME NEW d, NEW n, Execution(d,n), NEW j \in 0..n
    PROVE Available(d,j) \subseteq Available(d,n)
<1>1. \A i \in d.keys : d.sign[i][j].book.signed \subseteq d.sign[i][n].book.signed
       BY Zenon, KeepSigned
<1> QED BY Z3, <1>1 DEF Available

LEMMA Faulty ==
    ASSUME SignConfig, NEW i, NEW b, <<i,b>> \in Forged
    PROVE i \in Faults(Round(b))
<1>1. PICK r \in Nat : i \in Faults(r) /\ b \in AtRound(r) \cup {Dummy(r),Final(r)}
       BY Z3 DEF Forged
<1> QED BY Zenon, <1>1 DEF SignConfig, AtRound

LEMMA OriginAtCut ==
    ASSUME SignConfig, NEW d, NEW n, Cut(d,n), NEW i \in d.keys
    PROVE Covers(i,d.sign[i][n].book)
<1>1. SUFFICES ASSUME NEW r \in Nat, i \notin Faults(r),
                      NEW b \in AtRound(r) \cup {Dummy(r),Final(r)}, <<i,b>> \in v
               PROVE b \in d.sign[i][n].book.signed BY Zenon DEF Covers
<1>2. Round(b) = r BY Zenon, <1>1 DEF AtRound, SignConfig
<1>3. <<i,b>> \notin Forged BY Zenon, <1>1, <1>2, Faulty
<1> QED BY Z3, <1>1, <1>3 DEF Cut, Available

\* No agreement, history invariant or terminal signature envelope is
\* needed to justify an event's voters, including at an intermediate tick.
THEOREM PriorSignature ==
    ASSUME NEW d, NEW n, Execution(d,n), NEW i \in d.keys, NEW j \in 1..n,
           NEW a, NEW b, <<a,b>> \in d.events[i][j].facts, a \notin Faults(Round(b))
    PROVE a \in d.keys /\ b \in d.sign[a][j-1].book.signed
<1>1. SignConfig /\ <<a,b>> \in Available(d,j-1)
       BY Zenon DEF Execution, Observer, CheckAt
<1>2. <<a,b>> \notin Forged BY Zenon, <1>1, Faulty
<1> QED BY Z3, <1>1, <1>2 DEF Available

LEMMA CheckedAtCut ==
    ASSUME NEW d, NEW n, Execution(d,n), Cut(d,n), NEW i \in d.keys
    PROVE CheckedTrace(i,d.views[i],d.sign[i],d.events[i],n)
<1>1. \A j \in 1..n : j-1 \in 0..n BY Z3 DEF Execution
<1>2. \A j \in 1..n : Available(d,j-1) \subseteq v BY Zenon, <1>1, KeepFacts DEF Cut
<1> QED BY Zenon, <1>2 DEF CheckedTrace, Check, CheckAt, Execution, Observer

LEMMA Project ==
    ASSUME NEW d, NEW n, Execution(d,n), Cut(d,n), NEW i \in d.keys, NEW j \in 0..n
    PROVE /\ LocalHistory(d.views[i][j]) /\ LocalOutput(d.views[i][j])
          /\ SignTrace(i,d.views[i],d.sign[i],j)
          /\ ValidCache(d.views[i][j],d.events[i],j)
<1>1. j \in 0..j /\ 0..j \subseteq 0..n BY Z3 DEF Execution
<1>2. \A k \in 0..j : d.views[i][k] \in Views BY Z3, <1>1 DEF Cut
<1>3. CheckedTrace(i,d.views[i],d.sign[i],d.events[i],n) BY Zenon, CheckedAtCut
<1>4. ViewTrace(d.views[i],j) /\ SignTrace(i,d.views[i],d.sign[i],j)
       /\ ValidCache(d.views[i][j],d.events[i],j)
       BY Zenon, <1>2, <1>3, CheckedPrefix DEF Execution
<1>5. Trace(d.views[i],j) /\ LocalOutput(d.views[i][j])
       BY Zenon, <1>1, <1>2, <1>4, ViewPreservation, ViewOutputs DEF Execution
<1> QED BY Zenon, <1>2, <1>4, <1>5 DEF LocalHistory

LEMMA AllOrigins ==
    ASSUME NEW d, NEW n, Execution(d,n), Cut(d,n), NEW i \in d.keys
    PROVE Origins(i)
<1>1. n \in 0..n BY Z3 DEF Execution
<1>2. SignTrace(i,d.views[i],d.sign[i],n) /\ Covers(i,d.sign[i][n].book)
       BY Zenon, <1>1, Project, OriginAtCut DEF Execution
<1> QED BY Zenon, <1>2 DEF Origins

LEMMA AtCut ==
    ASSUME NEW d, NEW n, Execution(d,n), Cut(d,n)
    PROVE Premises
<1>1. SUFFICES ASSUME NEW x \in Views
               PROVE /\ LocalHistory(x) /\ LocalOutput(x)
                     /\ \A r \in Nat : Base <= r /\ Auth(x,r) => LocalRules(x,r)
       BY Zenon DEF Premises, Cut, Execution, SignConfig
<1>2. PICK i \in d.keys, j \in 0..n : x = d.views[i][j] BY Z3, <1>1 DEF Cut
<1>3. LocalHistory(x) /\ LocalOutput(x) /\ Budget(d,x)
       BY Zenon, <1>2, Project DEF Execution
<1>4. \A a \in d.keys : Origins(a) BY Zenon, AllOrigins
<1> QED BY Zenon, <1>3, <1>4, SigningRules DEF Budget, Execution

THEOREM PrefixAgreement ==
    ASSUME NEW d, NEW n, Execution(d,n), NEW k \in 0..n, Cut(d,k)
    PROVE /\ Premises
          /\ \A i \in d.keys : ValidCache(d.views[i][k],d.events[i],k)
          /\ \A r \in Nat : Same(r)
          /\ \A x,y \in Views : Extends(x,y) \/ Extends(y,x)
<1>1. Execution(d,k) BY Zenon, Shorten
<1>2. Premises BY Zenon, <1>1, AtCut
<1>3. k \in 0..k BY Z3, <1>1 DEF Execution
<1>4. \A i \in d.keys : ValidCache(d.views[i][k],d.events[i],k)
       BY Zenon, <1>1, <1>3, Project
<1>5. \A x \in Views : Increasing(x)
  <2>1. SUFFICES ASSUME NEW x \in Views PROVE Increasing(x) BY Zenon
  <2>2. PICK t,m : Trace(t,m) /\ t[m] = x /\ \A j \in 0..m : t[j] \in Views
         BY Zenon, <1>2, <2>1 DEF Premises, LocalHistory
  <2> QED BY Z3, <2>2 DEF Trace, Applied
<1> QED BY Zenon, <1>2, <1>4, <1>5, SnapshotAgreement, OutputAgreement DEF Premises
====
