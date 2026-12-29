---- MODULE Rotation ----
EXTENDS Integers, FiniteSets

\* Pinned genesis, followed by sparse finalized imports at 4 and 8.
\* Rotate all four keys at the earliest activation allowed by Applied
\* (not the Rust reservation formula). Quorums omit one faulty key.
Bound == 0..13
Old == <<1,2,3,4>>
New == <<8,7,6,5>>
KeysOf(s) == {s[i] : i \in DOMAIN s}
Roster(r) == KeysOf(IF r < 8 THEN Old ELSE New)
Bad(r) == IF r < 8 THEN {4} ELSE {8}
Height(b) == b
Prev(b) == b-4
Skip(r) == 100+r
Seal(r) == 200+r
OldVotes == {1,2,3} \X ({4,Seal(4)} \cup {Skip(r) : r \in {1,2,3,5,6,7}})
NewVotes == {5,6,7} \X {8,Seal(8)}

Empty == [k \in {} |-> Old]
Change(k,s) == [j \in {k} |-> s]
Writes(b) == IF b = 4 THEN Change(8,New) ELSE Empty

\* Only position 1 can write. Compute the expected index directly,
\* independently of the recurrence checked by Applied.
View(n,a,w) ==
    [len |-> n, frontier |-> a, chain |-> [i \in 0..n |-> 4*i],
     writes |-> [i \in 0..n |-> IF i = 1 THEN w ELSE Empty],
     index |-> [i \in (-1)..13 |-> [k \in Bound |->
         IF k = 0 THEN Old
         ELSE IF i >= 1 /\ n >= 1 /\ k \in DOMAIN w THEN w[k] ELSE <<>>]]]

Pinned == View(0,0,Empty)
Start == View(0,1,Empty)
Sparse == View(1,1,Empty)
Partial == View(1,1,Change(8,<<5,6,7,8>>))
Written == View(1,1,Writes(4))
Ready == View(1,5,Writes(4))
Imported == View(2,5,Writes(4))
Done == View(2,9,Writes(4))
Slow == [i \in 0..9 |->
    <<Pinned,Start,Sparse,Partial,Partial,Written,Ready,Ready,Imported,Done>>[i+1]]
Fast == [i \in 0..2 |-> <<Start,Ready,Done>>[i+1]]
Observers == {Pinned,Start,Sparse,Partial,Written,Ready,Imported,Done}

D(votes) == INSTANCE ViewDomain WITH
    Base <- 1, Root <- 0, Real <- {4,8}, Round <- Height, Parent <- Prev,
    Dummy <- Skip, Final <- Seal, Members <- Roster, Faults <- Bad, v <- votes,
    Delay <- 4, InitialSnapshot <- Old, Absent <- <<>>, Effects <- Writes,
    Views <- Observers, Signers <- KeysOf
Votes == OldVotes \cup NewVotes

\* Each trace prefix supplies a concrete witness for LocalHistory.
Positive ==
    /\ D(Votes)!ViewConfig /\ D(Votes)!ViewTrace(Slow,9)
    /\ D(Votes)!Trace(Slow,9) /\ D(Votes)!Trace(Fast,2)
    /\ Observers = {Slow[i] : i \in 0..9}
    /\ D(Votes)!Selector
    /\ \A x \in Observers :
          /\ D(Votes)!LocalOutput(x)
          /\ \A r \in 1..12 : D(Votes)!Auth(x,r) => D(Votes)!LocalRules(x,r)
    /\ D(Votes)!First(Slow,6,8) /\ D(Votes)!First(Fast,1,8)
    /\ ~D(Votes)!Auth(Partial,8)
    /\ D(Votes)!Lookup(Partial,8) = <<5,6,7,8>>
    /\ D(Votes)!Lookup(Done,7) = Old /\ D(Votes)!Lookup(Done,8) = New
    /\ D(Votes)!Through(12) /\ D(Votes)!Evidence(12)
    /\ \A x,y \in Observers : D(Votes)!Extends(x,y) \/ D(Votes)!Extends(y,x)

\* LocalQC can use Start. It does not order that observation before
\* import. Advance independently rejects crossing the horizon in one jump.
Timing ==
    LET early == View(1,1,Change(4,New))
        behind == View(2,1,Writes(4))
    IN
    /\ D(Votes)!LocalQC(4,Seal(4)) /\ D(Votes)!Applied(Pinned)
    /\ D(Votes)!Horizon(Pinned) = 4 /\ D(Votes)!Auth(Ready,4)
    /\ ~D(Votes)!Advance(Pinned,Ready)
    /\ D(Votes)!Advance(Start,early) /\ D(Votes)!Auth(Start,4)
    /\ D(Votes)!Lookup(Start,4) # D(Votes)!Lookup(early,4)
    /\ ~D(Votes)!Applied(early)
    /\ ~D(Votes)!ViewStep(Pinned,View(1,0,Empty))
    /\ ~D(Votes)!ViewStep(Sparse,early)
    /\ ~D(Votes)!ViewStep(Partial,View(1,5,Change(8,<<5,6,7,8>>)))
    /\ ~D(Votes)!ViewStep(behind,Done)

Certificates ==
    LET stale == OldVotes \cup ({5,6,7} \X {8}) \cup ({1,2,3} \X {Seal(8)})
        missing == Votes \ {<<1,Skip(7)>>}
    IN /\ D(stale)!LocalQC(8,8) /\ ~D(stale)!LocalQC(8,Seal(8))
       /\ ~D(stale)!LocalOutput(Imported)
       /\ ~D(stale)!ViewStep(Ready,Imported)
       /\ D(missing)!LocalOutput(Imported)
       /\ ~D(missing)!LocalRules(Ready,8)

\* Fit two blocks under Start's horizon by assigning rounds 2 and 4.
\* Only the tip needs finality, but both blocks need notarizations.
BatchRound(b) == IF b = 4 THEN 2 ELSE 4
Batch(votes) == INSTANCE ViewDomain WITH
    Base <- 1, Root <- 0, Real <- {4,8}, Round <- BatchRound, Parent <- Prev,
    Dummy <- Skip, Final <- Seal, Members <- Roster, Faults <- Bad, v <- votes,
    Delay <- 4, InitialSnapshot <- Old, Absent <- <<>>, Effects <- Writes,
    Views <- Observers, Signers <- KeysOf
Intermediate ==
    LET votes == {1,2,3} \X {4,8,Seal(4)}
        both == View(2,1,Empty)
    IN /\ Batch(votes)!ViewStep(Start,both)
       /\ ~Batch(votes \ {<<1,4>>})!ViewStep(Start,both)

VARIABLE checked
Init == checked = TRUE
Next == UNCHANGED checked
Controls == checked /\ Positive /\ Timing /\ Certificates /\ Intermediate
====
