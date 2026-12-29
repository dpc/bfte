---- MODULE Pruning ----
EXTENDS Temporal

\* Keep signatures and certificate witnesses in the ghost history.
\* Only duplicate collection rows and local signing markers expire.
Live(s) ==
    LET n == Boundary(s.output)
    IN [dummy |-> {r \in s.dummy : n <= r},
        auth |-> {r \in s.auth : n <= r},
        evidence |-> {v \in s.evidence : n <= Round(v[2])},
        witnesses |-> [r \in s.certs |-> Signers(s.evidence,Final(r))]]

\* The round-indexed lookups in Vote, Finish and SignFinal.
Lookups(s,r) ==
    <<r \in s.auth, AuthNotTimedOut(s,r), Signers(s.evidence,Final(r))>>

Expired(s,r) ==
    /\ r \notin Live(s).dummy /\ r \notin Live(s).auth
    /\ Signers(Live(s).evidence,Final(r)) = {}

LEMMA LiveFilter ==
    ASSUME Model, NEW s, Boundary(s.output) \in Nat, NEW r \in Rounds
    PROVE /\ Boundary(s.output) <= r => Lookups(Live(s),r) = Lookups(s,r)
          /\ r < Boundary(s.output) => Expired(s,r)
<1>1. Round(Final(r)) = r BY Zenon DEF Model, Identifiers
<1>2. \A i : (<<i,Final(r)>> \in Live(s).evidence) =
              (<<i,Final(r)>> \in s.evidence /\ Boundary(s.output) <= r)
      BY Z3, <1>1 DEF Live
<1>3. Boundary(s.output) <= r =>
          Signers(Live(s).evidence,Final(r)) = Signers(s.evidence,Final(r))
      BY Zenon, <1>2 DEF Signers, Voters
<1>4. r < Boundary(s.output) => Signers(Live(s).evidence,Final(r)) = {}
      BY Z3, <1>2 DEF Signers, Voters, Rounds, Model, Base
<1> QED BY Z3, <1>3, <1>4 DEF Live, Lookups, AuthNotTimedOut, Expired, Rounds, Model, Base

LEMMA Frontier ==
    ASSUME Model, NEW c \in Seq(Blocks), Offset <= Len(c)
    PROVE Cursor(Boundary(c),c)
<1>1. Len(c) \in Nat /\ DOMAIN c = 1..Len(c) BY Zenon, LenProperties
<1>2. c # <<>> => Len(c) \in DOMAIN c BY Z3, <1>1, EmptySeq
<1>3. c # <<>> => Tip(c) \in Items(c) BY Zenon, <1>2 DEF Tip, Items
<1>4. Anchor \in Seq(Blocks) BY Zenon DEF Model
<1>5. c = <<>> => Anchor = <<>> BY Z3, <1>1, <1>4, EmptySeq, LenProperties DEF Offset
<1> QED BY Zenon, <1>3, <1>5 DEF Cursor, Boundary, Base

BoundedOutput(c) ==
    /\ Boundary(c) \in Nat
    /\ \A n : Cursor(n,c) => n <= Boundary(c)

LEMMA Bounds ==
    ASSUME Model, Pinned, HistInv, NEW p \in Honest
    PROVE BoundedOutput(db[p].output)
<1> DEFINE c == db[p].output
<1>2. Path(c,Possible) /\ ProgressInv BY Zenon, OutputPath DEF HistInv, Sealed, c
<1>3. Len(c) \in Nat /\ (c # <<>> => Len(c) # 0)
      BY Zenon, LenProperties, EmptySeq DEF HistInv, c
<1>4. c # <<>> => Round(Tip(c)) \in Nat BY Z3, <1>2, <1>3, Adjacent DEF Tip
<1>5. Boundary(c) \in Nat BY Z3, <1>4 DEF Boundary
<1> QED BY Zenon, <1>2, <1>5, Within DEF c, BoundedOutput

LEMMA AdvanceBoundary ==
    ASSUME Model, Pinned, HistInv, HistInv', Continuity, NEW p \in Honest, BoundedOutput(db'[p].output)
    PROVE Boundary(db[p].output) <= Boundary(db'[p].output)
<1>1. Items(db[p].output) \subseteq Items(db'[p].output)
      BY Zenon, PrefixItems DEF Continuity, HistInv
<1>2. Cursor(Boundary(db[p].output),db[p].output) BY Zenon, Frontier DEF HistInv
<1>3. Cursor(Boundary(db[p].output),db'[p].output) BY Zenon, <1>1, <1>2 DEF Cursor
<1> QED BY Zenon, <1>3 DEF BoundedOutput

StableBounds == HistInv /\ \A p \in Honest : BoundedOutput(db[p].output)

LEMMA Established == Model /\ Pinned /\ OriginsInv => StableBounds
BY Zenon, Bounds DEF StableBounds, OriginsInv, StorageInv, RecoveryInv

Stale(p,r) == r < Boundary(db[p].output)

LEMMA NoReturn ==
    ASSUME Model, Pinned, StableBounds, StableBounds', [Continuity]_core,
           NEW p \in Honest, NEW r \in Rounds, Stale(p,r)
    PROVE Stale(p,r)'
<1>1. Continuity => Boundary(db[p].output) <= Boundary(db'[p].output)
      BY Zenon, AdvanceBoundary DEF StableBounds
<1> QED BY Z3, <1>1 DEF StableBounds, BoundedOutput, Stale, core, Rounds, Model, Base

Projection(s,r) ==
    /\ Boundary(s.output) <= r => Lookups(Live(s),r) = Lookups(s,r)
    /\ r < Boundary(s.output) => Expired(s,r)
    /\ r \in s.certs =>
         /\ Live(s).witnesses[r] = Signers(s.evidence,Final(r))
         /\ Cardinality(Live(s).witnesses[r]) >= Quorum
         /\ Live(s).witnesses[r] \X {Final(r)} \subseteq Possible

LEMMA Project ==
    ASSUME Model, StableBounds, NEW p \in Honest, NEW r \in Rounds
    PROVE Projection(db[p],r)
<1> DEFINE s == db[p]
<1>1. Backed(s,Possible) BY Zenon DEF StableBounds, HistInv, FinalInv, s
<1>2. r \in s.certs => Live(s).witnesses[r] = Signers(s.evidence,Final(r))
      BY Zenon DEF Live
<1>3. Signers(s.evidence,Final(r)) \X {Final(r)} \subseteq Possible
      BY Z3, <1>1 DEF Signers, Voters, Backed
<1>4. r \in s.certs => Cardinality(Signers(s.evidence,Final(r))) >= Quorum
      BY Zenon, <1>1 DEF Signers, QC, Certified, Quorum, Backed
<1> QED BY Zenon, <1>2, <1>3, <1>4, LiveFilter DEF Projection, StableBounds, BoundedOutput, s

THEOREM PruningSafety ==
    ASSUME Model, Pinned, NEW p \in Honest, NEW r \in Rounds
    PROVE Spec => []Projection(db[p],r) /\ [](Stale(p,r) => []Stale(p,r))
<1>1. Model /\ Pinned /\ OriginsInv /\ [Next]_core => OriginsInv' /\ [Continuity]_core
      BY Zenon, OriginsStep, CoreContinuity DEF OriginsInv, StorageInv, RecoveryInv
<1>2. Spec => []StableBounds /\ [][Continuity]_core
      BY PTL, OriginsInit, <1>1, Established DEF Spec
<1>3. StableBounds /\ StableBounds' /\ [Continuity]_core /\ Stale(p,r) => Stale(p,r)'
      BY Zenon, NoReturn
<1>4. StableBounds => Projection(db[p],r) BY Zenon, Project
<1> QED BY PTL, <1>2, <1>3, <1>4

=============================================================================
