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


\* Give the two proposals at round four the same parent.
StatementRound(b) ==
    IF b >= 200 THEN b-200 ELSE IF b >= 100 THEN b-100 ELSE IF b = 44 THEN 4 ELSE b
StatementParent(b) == IF b = 44 THEN 0 ELSE Prev(b)
S(votes) == INSTANCE CheckDomain WITH
    Base <- 1, Root <- 0, Real <- {4,8,44}, Round <- StatementRound, Parent <- StatementParent,
    Dummy <- Skip, Final <- Seal, Members <- Roster, Faults <- Bad, v <- votes,
    Delay <- 4, InitialSnapshot <- Old, Absent <- <<>>, Effects <- Writes,
    Views <- Observers, Signers <- KeysOf

Signer(tip,r,c,d,a,w) ==
    [pace |-> [tip |-> tip, clock |-> r],
     book |-> [choices |-> c, dummy |-> d, auth |-> a, signed |-> w]]
Blank(tip,r) == Signer(tip,r,{},{},{},{})
Timeouts == {1,2,3}
Skips == {Skip(r) : r \in Timeouts}
Proposed == Signer(0,4,{4},Timeouts,{},Skips)
Authorized == Signer(4,5,{4},Timeouts,{4},Skips \cup {4})
Sealed == [Authorized EXCEPT !.book.signed = @ \cup {Seal(4)}]
OldTrace == [j \in 0..13 |->
    IF j < 4 THEN Signer(0,j+1,{},1..j,{},{Skip(r) : r \in 1..j})
    ELSE IF j < 8 THEN <<Proposed,Proposed,Authorized,Sealed>>[j-3]
    ELSE IF j <= 10 THEN Sealed
    ELSE Signer(4,j-5,{4},Timeouts \cup (5..(j-6)),{4},
                Sealed.book.signed \cup {Skip(r) : r \in 5..(j-6)})]
OldViews == [j \in 0..13 |-> IF j = 0 THEN Pinned ELSE IF j < 8 THEN Start
                           ELSE IF j = 8 THEN Sparse ELSE IF j = 9 THEN Written ELSE Ready]
NewTrace == [j \in 0..11 |->
    IF j < 3 THEN Blank(0,1)
    ELSE IF j < 7 THEN Blank(4,5)
    ELSE IF j < 10 THEN Blank(4,j-1)
    ELSE IF j = 10 THEN Signer(4,8,{8},{},{},{8})
    ELSE Signer(8,9,{8},{},{8},{8,Seal(8)})]
NewViews == [j \in 0..11 |-> Slow[IF j < 7 THEN j ELSE 6]]
Signing ==
    /\ S(Votes)!SignConfig
    /\ S(Votes)!ViewTrace(OldViews,13) /\ S(Votes)!ViewTrace(NewViews,11)
    /\ \A i \in {1,2,3} :
          /\ S(Votes)!SignTrace(i,OldViews,OldTrace,13)
          /\ S(Votes)!Covers(i,OldTrace[13].book)
    /\ \A i \in {5,6,7} :
          /\ S(Votes)!SignTrace(i,NewViews,NewTrace,11)
          /\ S(Votes)!Covers(i,NewTrace[11].book)
    /\ S(Votes)!SignStep(5,Ready,Blank(0,7),Blank(4,7))

SignGuards ==
    LET dual == [Authorized EXCEPT !.book.dummy = @ \cup {4}]
        conflict == [Proposed EXCEPT !.book.choices = @ \cup {44}]
        stale == [NewTrace[9] EXCEPT !.pace.tip = 0]
    IN
    /\ ~S(Votes)!SignStep(1,Start,Proposed,OldTrace[3])
    /\ ~S(Votes)!SignStep(1,Start,Proposed,conflict)
    /\ ~S(Votes)!SignStep(1,Start,Proposed,dual)
    /\ ~S(Votes)!SignStep(1,Start,Authorized,[Authorized EXCEPT !.book.auth = {}])
    /\ ~S(Votes)!SignStep(1,Start,Proposed,[Proposed EXCEPT !.book.signed = @ \cup {Seal(4)}])
    /\ ~S(Votes)!SignStep(1,Start,OldTrace[3],[OldTrace[3] EXCEPT !.book.signed = @ \cup {4}])
    /\ ~S(Votes)!SignStep(1,Sparse,Authorized,Sealed)
    /\ ~S(Votes)!SignStep(5,Ready,stale,[NewTrace[10] EXCEPT !.pace.tip = 0])
    /\ ~S(Votes)!SignStep(1,Ready,NewTrace[9],NewTrace[10])
    /\ ~S(Votes)!SignStep(5,Written,NewTrace[9],NewTrace[10])
    /\ ~S(Votes)!SignStep(5,Written,Blank(4,5),Blank(8,9))
    /\ ~S(Votes \ {<<1,Skip(7)>>})!SignStep(5,Ready,NewTrace[8],NewTrace[9])
    /\ ~S(Votes \ {<<1,4>>})!SignStep(1,Start,Proposed,Authorized)
    /\ ~S(Votes \ {<<1,4>>})!SignStep(5,Start,Blank(0,1),Blank(4,5))

\* Observer 8 need not sign. Check 4 before import and reuse it to
\* raise the tentative tip after partial writes, reopen and rotation.
CheckedViews == [j \in 0..12 |->
    <<Pinned,Start,Start,Sparse,Partial,Partial,Written,Ready,Ready,Ready,Ready,Imported,Done>>[j+1]]
CheckedSigner == [j \in 0..12 |->
    IF j < 8 THEN Blank(0,1) ELSE IF j = 8 THEN Blank(4,5)
    ELSE IF j < 11 THEN Blank(4,6) ELSE Blank(8,9)]
BatchCheck(keys,bs) == [checks |-> bs, facts |-> keys \X bs]
Checks == [j \in 1..12 |->
    CASE j = 2 -> BatchCheck({1,2,3},{4,Seal(4)})
      [] j = 8 -> BatchCheck({1,2,3},{Skip(5)})
      [] j = 9 -> BatchCheck({5,6,7},{8,Seal(8)})
      [] OTHER -> BatchCheck({},{})]
Verification ==
    LET good(e) == S(Votes)!CheckedTrace(8,CheckedViews,CheckedSigner,e,12)
    IN
    /\ good(Checks)
    /\ S(Votes)!ViewTrace(CheckedViews,12)
    /\ S(Votes)!SignTrace(8,CheckedViews,CheckedSigner,12)
    /\ ~good([Checks EXCEPT ![2].facts = @ \ {<<1,4>>}])
    /\ ~good([Checks EXCEPT ![2].checks = {4}])
    /\ ~good([Checks EXCEPT ![2] = Checks[1], ![3] = Checks[2]])
    /\ ~good([Checks EXCEPT ![7] = Checks[9]])
    /\ ~good([Checks EXCEPT ![8] = Checks[1]])
    /\ ~good([Checks EXCEPT ![9].checks = {Seal(8)}])
    /\ ~S(Votes)!CachedSign(1,Start,Proposed,[Authorized EXCEPT !.pace = Proposed.pace],Checks,1)
    /\ S(Votes)!CachedSign(1,Start,Proposed,[Authorized EXCEPT !.pace = Proposed.pace],Checks,2)

VARIABLE checked
Init == checked = TRUE
Next == UNCHANGED checked
Controls == checked /\ Positive /\ Timing /\ Certificates /\ Intermediate
            /\ Signing /\ SignGuards /\ Verification
====
