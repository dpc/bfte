---- MODULE Origins ----
EXTENDS Storage

\* Local origin is stronger than membership in Possible. An unreleased
\* signature can enter a record only at the signer.
Source(p,s,w) == w \cup ({p} \X s.signed)
Traceable(p,s,w) ==
    /\ s.votes \subseteq Peers \X (Real \cup Dummies)
    /\ s.proofs \subseteq Peers \X Real
    /\ s.evidence \subseteq Peers \X Finals
    /\ s.signed \subseteq Objects
    /\ s.dummy \subseteq Rounds
    /\ s.payloads \subseteq Blocks
    /\ (s.votes \cup s.proofs \cup s.evidence) \subseteq Source(p,s,w)

Recorded(s) ==
    /\ s.round \in Base..(MaxRound+1)
    /\ s.auth \subseteq Rounds
    /\ \A r \in s.auth : r < s.round /\ At(s.archive,r) # {}

Record(p,s,w) ==
    /\ {"signed","chain","round","auth","archive","payloads","dummy","votes","proofs","evidence"} \subseteq DOMAIN s
    /\ Traceable(p,s,w) /\ Recorded(s)

OriginsInv ==
    /\ StorageInv /\ released \subseteq Facts
    /\ \A p \in Honest : Record(p,db[p],released)

LEMMA BlockItems ==
    ASSUME NEW c \in Seq(Blocks)
    PROVE Items(c) \subseteq Blocks
<1>1. DOMAIN c = 1..Len(c) BY Zenon, LenProperties
<1> QED BY Zenon, <1>1, ElementOfSeq DEF Items

THEOREM OriginsInit == Model /\ Init => OriginsInv
<1>1. Model => Pins \subseteq Blocks BY Zenon, BlockItems DEF Pins, Model
<1>2. Model => Base \in Base..(MaxRound+1) BY Z3 DEF Model, Base, Rounds
<1>3. Model => \A p : Record(p,Empty,{}) BY Zenon, <1>1, <1>2 DEF Record, Recorded, Traceable, Empty
<1> QED BY Zenon, <1>3, StorageInit DEF OriginsInv, Init

\* Both processed and round may advance one past MaxRound.
LEMMA BlockRange ==
    ASSUME Model, Pinned, NEW b \in Blocks
    PROVE Round(b) \in 0..MaxRound
<1>1. DOMAIN Anchor = 1..Offset BY Zenon, LenProperties DEF Model, Offset
<1>2. b \in Real \/ Round(b) = 0 BY Zenon, <1>1 DEF Real, Pinned
<1> QED BY Z3, <1>2 DEF Model, Rounds, Base

LEMMA ChainRange ==
    ASSUME Model, Pinned, NEW c \in Seq(Blocks)
    PROVE Boundary(c) \in 0..(MaxRound+1)
<1>1. Len(c) \in Nat /\ (c = <<>>) = (Len(c) = 0) BY Zenon, LenProperties, EmptySeq
<1>2. c # <<>> => Len(c) \in 1..Len(c) BY Z3, <1>1
<1>3. c # <<>> => Round(Tip(c)) \in 0..MaxRound
      BY Zenon, <1>2, ElementOfSeq, BlockRange DEF Tip
<1> QED BY Z3, <1>3 DEF Model, Boundary

LEMMA ProcessRange ==
    ASSUME Model, Pinned, NEW c \in Seq(Blocks), NEW n, Cursor(n,c)
    PROVE n \in Base..(MaxRound+1)
<1>1. \A b \in Items(c) : Round(b) \in 0..MaxRound BY Zenon, BlockItems, BlockRange
<1> QED BY Z3, <1>1 DEF Model, Cursor, Base, Rounds

LEMMA SameActivation ==
    ASSUME NEW p, NEW s, NEW w, Record(p,s,w)
    PROVE Record(p,Activate(s),w)
<1>1. \A c : Record(p,[s EXCEPT !.output = c],w)
      BY Z3 DEF Record, Recorded, Traceable, Source
<1> QED BY Zenon, <1>1 DEF Activate

LEMMA RoundRecord ==
    ASSUME Model, Pinned, NEW p, NEW s, NEW w, Record(p,s,w),
           s.chain \in Seq(Blocks), Items(s.chain) \subseteq s.archive
    PROVE Record(p,Finish(s),w)
<1> DEFINE r == s.round
           d == Boundary(s.chain)
           n == IF d > r THEN d ELSE IF r \in Rounds /\ QC(s.votes,Dummy(r)) THEN r+1 ELSE r
<1>1. d \in 0..(MaxRound+1) BY Zenon, ChainRange DEF d
<1>2. n \in Base..(MaxRound+1) /\ r <= n /\ (d > r => r < n /\ r \in Rounds)
      BY Z3, <1>1 DEF Record, Recorded, Model, Rounds, Base, n, r
<1>3. \A i \in s.auth : i < n BY Z3, <1>2 DEF Record, Recorded, Model, Rounds, Base, r
<1>4. At(Items(s.chain),r) # {} => At(s.archive,r) # {} BY Zenon DEF At
<1>a. \A a : Traceable(p,Adjusted(s,n,a),w)
      BY Z3 DEF Adjusted, Record, Traceable, Source
<1>5. \A a : (a = s.auth \/ (a = s.auth \cup {r} /\ d > r /\ At(Items(s.chain),r) # {}))
             => Record(p,Adjusted(s,n,a),w)
      BY Zenon, <1>2, <1>3, <1>4, <1>a DEF Record, Recorded, Adjusted
<1> QED BY Zenon, <1>5, SameActivation DEF Finish, Adjusted, r, d, n

Written == released' \subseteq Facts /\ \A p \in Honest : Record(p,db'[p],released')

LEMMA SaveOrigins ==
    ASSUME OriginsInv, NEW p \in Honest, NEW s, Commit(p,s), Record(p,s,released)
    PROVE Written
<1>1. DOMAIN db = Honest BY Zenon DEF OriginsInv, StorageInv, RecoveryInv, HistInv, ProgressInv, Inv
<1> QED BY Zenon, <1>1 DEF Written, OriginsInv, Commit

LEMMA NewChain ==
    ASSUME OriginsInv, StorageInv', NEW p \in Honest, NEW s, {"chain","archive"} \subseteq DOMAIN s,
           Commit(p,Finish(s))
    PROVE s.chain \in Seq(Blocks) /\ Items(s.chain) \subseteq s.archive
<1>1. DOMAIN db = Honest BY Zenon DEF OriginsInv, StorageInv, RecoveryInv, HistInv, ProgressInv, Inv
<1>2. db'[p] = Finish(s) BY Zenon, <1>1 DEF Commit
<1>a. \A n,h : Activate(Adjusted(s,n,h)).chain = s.chain
                  /\ Activate(Adjusted(s,n,h)).archive = s.archive
      BY Z3 DEF Adjusted, Activate
<1>b. \E n,h : db'[p] = Activate(Adjusted(s,n,h)) BY Zenon, <1>2 DEF Finish, Adjusted
<1>3. db'[p].chain = s.chain /\ db'[p].archive = s.archive
      BY Zenon, <1>a, <1>b
<1> QED BY Zenon, <1>3 DEF StorageInv, RecoveryInv, HistInv, Path, Stored

Updating == Model /\ Pinned /\ OriginsInv /\ StorageInv'

LEMMA WriteFinish ==
    ASSUME Updating, NEW p \in Honest, NEW s, Record(p,s,released), Commit(p,Finish(s))
    PROVE Written
BY Zenon, NewChain, RoundRecord, SaveOrigins DEF Updating, Record

LEMMA WriteArchive ==
    ASSUME Updating, NEW p \in Honest, NEW s, Record(p,s,released),
           NEW c, NEW v, v \subseteq Peers \X Real, v \subseteq Source(p,s,released),
           Commit(p,Finish(Archive(s,c,v)))
    PROVE Written
<1>a. Archive(s,c,v).chain \in Seq(Blocks) BY Zenon, NewChain DEF Updating, Record, Archive
<1>1. Items(c) \subseteq Blocks BY Zenon, BlockItems, <1>a DEF Record, Archive
<1>2. Traceable(p,Archive(s,c,v),released) BY Z3, <1>1 DEF Archive, Record, Traceable, Source
<1>3. Record(p,Archive(s,c,v),released) BY Zenon, <1>2 DEF Record, Recorded, Archive, At
<1> QED BY Zenon, <1>3, WriteFinish

LEMMA ImportedOrigins ==
    ASSUME Updating, NEW p \in Honest, NEW b \in Real, NEW u \in SUBSET Peers,
           ImportQC(p,b,u)
    PROVE Written
<1>1. u \X {b} \subseteq Peers \X Real BY Z3
<1>2. u \X {b} \subseteq Source(p,db[p],released) BY Zenon DEF Source, ImportQC
<1> QED BY Zenon, <1>1, <1>2, WriteArchive DEF ImportQC, Updating, OriginsInv

LEMMA InstalledOrigins ==
    ASSUME Updating, NEW p \in Honest, NEW h, NEW v, NEW a, InstallHistory(p,h,v,a)
    PROVE Written
<1>1. v \subseteq Peers \X Real BY Z3 DEF InstallHistory
<1>2. v \subseteq Source(p,db[p],released) BY Zenon DEF Source, InstallHistory
<1> QED BY Zenon, <1>1, <1>2, WriteArchive DEF InstallHistory, Updating, OriginsInv

LEMMA VotedOrigins ==
    ASSUME NEW p, NEW s, Record(p,s,released), NEW i \in Peers, NEW b \in Real \cup Dummies,
           NEW a, a => b \in Real, s.round \in Rounds, i=p \/ <<i,b>> \in released
    PROVE Record(p,Voted(s,b,a,i=p,s.votes \cup {<<i,b>>}),released)
<1> DEFINE t == Voted(s,b,a,i=p,s.votes \cup {<<i,b>>})
<1>1. Source(p,s,released) \cup {<<i,b>>} \subseteq Source(p,t,released)
      BY Z3 DEF Source, t, Voted, Record
<1>a. <<i,b>> \in Peers \X (Real \cup Dummies) /\ b \in Objects BY Z3 DEF Objects
<1>b. (t.votes \cup t.proofs \cup t.evidence) \subseteq Source(p,t,released)
      BY Z3, <1>1 DEF Traceable, Record, t, Voted
<1>c. a => b \in Blocks BY Zenon DEF Real
<1>d. t.payloads \subseteq Blocks /\ t.dummy \subseteq Rounds
      BY Z3, <1>c DEF Traceable, Record, t, Voted
<1>2. Traceable(p,t,released)
      BY Z3, <1>a, <1>b, <1>d DEF Traceable, Record, t, Voted
<1> QED BY Zenon, <1>2 DEF t, Voted, Record, Recorded

LEMMA VoteOrigins ==
    ASSUME Updating, NEW p \in Honest, NEW i \in Peers, NEW b \in Real \cup Dummies,
           NEW a, Vote(p,i,b,a)
    PROVE Written
<1> DEFINE s == db[p]
           t == Voted(s,b,a,i=p,s.votes \cup {<<i,b>>})
           win == {x \in At(t.proposals,s.round) : QC(t.votes,x)}
           x == CHOOSE y \in win : TRUE
           v == t.votes \cap (Peers \X {x})
<1>1. Record(p,s,released) /\ Ready(s,Possible)
      BY Zenon DEF Updating, OriginsInv, StorageInv, RecoveryInv, HistInv, ProgressInv, s
<1>2. Record(p,t,released) BY Zenon, <1>1, VotedOrigins DEF Vote, s, t
<1>3. a => b \in Real BY Zenon DEF Vote
<1>4. t.proposals \subseteq Real /\ t.votes = s.votes \cup {<<i,b>>}
      BY Zenon, <1>1, <1>3 DEF Ready, Data, t, Voted
<1>5. win # {} => x \in win BY Zenon DEF x
<1>6. win # {} => x \in Real BY Zenon, <1>4, <1>5 DEF win, At
<1>a. \A y \in Real : Peers \X {y} \subseteq Peers \X Real BY Z3
<1>7. win # {} => v \subseteq Peers \X Real BY Zenon, <1>6, <1>a DEF v
<1>8. v \subseteq Source(p,t,released) BY Zenon, <1>2 DEF Record, Traceable, v
<1>9. IF win = {} THEN Commit(p,Finish(t))
      ELSE Commit(p,Finish(Archive(t,Append(s.chain,x),v)))
      BY Zenon, <1>4 DEF Vote, s, t, Voted, win, x, v
<1> QED BY Zenon, <1>2, <1>7, <1>8, <1>9, WriteFinish, WriteArchive

LEMMA WriteEvidence ==
    ASSUME Updating, NEW p \in Honest, NEW s, Record(p,s,released), NEW r, NEW v,
           v \subseteq Peers \X Finals, v \subseteq Source(p,s,released), Commit(p,Evidence(s,r,v))
    PROVE Written
<1>1. \A c : Record(p,[s EXCEPT !.evidence = s.evidence \cup v, !.certs = c],released)
      BY Z3 DEF Record, Recorded, Traceable, Source
<1> QED BY Zenon, <1>1, SameActivation, SaveOrigins DEF Updating, Evidence

LEMMA FinalOrigins ==
    ASSUME Updating, NEW p \in Honest, NEW r \in Rounds, SignFinal(p,r)
    PROVE Written
<1> DEFINE s == db[p]
           t == WithFinal(s,r)
<1>1. Record(p,s,released) BY Zenon DEF Updating, OriginsInv, s
<1>2. Final(r) \in Finals /\ Final(r) \in Objects BY Zenon DEF Finals, Objects
<1>3. {<<p,Final(r)>>} \subseteq Peers \X Finals BY Z3, <1>2 DEF Honest
<1>4. {<<p,Final(r)>>} \subseteq Source(p,t,released)
      /\ Source(p,s,released) \subseteq Source(p,t,released)
      BY Z3, <1>1 DEF Record, Source, t, WithFinal
<1>a. Traceable(p,t,released) BY Z3, <1>1, <1>2, <1>4 DEF t, WithFinal, Record, Traceable
<1>5. Record(p,t,released) BY Zenon, <1>1, <1>a DEF t, WithFinal, Record, Recorded
<1> QED BY Zenon, <1>3, <1>4, <1>5, WriteEvidence DEF SignFinal, t, s, WithFinal

LEMMA RemoteOrigins ==
    ASSUME Updating, NEW p \in Honest, NEW r \in Rounds, NEW u \in SUBSET Peers,
           ReceiveFinal(p,r,u) \/ ImportDummy(p,r,u)
    PROVE Written
<1> DEFINE s == db[p]
           v == u \X {Dummy(r)}
<1>1. Record(p,s,released) BY Zenon DEF Updating, OriginsInv, s
<1>2. Final(r) \in Finals /\ Dummy(r) \in Dummies BY Zenon DEF Finals, Dummies
<1>3. u \X {Final(r)} \subseteq Peers \X Finals /\ v \subseteq Peers \X (Real \cup Dummies)
      BY Z3, <1>2 DEF v
<1>4. v \subseteq released => Record(p,[s EXCEPT !.votes = s.votes \cup v],released)
      BY Z3, <1>1, <1>3 DEF Record, Recorded, Traceable, Source
<1>5. ReceiveFinal(p,r,u) => u \X {Final(r)} \subseteq Source(p,s,released)
      BY Zenon DEF ReceiveFinal, Source
<1> QED BY Zenon, <1>1, <1>3, <1>4, <1>5, WriteEvidence, WriteFinish
           DEF s, v, ReceiveFinal, ImportDummy

LEMMA IdleOrigins ==
    ASSUME Updating, NEW p \in Honest, Process(p) \/ Reopen(p)
    PROVE Written
<1>1. Record(p,db[p],released) BY Zenon DEF Updating, OriginsInv
<1>2. \A n : Record(p,[db[p] EXCEPT !.processed = n],released)
      BY Z3, <1>1 DEF Record, Recorded, Traceable, Source
<1> QED BY Zenon, <1>1, <1>2, SaveOrigins DEF Updating, Process, Reopen

LEMMA ReleaseOrigins ==
    ASSUME OriginsInv, UNCHANGED db, released \subseteq released', released' \subseteq Facts
    PROVE Written
<1>1. \A p,s : Record(p,s,released) => Record(p,s,released')
      BY Zenon DEF Record, Traceable, Source
<1> QED BY Zenon, <1>1 DEF OriginsInv, Written

THEOREM OriginsStep ==
    ASSUME Model, Pinned, OriginsInv, [Next]_core
    PROVE OriginsInv'
<1>1. Updating BY Zenon, StorageStep DEF Updating, OriginsInv
<1>2. \A p \in Peers, b \in Objects : <<p,b>> \in Facts BY Z3 DEF Facts
<1>e. \A p \in Peers, b \in Objects : Release(p,b) => released' \subseteq Facts
      BY Zenon, <1>2 DEF Release, OriginsInv
<1>4. released \subseteq released' BY Zenon, Step DEF OriginsInv, StorageInv, RecoveryInv,
           HistInv, ProgressInv, Model, Post
<1>3. UNCHANGED core => Written BY Zenon DEF OriginsInv, core, Written
<1>5. Written BY Zenon, <1>1, <1>4, <1>3, <1>e, ReleaseOrigins, IdleOrigins, RemoteOrigins, FinalOrigins,
           VoteOrigins, ImportedOrigins, InstalledOrigins DEF Next, core, Release
<1> QED BY Zenon, <1>1, <1>5 DEF OriginsInv, Updating, Written

THEOREM ConcreteOrigins == OriginsInv => Provenance
<1>1. OriginsInv => Inv /\ FinalInv /\ StorageInv
      BY Zenon DEF OriginsInv, StorageInv, RecoveryInv, HistInv, ProgressInv
<1>2. OriginsInv => \A p \in Honest : Signed(p,released) \subseteq db[p].signed
      BY Zenon, <1>1 DEF Signed, Inv
<1> QED BY Zenon, <1>1, <1>2 DEF OriginsInv, Record, Recorded, Traceable, Source,
           Provenance, Inv, Safe, FinalInv, Backed, StorageInv, Stored

THEOREM ConcreteTypes ==
    ASSUME Model, Pinned, OriginsInv
    PROVE TypeOK
<1>1. RecoveryInv /\ HistInv /\ ProgressInv /\ FinalInv /\ Inv
      BY Zenon DEF OriginsInv, StorageInv, RecoveryInv, HistInv, ProgressInv
<1>2. \A p \in Honest : db[p].processed \in Base..(MaxRound+1)
      BY Zenon, <1>1, ProcessRange DEF RecoveryInv, HistInv
<1>3. \A p \in Honest : db[p].archive \subseteq Blocks
      BY Zenon DEF OriginsInv, StorageInv, Stored, Record, Traceable
<1> QED BY Zenon, <1>1, <1>2, <1>3 DEF TypeOK, OriginsInv, Record, Recorded, Traceable,
           HistInv, Path, ProgressInv, Ready, Inv, FinalInv, Backed

=============================================================================
