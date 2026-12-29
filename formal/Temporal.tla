---- MODULE Temporal ----
EXTENDS Origins

LEMMA AtMostOne ==
    ASSUME NEW S, \A x,y \in S : x = y
    PROVE Cardinality(S) <= 1
<1>1. S = {} => Cardinality(S) <= 1 BY Z3, FS_EmptySet
<1>2. SUFFICES ASSUME S # {} PROVE Cardinality(S) <= 1 BY Zenon, <1>1
<1>3. PICK x \in S : TRUE BY Zenon, <1>2
<1>4. S \in SUBSET {x} BY Zenon, <1>3
<1>5. IsFiniteSet({x}) /\ Cardinality({x}) = 1 BY Zenon, FS_Singleton
<1> QED BY Z3, <1>4, <1>5, FS_Subset

LEMMA Choices == Inv => OneChoice /\ DummyExclusion
<1>1. Inv => OneChoice BY Zenon, AtMostOne DEF Inv, Safe, At, OneChoice
<1> QED BY Zenon, <1>1 DEF Inv, Safe, DummyExclusion, Signed

\* For a gap inside the chain, take the first later block. Its
\* justification covers the gap, independently of the trailing cursor.
LEMMA InsideGap ==
    ASSUME Model, ProgressInv, NEW c, Path(c,Possible),
           NEW r \in Rounds, r < Boundary(c), At(Items(c),r) = {}
    PROVE QC(Possible,Dummy(r))
<1> DEFINE later == {i \in (Offset+1)..Len(c) : r < Round(c[i])}
<1>1. Offset \in Nat /\ Len(c) \in Nat /\ Width(c) \in Nat BY Zenon, Lengths
<1>2. c # Anchor /\ Width(c) > 0 BY Z3, <1>1, AtRoot DEF Rounds, Model
<1>3. Tip(c) \in Real BY Z3, <1>2, ViewTip
<1>a. Round(Tip(c)) \in Nat /\ r \in Nat BY Z3, <1>3 DEF Model, Rounds, Base
<1>b. c # <<>> /\ r <= Round(Tip(c)) BY Z3, <1>a DEF Boundary
<1>c. Len(c) \in DOMAIN c BY Z3, <1>1, <1>2, LenProperties DEF Path, Width
<1>d. Round(c[Len(c)]) # r BY Zenon, <1>c DEF At, Items
<1>4. Len(c) \in later /\ later \subseteq Nat
      BY Z3, <1>1, <1>2, <1>a, <1>b, <1>d DEF later, Width, Tip
<1>5. PICK i \in later : \A k \in later : ~(k < i) BY Zenon, <1>4, FirstIndex
<1>6. i \in (Offset+1)..Len(c) /\ i-1 \notin later /\ r < Round(c[i])
      BY Z3, <1>1, <1>5 DEF later
<1>7. A!Justified(c[i])
      BY Zenon, <1>6, AncestryEvidence, AllQC, A!CommonSigner DEF A!Evidence, A!QC, Path
<1>8. i = Offset+1 => Parent(c[i]) = Tip(Anchor) BY Zenon, <1>2, RootParent
<1>9. i # Offset+1 => Round(Parent(c[i])) < r
  <2>1. i # Offset+1 => i-1 \in (Offset+1)..Len(c) /\ i-1 \in DOMAIN c /\ i # 1
        BY Z3, <1>1, <1>6, LenProperties DEF Path
  <2>2. i # Offset+1 => Round(c[i-1]) # r BY Zenon, <2>1 DEF Items, At
  <2> QED BY Z3, <2>1, <2>2, <1>6 DEF Path, Model, Rounds, later
<1>10. A!QC(Dummy(r))
       BY Z3, <1>6, <1>7, <1>8, <1>9 DEF A!Justified, D, Index, Rounds, Base
<1> QED BY Zenon, <1>10, AllQC

LEMMA Gaps == Model /\ HistInv => GapEvidence
<1>1. Model /\ HistInv => \A p \in Honest, r \in Rounds :
          r < Boundary(db[p].chain) /\ At(Items(db[p].chain),r) = {} => QC(Possible,Dummy(r))
      BY Zenon, InsideGap DEF HistInv
<1> QED BY Z3, <1>1 DEF GapEvidence, HistInv, ProgressInv, Ready, Trailing, Rounds, Base

ConcreteSafety ==
    /\ TypeOK /\ OneChoice /\ DummyExclusion /\ Provenance
    /\ LocalSigning /\ UniqueQC /\ NoDualQC /\ GapEvidence
    /\ CertifiedOutput /\ Agreement /\ AppendOnly

LEMMA Consequences ==
    ASSUME Model, Pinned, RootLink, OriginsInv
    PROVE ConcreteSafety
<1>1. StorageInv /\ RecoveryInv /\ HistInv /\ Inv
      BY Zenon DEF OriginsInv, StorageInv, RecoveryInv, HistInv, ProgressInv
<1> QED BY Zenon, <1>1, ConcreteTypes, Choices, ConcreteOrigins, SigningDiscipline,
           Certificates, Gaps, LocalOutput, OutputAgreement, AppendSafety DEF ConcreteSafety

Spec == Init /\ [][Next]_core

THEOREM FixedCommitteeSafety ==
    ASSUME Model, Pinned, RootLink
    PROVE Spec => []ConcreteSafety /\ [][Continuity]_core
<1>1. Model /\ Pinned /\ OriginsInv /\ [Next]_core => OriginsInv' /\ [Continuity]_core
      BY Zenon, OriginsStep, CoreContinuity DEF OriginsInv, StorageInv, RecoveryInv
<1> QED BY PTL, OriginsInit, <1>1, Consequences DEF Spec

=============================================================================
