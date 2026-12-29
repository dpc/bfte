---- MODULE Support ----
EXTENDS Progress

\* Ancestry asks about all naturals. Outside Rounds there are no real
\* blocks and no gaps to justify. Repeat Base's exclusive pair there.
Index(r) == IF r \in Rounds THEN r ELSE Base
D(r) == Dummy(Index(r))
Fid(r) == Final(Index(r))
A == INSTANCE Ancestry WITH P <- Peers, F <- Faulty, v <- Possible,
                            Root <- Tip(Anchor), Dummy <- D, Final <- Fid

LEMMA ToNatural ==
    ASSUME Model, NEW b \in Real, Justified(b)
    PROVE A!Justified(b)
<1>1. \A x : QC(Possible,x) = A!QC(x)
      BY Zenon DEF QC, A!QC, Certified, A!Certified, Voters, A!Voters,
                   Threshold, A!Threshold, Cardinality, A!Cardinality
<1> QED BY Z3, <1>1 DEF Model, Justified, A!Justified, A!Notarized, D, Index, Base, Rounds

THEOREM AncestryEvidence == Model /\ ProgressInv => A!Evidence
<1>1. Model /\ ProgressInv =>
        \A i \in Honest, b \in Real : <<i,b>> \in Possible => A!Justified(b)
      BY Zenon, Owned, ToNatural DEF ProgressInv, Inv, Safe
<1>2. Model /\ ProgressInv =>
        \A r \in Nat :
         /\ SingleChoice(Peers,Faulty,Possible,A!AtRound(r))
         /\ Exclusive(Peers,Faulty,Possible,D(r),Fid(r))
      BY Z3, SigningDiscipline DEF ProgressInv, Model, LocalSigning, A!AtRound,
           At, SingleChoice, D, Fid, Index
<1>3. Model => Base \in Nat /\ \A b \in Real : Round(b) \in Nat /\ Base <= Round(b)
      BY Z3 DEF Model, Base, Rounds
<1> QED BY Zenon, CommitteeOK, <1>1, <1>2, <1>3 DEF Model, A!Evidence, Honest,
       A!Committee, Committee, Cardinality, A!Cardinality, IsFiniteSet, A!IsFiniteSet,
       A!SingleChoice, SingleChoice, A!Exclusive, Exclusive

=============================================================================
