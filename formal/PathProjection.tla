---- MODULE PathProjection ----
EXTENDS RetainSteps

LEMMA CheckedInstall ==
    ASSUME NEW x, NEW y, NEW a, NEW e, NEW k, x.len \in Nat,
           CheckedPath(a,e,k), Extends(x,a), CachedInstall(x,y,e,k),
           \A j \in (x.len+1)..y.len : Round(y.chain[j]) \in Nat
    PROVE CheckedPath(y,e,k)
<1>1. Increasing(a) /\ y.len \in Nat /\ x.len < y.len
       BY Zenon DEF CheckedPath, CachedInstall, InstallShape
<1>2. \A j \in 0..x.len : y.chain[j] = a.chain[j]
       BY Z3 DEF Extends, Prefix, CachedInstall, InstallShape
<1>3. x.len <= a.len BY Zenon DEF Extends, Prefix
<1>4. Increasing(y) BY Z3, <1>1, <1>2, <1>3 DEF Increasing, Source, CachedInstall, InstallShape
<1> QED BY Z3, <1>1, <1>2, <1>3, <1>4 DEF CheckedPath, Increasing, CachedInstall, InstallShape

LEMMA Replacement ==
    ASSUME NEW a, NEW b, NEW y, NEW e, NEW k, NEW p, NEW q,
           CheckedPath(a,e,k), CheckedPath(y,e,k), y.len > 0, p.tip = Tip(a),
           ReplacePath(a,y,b,p,q), Edge(y) <= Edge(a) => Extends(y,a)
    PROVE CheckedPath(b,e,k) /\ Extends(y,b) /\ CachedPace(p,q,e,k)
<1>1. Increasing(y) /\ Increasing(a) /\ q.tip = Tip(b)
       BY Zenon DEF CheckedPath, ReplacePath
<1>2. Edge(y) <= Edge(a) \/ Edge(a) < Edge(y)
       BY Z3, <1>1 DEF Increasing, Edge, Source
<1>3. Edge(y) <= Edge(a) => (Edge(y) < Edge(a) /\ Retain(a,y)) \/ Tip(y) = Tip(a)
  <2>1. SUFFICES ASSUME Edge(y) <= Edge(a)
                 PROVE (Edge(y) < Edge(a) /\ Retain(a,y)) \/ Tip(y) = Tip(a) BY Zenon
  <2>2. Edge(y) < Edge(a) \/ Edge(y) = Edge(a)
         BY Z3, <1>1, <2>1 DEF Increasing, Edge, Source
  <2> QED BY Zenon, <1>1, <2>1, <2>2, Successor
<1>4. Edge(a) < Edge(y) => ~Retain(a,y)
       BY Z3, <1>1 DEF Retain, FirstAbove, Edge, Source, Tip, Increasing
<1>5. Extends(y,y) /\ Held(e,k,Tip(y)) BY Z3 DEF CheckedPath, Increasing, Extends, Prefix, Tip
<1> QED BY Z3, <1>1, <1>2, <1>3, <1>4, <1>5 DEF ReplacePath, CachedPace

LEMMA OnePath ==
    ASSUME Root \notin Real, NEW x, NEW y, NEW a, NEW b, NEW p, NEW q, NEW e, NEW k,
           x.len \in Nat, CheckedPath(a,e,k), Extends(x,a), p.tip = Tip(a),
           PathStep(x,y,a,b,p,q,e,k), x.len < y.len /\ Edge(y) <= Edge(a) => Extends(y,a)
    PROVE /\ y.len \in Nat /\ CheckedPath(b,e,k) /\ Extends(y,b) /\ q.tip = Tip(b)
          /\ CachedView(x,y,e,k) /\ CachedPace(p,q,e,k)
<1>1. CachedView(x,y,e,k) BY Zenon DEF PathStep, CachedView
<1>2. CASE y = x \/ (Indexed(y) /\ \E j \in 0..x.len : ApplyView(x,y,j))
  <2>1. y.len = x.len /\ y.chain = x.chain BY Zenon, <1>2 DEF ApplyView
  <2>2. ~CachedInstall(x,y,e,k) BY Z3, <2>1 DEF CachedInstall, InstallShape
  <2>3. CheckedPath(b,e,k) /\ q.tip = Tip(b) /\ Extends(x,b)
         BY Zenon, <2>2 DEF PathStep, SkipClock
  <2>4. RaiseClock(p,q) => Held(e,k,q.tip)
         BY Z3, <2>3 DEF Tip, CheckedPath, Increasing, RaiseClock
  <2> QED BY Z3, <1>1, <2>1, <2>2, <2>3, <2>4 DEF Extends, PathStep, CachedPace
<1>3. CASE Indexed(y) /\ CachedInstall(x,y,e,k) /\ ReplacePath(a,y,b,p,q)
           /\ \A j \in (x.len+1)..y.len : Round(y.chain[j]) \in Nat
  <2>1. x.len < y.len /\ y.len \in Nat /\ y.len > 0 BY Z3, <1>3 DEF CachedInstall, InstallShape
  <2>2. CheckedPath(y,e,k) BY Zenon, <1>3, CheckedInstall
  <2> QED BY Zenon, <1>1, <1>3, <2>1, <2>2, Replacement DEF ReplacePath
<1> QED BY Zenon, <1>2, <1>3 DEF PathStep

LEMMA PathTick ==
    ASSUME Root \notin Real, NEW d, NEW i, NEW j \in Nat,
           Aligned(d,i,j-1), PathObserver(d,i,j), Fits(d,i,j)
    PROVE Aligned(d,i,j) /\ Observer(d,i,j)
<1> DEFINE a == d.paths[i][j]
           y == d.views[i][j]
           e == d.events[i]
           p == d.sign[i][j-1].pace
           q == d.sign[i][j].pace
<1>1. y.len \in Nat /\ CheckedPath(a,e,j-1) /\ Extends(y,a) /\ q.tip = Tip(a)
       /\ CachedView(d.views[i][j-1],y,e,j-1) /\ CachedPace(p,q,e,j-1)
       BY Z3, OnePath DEF PathObserver, Aligned, Fits, a, y, e, p, q
<1>2. CheckedPath(a,e,j) BY Z3, <1>1 DEF CheckedPath, Held
<1> QED BY Zenon, <1>1, <1>2 DEF Observer, CachedSign, PathObserver, Aligned, a, y, e, p, q

LEMMA ProjectPaths ==
    ASSUME NEW d, NEW n, PathExecution(d,n), NEW k \in 0..n,
           \A j \in 1..k, i \in d.keys : Fits(d,i,j)
    PROVE Execution(d,k) /\ \A i \in d.keys : Aligned(d,i,k)
<1> DEFINE Lost == {j \in 0..k : \E i \in d.keys : ~Aligned(d,i,j)}
<1>1. k \in Nat /\ 0..k \subseteq 0..n /\ 1..k \subseteq 1..n /\ Lost \subseteq Nat
       BY Z3 DEF Lost, PathExecution
<1>2. Root \notin Real /\ Base \in Nat /\ \A i \in d.keys :
         ViewInit(d.views[i][0]) /\ SignInit(d.sign[i][0]) /\ d.paths[i][0] = d.views[i][0]
       BY Zenon DEF PathExecution, SignConfig
<1>3. \A i \in d.keys : Aligned(d,i,0)
       BY Z3, <1>2 DEF ViewInit, SignInit, Aligned, CheckedPath, Increasing, Extends, Prefix, Tip
<1>4. Lost = {}
  <2>1. SUFFICES ASSUME Lost # {} PROVE FALSE BY Zenon
  <2>2. PICK j \in Lost : \A l \in Lost : ~(l < j) BY Zenon, <1>1, <2>1, Minimum
  <2>3. j \in 1..k /\ \A i \in d.keys : Aligned(d,i,j-1)
         BY Z3, <1>3, <2>2 DEF Lost
  <2>4. j \in Nat /\ j \in 1..n BY Z3, <1>1, <2>3
  <2> QED BY Zenon, <1>2, <2>2, <2>3, <2>4, PathTick DEF Lost, PathExecution
<1>5. \A j \in 1..k : j \in Nat /\ \A i \in d.keys : Aligned(d,i,j-1)
       BY Z3, <1>1, <1>4 DEF Lost
<1>6. \A i \in d.keys, j \in 1..k : Observer(d,i,j)
       BY Zenon, <1>1, <1>2, <1>5, PathTick DEF PathExecution
<1>7. \A i \in d.keys : Aligned(d,i,k) BY Z3, <1>1, <1>4 DEF Lost
<1> QED BY Zenon, <1>1, <1>6, <1>7 DEF Execution, PathExecution

LEMMA InstallAt ==
    ASSUME NEW d, NEW n, PathExecution(d,n), NEW j \in 1..n, NEW i \in d.keys,
           Execution(d,j-1), Cut(d,j-1), Aligned(d,i,j-1)
    PROVE Fits(d,i,j)
<1> DEFINE x == d.views[i][j-1]
           y == d.views[i][j]
<1>1. SUFFICES ASSUME x.len < y.len, Edge(y) <= Edge(d.paths[i][j-1])
               PROVE Extends(y,d.paths[i][j-1]) BY Zenon DEF Fits, x, y
<1>2. x.len \in Nat /\ PathObserver(d,i,j) BY Zenon DEF PathExecution, Aligned, x
<1>3. CachedInstall(x,y,d.events[i],j-1)
  <2>1. y.len # x.len BY Z3, <1>1, <1>2
  <2> QED BY Zenon, <1>2, <2>1 DEF PathObserver, PathStep, ApplyView, x, y
<1> QED BY Zenon, <1>1, <1>3, BeforeInstall DEF x

LEMMA ExtendProjection ==
    ASSUME NEW d, NEW n, PathExecution(d,n), NEW k \in 0..n, k+1 \in 1..n,
           Cut(d,k), \A j \in 1..k, i \in d.keys : Fits(d,i,j)
    PROVE \A i \in d.keys : Fits(d,i,k+1)
<1>1. k+1-1 = k BY Z3
<1>2. Execution(d,k) /\ \A i \in d.keys : Aligned(d,i,k) BY Zenon, ProjectPaths
<1> QED BY Z3, <1>1, <1>2, InstallAt
====
