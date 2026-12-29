---- MODULE Histories ----
EXTENDS Finality

\* Concrete indices start at 1. The common anchor contributes no
\* live blocks, whether empty at bootstrap or pinned to G0.
Offset == Len(Anchor)
Width(c) == Len(c)-Offset
View(c) == [i \in 0..Width(c) |-> IF i = 0 THEN Tip(Anchor) ELSE c[Offset+i]]
Matches(c,d) == Len(c) <= Len(d) /\ \A i \in 1..Len(c) : c[i] = d[i]

Path(c,w) ==
    /\ c \in Seq(Blocks)
    /\ Matches(Anchor,c)
    /\ \A i \in (Offset+1)..Len(c) :
         /\ c[i] \in Real /\ QC(w,c[i])
         /\ Parent(c[i]) = IF i = 1 THEN "-" ELSE c[i-1]

Sealed(c,w) == Path(c,w) /\ (c = Anchor \/ QC(w,Final(Round(Tip(c)))))

LEMMA Lengths ==
    ASSUME Model, NEW c, NEW w, Path(c,w)
    PROVE Offset \in Nat /\ Len(c) \in Nat /\ Width(c) \in Nat
<1>1. Len(Anchor) \in Nat /\ Len(c) \in Nat BY Zenon, LenProperties DEF Model, Path
<1> QED BY Z3, <1>1 DEF Offset, Width, Path, Matches

LEMMA AtRoot ==
    ASSUME Model, NEW c, NEW w, Path(c,w)
    PROVE (Width(c) = 0) = (c = Anchor)
<1>1. Len(c) \in Nat /\ Len(Anchor) \in Nat BY Zenon, Lengths DEF Offset
<1>2. (Width(c) = 0) = (Len(c) = Len(Anchor)) BY Z3, <1>1 DEF Width, Offset
<1> QED BY Zenon, <1>2, SeqEqual DEF Model, Path, Matches

LEMMA RootParent ==
    ASSUME Model, NEW c, NEW w, Path(c,w), Width(c) > 0
    PROVE Parent(c[Offset+1]) = Tip(Anchor)
<1>1. Offset \in Nat /\ Len(c) \in Nat BY Zenon, Lengths
<1>2. (Offset = 0) = (Anchor = <<>>) BY Z3, EmptySeq DEF Model, Offset
<1>3. Offset+1 \in (Offset+1)..Len(c) BY Z3, <1>1 DEF Width
<1>4. Parent(c[Offset+1]) = IF Offset+1 = 1 THEN "-" ELSE c[Offset+1-1]
      BY Z3, <1>1, <1>3 DEF Path
<1> QED BY Z3, <1>1, <1>2, <1>4 DEF Path, Matches, Offset, Tip

LEMMA AllQC == \A x : QC(Possible,x) = A!QC(x)
BY Zenon DEF QC, A!QC, Certified, A!Certified, Voters, A!Voters,
             Threshold, A!Threshold, Cardinality, A!Cardinality

THEOREM Normalize ==
    ASSUME Model, NEW c, Path(c,Possible)
    PROVE A!History(View(c),Width(c))
<1>1. Offset \in Nat /\ Len(c) \in Nat /\ Width(c) \in Nat BY Zenon, Lengths
<1>2. Width(c) > 0 => Parent(c[Offset+1]) = Tip(Anchor) BY Zenon, RootParent
<1>3. \A i \in (Offset+1)..Len(c) : A!Notarized(c[i])
      BY Zenon, AllQC DEF Path, A!Notarized
<1> QED BY Z3, <1>1, <1>2, <1>3 DEF A!History, View, Width, Path

LEMMA ViewTip ==
    ASSUME Model, NEW c, Path(c,Possible), Width(c) # 0
    PROVE View(c)[Width(c)] = Tip(c) /\ Tip(c) \in Real
<1>1. Offset \in Nat /\ Len(c) \in Nat /\ Width(c) \in Nat BY Zenon, Lengths
<1>2. Len(c) \in (Offset+1)..Len(c) /\ Len(c) # 0 BY Z3, <1>1 DEF Width
<1>3. c # <<>> BY Zenon, <1>2, EmptySeq
<1> QED BY Z3, <1>1, <1>2, <1>3 DEF View, Width, Tip, Path

THEOREM NormalizeOutput ==
    ASSUME Model, NEW c, Sealed(c,Possible)
    PROVE A!Output(View(c),Width(c))
<1>1. A!History(View(c),Width(c)) BY Zenon, Normalize DEF Sealed
<1>2. Width(c) # 0 => /\ View(c)[Width(c)] = Tip(c) /\ Tip(c) \in Real
                      /\ QC(Possible,Final(Round(Tip(c))))
      BY Zenon, AtRoot, ViewTip DEF Sealed
<1>3. Width(c) # 0 => Width(c) \in 1..Width(c) BY Z3, <1>1 DEF A!History
<1> QED BY Zenon, <1>1, <1>2, <1>3, AllQC
           DEF Model, A!Output, A!History, A!Finalized, Fid, Index

LEMMA Cut ==
    ASSUME NEW d \in Seq(Blocks), NEW n \in Nat, n <= Len(d)
    PROVE /\ SubSeq(d,1,n) \in Seq(Blocks) /\ Len(SubSeq(d,1,n)) = n
          /\ \A i \in 1..n : SubSeq(d,1,n)[i] = d[i]
<1>1. Len(d) \in Nat BY Zenon, LenProperties
<1>2. 1 \in Int /\ n \in Int /\ \A i \in 1..n : i \in 1..Len(d) BY Z3, <1>1
<1>3. \A i \in 1..n : d[i] \in Blocks BY Zenon, <1>2, ElementOfSeq
<1>4. /\ SubSeq(d,1,n) \in Seq(Blocks)
      /\ Len(SubSeq(d,1,n)) = IF 1 <= n THEN n-1+1 ELSE 0
      /\ \A i \in 1..(n-1+1) : SubSeq(d,1,n)[i] = d[1+i-1]
      BY Z3, <1>2, <1>3, SubSeqProperties
<1> QED BY Z3, <1>4

LEMMA Concrete ==
    ASSUME NEW c \in Seq(Blocks), NEW d \in Seq(Blocks), Matches(c,d)
    PROVE Prefix(c,d)
<1>1. Len(c) \in Nat BY Zenon, LenProperties
<1>2. /\ SubSeq(d,1,Len(c)) \in Seq(Blocks) /\ Len(SubSeq(d,1,Len(c))) = Len(c)
      /\ \A i \in 1..Len(c) : SubSeq(d,1,Len(c))[i] = d[i]
      BY Zenon, Cut, <1>1 DEF Matches
<1> QED BY Zenon, SeqEqual, <1>2 DEF Matches, Prefix

THEOREM Denormalize ==
    ASSUME Model, NEW c, NEW d, Path(c,Possible), Path(d,Possible),
           A!Prefix(View(c),Width(c),View(d),Width(d))
    PROVE Prefix(c,d)
<1>1. Offset \in Nat /\ Len(c) \in Nat /\ Len(d) \in Nat BY Zenon, Lengths
<1>2. \A i \in 1..Offset : c[i] = d[i] BY Zenon DEF Offset, Matches, Path
<1>3. Matches(c,d)
  <2>1. Len(c) <= Len(d) BY Z3, <1>1 DEF A!Prefix, Width
  <2>2. \A i \in (Offset+1)..Len(c) : c[i] = d[i]
    <3>1. SUFFICES ASSUME NEW i \in (Offset+1)..Len(c) PROVE c[i] = d[i] BY Zenon
    <3>2. i-Offset \in 0..Width(c) BY Z3, <1>1 DEF Width
    <3>3. View(c)[i-Offset] = View(d)[i-Offset] BY Zenon, <3>2 DEF A!Prefix
    <3> QED BY Z3, <1>1, <2>1, <3>3 DEF View, Width
  <2> QED BY Z3, <1>1, <1>2, <2>1, <2>2 DEF Matches
<1> QED BY Zenon, <1>3, Concrete DEF Path

THEOREM ConcreteOrdered ==
    ASSUME Model, ProgressInv, NEW c, NEW d, Sealed(c,Possible), Path(d,Possible),
           c # Anchor, d # Anchor, Round(Tip(c)) <= Round(Tip(d))
    PROVE Prefix(c,d)
<1>1. A!Output(View(c),Width(c)) /\ A!History(View(d),Width(d))
      BY Zenon, NormalizeOutput, Normalize
<1>2. Width(d) \in Nat /\ Width(d) # 0 /\ Width(c) # 0
      BY Zenon, AtRoot, Lengths DEF Sealed
<1>3. Width(d) > 0 BY Z3, <1>2
<1>4. Round(View(c)[Width(c)]) <= Round(View(d)[Width(d)])
      <2>1. View(c)[Width(c)] = Tip(c) /\ View(d)[Width(d)] = Tip(d)
            BY Zenon, ViewTip, <1>2 DEF Sealed
      <2> QED BY Zenon, <2>1
<1>5. A!Prefix(View(c),Width(c),View(d),Width(d))
      BY Zenon, AncestryEvidence, <1>1, <1>3, <1>4, A!Ordered
<1> QED BY Zenon, <1>5, Denormalize DEF Sealed

THEOREM ConcreteAgreement ==
    ASSUME Model, ProgressInv, NEW c, NEW d, Sealed(c,Possible), Sealed(d,Possible)
    PROVE Prefix(c,d) \/ Prefix(d,c)
<1>1. A!Output(View(c),Width(c)) /\ A!Output(View(d),Width(d))
      BY Zenon, NormalizeOutput
<1>2. A!Prefix(View(c),Width(c),View(d),Width(d)) \/
      A!Prefix(View(d),Width(d),View(c),Width(c))
      BY Zenon, AncestryEvidence, <1>1, A!Agreement
<1> QED BY Zenon, <1>2, Denormalize DEF Sealed

\* The remaining induction needs only a path at each chain,
\* with output a prefix ending at the anchor or a local certificate.
HistInv ==
    /\ FinalInv /\ ProgressInv
    /\ \A p \in Honest :
         LET s == db[p] IN
         /\ "output" \in DOMAIN s
         /\ Path(s.chain,Possible) /\ Prefix(s.output,s.chain)
         /\ s.output \in Seq(Blocks) /\ Offset <= Len(s.output)
         /\ s.output = Anchor \/ Round(Tip(s.output)) \in s.certs

THEOREM HistInit == Model /\ Init => HistInv
<1>1. Model => Offset \in Nat BY Zenon, LenProperties DEF Offset, Model
<1>2. Model => Path(Anchor,Possible) /\ Offset <= Len(Anchor)
      BY Z3, <1>1 DEF Path, Matches, Model, Offset
<1>3. Model => Prefix(Anchor,Anchor) BY Zenon, Concrete, <1>2 DEF Path
<1>4. Model /\ Init => FinalInv /\ ProgressInv BY Zenon, Start, FinalInit
<1>5. Model => /\ "output" \in DOMAIN Empty /\ Path(Empty.chain,Possible)
               /\ Prefix(Empty.output,Empty.chain) /\ Empty.output \in Seq(Blocks)
               /\ Offset <= Len(Empty.output) /\ Empty.output = Anchor
      BY Zenon, <1>2, <1>3 DEF Empty, Model
<1> QED BY Zenon, <1>4, <1>5 DEF Init, HistInv

LEMMA Shorter ==
    ASSUME Model, NEW c, NEW w, Path(c,w), NEW n \in Nat, Offset <= n, n <= Len(c)
    PROVE Path(SubSeq(c,1,n),w)
<1>1. Offset \in Nat /\ Len(c) \in Nat BY Zenon, Lengths
<1>2. /\ SubSeq(c,1,n) \in Seq(Blocks) /\ Len(SubSeq(c,1,n)) = n
      /\ \A i \in 1..n : SubSeq(c,1,n)[i] = c[i] BY Zenon, Cut DEF Path
<1> QED BY Z3, <1>1, <1>2 DEF Path, Matches, Offset

LEMMA OutputPath ==
    ASSUME Model, HistInv, NEW p \in Honest
    PROVE Sealed(db[p].output,Possible)
<1> DEFINE s == db[p]
<1>1. Len(s.output) \in Nat BY Zenon, LenProperties DEF HistInv, s
<1>2. Path(s.output,Possible) BY Zenon, Shorter, <1>1 DEF HistInv, Prefix, s
<1> QED BY Zenon, <1>2, FinalQC DEF Sealed, HistInv, s

THEOREM OutputAgreement == Model /\ HistInv => Agreement
BY Zenon, ConcreteAgreement, OutputPath DEF HistInv, Agreement

THEOREM AppendPath ==
    ASSUME Model, NEW c, NEW w, Path(c,w), NEW b \in Real, QC(w,b), Parent(b) = Tip(c)
    PROVE Path(Append(c,b),w)
<1>1. Offset \in Nat /\ Len(c) \in Nat BY Zenon, Lengths
<1>2. b \in Blocks /\ c \in Seq(Blocks) BY Zenon DEF Real, Path
<1>3. /\ Append(c,b) \in Seq(Blocks) /\ Append(c,b) # <<>> /\ Len(Append(c,b)) = Len(c)+1
      /\ \A i \in 1..Len(c) : Append(c,b)[i] = c[i]
      /\ Append(c,b)[Len(c)+1] = b
      BY Z3, <1>2, AppendProperties
<1>4. (Len(c) = 0) = (c = <<>>) BY Z3, EmptySeq DEF Path
<1> QED BY Z3, <1>1, <1>3, <1>4 DEF Path, Matches, Offset, Tip

LEMMA PathGrowth ==
    ASSUME Post, NEW c, Path(c,Possible)
    PROVE Path(c,Possible')
BY Zenon, MoreFacts, Growth DEF Path

=============================================================================
