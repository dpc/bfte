---- MODULE CheckSteps ----
EXTENDS CheckDomain, ViewSteps, FirstAuthentication

LEMMA MoreFacts ==
    ASSUME NEW P, IsFiniteSet(P), NEW w, w \subseteq v, NEW b, Certified(P,w,b)
    PROVE Certified(P,v,b)
<1>1. Voters(P,w,b) \in SUBSET Voters(P,v,b) /\ Voters(P,v,b) \in SUBSET P
       BY Zenon DEF Voters
<1>2. IsFiniteSet(Voters(P,v,b)) BY Zenon, <1>1, FS_Subset
<1>3. Cardinality(Voters(P,w,b)) <= Cardinality(Voters(P,v,b))
       /\ IsFiniteSet(Voters(P,w,b)) BY Zenon, <1>1, <1>2, FS_Subset
<1>4. Cardinality(Voters(P,w,b)) \in Nat /\ Cardinality(Voters(P,v,b)) \in Nat
       /\ Cardinality(P) \in Nat BY Zenon, <1>2, <1>3, FS_CardinalityType
<1> QED BY Z3, <1>3, <1>4 DEF Certified, Threshold

ValidCache(x,e,j) == \A b : Held(e,j,b) => Verified(x,b)

LEMMA CacheSound ==
    ASSUME NEW u, NEW e, NEW j, Trace(u,j),
           \A k \in 1..j : Check(u[k-1],e[k])
    PROVE ValidCache(u[j],e,j)
<1>1. SUFFICES ASSUME NEW b, Held(e,j,b) PROVE Verified(u[j],b)
       BY Zenon DEF ValidCache
<1>2. PICK k \in 1..j : b \in e[k].checks BY Zenon, <1>1 DEF Held
<1>3. k-1 \in 0..j BY Z3, <1>2 DEF Trace
<1>4. Auth(u[k-1],Round(b)) /\ Certified(Group(u[k-1],Round(b)),v,b)
       BY Zenon, <1>2, MoreFacts DEF Check, CheckAt
<1>5. Auth(u[j],Round(b)) /\ Lookup(u[k-1],Round(b)) = Lookup(u[j],Round(b))
       BY Zenon, <1>3, <1>4, Persist
<1> QED BY Zenon, <1>4, <1>5 DEF Group, Verified

LEMMA UseView ==
    ASSUME SignConfig, NEW x, NEW y, NEW e, NEW j, ValidCache(x,e,j), CachedView(x,y,e,j)
    PROVE ViewStep(x,y)
<1>1. \A r \in Nat : Held(e,j,Final(r)) =>
          Auth(x,r) /\ Certified(Group(x,r),v,Final(r))
       BY Zenon DEF ValidCache, Verified, SignConfig
<1> QED BY Zenon, <1>1 DEF CachedView, ViewStep, CachedInstall, InstallView, VerifiedFinal, ValidCache

LEMMA UseSign ==
    ASSUME SignConfig, NEW i, NEW x, NEW z, NEW w, NEW e, NEW j,
           ValidCache(x,e,j), CachedSign(i,x,z,w,e,j)
    PROVE SignStep(i,x,z,w)
<1>1. \A r \in Nat : Held(e,j,Dummy(r)) =>
          Auth(x,r) /\ Certified(Group(x,r),v,Dummy(r))
       BY Zenon DEF ValidCache, Verified, SignConfig
<1>2. PaceStep(x,z.pace,w.pace)
       BY Zenon, <1>1 DEF CachedSign, CachedPace, PaceStep, SkipStep, RaiseStep, ValidCache
<1> QED BY Zenon, <1>2 DEF SignStep, BookStep, Decide, CachedSign, CachedBook, ValidCache

\* Only the already projected prefix supplies Persist for the next use.
THEOREM OrderedChecks ==
    ASSUME ViewConfig, SignConfig, NEW i, NEW u, NEW t, NEW e, NEW n, CheckedTrace(i,u,t,e,n)
    PROVE ViewTrace(u,n) /\ (\A j \in 1..n : SignStep(i,u[j-1],t[j-1],t[j]))
<1> DEFINE Bad == {j \in 1..n : ~(ViewStep(u[j-1],u[j]) /\ SignStep(i,u[j-1],t[j-1],t[j]))}
<1>1. Bad \subseteq Nat BY Z3 DEF Bad
<1>2. SUFFICES ASSUME Bad # {} PROVE FALSE BY Zenon DEF Bad, CheckedTrace, ViewTrace
<1>3. PICK j \in Bad : \A k \in Bad : ~(k < j)
       BY Zenon, Minimum, <1>1, <1>2
<1>4. j-1 \in Nat /\ (\A k \in 1..(j-1) : k \in 1..n /\ k \notin Bad)
       BY Z3, <1>3 DEF CheckedTrace, Bad
<1>5. ViewTrace(u,j-1) /\ (\A k \in 1..(j-1) : Check(u[k-1],e[k]))
       BY Zenon, <1>4 DEF ViewTrace, CheckedTrace, Bad
<1>6. ValidCache(u[j-1],e,j-1) BY Zenon, <1>5, CacheSound, ViewPreservation
<1> QED BY Zenon, <1>3, <1>6, UseSign, UseView DEF Bad, CheckedTrace

THEOREM CheckedPrefix ==
    ASSUME ViewConfig, SignConfig, NEW i, NEW u, NEW t, NEW e, NEW n, CheckedTrace(i,u,t,e,n),
           NEW j \in 0..n, \A k \in 0..j : u[k] \in Views
    PROVE ViewTrace(u,j) /\ SignTrace(i,u,t,j) /\ ValidCache(u[j],e,j)
<1>1. j \in Nat /\ (\A k \in 1..j : k \in 1..n) BY Z3 DEF CheckedTrace
<1>2. CheckedTrace(i,u,t,e,j) BY Zenon, <1>1 DEF CheckedTrace
<1>3. ViewTrace(u,j) /\ SignTrace(i,u,t,j)
       BY Zenon, <1>2, OrderedChecks DEF CheckedTrace, SignTrace
<1> QED BY Zenon, <1>2, <1>3, CacheSound, ViewPreservation DEF CheckedTrace
====
