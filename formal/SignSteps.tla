---- MODULE SignSteps ----
EXTENDS SignDomain, RoundAncestry

Trailing(p) ==
    /\ Base \in Nat /\ p.clock \in Nat /\ TipEdge(p) <= p.clock
    /\ p.tip = Root \/ (p.tip \in Real /\ Round(p.tip) \in Nat
          /\ Base <= Round(p.tip) /\ LocalQC(Round(p.tip),p.tip))
    /\ \A r \in TipEdge(p)..(p.clock-1) : LocalQC(r,Dummy(r))

LEMMA SkipPreserves ==
    ASSUME NEW x \in Views, NEW p, NEW q, Trailing(p), SkipStep(x,p,q)
    PROVE Trailing(q)
<1>1. LocalQC(p.clock,Dummy(p.clock)) BY Zenon DEF SkipStep, SkipClock, LocalQC
<1> QED BY Z3, <1>1 DEF Trailing, SkipStep, SkipClock, TipEdge

LEMMA RaisePreserves ==
    ASSUME SignConfig, NEW x \in Views, NEW p, NEW q, Trailing(p), RaiseStep(x,p,q)
    PROVE Trailing(q)
<1>1. LocalQC(Round(q.tip),q.tip) BY Zenon DEF RaiseStep, RaiseClock, Verified, LocalQC
<1>2. q.tip # Root /\ Round(q.tip) \in Nat BY Zenon DEF SignConfig, RaiseStep, RaiseClock, Verified, Auth
<1> QED BY Z3, <1>1, <1>2 DEF Trailing, RaiseStep, RaiseClock, TipEdge

LEMMA Supported ==
    ASSUME NEW p, Trailing(p), NEW b \in AtRound(p.clock), Parent(b) = p.tip
    PROVE LocalSupport(b)
BY Z3 DEF Trailing, LocalSupport, TipEdge, AtRound

Remembered(s) ==
    /\ \A b \in s.choices : b \in Real /\ LocalSupport(b)
    /\ \A a,b \in s.choices : Round(a) = Round(b) => a = b

LEMMA KeepChoices ==
    ASSUME NEW x, NEW p, NEW s, NEW t, Trailing(p), Remembered(s), Accept(x,p,s,t)
    PROVE Remembered(t)
<1>1. \A b \in t.choices : b \in Real /\ LocalSupport(b)
       BY Zenon, Supported DEF Remembered, Accept, AtRound
<1> QED BY Zenon, <1>1 DEF Remembered, Accept, AtRound

Separated(s) ==
    /\ s.auth \subseteq Nat /\ s.dummy \subseteq Nat
    /\ \A r \in s.auth : r \notin s.dummy

LEMMA KeepDecisions ==
    ASSUME NEW i, NEW x, NEW p, NEW s, NEW t, Separated(s), Decide(i,x,p,s,t)
    PROVE Separated(t) /\ s.dummy \subseteq t.dummy /\ s.auth \subseteq t.auth
BY Zenon DEF Separated, Decide, Decisions, Eligible, Auth

Backed(s,b) ==
    /\ b \in Real => b \in s.choices
    /\ \A r \in Nat :
          /\ b = Dummy(r) => r \in s.dummy
          /\ b = Final(r) => r \in s.auth

LEMMA NewSignature ==
    ASSUME SignConfig, NEW i, NEW x, NEW p, NEW t, Remembered(t),
           NEW b, Permit(i,x,p,t,b)
    PROVE Backed(t,b)
<1>1. \A r,k \in Nat : Dummy(r) # Final(k)
          /\ (Dummy(r) = Dummy(k) => r = k) /\ (Final(r) = Final(k) => r = k)
       BY Zenon DEF SignConfig
<1> QED BY Zenon, <1>1 DEF Backed, Permit, Eligible, Auth, Remembered, SignConfig

SoundBook(s) ==
    /\ Remembered(s) /\ Separated(s)
    /\ \A b \in s.signed : Backed(s,b)

LEMMA KeepBook ==
    ASSUME SignConfig, NEW i, NEW x, NEW p, NEW s, NEW t, Trailing(p),
           SoundBook(s), BookStep(i,x,p,s,t)
    PROVE SoundBook(t)
<1>1. Remembered(t) /\ s.choices \subseteq t.choices
       BY Zenon, KeepChoices DEF SoundBook, BookStep, Accept
<1>2. Separated(t) /\ s.dummy \subseteq t.dummy /\ s.auth \subseteq t.auth
       BY Zenon, KeepDecisions DEF SoundBook, BookStep
<1>3. \A b \in s.signed : Backed(t,b)
       BY Zenon, <1>1, <1>2 DEF SoundBook, Backed
<1> QED BY Zenon, <1>1, <1>2, <1>3, NewSignature DEF SoundBook, BookStep

SoundSigner(z) == Trailing(z.pace) /\ SoundBook(z.book)

LEMMA SignPreserved ==
    ASSUME SignConfig, NEW i, NEW x \in Views, NEW z, NEW w,
           SoundSigner(z), SignStep(i,x,z,w)
    PROVE SoundSigner(w)
BY Zenon, KeepBook, SkipPreserves, RaisePreserves DEF SignStep, PaceStep, SoundSigner

THEOREM SigningPreservation ==
    ASSUME SignConfig, NEW i, NEW u, NEW t, NEW n, SignTrace(i,u,t,n)
    PROVE \A j \in 0..n : SoundSigner(t[j])
<1> DEFINE Bad == {j \in 0..n : ~SoundSigner(t[j])}
<1>1. Bad \subseteq Nat BY Z3 DEF Bad
<1>2. SUFFICES ASSUME Bad # {} PROVE FALSE BY Zenon DEF Bad
<1>3. PICK j \in Bad : \A k \in Bad : ~(k < j)
       BY Zenon, Minimum, <1>1, <1>2
<1>4. SignInit(t[0]) /\ Base \in Nat BY Zenon DEF SignTrace, SignConfig
<1>5. SoundSigner(t[0])
       BY Z3, <1>4 DEF SoundSigner, SoundBook, Remembered, Separated, Trailing, TipEdge, SignInit
<1>6. j \in 1..n /\ j-1 \in 0..n /\ j-1 \notin Bad
       BY Z3, <1>3, <1>5 DEF SignTrace, Bad
<1> QED BY Zenon, <1>3, <1>6, SignPreserved DEF Bad, SignTrace

Origins(i) == \E u,t,n : SignTrace(i,u,t,n) /\ Covers(i,t[n].book)

LEMMA HonestSigner ==
    ASSUME SignConfig, NEW r \in Nat, NEW i, i \notin Faults(r), Origins(i)
    PROVE /\ \A a,b \in AtRound(r) : <<i,a>> \in v /\ <<i,b>> \in v => a = b
          /\ ~(<<i,Dummy(r)>> \in v /\ <<i,Final(r)>> \in v)
          /\ \A b \in AtRound(r) : <<i,b>> \in v => LocalSupport(b)
<1>1. PICK u,t,n : SignTrace(i,u,t,n) /\ Covers(i,t[n].book) BY Zenon DEF Origins
<1>2. n \in 0..n BY Z3, <1>1 DEF SignTrace
<1>3. SoundBook(t[n].book) BY Zenon, <1>1, <1>2, SigningPreservation DEF SoundSigner
<1>4. \A b \in AtRound(r) : <<i,b>> \in v => b \in t[n].book.choices
       BY Zenon, <1>1, <1>3 DEF Covers, SoundBook, Backed, AtRound
<1>5. ~(<<i,Dummy(r)>> \in v /\ <<i,Final(r)>> \in v)
       BY Zenon, <1>1, <1>3 DEF Covers, SoundBook, Backed, Separated
<1> QED BY Zenon, <1>3, <1>4, <1>5 DEF SoundBook, Remembered, AtRound

THEOREM SigningRules ==
    ASSUME SignConfig, NEW x, NEW r \in Nat, Committee(Group(x,r),Faults(r)),
           \A i \in Group(x,r) \ Faults(r) : Origins(i)
    PROVE LocalRules(x,r)
BY Zenon, HonestSigner DEF LocalRules, SingleChoice, Exclusive
====
