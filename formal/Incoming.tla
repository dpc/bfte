---- MODULE Incoming ----
EXTENDS Histories

LEMMA Joined ==
    ASSUME NEW c \in Seq(Blocks), NEW h \in Seq(Blocks)
    PROVE /\ c \o h \in Seq(Blocks) /\ Len(c \o h) = Len(c)+Len(h)
          /\ Matches(c,c \o h)
          /\ \A j \in 1..Len(h) : (c \o h)[Len(c)+j] = h[j]
<1>1. Len(c) \in Nat /\ Len(h) \in Nat BY Zenon, LenProperties
<1>2. /\ c \o h \in Seq(Blocks) /\ Len(c \o h) = Len(c)+Len(h)
      /\ \A i \in 1..(Len(c)+Len(h)) :
          (c \o h)[i] = IF i <= Len(c) THEN c[i] ELSE h[i-Len(c)]
      BY Zenon, ConcatProperties
<1> QED BY Z3, <1>1, <1>2 DEF Matches

LEMMA Last ==
    ASSUME NEW c \in Seq(Blocks), NEW h \in Seq(Blocks), h # <<>>
    PROVE Tip(c \o h) = Tip(h) /\ c \o h # <<>>
<1>1. Len(c) \in Nat /\ Len(h) \in Nat \ {0} /\ Len(<<>>) = 0
      BY Zenon, LenProperties, EmptySeq
<1>2. Len(c \o h) = Len(c)+Len(h) /\ \A j \in 1..Len(h) : (c \o h)[Len(c)+j] = h[j]
      BY Zenon, Joined
<1> QED BY Z3, <1>1, <1>2 DEF Tip

LEMMA Prior ==
    ASSUME NEW c \in Seq(Blocks), NEW h \in Seq(Blocks), NEW j \in 1..Len(h)
    PROVE Tip(c \o SubSeq(h,1,j-1)) =
            IF j = 1 THEN Tip(c) ELSE h[j-1]
<1> DEFINE d == SubSeq(h,1,j-1)
<1>1. Len(h) \in Nat /\ Len(<<>>) = 0 BY Zenon, LenProperties, EmptySeq
<1>2. j-1 \in Nat /\ j-1 <= Len(h) BY Z3, <1>1
<1>3. d \in Seq(Blocks) /\ Len(d) = j-1 /\ \A i \in 1..(j-1) : d[i] = h[i]
      BY Zenon, Cut, <1>2 DEF d
<1>4. (d = <<>>) = (j = 1) BY Z3, <1>1, <1>3, EmptySeq
<1>5. d # <<>> => Tip(c \o d) = Tip(d) BY Zenon, Last, <1>3
<1>6. c \o <<>> = c BY Zenon, ConcatEmptySeq
<1> QED BY Z3, <1>1, <1>3, <1>4, <1>5, <1>6 DEF Tip, d

LEMMA Concatenate ==
    ASSUME Model, NEW c, Path(c,Possible), NEW h \in Seq(Blocks),
           \A j \in 1..Len(h) :
               /\ h[j] \in Real /\ QC(Possible,h[j])
               /\ Parent(h[j]) = Tip(c \o SubSeq(h,1,j-1))
    PROVE Path(c \o h,Possible)
<1>1. Offset \in Nat /\ Len(c) \in Nat /\ Len(h) \in Nat
      BY Zenon, Lengths, LenProperties
<1>2. /\ c \o h \in Seq(Blocks) /\ Len(c \o h) = Len(c)+Len(h)
      /\ Matches(c,c \o h)
      /\ \A j \in 1..Len(h) : (c \o h)[Len(c)+j] = h[j]
      BY Zenon, Joined DEF Path
<1>3. \A j \in 1..Len(h) :
        Parent(h[j]) = IF j = 1 THEN Tip(c) ELSE h[j-1]
      BY Zenon, Prior DEF Path
<1>4. (Len(c) = 0) = (c = <<>>) BY Z3, EmptySeq DEF Path
<1>5. \A i \in (Len(c)+1)..Len(c \o h) :
         /\ (c \o h)[i] \in Real /\ QC(Possible,(c \o h)[i])
         /\ Parent((c \o h)[i]) = IF i = 1 THEN "-" ELSE (c \o h)[i-1]
  <2>1. SUFFICES ASSUME NEW i \in (Len(c)+1)..Len(c \o h)
                 PROVE /\ (c \o h)[i] \in Real /\ QC(Possible,(c \o h)[i])
                       /\ Parent((c \o h)[i]) = IF i = 1 THEN "-" ELSE (c \o h)[i-1]
         BY Zenon
  <2>2. i-Len(c) \in 1..Len(h) BY Z3, <1>1, <1>2
  <2>3. /\ h[i-Len(c)] \in Real /\ QC(Possible,h[i-Len(c)])
        /\ Parent(h[i-Len(c)]) = IF i-Len(c) = 1 THEN Tip(c) ELSE h[i-Len(c)-1]
        BY Z3, <2>2, <1>3
  <2> QED BY Z3, <1>1, <1>2, <1>4, <2>2, <2>3 DEF Matches, Tip
<1> QED BY Z3, <1>1, <1>2, <1>5 DEF Path, Matches, Offset

THEOREM IncomingPath ==
    ASSUME Model, HistInv, NEW p \in Honest, NEW h \in Seq(Real),
           NEW v, NEW a, InstallHistory(p,h,v,a)
    PROVE /\ Path(db[p].output \o h,Possible)
          /\ Tip(db[p].output \o h) = Tip(h) /\ Tip(h) \in Real
          /\ Matches(db[p].output,db[p].output \o h)
<1> DEFINE c == db[p].output
<1>1. h \in Seq(Blocks) /\ h # <<>> BY Zenon, SeqMonotonic DEF Real, InstallHistory
<1>2. Path(c,Possible) /\ c \in Seq(Blocks) BY Zenon, OutputPath DEF Sealed, Path, c
<1>3. Len(h) \in Nat \ {0} /\ DOMAIN h = 1..Len(h)
      BY Zenon, <1>1, EmptySeq, LenProperties
<1>4. Len(h) \in DOMAIN h BY Z3, <1>3
<1>5. Tip(h) \in Real BY Zenon, <1>1, <1>4 DEF Tip, InstallHistory, Items
<1>6. v \subseteq Possible BY Zenon DEF Possible, InstallHistory
<1>7. \A j \in 1..Len(h) :
         /\ h[j] \in Real /\ QC(Possible,h[j])
         /\ Parent(h[j]) = Tip(c \o SubSeq(h,1,j-1))
      BY Zenon, <1>3, <1>6, MoreFacts DEF c, InstallHistory, Items
<1> QED BY Zenon, <1>1, <1>2, <1>5, <1>7, Concatenate, Last, Joined DEF c

\* A final install can arrive below the current tip. Prove the prefix
\* before the transaction, using only votes already in Possible.
THEOREM LowerInstall ==
    ASSUME Model, HistInv, NEW p \in Honest, NEW h \in Seq(Real),
           NEW v, NEW a, InstallHistory(p,h,v,a),
           ~(Boundary(db[p].chain) <= Round(Tip(h))+1)
    PROVE /\ Prefix(db[p].output \o h,db[p].chain)
          /\ Round(Tip(h)) < Round(Tip(db[p].chain))
<1> DEFINE d == db[p].chain
           c == db[p].output \o h
           r == Round(Tip(h))
<1>1. Path(c,Possible) /\ Tip(c) = Tip(h) /\ Tip(h) \in Real
      BY Zenon, IncomingPath DEF c
<1>2. Path(d,Possible) /\ Trailing(d,db[p].round,Possible)
      BY Zenon DEF HistInv, ProgressInv, Ready, d
<1>3. r \in Rounds /\ Boundary(d) \in Nat
      BY Zenon, <1>1, <1>2 DEF Model, Trailing, r
<1>4. ~(Boundary(d) <= r+1) BY Zenon DEF d, r
<1>5. Boundary(d) # Base /\ ~(r >= Boundary(d))
      BY Z3, <1>3, <1>4 DEF Base, Rounds
<1>6. r \in db[p].certs BY Zenon, <1>5 DEF InstallHistory, d, r
<1>7. Sealed(c,Possible) /\ c # Anchor
      BY Zenon, <1>1, <1>6, FinalQC DEF Model, HistInv, Sealed, r
<1>8. d # Anchor /\ Tip(d) \in Real /\ Boundary(d) = Round(Tip(d))+1
      BY Zenon, <1>2, <1>5 DEF Model, Trailing
<1>9. r < Round(Tip(d)) /\ Round(Tip(c)) <= Round(Tip(d))
      BY Z3, <1>1, <1>3, <1>4, <1>8 DEF Model, Base, Rounds, r
<1> QED BY Zenon, <1>2, <1>7, <1>8, <1>9, ConcreteOrdered DEF HistInv, d, c, r

=============================================================================
