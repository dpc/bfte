---- MODULE Recovery ----
EXTENDS Safety

LEMMA PrefixItems ==
    ASSUME NEW c \in Seq(Blocks), NEW d \in Seq(Blocks), Prefix(c,d)
    PROVE Items(c) \subseteq Items(d)
<1>1. Len(c) \in Nat /\ Len(d) \in Nat /\ DOMAIN c = 1..Len(c) /\ DOMAIN d = 1..Len(d)
      BY Zenon, LenProperties
<1>2. DOMAIN c \subseteq DOMAIN d BY Z3, <1>1 DEF Prefix
<1>a. \A i \in 1..Len(c) : c[i] = d[i] BY Zenon, <1>1, Cut DEF Prefix
<1>3. \A i \in DOMAIN c : c[i] = d[i] BY Zenon, <1>1, <1>a
<1> QED BY Zenon, <1>2, <1>3 DEF Items

\* Keep the origin of the frontier, rather than comparing two tips.
Cursor(n,c) == n = Base \/ \E b \in Items(c) : n = Round(b)+1

LEMMA Within ==
    ASSUME Model, ProgressInv, Pinned, NEW c, Path(c,Possible), NEW n, Cursor(n,c)
    PROVE n <= Boundary(c)
<1>1. Offset \in Nat /\ Len(c) \in Nat /\ DOMAIN c = 1..Len(c)
      BY Zenon, Lengths, LenProperties DEF Path
<1>2. \A i \in 1..Len(c) : Round(c[i]) \in Nat BY Zenon, Adjacent
<1>3. \A i \in 1..Len(c), j \in (Offset+1)..Len(c) :
         i < j => Round(c[i]) < Round(c[j]) BY Zenon, Increasing
<1>4. \A i \in 1..Offset : Round(c[i]) = 0 /\ Base = 1
      BY Zenon DEF Pinned, Path, Matches, Offset
<1>5. (c = <<>>) = (Len(c) = 0) BY Zenon, EmptySeq DEF Path
<1>6. Base <= Boundary(c) BY Z3, <1>1, <1>2, <1>5 DEF Base, Boundary, Tip, Path, Matches, Offset
<1>7. \A i \in DOMAIN c : Round(c[i])+1 <= Boundary(c)
      BY Z3, <1>1, <1>2, <1>3, <1>4, <1>5 DEF Boundary, Tip, Path, Matches, Offset
<1> QED BY Zenon, <1>6, <1>7 DEF Cursor, Items

RecoveryInv ==
    /\ HistInv
    /\ \A p \in Honest :
         /\ "processed" \in DOMAIN db[p]
         /\ Cursor(db[p].processed,db[p].output)
         /\ Prefix(previous[p],db[p].output)

THEOREM RecoverInit == Model /\ Init => RecoveryInv
<1>1. Model => Prefix(Anchor,Anchor) BY Zenon, SelfPrefix DEF Model
<1>2. "processed" \in DOMAIN Empty /\ Empty.output = Anchor /\ Cursor(Empty.processed,Empty.output)
      BY Zenon DEF Empty, Cursor
<1> QED BY Zenon, HistInit, <1>1, <1>2 DEF RecoveryInv, Init

Frame ==
    /\ previous' = [i \in Honest |-> db[i].output]
    /\ \A p \in Honest :
         /\ "processed" \in DOMAIN db'[p]
         /\ Cursor(db'[p].processed,db[p].output)

LEMMA WriteCursor ==
    ASSUME RecoveryInv, NEW p \in Honest, NEW s, Commit(p,s),
           "processed" \in DOMAIN s, Cursor(s.processed,db[p].output)
    PROVE Frame
<1>1. DOMAIN db = Honest BY Zenon DEF RecoveryInv, HistInv, ProgressInv, Inv
<1> QED BY Zenon, <1>1 DEF Frame, Commit, RecoveryInv

Stable(s,t) == "processed" \in DOMAIN t /\ t.processed = s.processed

LEMMA Processing ==
    ASSUME RecoveryInv, NEW p \in Honest, Process(p)
    PROVE Frame
<1>1. "processed" \in DOMAIN db[p] BY Zenon DEF RecoveryInv
<1>2. \A b \in Items(db[p].output) :
         LET t == [db[p] EXCEPT !.processed = Round(b)+1]
         IN "processed" \in DOMAIN t /\ Cursor(t.processed,db[p].output)
      BY Zenon, <1>1 DEF Cursor
<1> QED BY Zenon, <1>2, WriteCursor DEF Process

LEMMA Durable ==
    ASSUME NEW s, NEW t, Stable(s,t), NEW c, NEW v, NEW r
    PROVE /\ Stable(s,Finish(t))
          /\ Stable(s,Finish(Archive(t,c,v)))
          /\ Stable(s,Evidence(t,r,v))
<1>1. \A u : Stable(s,u) => Stable(s,Activate(u)) BY Zenon DEF Stable, Activate
<1>2. \A u : Stable(s,u) => Stable(s,Finish(u)) BY Zenon, <1>1 DEF Stable, Finish
<1> QED BY Zenon, <1>1, <1>2 DEF Archive, Evidence, Stable

LEMMA Transactions ==
    ASSUME RecoveryInv, NEW p \in Honest
    PROVE /\ \A i,b,a : Vote(p,i,b,a) => Frame
          /\ \A b,v : ImportQC(p,b,v) => Frame
          /\ \A r,v : ImportDummy(p,r,v) \/ ReceiveFinal(p,r,v) => Frame
          /\ \A r : SignFinal(p,r) => Frame
          /\ \A h,v,a : InstallHistory(p,h,v,a) => Frame
          /\ Reopen(p) => Frame
<1> DEFINE s == db[p]
<1>1. Stable(s,s) BY Zenon DEF Stable, RecoveryInv, s
<1>2. \A t : Stable(s,t) /\ Commit(p,t) => Frame
      BY Zenon, WriteCursor DEF Stable, RecoveryInv, s
<1>a. \A i,b,a,v : Stable(s,Voted(s,b,a,i=p,v))
      BY Zenon, <1>1 DEF Stable, Voted
<1>b. \A r,v : Stable(s,WithFinal(s,r)) /\ Stable(s,[s EXCEPT !.votes = v])
      BY Zenon, <1>1 DEF Stable, WithFinal
<1>3. \A i,b,a : Vote(p,i,b,a) => Frame
  <2>1. SUFFICES ASSUME NEW i, NEW b, NEW a, Vote(p,i,b,a) PROVE Frame BY Zenon
  <2> DEFINE t == Voted(s,b,a,i=p,s.votes \cup {<<i,b>>})
  <2>2. Stable(s,t) BY Zenon, <1>a DEF t
  <2>3. Commit(p,Finish(t)) \/ \E c,v : Commit(p,Finish(Archive(t,c,v)))
        BY Zenon, <2>1 DEF Vote, t, Voted, s
  <2> QED BY Zenon, <1>2, Durable, <2>2, <2>3
<1>4. \A b,v : ImportQC(p,b,v) => Frame BY Zenon, <1>1, <1>2, Durable DEF ImportQC, s
<1>5. \A r,v : ImportDummy(p,r,v) \/ ReceiveFinal(p,r,v) => Frame
      BY Zenon, <1>1, <1>b, <1>2, Durable DEF ImportDummy, ReceiveFinal, s
<1>6. \A r : SignFinal(p,r) => Frame BY Zenon, <1>b, <1>2, Durable DEF SignFinal, WithFinal, s
<1>7. \A h,v,a : InstallHistory(p,h,v,a) => Frame
      BY Zenon, <1>1, <1>2, Durable DEF InstallHistory, s
<1> QED BY Zenon, <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7 DEF Reopen, s

THEOREM RecoverStep ==
    ASSUME Model, Pinned, RecoveryInv, [Next]_core
    PROVE RecoveryInv'
<1>1. HistInv' /\ Continuity BY Zenon, HistStep, CoreContinuity DEF RecoveryInv
<1>2. Next => Frame
  <2>1. \A p,b : Release(p,b) => Frame BY Zenon DEF Release, Frame, RecoveryInv
  <2> QED BY Zenon, Transactions, Processing, <2>1 DEF Next
<1>3. \A p \in Honest : Items(db[p].output) \subseteq Items(db'[p].output)
      BY Zenon, PrefixItems, <1>1 DEF RecoveryInv, HistInv, Continuity
<1>4. Frame => RecoveryInv'
      BY Zenon, <1>1, <1>3 DEF Frame, Continuity, RecoveryInv, Cursor
<1> QED BY Zenon, <1>1, <1>2, <1>4 DEF core, RecoveryInv

THEOREM AppendSafety == Model /\ Pinned /\ RecoveryInv => AppendOnly
BY Zenon, Within, OutputPath DEF RecoveryInv, HistInv, Sealed, AppendOnly

=============================================================================
