---- MODULE Safety ----
EXTENDS ActivationPaths

\* Check the updated record against the post-step signature set.
Prepared(p,s) == LocalPath(s,Possible') /\ s.output = db[p].output
Continuity == \A p \in Honest :
    LocalPath(db'[p],Possible') /\ Prefix(db[p].output,db'[p].output)

LEMMA OldRecord ==
    ASSUME HistInv, Post, NEW p \in Honest
    PROVE Prepared(p,db[p])
<1>1. {"output","chain","certs"} \subseteq DOMAIN db[p]
      BY Zenon DEF HistInv, ProgressInv, Ready, Data, FinalInv, Backed
<1> QED BY Zenon, <1>1, PathGrowth DEF HistInv, Prepared, LocalPath

LEMMA Unwritten ==
    ASSUME HistInv, Post, NEW p \in Honest
    PROVE LocalPath(db[p],Possible') /\ Prefix(db[p].output,db[p].output)
BY Zenon, OldRecord, SelfPrefix DEF Prepared, HistInv

LEMMA SaveRecord ==
    ASSUME HistInv, Post, NEW p \in Honest, NEW s, Commit(p,s),
           LocalPath(s,Possible'), Prefix(db[p].output,s.output)
    PROVE Continuity
<1>1. DOMAIN db = Honest BY Zenon DEF HistInv, ProgressInv, Inv
<1> QED BY Zenon, <1>1, Unwritten DEF Commit, Continuity

LEMMA SaveActivation ==
    ASSUME Model, HistInv, Post, NEW p \in Honest, NEW s, Prepared(p,s),
           Commit(p,Activate(s))
    PROVE Continuity
BY Zenon, SaveRecord, Activation DEF Prepared

LEMMA SaveRound ==
    ASSUME Model, HistInv, Post, NEW p \in Honest, NEW s, Prepared(p,s),
           Commit(p,Finish(s))
    PROVE Continuity
<1>1. \A n,a : Prepared(p,Adjusted(s,n,a)) BY Zenon DEF Prepared, LocalPath, Adjusted
<1> QED BY Zenon, <1>1, SaveActivation DEF Finish, Adjusted

LEMMA SaveChain ==
    ASSUME Model, HistInv, Post, NEW p \in Honest, NEW s, Prepared(p,s),
           NEW c, Path(c,Possible'), Prefix(db[p].output,c),
           NEW v, Commit(p,Finish(Archive(s,c,v)))
    PROVE Continuity
<1>1. Prepared(p,Archive(s,c,v)) BY Zenon DEF Prepared, LocalPath, Archive
<1> QED BY Zenon, <1>1, SaveRound

LEMMA SaveInstall ==
    ASSUME Model, HistInv, Post, Pinned, NEW p \in Honest, NEW h \in Seq(Real),
           NEW v, NEW a, InstallHistory(p,h,v,a)
    PROVE Continuity
<1>1. Path(InstallChain(p,h),Possible) /\ Prefix(db[p].output,InstallChain(p,h))
      BY Zenon, InstallResult DEF HistInv
<1>2. Commit(p,Finish(Archive(db[p],InstallChain(p,h),v)))
      BY Zenon DEF InstallHistory, InstallChain, TailAbove
<1> QED BY Zenon, <1>1, <1>2, SaveChain, OldRecord, PathGrowth

LEMMA SaveEvidence ==
    ASSUME Model, HistInv, Post, NEW p \in Honest, NEW s, Prepared(p,s),
           NEW r, NEW v, Commit(p,Evidence(s,r,v))
    PROVE Continuity
<1>1. \A e,c : s.certs \subseteq c => Prepared(p,[s EXCEPT !.evidence = e, !.certs = c])
      BY Zenon DEF Prepared, LocalPath
<1> QED BY Zenon, <1>1, SaveActivation DEF Evidence

LEMMA FinalActions ==
    ASSUME Model, HistInv, Post, NEW p \in Honest, NEW r, NEW signers,
           SignFinal(p,r) \/ ReceiveFinal(p,r,signers)
    PROVE Continuity
<1>1. Prepared(p,db[p]) BY Zenon, OldRecord
<1>2. Prepared(p,WithFinal(db[p],r)) BY Zenon, <1>1 DEF Prepared, LocalPath, WithFinal
<1> QED BY Zenon, <1>1, <1>2, SaveEvidence DEF WithFinal, SignFinal, ReceiveFinal

LEMMA OtherActions ==
    ASSUME Model, HistInv, Post, NEW p \in Honest, NEW r, NEW signers,
           Process(p) \/ ImportDummy(p,r,signers) \/ Reopen(p)
    PROVE Continuity
<1>1. Prepared(p,db[p]) BY Zenon, OldRecord
<1>2. \A v : Prepared(p,[db[p] EXCEPT !.votes = v])
              /\ Prepared(p,[db[p] EXCEPT !.processed = v])
      BY Zenon, <1>1 DEF Prepared, LocalPath
<1>3. \A s : Prepared(p,s) /\ Commit(p,s) => Continuity
      BY Zenon, SaveRecord, SelfPrefix DEF HistInv, Prepared
<1> QED BY Zenon, <1>1, <1>2, <1>3, SaveRound DEF Process, ImportDummy, Reopen

LEMMA ExtendOutput ==
    ASSUME NEW d \in Seq(Blocks), NEW c \in Seq(Blocks), Prefix(d,c), NEW x \in Real
    PROVE Prefix(d,Append(c,x))
<1>1. Len(d) \in Nat /\ Len(c) \in Nat /\ x \in Blocks BY Zenon, LenProperties DEF Real
<1>2. /\ Append(c,x) \in Seq(Blocks) /\ Len(Append(c,x)) = Len(c)+1
      /\ \A i \in 1..Len(c) : Append(c,x)[i] = c[i]
      BY Z3, <1>1, AppendProperties
<1>3. \A i \in 1..Len(d) : d[i] = c[i] BY Zenon, <1>1, Cut DEF Prefix
<1>4. Matches(d,Append(c,x)) BY Z3, <1>1, <1>2, <1>3 DEF Matches, Prefix
<1> QED BY Zenon, <1>2, <1>4, Concrete

LEMMA SaveBlock ==
    ASSUME Model, HistInv, Post, NEW p \in Honest, NEW s, Prepared(p,s),
           NEW c, Path(c,Possible'), Prefix(db[p].output,c),
           NEW x \in Real, Parent(x) = Tip(c), QC(Possible',x),
           NEW v, Commit(p,Finish(Archive(s,Append(c,x),v)))
    PROVE Continuity
<1>1. Prefix(db[p].output,Append(c,x)) BY Zenon, ExtendOutput DEF HistInv, Path
<1> QED BY Zenon, <1>1, AppendPath, SaveChain

LEMMA Rewind ==
    ASSUME Model, NEW s, NEW w, LocalPath(s,w), Len(s.chain) > Len(s.output)
    PROVE LET c == SubSeq(s.chain,1,Len(s.chain)-1)
          IN Path(c,w) /\ Prefix(s.output,c)
<1>1. Offset \in Nat /\ Len(s.output) \in Nat /\ Len(s.chain) \in Nat
      BY Zenon, Lengths, LenProperties DEF LocalPath
<1>2. /\ Len(s.chain)-1 \in Nat /\ Len(s.chain)-1 <= Len(s.chain)
      /\ Len(s.output) <= Len(s.chain)-1 /\ Offset <= Len(s.chain)-1
      BY Z3, <1>1 DEF LocalPath
<1> QED BY Zenon, <1>2, Shorter, Nested DEF LocalPath, Path

LEMMA ImportAction ==
    ASSUME Model, HistInv, Post, NEW p \in Honest, NEW b, NEW signers,
           ImportQC(p,b,signers)
    PROVE Continuity
<1> DEFINE c == db[p].chain
           base == IF Parent(b) = Tip(c) THEN c ELSE SubSeq(c,1,Len(c)-1)
<1>1. Prepared(p,db[p]) BY Zenon, OldRecord
<1>2. Path(base,Possible') /\ Prefix(db[p].output,base)
      BY Zenon, <1>1, Rewind DEF Prepared, LocalPath, c, base, ImportQC
<1>3. QC(Possible',b)
  <2>1. signers \X {b} \subseteq Possible' BY Zenon DEF ImportQC, Post, Possible
  <2> QED BY Zenon, <2>1, MoreFacts DEF ImportQC
<1> QED BY Zenon, <1>1, <1>2, <1>3, SaveBlock DEF c, base, ImportQC

LEMMA VoteAction ==
    ASSUME Model, HistInv, Post, NEW p \in Honest, NEW i, NEW b, NEW proposal,
           Vote(p,i,b,proposal)
    PROVE Continuity
<1> DEFINE s == db[p]
           t == Voted(s,b,proposal,i=p,s.votes \cup {<<i,b>>})
           win == {x \in At(t.proposals,s.round) : QC(t.votes,x)}
           x == CHOOSE y \in win : TRUE
<1>1. Prepared(p,s) BY Zenon, OldRecord DEF s
<1>2. Prepared(p,t) /\ t.chain = s.chain /\ t.votes = s.votes \cup {<<i,b>>}
      BY Zenon, <1>1 DEF Prepared, LocalPath, s, t, Voted, HistInv, ProgressInv, Ready, Data
<1>3. proposal => b \in Real /\ Justified(b)
      BY Zenon, Proposal DEF Vote, HistInv, ProgressInv, s
<1>4. <<i,b>> \in Possible' BY Zenon, Fresh DEF Model, HistInv
<1>5. Sound(t) BY Zenon, Accept, <1>3, <1>4, Kept, StillJustified DEF t, s, HistInv
<1>6. win # {} => x \in win BY Zenon DEF x
<1>7. win # {} => x \in Real /\ QC(Possible',x)
      BY Zenon, <1>5, <1>6, MoreFacts DEF win, At, Sound, Ready
<1>8. IF win = {} THEN Commit(p,Finish(t))
      ELSE /\ Parent(x) = Tip(s.chain)
           /\ Commit(p,Finish(Archive(t,Append(s.chain,x),t.votes \cap (Peers \X {x}))))
      BY Zenon, <1>2 DEF Vote, s, t, Voted, win, x
<1>9. Path(s.chain,Possible') /\ Prefix(db[p].output,s.chain)
      BY Zenon, <1>1 DEF s, Prepared, LocalPath
<1> QED BY Zenon, <1>2, <1>7, <1>8, <1>9, SaveBlock, SaveRound

THEOREM CoreContinuity ==
    ASSUME Model, Pinned, HistInv, [Next]_core
    PROVE Continuity
<1>1. Post BY Zenon, Step DEF HistInv, ProgressInv, Model
<1>2. UNCHANGED db => Continuity BY Zenon, <1>1, Unwritten DEF Continuity
<1>3. \A p \in Honest : Process(p) \/ Reopen(p) => Continuity
      BY Zenon, <1>1, OtherActions
<1>4. \A p \in Honest, r \in Rounds : SignFinal(p,r) => Continuity
      BY Zenon, <1>1, FinalActions
<1> QED BY Zenon, <1>1, <1>2, <1>3, <1>4, SaveInstall, FinalActions, OtherActions,
           ImportAction, VoteAction DEF Next, core, Release

THEOREM HistStep ==
    ASSUME Model, Pinned, HistInv, [Next]_core
    PROVE HistInv'
<1>1. HistoryStep BY Zenon, InstallStep
<1>2. ProgressInv' /\ FinalInv' BY Zenon, <1>1, Preserve, FinalStep DEF Model, HistInv
<1>3. Continuity BY Zenon, CoreContinuity
<1> QED BY Zenon, <1>2, <1>3 DEF Continuity, LocalPath, HistInv

=============================================================================
