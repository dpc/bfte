---- MODULE RetainSteps ----
EXTENDS CutSteps, PathDomain

LEMMA PathCoverage ==
    ASSUME Premises, NEW x \in Views, NEW a, NEW e, NEW k,
           ValidCache(x,e,k), CheckedPath(a,e,k), a.len > 0
    PROVE Through(Edge(a)-1) /\ History(Edge(a)-1,a.chain,a.len)
<1> DEFINE h == Edge(a)-1
<1>1. Increasing(a) /\ a.chain[0] = Root BY Zenon DEF CheckedPath
<1>2. h = Round(Tip(a)) /\ h \in Nat /\ a.len \in 1..a.len
       /\ \A j \in 1..a.len : Round(a.chain[j]) \in Base..h
       BY Z3, <1>1 DEF h, Tip, Increasing, Source, Edge
<1>3. \A j \in 1..a.len : Verified(x,a.chain[j])
       BY Zenon DEF ValidCache, CheckedPath
<1>4. Seen(h) BY Zenon, <1>2, <1>3 DEF Tip, Verified, Seen
<1>5. \A r \in Base..(h-1) : Seen(r) BY Zenon, <1>4, Lower
<1>6. \A r \in Base..h : Seen(r) /\ r \in Nat BY Z3, <1>2, <1>4, <1>5 DEF Premises
<1>7. Through(h) BY Z3, <1>2, <1>6, SnapshotAgreement DEF Through
<1>8. \A j \in 1..a.len : LocalQC(Round(a.chain[j]),a.chain[j])
       BY Zenon, <1>3 DEF LocalQC, Verified
<1>9. History(h,a.chain,a.len)
       BY Zenon, <1>2, <1>7, <1>8, LiftQC DEF History, Notarized, CheckedPath, Increasing
<1> QED BY Zenon, <1>7, <1>9 DEF h

LEMMA IncomingPath ==
    ASSUME Premises, SignConfig, NEW x \in Views, NEW y, NEW e, NEW k,
           ValidCache(x,e,k), CachedInstall(x,y,e,k)
    PROVE Increasing(y) /\ LocalOutput(y) /\ y.len > 0
<1>1. PICK t,n : Trace(t,n) /\ t[n] = x /\ \A j \in 0..n : t[j] \in Views
       BY Zenon DEF Premises, LocalHistory
<1>2. Applied(x) /\ y.len > 0 BY Z3, <1>1 DEF Trace, Applied, Increasing, CachedInstall, InstallShape
<1>3. \A r \in Nat : Held(e,k,Final(r)) =>
          Auth(x,r) /\ Certified(Group(x,r),v,Final(r))
       BY Zenon DEF ValidCache, Verified, SignConfig
<1>4. InstallView(x,y) BY Zenon, <1>3 DEF CachedInstall, InstallView, VerifiedFinal, ValidCache
<1> QED BY Zenon, <1>2, <1>4, InstallOrder, InstallOutput DEF Premises

LEMMA LowerPrefix ==
    ASSUME Premises, SignConfig, NEW x \in Views, NEW y, NEW a, NEW e, NEW k,
           ValidCache(x,e,k), CheckedPath(a,e,k), CachedInstall(x,y,e,k), Edge(y) <= Edge(a)
    PROVE Extends(y,a)
<1> DEFINE h == Edge(a)-1
<1>1. Increasing(y) /\ LocalOutput(y) /\ y.len > 0 BY Zenon, IncomingPath
<1>2. a.len > 0 /\ Round(Tip(y)) <= Round(Tip(a)) /\ Below(y,h+1)
       BY Z3, <1>1 DEF CheckedPath, Increasing, Tip, Source, Edge, Below, h
<1>3. Through(h) /\ History(h,a.chain,a.len) BY Zenon, <1>2, PathCoverage DEF h
<1>4. Evidence(h) /\ Output(h,y.chain,y.len) BY Zenon, <1>1, <1>2, <1>3, LiftEvidence, LiftOutput
<1> QED BY Zenon, <1>2, <1>3, <1>4, Ordered DEF Extends, Tip

LEMMA Successor ==
    ASSUME NEW y, NEW a, NEW e, NEW k, CheckedPath(a,e,k), Increasing(y), y.len > 0,
           Extends(y,a), Edge(y) <= Edge(a)
    PROVE /\ Edge(y) < Edge(a) => Retain(a,y)
          /\ Edge(y) = Edge(a) => Tip(y) = Tip(a)
<1>1. Increasing(a) /\ y.len \in 1..a.len /\ Tip(y) = a.chain[y.len]
       BY Z3 DEF CheckedPath, Increasing, Extends, Prefix, Tip
<1>2. (Edge(y) = Edge(a) => Tip(y) = Tip(a))
       /\ (Edge(y) < Edge(a) => y.len+1 \in 1..a.len)
       BY Z3, <1>1 DEF Edge, Source, Increasing, Tip
<1>3. SUFFICES ASSUME Edge(y) < Edge(a) PROVE Retain(a,y) BY Zenon, <1>2
<1>4. FirstAbove(a,Round(Tip(y)),y.len+1) /\ y.len+1-1 = y.len
       BY Z3, <1>1, <1>2, <1>3 DEF Increasing, FirstAbove, Source
<1> QED BY Z3, <1>1, <1>2, <1>3, <1>4 DEF Retain, CheckedPath

\* No successor state is needed, even for an install not yet committed.
THEOREM BeforeInstall ==
    ASSUME NEW d, NEW k, Execution(d,k), Cut(d,k), NEW i \in d.keys,
           Aligned(d,i,k), NEW y, CachedInstall(d.views[i][k],y,d.events[i],k)
    PROVE LET a == d.paths[i][k] IN
          /\ Edge(y) <= Edge(a) => Extends(y,a)
          /\ Edge(y) < Edge(a) => Retain(a,y)
<1>1. Premises /\ SignConfig /\ k \in 0..k BY Z3, AtCut DEF Execution
<1>2. ValidCache(d.views[i][k],d.events[i],k) BY Zenon, <1>1, Project
<1>3. d.views[i][k] \in Views BY Z3, <1>1 DEF Cut
<1>4. Increasing(y) /\ y.len > 0 BY Zenon, <1>1, <1>2, <1>3, IncomingPath
<1>5. Edge(y) <= Edge(d.paths[i][k]) => Extends(y,d.paths[i][k])
       BY Zenon, <1>1, <1>2, <1>3, LowerPrefix DEF Aligned
<1>6. Edge(y) < Edge(d.paths[i][k]) => Edge(y) <= Edge(d.paths[i][k])
       BY Z3, <1>4 DEF Aligned, CheckedPath, Increasing, Source, Edge
<1> QED BY Zenon, <1>4, <1>5, <1>6, Successor DEF Aligned
====
