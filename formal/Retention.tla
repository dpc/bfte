---- MODULE Retention ----
EXTENDS Incoming, Selection

\* Vacuous at bootstrap. The pinned G0 has round zero.
Pinned == \A i \in 1..Offset : Round(Anchor[i]) = 0 /\ Base = 1

LEMMA Adjacent ==
    ASSUME Model, ProgressInv, Pinned, NEW c, Path(c,Possible)
    PROVE /\ \A i \in 1..Len(c) : Round(c[i]) \in Nat
          /\ \A i \in (Offset+1)..Len(c) : i > 1 => Round(c[i-1]) < Round(c[i])
<1>1. Offset \in Nat /\ Len(c) \in Nat BY Zenon, Lengths
<1>2. \A b \in Real : QC(Possible,b) => A!Justified(b)
      BY Zenon, AncestryEvidence, AllQC, A!CommonSigner DEF A!Evidence, A!QC
<1>3. \A i \in (Offset+1)..Len(c) :
         /\ Round(c[i]) \in Rounds
         /\ i > Offset+1 => Round(c[i-1]) < Round(c[i])
  <2>1. SUFFICES ASSUME NEW i \in (Offset+1)..Len(c)
                 PROVE /\ Round(c[i]) \in Rounds
                       /\ i > Offset+1 => Round(c[i-1]) < Round(c[i]) BY Zenon
  <2>2. A!Justified(c[i]) /\ Round(c[i]) \in Rounds BY Zenon, <1>2 DEF Path, Model
  <2>3. i > Offset+1 => i-1 \in (Offset+1)..Len(c) /\ i # 1 BY Z3, <1>1
  <2> QED BY Zenon, <2>2, <2>3 DEF A!Justified, Path, Model
<1>4. \A i \in 1..Offset : Round(c[i]) = 0 /\ Base = 1 BY Zenon DEF Pinned, Path, Matches, Offset
<1> QED BY Z3, <1>1, <1>3, <1>4 DEF Model, Base, Rounds

LEMMA Increasing ==
    ASSUME Model, ProgressInv, Pinned, NEW c, Path(c,Possible)
    PROVE \A i \in 1..Len(c), j \in (Offset+1)..Len(c) :
             i < j => Round(c[i]) < Round(c[j])
<1> DEFINE bad == {j \in (Offset+1)..Len(c) :
                      \E i \in 1..Len(c) : i < j /\ ~(Round(c[i]) < Round(c[j]))}
<1>1. Offset \in Nat /\ Len(c) \in Nat BY Zenon, Lengths
<1>2. bad \subseteq Nat BY Z3, <1>1 DEF bad
<1>3. /\ \A i \in 1..Len(c) : Round(c[i]) \in Nat
      /\ \A i \in (Offset+1)..Len(c) : i > 1 => Round(c[i-1]) < Round(c[i])
      BY Zenon, Adjacent
<1>4. bad = {}
  <2>1. SUFFICES ASSUME bad # {} PROVE FALSE BY Zenon
  <2>2. PICK j \in bad : \A k \in bad : ~(k < j) BY Zenon, <2>1, <1>2, FirstIndex
  <2>3. PICK i \in 1..Len(c) : i < j /\ ~(Round(c[i]) < Round(c[j]))
        BY Zenon, <2>2 DEF bad
  <2>4. j \in (Offset+1)..Len(c) /\ j-1 \notin bad BY Z3, <1>1, <2>2 DEF bad
  <2>5. i > Offset BY Z3, <1>1, <2>3, <2>4 DEF Path, Matches, Pinned, Model, Base, Rounds, Offset
  <2> QED BY Z3, <1>1, <1>3, <2>3, <2>4, <2>5 DEF bad
<1> QED BY Zenon, <1>4 DEF bad

TailAbove(c,r) == Higher(c,r)[Len(c)]

LEMMA NoTail ==
    ASSUME Model, ProgressInv, Pinned, NEW c, Path(c,Possible),
           NEW r \in Rounds, Boundary(c) <= r+1
    PROVE TailAbove(c,r) = <<>>
<1>1. Offset \in Nat /\ Len(c) \in Nat /\ Offset <= Len(c)
      BY Zenon, Lengths DEF Path, Matches, Offset
<1>2. \A i \in 1..Offset : Round(c[i]) = 0 BY Zenon DEF Pinned, Path, Matches, Offset
<1>3. \A i \in 1..Len(c), j \in (Offset+1)..Len(c) :
             i < j => Round(c[i]) < Round(c[j]) BY Zenon, Increasing
<1>4. Len(<<>>) = 0 BY Zenon, EmptySeq
<1>5. \A i \in 1..Len(c) : Round(c[i]) \in Nat BY Zenon, Adjacent
<1>6. /\ Len(c) \in 0..Len(c)
      /\ \A i \in 1..Len(c) : (Round(c[i]) > r) = (i > Len(c))
      BY Z3, <1>1, <1>2, <1>3, <1>4, <1>5 DEF Model, Rounds, Base, Tip, Boundary
<1>7. SubSeq(c,Len(c)+1,Len(c)) = <<>> BY Z3, <1>1, SubSeqEmpty
<1> QED BY Zenon, <1>6, <1>7, Filter DEF TailAbove, Path

LEMMA KeepTail ==
    ASSUME Model, ProgressInv, Pinned, NEW c, Path(c,Possible),
           NEW d, Path(d,Possible), Prefix(c,d), Tip(c) \in Real,
           Round(Tip(c)) < Round(Tip(d))
    PROVE /\ TailAbove(d,Round(Tip(c))) # <<>>
          /\ Parent(TailAbove(d,Round(Tip(c)))[1]) = Tip(c)
          /\ c \o TailAbove(d,Round(Tip(c))) = d
          /\ d # <<>> /\ Tip(d) \in Real
<1> DEFINE m == Len(c)
           n == Len(d)
           h == SubSeq(d,m+1,n)
<1>1. Offset \in Nat /\ m \in Nat /\ n \in Nat /\ m <= n /\ Width(c) # 0
      BY Zenon, Lengths, AtRoot DEF Prefix, Model, m, n
<1>2. /\ \A i \in 1..n : Round(d[i]) \in Nat
      /\ \A i \in 1..n, j \in (Offset+1)..n : i < j => Round(d[i]) < Round(d[j])
      BY Zenon, Adjacent, Increasing DEF n
<1>3. Offset < m /\ Len(<<>>) = 0 BY Z3, <1>1 DEF Width, Path, Offset, Matches, m
<1>4. m \in 1..m /\ m \in 0..n /\ d # <<>> /\ c # <<>> BY Z3, <1>1, <1>3 DEF m, n
<1>a. \A i \in 1..m : SubSeq(d,1,m)[i] = d[i] BY Zenon, <1>1, Cut DEF Path, n
<1>5. Tip(c) = d[m] /\ Tip(d) = d[n] BY Zenon, <1>a, <1>4 DEF Prefix, Tip, m, n
<1>6. /\ m < n /\ m+1 \in 1..n /\ n \in (Offset+1)..n
      /\ \A i \in 1..n : (Round(d[i]) > Round(Tip(c))) = (i > m)
      BY Z3, <1>1, <1>2, <1>3, <1>5
<1>7. TailAbove(d,Round(Tip(c))) = h BY Zenon, <1>4, <1>6, Filter DEF Path, TailAbove, n, h
<1>8. h # <<>> /\ h[1] = d[m+1] BY Zenon, <1>1, <1>6, FirstSuffix DEF Path, h, n
<1>9. Parent(h[1]) = Tip(c) /\ Tip(d) \in Real
       BY Z3, <1>1, <1>3, <1>5, <1>6, <1>8 DEF Path, n
<1>10. 1 \in 1..(n+1) /\ m \in (1-1)..n /\ n \in m..n BY Z3, <1>1
<1>11. SubSeq(d,1,m) \o h = SubSeq(d,1,n) BY Zenon, <1>10, ConcatAdjacentSubSeq DEF Path, n, h
<1> QED BY Zenon, <1>4, <1>7, <1>8, <1>9, <1>11, SubSeqFull DEF Path, Prefix, m, n

InstallChain(p,h) ==
    LET tail == TailAbove(db[p].chain,Round(Tip(h)))
        c == db[p].output \o h
    IN IF tail # <<>> /\ Parent(tail[1]) = Tip(h) THEN c \o tail ELSE c

THEOREM InstallResult ==
    ASSUME Model, ProgressInv, HistInv, Pinned, NEW p \in Honest, NEW h \in Seq(Real),
           NEW v, NEW a, InstallHistory(p,h,v,a)
    PROVE /\ HistoryShape(p,h)
          /\ InstallChain(p,h) \in {db[p].chain, db[p].output \o h}
          /\ Path(InstallChain(p,h),Possible) /\ Prefix(db[p].output,InstallChain(p,h))
<1> DEFINE c == db[p].output \o h
           d == db[p].chain
           r == Round(Tip(h))
<1>1. Commit(p,Finish(Archive(db[p],InstallChain(p,h),v)))
      BY Zenon DEF InstallHistory, InstallChain, TailAbove
<1>2. db'[p].chain = InstallChain(p,h) BY Zenon, Written, <1>1
<1>3. /\ Path(c,Possible) /\ Tip(c) = Tip(h) /\ Tip(h) \in Real
      /\ Matches(db[p].output,c) BY Zenon, IncomingPath DEF c
<1>4. Path(d,Possible) /\ Prefix(db[p].output,d) /\ db[p].output \in Seq(Blocks)
      BY Zenon DEF HistInv, d
<1>5. CASE Boundary(d) <= r+1
  <2>1. TailAbove(d,r) = <<>> BY Zenon, <1>3, <1>4, <1>5, NoTail DEF r, Model
  <2>2. InstallChain(p,h) = c BY Zenon, <2>1 DEF InstallChain, d, r, c
  <2>3. c # <<>> BY Zenon, Last, <1>4, SeqMonotonic DEF InstallHistory, Real, c
  <2>4. Prefix(db[p].output,c) BY Zenon, Concrete, <1>3, <1>4 DEF Path
  <2> QED BY Zenon, <1>2, <1>3, <1>5, <2>2, <2>3, <2>4 DEF HistoryShape, Path, d, r
<1>6. CASE ~(Boundary(d) <= r+1)
  <2>1. Prefix(c,d) /\ Round(Tip(c)) < Round(Tip(d))
        BY Zenon, <1>3, <1>6, LowerInstall DEF c, d, r
  <2>a. /\ TailAbove(d,Round(Tip(c))) # <<>>
        /\ Parent(TailAbove(d,Round(Tip(c)))[1]) = Tip(c)
        /\ c \o TailAbove(d,Round(Tip(c))) = d /\ d # <<>> /\ Tip(d) \in Real
        BY Zenon, <1>3, <1>4, <2>1, KeepTail
  <2>2. /\ TailAbove(d,r) # <<>> /\ Parent(TailAbove(d,r)[1]) = Tip(h)
        /\ c \o TailAbove(d,r) = d /\ d # <<>> /\ Tip(d) \in Real
        BY Zenon, <1>3, <2>a DEF r
  <2>3. InstallChain(p,h) = d BY Zenon, <2>2 DEF InstallChain, d, c, r
  <2> QED BY Zenon, <1>2, <1>4, <2>2, <2>3 DEF HistoryShape, Path, d
<1> QED BY Zenon, <1>5, <1>6

THEOREM InstallStep == Model /\ HistInv /\ Pinned => HistoryStep
BY Zenon, InstallResult DEF HistInv, HistoryStep

=============================================================================
