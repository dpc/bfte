------------------------------ MODULE Quorums ------------------------------
EXTENDS Naturals, FiniteSets

Committee(P,F) ==
    /\ IsFiniteSet(P) /\ Cardinality(P) > 0
    /\ F \in SUBSET P /\ 3*Cardinality(F) < Cardinality(P)

Threshold(P) == Cardinality(P) - ((Cardinality(P)-1) \div 3)
Voters(P,v,b) == {i \in P : <<i,b>> \in v}
Certified(P,v,b) == Cardinality(Voters(P,v,b)) >= Threshold(P)

\* v includes private signatures. bs contains the real blocks at one round;
\* d and f are that round's dummy and finality statements.
SingleChoice(P,F,v,bs) ==
    \A i \in P \ F, x,y \in bs : <<i,x>> \in v /\ <<i,y>> \in v => x = y
Exclusive(P,F,v,d,f) ==
    \A i \in P \ F : ~(<<i,d>> \in v /\ <<i,f>> \in v)

Unique(P,v,bs) ==
    \A x,y \in bs : Certified(P,v,x) /\ Certified(P,v,y) => x = y
NoDual(P,v,d,f) == ~(Certified(P,v,d) /\ Certified(P,v,f))
=============================================================================
