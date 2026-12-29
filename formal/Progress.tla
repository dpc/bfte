---- MODULE Progress ----
EXTENDS Signing, SequenceTheorems

Model ==
    /\ Identifiers /\ MaxRound \in Nat /\ Base \in Rounds
    /\ Tip(Anchor) \notin Real /\ Boundary(Anchor) = Base
    /\ Anchor \in Seq(Blocks)
    /\ \A b \in Real : Round(b) \in Rounds

Data == {"chain", "votes", "round", "proposals"}

Trailing(c,n,w) ==
    /\ c \in Seq(Blocks)
    /\ n \in Nat /\ Boundary(c) \in Nat /\ Boundary(c) <= n
    /\ IF Tip(c) = Tip(Anchor) THEN Boundary(c) = Base
       ELSE /\ Tip(c) \in Real /\ QC(w,Tip(c))
            /\ Boundary(c) = Round(Tip(c))+1
    /\ \A r \in Rounds : Boundary(c) <= r /\ r < n => QC(w,Dummy(r))

Ready(s,w) ==
    /\ Data \subseteq DOMAIN s
    /\ s.votes \subseteq w
    /\ s.proposals \subseteq Real
    /\ Trailing(s.chain,s.round,w)

ProgressInv ==
    /\ Inv
    /\ \A p \in Honest :
        /\ Ready(db[p],Possible)
        /\ \A b \in db[p].proposals : Justified(b)

THEOREM Start == Model /\ Init => ProgressInv
<1>1. Base \in Nat BY Z3 DEF Base
<1>2. Model => Trailing(Anchor,Base,Possible) BY Z3, <1>1 DEF Trailing, Model
<1>3. Model => Ready(Empty,Possible) BY Zenon, <1>2 DEF Ready, Empty, Data
<1>4. Model => Ready(Empty,Possible) /\ \A b \in Empty.proposals : Justified(b)
      BY Zenon, <1>3 DEF Empty
<1> QED BY Zenon, Initial, <1>4 DEF Init, ProgressInv

LEMMA Proposal ==
    ASSUME NEW s, Ready(s,Possible), NEW b,
           Parent(b) = Tip(s.chain), Round(b) = s.round
    PROVE Justified(b)
BY Zenon DEF Ready, Trailing, Justified


\* Check the written record against the post-step envelope: the vote
\* completing a certificate may have just been signed locally.
Sound(s) ==
    /\ Ready(s,Possible')
    /\ \A b \in s.proposals : Justified(b)'

LEMMA Kept ==
    ASSUME ProgressInv, Post, NEW p \in Honest
    PROVE Sound(db[p])
BY Zenon, Growth, MoreFacts, StillJustified DEF ProgressInv, Ready, Trailing, Sound

LEMMA Saved ==
    ASSUME ProgressInv, Post, NEW p \in Honest, NEW s, Sound(s), Commit(p,s)
    PROVE ProgressInv'
<1>1. DOMAIN db = Honest BY Zenon DEF ProgressInv, Inv
<1>2. \A q \in Honest : Sound(db'[q]) BY Zenon, Kept, <1>1 DEF Commit
<1> QED BY Zenon, <1>2 DEF ProgressInv, Post, Sound

LEMMA NoWrite ==
    ASSUME ProgressInv, Post, UNCHANGED db
    PROVE ProgressInv'
BY Zenon, Kept DEF ProgressInv, Post, Sound

LEMMA Advance ==
    ASSUME NEW c, NEW n, NEW w, Trailing(c,n,w),
           n \in Rounds, QC(w,Dummy(n))
    PROVE Trailing(c,n+1,w)
BY Z3 DEF Trailing, Rounds, Base

LEMMA ActivatedSound ==
    ASSUME NEW s, Sound(s)
    PROVE Sound(Activate(s))
BY Zenon DEF Activate, Sound, Ready, Data

Adjusted(s,n,a) == [s EXCEPT !.round = n, !.auth = a]
LEMMA Adjust ==
    ASSUME NEW s, NEW n, NEW a,
           Data \subseteq DOMAIN s, s.votes \subseteq Possible',
           s.proposals \subseteq Real, \A b \in s.proposals : Justified(b)',
           Trailing(s.chain,n,Possible')
    PROVE Sound(Adjusted(s,n,a))
BY Zenon DEF Ready, Sound, Data, Adjusted

\* A new chain can raise the boundary above the old clock. Below
\* the clock it may only shorten the gap, never uncover new rounds.
Pending(s) ==
    /\ Data \subseteq DOMAIN s /\ s.votes \subseteq Possible'
    /\ s.proposals \subseteq Real /\ \A b \in s.proposals : Justified(b)'
    /\ s.round \in Nat /\ Boundary(s.chain) \in Nat
    /\ Trailing(s.chain,IF Boundary(s.chain) > s.round
                         THEN Boundary(s.chain) ELSE s.round,Possible')

LEMMA Clock ==
    ASSUME NEW s, Pending(s)
    PROVE Sound(Finish(s))
<1> DEFINE n == IF Boundary(s.chain) > s.round THEN Boundary(s.chain)
                ELSE IF s.round \in Rounds /\ QC(s.votes,Dummy(s.round))
                     THEN s.round+1 ELSE s.round
<1>1. Trailing(s.chain,n,Possible') BY Zenon, MoreFacts, Advance DEF Pending, n
<1>2. \A a : Sound(Adjusted(s,n,a)) BY Zenon, <1>1, Adjust DEF Pending
<1> QED BY Zenon, <1>2, ActivatedSound DEF Finish, n, Adjusted

LEMMA Await ==
    ASSUME NEW s, Sound(s)
    PROVE Pending(s)
<1>1. ~(Boundary(s.chain) > s.round) BY Z3 DEF Sound, Ready, Trailing
<1> QED BY Zenon, <1>1 DEF Pending, Sound, Ready, Trailing

Raised(c,d) ==
    /\ d \in Seq(Blocks) /\ d # <<>>
    /\ Tip(d) \in Real /\ QC(Possible',Tip(d))
    /\ Boundary(c) <= Round(Tip(d))+1

LEMMA Progression ==
    ASSUME Model, NEW c, NEW d, NEW n, Trailing(c,n,Possible'), Raised(c,d)
    PROVE /\ Boundary(d) \in Nat
          /\ Trailing(d,IF Boundary(d) > n THEN Boundary(d) ELSE n,Possible')
<1>1. Tip(d) # Tip(Anchor) /\ Boundary(d) = Round(Tip(d))+1
      BY Zenon DEF Raised, Model, Boundary
<1> QED BY Z3, <1>1 DEF Raised, Trailing, Model, Rounds, Base

LEMMA Replace ==
    ASSUME Model, NEW s, NEW d, NEW v, Sound(s), Raised(s.chain,d)
    PROVE Sound(Finish(Archive(s,d,v)))
<1>1. /\ Boundary(d) \in Nat
      /\ Trailing(d,IF Boundary(d) > s.round THEN Boundary(d) ELSE s.round,Possible')
      BY Zenon, Progression DEF Sound, Ready
<1>2. s.round \in Nat BY Zenon DEF Sound, Ready, Trailing
<1>3. Pending(Archive(s,d,v))
      BY Zenon, <1>1, <1>2 DEF Pending, Archive, Sound, Ready, Data
<1> QED BY Zenon, <1>3, Clock

LEMMA Extend ==
    ASSUME NEW c, NEW base \in Seq(Blocks), NEW b \in Real,
           QC(Possible',b), Boundary(c) <= Round(b)+1
    PROVE Raised(c,Append(base,b))
<1>1. b \in Blocks BY Zenon DEF Real
<1>2. /\ Append(base,b) \in Seq(Blocks) /\ Append(base,b) # <<>>
      /\ Len(Append(base,b)) = Len(base)+1
      /\ Append(base,b)[Len(base)+1] = b
      BY Zenon, <1>1, AppendProperties
<1> QED BY Zenon, <1>2 DEF Raised, Tip

LEMMA UpdatedVotes ==
    ASSUME NEW s, Sound(s), NEW v, v \subseteq Possible'
    PROVE Sound([s EXCEPT !.votes = @ \cup v])
BY Zenon DEF Ready, Sound, Data

LEMMA Timeout ==
    ASSUME ProgressInv, Post, NEW p \in Honest, NEW r, NEW signers,
           ImportDummy(p,r,signers)
    PROVE ProgressInv'
<1> DEFINE v == signers \X {Dummy(r)}
<1>1. v \subseteq Possible' BY Zenon DEF Post, ImportDummy, Possible, v
<1>2. Sound([db[p] EXCEPT !.votes = @ \cup v])
      BY Zenon, <1>1, UpdatedVotes, Kept
<1> QED BY Zenon, <1>2, Saved, Clock, Await DEF ImportDummy, v

LEMMA Trim ==
    ASSUME NEW c \in Seq(Blocks)
    PROVE SubSeq(c,1,Len(c)-1) \in Seq(Blocks)
<1>1. Len(c) \in Nat BY Zenon, LenProperties
<1>2. /\ 1 \in Int /\ Len(c)-1 \in Int
      /\ \A i \in 1..(Len(c)-1) : i \in 1..Len(c)
      BY Z3, <1>1
<1>3. \A i \in 1..(Len(c)-1) : c[i] \in Blocks BY Zenon, <1>2, ElementOfSeq
<1> QED BY Zenon, <1>2, <1>3, SubSeqProperties

LEMMA Import ==
    ASSUME Model, ProgressInv, Post, NEW p \in Honest, NEW b, NEW signers,
           ImportQC(p,b,signers)
    PROVE ProgressInv'
<1> DEFINE c == db[p].chain
           base == IF Parent(b) = Tip(c) THEN c ELSE SubSeq(c,1,Len(c)-1)
<1>1. b \in Real /\ Round(b) >= Boundary(c) BY Zenon DEF ImportQC, c
<1>2. c \in Seq(Blocks) /\ Boundary(c) \in Nat
      BY Zenon DEF ProgressInv, Ready, Trailing, c
<1>3. base \in Seq(Blocks) BY Zenon, <1>2, Trim DEF base
<1>4. Boundary(c) <= Round(b)+1 BY Z3, <1>1, <1>2 DEF Model, Rounds, Base
<1>5. QC(Possible',b)
  <2>1. signers \X {b} \subseteq Possible' BY Zenon DEF ImportQC, Post, Possible
  <2> QED BY Zenon, <2>1, MoreFacts DEF ImportQC
<1>6. Raised(c,Append(base,b)) BY Zenon, <1>1, <1>3, <1>4, <1>5, Extend
<1> QED BY Zenon, <1>6, Kept, Replace, Saved DEF ImportQC, c, base

LEMMA Fresh ==
    ASSUME Identifiers, ProgressInv, Post, NEW p \in Honest, NEW i, NEW b, NEW proposal,
           Vote(p,i,b,proposal)
    PROVE <<i,b>> \in Possible'
<1> DEFINE t == Voted(db[p],b,proposal,i=p,db[p].votes \cup {<<i,b>>})
<1>1. Safe(t) /\ (i=p => b \in t.signed)
      <2>1. Safe(t) BY Zenon, Ballot DEF t, ProgressInv, Inv, Preserves, Vote
      <2> QED BY Zenon, <2>1 DEF t, ProgressInv, Inv, Safe, Fields, Voted
<1>2. \A s : Safe(s) /\ Commit(p,Finish(s)) => s.signed \subseteq db'[p].signed
      BY Zenon, Finished DEF Commit, Preserves, ProgressInv, Inv
<1>3. \A c,v : Commit(p,Finish(Archive(t,c,v))) => t.signed \subseteq db'[p].signed
      BY Zenon, <1>1, <1>2, Archived DEF Preserves
<1>4. i=p => b \in db'[p].signed BY Zenon, <1>1, <1>2, <1>3 DEF t, Vote, Voted
<1> QED BY Z3, <1>4 DEF Possible, Post, Vote

LEMMA Accept ==
    ASSUME NEW s, Sound(s), NEW b, NEW proposal, NEW local, NEW i,
           <<i,b>> \in Possible', proposal => b \in Real /\ Justified(b)'
    PROVE Sound(Voted(s,b,proposal,local,s.votes \cup {<<i,b>>}))
BY Zenon DEF Sound, Ready, Data, Voted

LEMMA Winner ==
    ASSUME Model, NEW t, Sound(t), NEW x \in At(t.proposals,t.round), QC(t.votes,x)
    PROVE Raised(t.chain,Append(t.chain,x))
<1>1. x \in Real /\ t.chain \in Seq(Blocks) /\ Round(x) = t.round
      BY Zenon DEF Sound, Ready, Trailing, At
<1>2. Boundary(t.chain) <= Round(x)+1 BY Z3, <1>1 DEF Sound, Ready, Trailing
<1>3. QC(Possible',x) BY Zenon, MoreFacts DEF Sound, Ready
<1> QED BY Zenon, <1>1, <1>2, <1>3, Extend

LEMMA Cast ==
    ASSUME Model, ProgressInv, Post, NEW p \in Honest, NEW i, NEW b, NEW proposal,
           Vote(p,i,b,proposal)
    PROVE ProgressInv'
<1> DEFINE s == db[p]
           t == Voted(s,b,proposal,i=p,s.votes \cup {<<i,b>>})
           win == {x \in At(t.proposals,s.round) : QC(t.votes,x)}
           x == CHOOSE y \in win : TRUE
<1>1. proposal => b \in Real /\ Justified(b)
      BY Zenon, Proposal DEF Vote, ProgressInv, s
<1>2. <<i,b>> \in Possible' BY Zenon, Fresh DEF Model
<1>3. Sound(t) BY Zenon, Accept, <1>1, <1>2, Kept, StillJustified DEF t, s
<1>4. t.round = s.round /\ t.chain = s.chain /\ t.votes = s.votes \cup {<<i,b>>}
      BY Zenon DEF t, s, Voted, ProgressInv, Ready, Data
<1>5. win # {} => x \in win BY Zenon DEF x
<1>6. win # {} => Raised(t.chain,Append(t.chain,x))
      BY Zenon, <1>3, <1>4, <1>5, Winner DEF win
<1>7. IF win = {} THEN Commit(p,Finish(t))
      ELSE Commit(p,Finish(Archive(t,Append(t.chain,x),t.votes \cap (Peers \X {x}))))
      BY Zenon, <1>4 DEF Vote, s, t, Voted, win, x
<1> QED BY Zenon, <1>3, <1>6, <1>7, Clock, Await, Saved, Replace

LEMMA CollectedSound ==
    ASSUME NEW s, NEW r, NEW v, Sound(s)
    PROVE Sound(Evidence(s,r,v))
<1>1. \A e,c : Sound([s EXCEPT !.evidence = e, !.certs = c])
      BY Zenon DEF Sound, Ready, Data
<1> QED BY Zenon, <1>1, ActivatedSound DEF Evidence

LEMMA Other ==
    ASSUME ProgressInv, Post, NEW p \in Honest, NEW r, NEW signers,
           SignFinal(p,r) \/ ReceiveFinal(p,r,signers) \/ Process(p) \/ Reopen(p)
    PROVE ProgressInv'
<1>1. Sound(db[p]) BY Zenon, Kept
<1>2. /\ Sound(WithFinal(db[p],r))
      /\ \A n : Sound([db[p] EXCEPT !.processed = n])
      BY Zenon, <1>1 DEF WithFinal, Sound, Ready, Data
<1> QED BY Zenon, <1>1, <1>2, Saved, CollectedSound
          DEF SignFinal, ReceiveFinal, Process, Reopen, WithFinal

\* Interface for the history proof. A final install below the old
\* tip needs Ordered on the pre-state to justify keeping that tip.
HistoryShape(p,h) ==
    LET old == db[p].chain
        d == db'[p].chain
    IN /\ d \in Seq(Blocks) /\ d # <<>>
       /\ \/ Tip(d) = Tip(h) /\ Boundary(old) <= Round(Tip(h))+1
          \/ old # <<>> /\ Tip(old) \in Real /\ Tip(d) = Tip(old)

HistoryStep ==
    \A p \in Honest, h \in Seq(Real), v \in SUBSET Facts, a \in BOOLEAN :
        InstallHistory(p,h,v,a) => HistoryShape(p,h)

LEMMA HistoryTip ==
    ASSUME Post, NEW p, NEW h \in Seq(Real), NEW v, NEW a,
           InstallHistory(p,h,v,a)
    PROVE Tip(h) \in Real /\ QC(Possible',Tip(h))
<1>1. h # <<>> BY Zenon DEF InstallHistory
<1>2. Len(h) \in Nat \ {0} /\ DOMAIN h = 1..Len(h)
      BY Zenon, <1>1, EmptySeq, LenProperties
<1>3. Len(h) \in DOMAIN h BY Z3, <1>2
<1>4. Tip(h) \in Real /\ QC(v,Tip(h))
      BY Zenon, <1>1, <1>3 DEF Tip, InstallHistory, Items
<1>5. v \subseteq Possible' BY Zenon DEF InstallHistory, Possible, Post
<1> QED BY Zenon, <1>4, <1>5, MoreFacts

LEMMA InstallRaised ==
    ASSUME Model, ProgressInv, Post, NEW p \in Honest, NEW h \in Seq(Real),
           NEW v, NEW a, InstallHistory(p,h,v,a), HistoryShape(p,h)
    PROVE Raised(db[p].chain,db'[p].chain)
<1> DEFINE c == db[p].chain
<1>1. Tip(h) \in Real /\ QC(Possible',Tip(h)) BY Zenon, HistoryTip
<1>2. Tip(c) \in Real => QC(Possible',Tip(c)) /\ Boundary(c) = Round(Tip(c))+1
      BY Zenon, Kept DEF Model, Sound, Ready, Trailing, c
<1>3. Tip(c) \in Real => Boundary(c) <= Round(Tip(c))+1
      BY Z3, <1>2 DEF Model, Rounds, Base
<1> QED BY Zenon, <1>1, <1>2, <1>3 DEF Raised, HistoryShape, c

LEMMA Written ==
    ASSUME ProgressInv, NEW p \in Honest, NEW d, NEW v,
           Commit(p,Finish(Archive(db[p],d,v)))
    PROVE db'[p].chain = d
<1>1. DOMAIN db = Honest /\ "chain" \in DOMAIN db[p]
      BY Zenon DEF ProgressInv, Inv, Ready, Data
<1>2. \A s : "chain" \in DOMAIN s => Activate(s).chain = s.chain
      BY Zenon DEF Activate
<1>3. \A s : "chain" \in DOMAIN s => Finish(s).chain = s.chain
      BY Zenon, <1>2 DEF Finish
<1> QED BY Zenon, <1>1, <1>3 DEF Commit, Archive

LEMMA Recover ==
    ASSUME Model, ProgressInv, Post, HistoryStep, NEW p \in Honest,
           NEW h \in Seq(Real), NEW v \in SUBSET Facts, NEW a \in BOOLEAN,
           InstallHistory(p,h,v,a)
    PROVE ProgressInv'
<1>1. Raised(db[p].chain,db'[p].chain) BY Zenon, InstallRaised DEF HistoryStep
<1>2. \A d : Commit(p,Finish(Archive(db[p],d,v))) => Raised(db[p].chain,d)
      BY Zenon, Written, <1>1
<1> QED BY Zenon, <1>2, Kept, Saved, Replace DEF InstallHistory

THEOREM Preserve ==
    ASSUME Model, ProgressInv, [Next]_core, HistoryStep
    PROVE ProgressInv'
<1>1. Post BY Zenon, Step DEF Model, ProgressInv
<1>2. \A p \in Honest :
          (Process(p) \/ Reopen(p)) => ProgressInv'
      BY Zenon, <1>1, Other
<1> QED BY Zenon, <1>1, <1>2, NoWrite, Cast, Import, Timeout, Other, Recover
           DEF Next, core, Release

=============================================================================
