---- MODULE ProofDomain ----
EXTENDS BfteCore

\* Require distinct statement IDs explicitly; no cardinality argument
\* about possibly infinite block sets is needed.
Identifiers ==
    \A r \in Rounds :
        /\ Round(Dummy(r)) = r /\ Round(Final(r)) = r
        /\ Dummy(r) \notin Real /\ Final(r) \notin Real
        /\ Dummy(r) # Final(r)

Model ==
    /\ Identifiers /\ MaxRound \in Nat /\ Base \in Rounds
    /\ Tip(Anchor) \notin Real /\ Boundary(Anchor) = Base
    /\ Anchor \in Seq(Blocks)
    /\ \A b \in Real : Round(b) \in Rounds

Offset == Len(Anchor)

\* Vacuous at bootstrap. The pinned G0 has round zero.
Pinned == \A i \in 1..Offset : Round(Anchor[i]) = 0 /\ Base = 1

RootLink == \A i \in 1..Offset : i = 1 /\ Parent(Anchor[i]) = "-"

=============================================================================
