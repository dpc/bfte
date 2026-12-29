---- MODULE DynamicAgreement ----
EXTENDS FirstAuthentication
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

LocalHistory(x) ==
    \E t,n : Trace(t,n) /\ t[n] = x /\ \A j \in 0..n : t[j] \in Views
Premises ==
    /\ Base \in Nat /\ Root \notin Real /\ Selector
    /\ \A x \in Views :
          /\ LocalHistory(x) /\ LocalOutput(x)
          /\ \A r \in Nat : Base <= r /\ Auth(x,r) => LocalRules(x,r)

LEMMA LiftQC ==
    ASSUME Premises, NEW h, Through(h), NEW r \in Base..h, NEW b, LocalQC(r,b)
    PROVE QC(r,b)
<1>1. r \in Nat /\ Seen(r) /\ Same(r) BY Z3 DEF Premises, Through
<1>2. PICK x \in Views : Auth(x,r) /\ Members(r) = Group(x,r)
       BY Zenon, <1>1 DEF Premises, Selector
<1>3. PICK y \in Views : Auth(y,r) /\ Certified(Group(y,r),v,b) BY Zenon DEF LocalQC
<1> QED BY Zenon, <1>1, <1>2, <1>3 DEF Same, Group, QC

LEMMA LiftSupport ==
    ASSUME Premises, NEW h, Through(h), NEW r \in Base..h, NEW b \in AtRound(r),
           LocalSupport(b)
    PROVE Justified(h,b)
<1> DEFINE a == Parent(b)
<1>1. Round(b) = r /\ Base \in Nat /\ h \in Int BY Zenon DEF AtRound, Premises, Through
<1>2. a # Root => a \in Real /\ Round(a) \in Base..h /\ Round(a) < r /\ LocalQC(Round(a),a)
       BY Z3, <1>1 DEF LocalSupport, a
<1>3. a # Root => Notarized(h,a) BY Zenon, <1>2, LiftQC DEF Notarized
<1>4. \A s \in Base..h : (a = Root \/ Round(a) < s) /\ s < r => LocalQC(s,Dummy(s))
       BY Z3, <1>1 DEF LocalSupport, a
<1> QED BY Zenon, <1>1, <1>2, <1>3, <1>4, LiftQC DEF Justified, a

LEMMA LiftEvidence ==
    ASSUME Premises, NEW h, Through(h)
    PROVE Evidence(h)
<1>1. SUFFICES ASSUME NEW r \in Base..h
               PROVE /\ Discipline(r)
                     /\ \A i \in Members(r) \ Faults(r), b \in AtRound(r) :
                           <<i,b>> \in v => Justified(h,b)
       BY Zenon DEF Evidence, Premises, Through
<1>2. r \in Nat /\ Base <= r /\ Seen(r) BY Z3 DEF Premises, Through
<1>3. PICK x \in Views : Auth(x,r) /\ Members(r) = Group(x,r)
       BY Zenon, <1>2 DEF Premises, Selector
<1>4. LocalRules(x,r) BY Zenon, <1>2, <1>3 DEF Premises
<1> QED BY Zenon, <1>3, <1>4, LiftSupport DEF LocalRules, Discipline

LEMMA LiftOutput ==
    ASSUME Premises, NEW h, Through(h), NEW x, LocalOutput(x), Below(x,h+1)
    PROVE Output(h,x.chain,x.len)
<1>1. LocalOutput(x) /\ Base \in Nat /\ h \in Int BY Zenon DEF Premises, Through
<1>2. \A j \in 1..x.len : Round(x.chain[j]) \in Base..h
       BY Z3, <1>1 DEF LocalOutput, Below, Source
<1>3. History(h,x.chain,x.len) BY Zenon, <1>1, <1>2, LiftQC DEF LocalOutput, History, Notarized
<1>4. x.len # 0 => x.len \in 1..x.len /\ LocalQC(Round(x.chain[x.len]),Final(Round(x.chain[x.len])))
       BY Z3, <1>1 DEF LocalOutput, Source
<1> QED BY Zenon, <1>2, <1>3, <1>4, LiftQC DEF History, Finalized, Output

LEMMA Lower ==
    ASSUME Premises, NEW r, Seen(r)
    PROVE r \in Nat /\ \A s \in Base..(r-1) : Seen(s)
<1>1. PICK x \in Views : Auth(x,r) BY Zenon DEF Seen
<1>2. PICK t,n : Trace(t,n) /\ t[n] = x /\ \A j \in 0..n : t[j] \in Views
       BY Zenon, <1>1 DEF Premises, LocalHistory
<1>3. Applied(x) /\ Base \in Nat BY Z3, <1>2 DEF Trace, Premises
<1>4. r \in Nat /\ \A s \in Base..(r-1) : Auth(x,s) BY Z3, <1>1, <1>3 DEF Auth, Applied
<1> QED BY Zenon, <1>1, <1>4 DEF Seen

LEMMA EarlierOutput ==
    ASSUME Premises, NEW r \in Nat, Through(r-1), NEW x \in Views, Auth(x,r)
    PROVE \E y \in Views : Applied(y) /\ Auth(y,r) /\ Lookup(y,r) = Lookup(x,r)
                            /\ Output(r-1,y.chain,y.len)
<1>1. PICK t,n : Trace(t,n) /\ t[n] = x /\ \A j \in 0..n : t[j] \in Views
       BY Zenon DEF Premises, LocalHistory
<1>2. PICK i \in 0..n : First(t,i,r) /\ Applied(t[i]) /\ Below(t[i],r)
                         /\ Lookup(t[i],r) = Lookup(t[n],r)
       BY Zenon, <1>1, Witness
<1>3. r-1+1 = r BY Z3
<1>4. Output(r-1,t[i].chain,t[i].len)
       BY Zenon, <1>1, <1>2, <1>3, LiftOutput DEF Premises
<1> QED BY Zenon, <1>1, <1>2, <1>4 DEF First

LEMMA RoundStep ==
    ASSUME Premises, NEW r \in Nat, Through(r-1)
    PROVE Same(r)
<1>1. SUFFICES ASSUME NEW x \in Views, NEW y \in Views, Auth(x,r), Auth(y,r)
               PROVE Lookup(x,r) = Lookup(y,r) BY Zenon DEF Same
<1>2. PICK a \in Views : Applied(a) /\ Auth(a,r) /\ Lookup(a,r) = Lookup(x,r)
                         /\ Output(r-1,a.chain,a.len)
       BY Zenon, <1>1, EarlierOutput
<1>3. PICK b \in Views : Applied(b) /\ Auth(b,r) /\ Lookup(b,r) = Lookup(y,r)
                         /\ Output(r-1,b.chain,b.len)
       BY Zenon, <1>1, EarlierOutput
<1>4. Evidence(r-1) BY Zenon, LiftEvidence
<1>5. Lookup(a,r) = Lookup(b,r) BY Z3, <1>2, <1>3, <1>4, CertifiedLookup
<1> QED BY Zenon, <1>2, <1>3, <1>5

THEOREM SnapshotAgreement == Premises => \A r \in Nat : Same(r)
<1> DEFINE Conflict == {r \in Nat : ~Same(r)}
<1>1. SUFFICES ASSUME Premises, Conflict # {} PROVE FALSE BY Zenon DEF Conflict
<1>2. Conflict \subseteq Nat BY Zenon DEF Conflict
<1>3. PICK r \in Conflict : \A s \in Conflict : ~(s < r) BY Zenon, <1>1, <1>2, Minimum
<1>4. Seen(r) /\ r \in Nat /\ ~Same(r) BY Zenon, <1>3 DEF Seen, Same, Conflict
<1>5. \A s \in Base..(r-1) : Seen(s) BY Zenon, <1>1, <1>4, Lower
<1>6. Through(r-1) BY Z3, <1>1, <1>3, <1>4, <1>5 DEF Premises, Through, Conflict
<1> QED BY Zenon, <1>1, <1>4, <1>6, RoundStep

LEMMA Covered ==
    ASSUME Premises, NEW x, Increasing(x), LocalOutput(x)
    PROVE Edge(x) \in Nat /\ Below(x,Edge(x)) /\ Through(Edge(x)-1)
<1>1. x.len # 0 => x.len \in 1..x.len /\ Seen(Source(x,x.len))
       BY Z3 DEF LocalOutput, LocalQC, Seen
<1>2. Edge(x) \in Nat /\ Below(x,Edge(x)) BY Z3 DEF Increasing, Below, Edge
<1>3. x.len # 0 => \A s \in Base..(Source(x,x.len)-1) : Seen(s)
       BY Zenon, <1>1, Lower
<1>4. \A s \in Base..(Edge(x)-1) : Seen(s) /\ s \in Nat
       BY Z3, <1>1, <1>2, <1>3 DEF Edge, Increasing
<1>5. Edge(x)-1 \in Int BY Z3, <1>2
<1> QED BY Zenon, <1>2, <1>4, <1>5, SnapshotAgreement DEF Through

\* The outputs need not even appear together in Views. Every certificate
\* must have a historical verifier there, including finality at each tip.
LEMMA Compare ==
    ASSUME Premises, NEW x, NEW y, Increasing(x), Increasing(y),
           LocalOutput(x), LocalOutput(y), Edge(x) <= Edge(y)
    PROVE Extends(x,y) \/ Extends(y,x)
<1> DEFINE h == Edge(y)-1
<1>1. Edge(x) \in Nat /\ Edge(y) \in Nat /\ Below(x,Edge(x))
       /\ Below(y,Edge(y)) /\ Through(h) BY Zenon, Covered DEF h
<1>2. Below(x,h+1) /\ Below(y,h+1) BY Z3, <1>1 DEF Below, h, Premises
<1>3. Output(h,x.chain,x.len) /\ Output(h,y.chain,y.len) /\ Evidence(h)
       BY Zenon, <1>1, <1>2, LiftEvidence, LiftOutput
<1> QED BY Zenon, <1>3, Agreement DEF Extends

THEOREM OutputAgreement ==
    ASSUME Premises, NEW x, NEW y, Increasing(x), Increasing(y),
           LocalOutput(x), LocalOutput(y)
    PROVE Extends(x,y) \/ Extends(y,x)
<1>1. Edge(x) \in Nat /\ Edge(y) \in Nat BY Zenon, Covered
<1>2. Edge(x) <= Edge(y) \/ Edge(y) <= Edge(x) BY Z3, <1>1
<1> QED BY Zenon, <1>2, Compare

====
