---- MODULE ViewSteps ----
EXTENDS ViewDomain, RoundAncestry

LEMMA Anchor ==
    ASSUME ViewConfig, NEW x, ViewInit(x)
    PROVE Applied(x) /\ LocalOutput(x)
BY Z3 DEF Applied, Increasing, ViewInit, ViewConfig, LocalOutput, Edge, Source

LEMMA InstallOrder ==
    ASSUME NEW x, NEW y, Applied(x), InstallView(x,y)
    PROVE Increasing(y) /\ Advance(x,y)
<1>1. Increasing(x) /\ x.frontier \in Nat /\ y.len \in Nat /\ x.len < y.len
       BY Zenon DEF Applied, InstallView, InstallShape
<1>2. \A i \in 1..y.len : Source(y,i) \in Nat /\ Base <= Source(y,i)
       BY Z3, <1>1 DEF Increasing, Source, InstallView, InstallShape, Verified, Auth
<1>3. \A i,j \in 1..y.len : i < j => Source(y,i) < Source(y,j)
       BY Z3, <1>1 DEF Increasing, Source, InstallView, InstallShape
<1>4. Advance(x,y)
       BY Z3, <1>1 DEF Increasing, Source, InstallView, InstallShape, VerifiedFinal, Advance, Extends, Prefix
<1> QED BY Zenon, <1>1, <1>2, <1>3, <1>4 DEF Increasing

LEMMA InstallApplied ==
    ASSUME NEW x, NEW y, Applied(x), InstallView(x,y), Indexed(y)
    PROVE Applied(y)
<1>1. Increasing(x) /\ Increasing(y) /\ x.frontier \in Nat /\ x.frontier <= Edge(x)
       /\ x.len < y.len /\ x.frontier = y.frontier
       BY Zenon, InstallOrder DEF Applied, InstallView, InstallShape
<1>2. Source(x,x.len) = Source(y,x.len)
       BY Z3, <1>1 DEF Increasing, Source, InstallView, InstallShape
<1>3. \A i \in (x.len+1)..y.len : y.frontier <= Source(y,i)
       BY Z3, <1>1, <1>2 DEF Increasing, Edge
<1>4. y.frontier <= Edge(y) /\ y.chain[0] = x.chain[0]
       BY Z3, <1>1, <1>3 DEF Increasing, Edge, InstallView, InstallShape
<1>5. \A i \in 0..y.len :
          /\ Source(y,i) < y.frontier => y.writes[i] = Effects(y.chain[i])
          /\ \A k \in DOMAIN y.writes[i] : k \in Nat /\ Source(y,i) + Delay <= k
       BY Z3, <1>1, <1>3 DEF Increasing, Source, InstallView, InstallShape, Applied
<1> QED BY Zenon, <1>1, <1>4, <1>5 DEF Applied

LEMMA ApplyBounds ==
    ASSUME NEW x, NEW y, Applied(x), NEW i \in 0..x.len, ApplyView(x,y,i)
    PROVE Advance(x,y) /\ y.frontier \in Nat /\ y.frontier <= Edge(y)
<1>1. Increasing(x) /\ x.frontier \in Nat /\ x.frontier <= Edge(x)
       BY Zenon DEF Applied
<1>2. Source(x,i) \in Nat /\ Source(x,i) < Edge(x)
       BY Z3, <1>1 DEF Increasing, Source, Edge, ApplyView, Pending
<1> QED BY Z3, <1>1, <1>2 DEF Increasing, ApplyView, Pending, Advance, Extends, Prefix, Edge, Source

Virtual(x) == Base = 0 => x.writes[0] = Effects(Root)

LEMMA Completed ==
    ASSUME NEW x, NEW y, Applied(x), Virtual(x), NEW i \in 0..x.len, ApplyView(x,y,i),
           NEW j \in 0..x.len, Source(x,j) < y.frontier
    PROVE y.writes[j] = Effects(x.chain[j])
<1>1. Increasing(x) /\ x.frontier \in Nat /\ Pending(x,i)
       BY Zenon DEF Applied, ApplyView
<1>2. i <= j => Source(x,i) <= Source(x,j)
       BY Z3, <1>1 DEF Increasing, Source
<1>3. j = i => y.writes[j] = Effects(x.chain[j])
       BY Z3, <1>1 DEF ApplyView, Pending, Source, Increasing
<1>4. j # i => Source(x,j) < x.frontier \/ (j = 0 /\ Base = 0)
       BY Z3, <1>1, <1>2 DEF ApplyView, Pending, Increasing, Source
<1> QED BY Z3, <1>1, <1>3, <1>4 DEF Applied, ApplyView, Source, Virtual

LEMMA ApplyApplied ==
    ASSUME NEW x, NEW y, Applied(x), Virtual(x), NEW i \in 0..x.len,
           ApplyView(x,y,i), Indexed(y)
    PROVE Applied(y)
<1>1. Increasing(x) /\ x.chain = y.chain /\ x.len = y.len
       BY Zenon DEF Applied, ApplyView
<1>2. Increasing(y) /\ (\A j \in 0..y.len : Source(y,j) = Source(x,j))
       BY Z3, <1>1 DEF Increasing, Source
<1>3. \A j \in 0..y.len : Source(y,j) < y.frontier => y.writes[j] = Effects(y.chain[j])
       BY Zenon, <1>1, <1>2, Completed
<1>4. \A j \in 0..y.len :
          \A k \in DOMAIN y.writes[j] : k \in Nat /\ Source(y,j) + Delay <= k
       BY Z3, <1>1, <1>2 DEF Applied, ApplyView
<1> QED BY Zenon, <1>1, <1>2, <1>3, <1>4, ApplyBounds DEF Applied

LEMMA Preserved ==
    ASSUME NEW x, NEW y, Applied(x), Virtual(x), ViewStep(x,y)
    PROVE Applied(y) /\ Virtual(y) /\ Advance(x,y)
<1>1. x.len \in Nat /\ x.frontier \in Nat BY Zenon DEF Applied, Increasing
<1>2. Virtual(y) BY Z3, <1>1 DEF Virtual, ViewStep, ApplyView, Pending, InstallView, InstallShape
<1>3. y = x => Advance(x,y) BY Z3, <1>1 DEF Advance, Extends, Prefix
<1> QED BY Zenon, <1>2, <1>3, ApplyApplied, ApplyBounds, InstallApplied, InstallOrder DEF ViewStep

THEOREM ViewPreservation ==
    ASSUME ViewConfig, NEW t, NEW n, ViewTrace(t,n)
    PROVE Trace(t,n)
<1> DEFINE BadViews == {i \in 0..n : ~(Applied(t[i]) /\ Virtual(t[i]))}
<1>1. BadViews \subseteq Nat BY Z3 DEF BadViews
<1>2. BadViews = {}
  <2>1. SUFFICES ASSUME BadViews # {} PROVE FALSE BY Zenon
  <2>2. PICK i \in BadViews : \A j \in BadViews : ~(j < i)
         BY Zenon, Minimum, <1>1, <2>1
  <2>3. Applied(t[0]) /\ Virtual(t[0]) BY Zenon, Anchor DEF ViewTrace, ViewInit, Virtual
  <2>4. i \in 1..n /\ i-1 \in 0..n /\ i-1 \notin BadViews
         BY Z3, <2>2, <2>3 DEF ViewTrace, BadViews
  <2> QED BY Zenon, <2>2, <2>4, Preserved DEF BadViews, ViewTrace
<1>3. \A i \in 1..n : i-1 \in 0..n BY Z3 DEF ViewTrace
<1> QED BY Zenon, <1>2, <1>3, Preserved DEF BadViews, ViewTrace, ViewInit, Trace

LEMMA InstallOutput ==
    ASSUME NEW x \in Views, NEW y, InstallView(x,y), LocalOutput(x)
    PROVE LocalOutput(y)
<1>1. x.len \in Nat /\ y.len \in Nat /\ x.len < y.len BY Zenon DEF LocalOutput, InstallView, InstallShape
<1>2. y.chain[0] = Root /\ (\A i \in 1..x.len :
         LET b == y.chain[i] IN
         b \in Real /\ Parent(b) = y.chain[i-1] /\ LocalQC(Round(b),b))
       BY Z3, <1>1 DEF InstallView, InstallShape, LocalOutput
<1>3. \A i \in (x.len+1)..y.len :
         LET b == y.chain[i] IN
         b \in Real /\ Parent(b) = y.chain[i-1] /\ LocalQC(Round(b),b)
       BY Zenon DEF InstallView, InstallShape, Verified, LocalQC
<1>4. LocalQC(Round(y.chain[y.len]),Final(Round(y.chain[y.len])))
       BY Zenon DEF InstallView, InstallShape, VerifiedFinal, LocalQC
<1> QED BY Z3, <1>1, <1>2, <1>3, <1>4 DEF LocalOutput, Source

LEMMA StepOutput ==
    ASSUME NEW x \in Views, NEW y, ViewStep(x,y), LocalOutput(x)
    PROVE LocalOutput(y)
<1>1. y.chain = x.chain /\ y.len = x.len => LocalOutput(y)
       BY Z3 DEF LocalOutput, Source
<1> QED BY Zenon, <1>1, InstallOutput DEF ViewStep, ApplyView

THEOREM ViewOutputs ==
    ASSUME ViewConfig, NEW t, NEW n, ViewTrace(t,n), \A i \in 0..n : t[i] \in Views
    PROVE \A i \in 0..n : LocalOutput(t[i])
<1> DEFINE Missing == {i \in 0..n : ~LocalOutput(t[i])}
<1>1. Missing \subseteq Nat BY Z3 DEF Missing
<1>2. SUFFICES ASSUME Missing # {} PROVE FALSE BY Zenon DEF Missing
<1>3. PICK i \in Missing : \A j \in Missing : ~(j < i)
       BY Zenon, Minimum, <1>1, <1>2
<1>4. LocalOutput(t[0]) BY Zenon, Anchor DEF ViewTrace
<1>5. i \in 1..n /\ i-1 \in 0..n /\ i-1 \notin Missing
       BY Z3, <1>3, <1>4 DEF ViewTrace, Missing
<1> QED BY Zenon, <1>3, <1>5, StepOutput DEF Missing, ViewTrace

====
