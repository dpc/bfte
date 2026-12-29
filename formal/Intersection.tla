---- MODULE Intersection ----
EXTENDS Quorums, Integers, FiniteSetTheorems, TLAPS

THEOREM HonestIntersection ==
  ASSUME NEW P, NEW F, IsFiniteSet(P), Cardinality(P) > 0,
         F \in SUBSET P, 3*Cardinality(F) < Cardinality(P),
         NEW A \in SUBSET P, NEW B \in SUBSET P,
         Cardinality(A) >= Threshold(P),
         Cardinality(B) >= Threshold(P)
  PROVE \E i \in A \cap B : i \notin F
<1>1. IsFiniteSet(A) /\ IsFiniteSet(B) /\ IsFiniteSet(F) BY Zenon, FS_Subset
<1>2. Cardinality(A \cup B) = Cardinality(A) + Cardinality(B) - Cardinality(A \cap B)
       BY Zenon, <1>1, FS_Union
<1>3. A \cup B \in SUBSET P BY Zenon
<1>4. Cardinality(A \cup B) <= Cardinality(P) BY Zenon, <1>3, FS_Subset
<1>5. IsFiniteSet(A \cap B) /\ IsFiniteSet(A \cup B)
       BY Zenon, <1>1, FS_Intersection, FS_Union
<1>6. /\ Cardinality(A) \in Nat /\ Cardinality(B) \in Nat
       /\ Cardinality(P) \in Nat /\ Cardinality(F) \in Nat
       /\ Cardinality(A \cap B) \in Nat /\ Cardinality(A \cup B) \in Nat
       BY Zenon, <1>1, <1>5, FS_CardinalityType
<1>7. Cardinality(A \cap B) > Cardinality(F) BY Z3, <1>2, <1>4, <1>6 DEF Threshold
<1>8. (A \cap B \in SUBSET F) => Cardinality(A \cap B) <= Cardinality(F)
       BY Zenon, <1>1, FS_Subset
<1>9. ~(A \cap B \in SUBSET F) BY Z3, <1>8, <1>6, <1>7
<1> QED BY Zenon, <1>9

Committee(P,F) ==
    /\ IsFiniteSet(P) /\ Cardinality(P) > 0
    /\ F \in SUBSET P /\ 3*Cardinality(F) < Cardinality(P)

THEOREM CommonSigner ==
  ASSUME NEW P, NEW F, NEW v, Committee(P,F), NEW x, NEW y, Certified(P,v,x), Certified(P,v,y)
  PROVE \E i \in P \ F : <<i,x>> \in v /\ <<i,y>> \in v
<1>1. Voters(P,v,x) \in SUBSET P /\ Voters(P,v,y) \in SUBSET P
       BY Zenon DEF Voters
<1>2. \E i \in Voters(P,v,x) \cap Voters(P,v,y) : i \notin F
       BY Z3, <1>1, HonestIntersection DEF Committee, Certified
<1> QED BY Zenon, <1>2 DEF Voters

THEOREM UniqueFromChoice ==
  ASSUME NEW P, NEW F, NEW v, Committee(P,F), NEW bs, SingleChoice(P,F,v,bs)
  PROVE Unique(P,v,bs)
<1>1. ASSUME NEW x \in bs, NEW y \in bs, Certified(P,v,x), Certified(P,v,y)
      PROVE x = y
  <2>1. PICK i \in P \ F : <<i,x>> \in v /\ <<i,y>> \in v
         BY Zenon, <1>1, CommonSigner
  <2> QED BY Zenon, <1>1, <2>1 DEF SingleChoice
<1> QED BY Zenon, <1>1 DEF Unique

THEOREM NoDualFromExclusion ==
  ASSUME NEW P, NEW F, NEW v, Committee(P,F), NEW d, NEW f, Exclusive(P,F,v,d,f)
  PROVE NoDual(P,v,d,f)
BY Zenon, CommonSigner DEF Exclusive, NoDual
=============================================================================
