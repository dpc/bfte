---- MODULE InstallTrace ----
EXTENDS Integers, FiniteSets

\* A single global execution. A signs before and after B's sole round.
Bound == 0..26
A == 1
B == 2
Owner(r) == IF r = 4 THEN B ELSE A
Roster(r) == {Owner(r)}
Bad(r) == {}
KeysOf(s) == {s[1]}
Blocks == <<1,3,4,5>>
RoundOf(b) == b % 100
ParentOf(b) == IF b = 3 THEN 1 ELSE b-1
Skip(r) == 100+r
Seal(r) == 200+r
Empty == [k \in {} |-> <<>>]
Rotation == [k \in {4,5} |-> <<Owner(k)>>]
EffectsOf(b) == IF b = 1 THEN Rotation ELSE Empty

P(pool,obs) == INSTANCE PathDomain WITH
    Base <- 1, Root <- 0, Real <- {1,3,4,5}, Round <- RoundOf, Parent <- ParentOf,
    Dummy <- Skip, Final <- Seal, Members <- Roster, Faults <- Bad, v <- pool,
    Delay <- 3, InitialSnapshot <- <<A>>, Absent <- <<>>, Effects <- EffectsOf,
    Views <- obs, Signers <- KeysOf

Output(n,f,w) ==
    [len |-> n, frontier |-> f,
     chain |-> [i \in 0..n |-> IF i = 0 THEN 0 ELSE Blocks[i]],
     writes |-> [i \in 0..n |-> IF i = 1 THEN w ELSE Empty],
     index |-> [i \in (-1)..26 |-> [k \in Bound |->
         IF k = 0 THEN <<A>>
         ELSE IF i >= 1 /\ k \in DOMAIN w THEN w[k] ELSE <<>>]]]

\* Lower install at 10, reopen at 12 and 15, batch install at 20.
Partial == [k \in {4} |-> <<A>>]
U == [j \in Bound |->
    CASE j = 0 -> Output(0,0,Empty)
      [] j \in 1..9 -> Output(0,1,Empty)
      [] j = 10 -> Output(1,1,Empty)
      [] j \in 11..12 -> Output(1,1,Partial)
      [] j = 13 -> Output(1,1,Rotation)
      [] j \in 14..19 -> Output(1,2,Rotation)
      [] j = 20 -> Output(3,2,Rotation)
      [] j \in 21..25 -> Output(3,4,Rotation)
      [] j = 26 -> Output(4,4,Rotation)]
Paths == [j \in Bound |->
    IF j < 3 THEN U[0] ELSE IF j < 9 THEN U[10]
    ELSE IF j < 18 THEN Output(2,1,Empty)
    ELSE IF j < 24 THEN U[20] ELSE U[26]]

Check(b) == [checks |-> {b}, facts |-> {<<Owner(RoundOf(b)),b>>}]
None == [checks |-> {}, facts |-> {}]
E == [j \in 1..26 |->
    CASE j = 2 -> Check(1)
      [] j = 4 -> Check(Seal(1))
      [] j = 5 -> Check(Skip(2))
      [] j = 8 -> Check(3)
      [] j = 17 -> Check(4)
      [] j = 19 -> Check(Seal(4))
      [] j = 20 -> Check(Seal(1))  \* Recheck round 1's finality QC after rotation.
      [] j = 23 -> Check(5)
      [] j = 25 -> Check(Seal(5))
      [] OTHER -> None]

\* Record each publication tick independently of the check schedule.
Release == [r \in {1,3,4,5} |-> CASE r = 1 -> 1 [] r = 3 -> 7 [] r = 4 -> 16 [] r = 5 -> 22]
State(i,j) ==
    LET tip == P({},{})!Tip(Paths[j])
        real == {r \in DOMAIN Release : Owner(r) = i /\ Release[r] <= j}
        auth == {r \in real : r # 3 /\ Release[r]+2 <= j}
        dummy == IF i = A /\ j >= 4 THEN {2} ELSE {}
    IN [pace |-> [tip |-> tip, clock |-> IF j \in 6..8 THEN 3 ELSE tip+1],
        book |-> [choices |-> real, dummy |-> dummy, auth |-> auth,
                  signed |-> real \cup {Seal(r) : r \in auth} \cup {Skip(r) : r \in dummy}]]
Keys == {A,B}
D == [keys |-> Keys, views |-> [i \in Keys |-> U], paths |-> [i \in Keys |-> Paths],
      sign |-> [i \in Keys |-> [j \in Bound |-> State(i,j)]], events |-> [i \in Keys |-> E]]

Positive ==
    /\ P({},{})!PathExecution(D,26)
    /\ P({},{})!Execution(D,26)
    /\ P({},{})!Retain(Paths[9],U[10])
    /\ P({},{})!Lookup(U[12],4) = <<A>> /\ ~P({},{})!Auth(U[12],4)
    /\ P({},{})!Lookup(U[14],4) = <<B>> /\ P({},{})!Auth(U[14],4)
    /\ \A j \in Bound :
        /\ P(P({},{})!Available(D,j),{U[k] : k \in 0..j})!Cut(D,j)
        /\ \A i \in Keys : P({},{})!Aligned(D,i,j)
        /\ j > 0 => P({},{})!Fits(D,A,j)

Rejected(d,j) == ~P({},{})!PathObserver(d,A,j)
Late == [E EXCEPT ![2] = None, ![3] = Check(1)]
SameTick ==
    \* B only raises its path. A only authorizes and signs; hold its pace and path.
    LET stationary == [D EXCEPT !.paths[A][3] = Paths[2],
                                !.sign[A][3].pace = State(A,2).pace]
    IN /\ P({},{})!PathObserver(stationary,A,3)
       /\ Rejected([stationary EXCEPT !.events[A] = Late],3)
       /\ ~P({},{})!PathObserver([D EXCEPT !.events[B] = Late],B,3)

Controls ==
    /\ Positive
    \* Future signature; check and consume together instead of in order.
    /\ Rejected([D EXCEPT !.events[A][1] = Check(1)],1)
    /\ SameTick
    /\ Rejected([D EXCEPT !.events[A][5] = None],6)
    \* Drop a checked descendant and rewind the clock.
    /\ Rejected([D EXCEPT !.paths[A][10] = U[10], !.sign[A][10].pace = State(A,3).pace],10)
    /\ Rejected([D EXCEPT !.views[A][11] = Output(1,1,[k \in {3} |-> <<B>>])],11)
    /\ Rejected([D EXCEPT !.views[A][12] = Output(1,2,Partial)],12)
    /\ Rejected([D EXCEPT !.views[A][21] = Output(3,5,Rotation)],21)
    \* Isolate authentication and membership from signature availability.
    /\ ~P({},{})!CheckAt(U[13],Check(4),Check(4).facts)
    /\ ~P({},{})!CheckAt(U[14],[Check(4) EXCEPT !.facts = {<<A,4>>}],{<<A,4>>})
    /\ Rejected([D EXCEPT !.sign[A][16].book.choices = @ \cup {4},
                          !.sign[A][16].book.signed = @ \cup {4}],16)
    /\ Rejected([D EXCEPT !.sign[A][15].book = State(A,0).book],15)
    /\ Rejected([D EXCEPT !.sign[A][22].book.dummy = {}],22)

VARIABLE checked
Init == checked = TRUE
Next == UNCHANGED checked
====
