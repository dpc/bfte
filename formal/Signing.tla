---- MODULE Signing ----
EXTENDS BfteCore, Intersection

\* Require distinct statement IDs explicitly; no cardinality argument
\* about possibly infinite block sets is needed.
Identifiers ==
    \A r \in Rounds :
        /\ Round(Dummy(r)) = r /\ Round(Final(r)) = r
        /\ Dummy(r) \notin Real /\ Final(r) \notin Real
        /\ Dummy(r) # Final(r)

Fields == {"proposals", "signed", "dummy", "auth"}
Safe(s) ==
    /\ Fields \subseteq DOMAIN s
    /\ s.signed \cap Real \subseteq s.proposals
    /\ \A x,y \in s.proposals : Round(x) = Round(y) => x = y
    /\ \A r \in Rounds :
          /\ Dummy(r) \in s.signed => r \in s.dummy
          /\ Final(r) \in s.signed => r \in s.auth
          /\ r \in s.dummy => r \notin s.auth

Inv ==
    /\ DOMAIN db = Honest
    /\ \A p \in Honest :
         /\ Safe(db[p])
         /\ \A b : <<p,b>> \in released => b \in db[p].signed

Preserves(s,t) == Safe(t) /\ s.signed \subseteq t.signed

THEOREM Initial == Init => Inv
<1>1. Safe(Empty) BY Zenon DEF Safe, Empty, Fields
<1> QED BY Zenon, <1>1 DEF Init, Inv

LEMMA Compose ==
    ASSUME NEW s, NEW t, NEW u, Preserves(s,t), Preserves(t,u)
    PROVE Preserves(s,u)
BY Zenon DEF Preserves

LEMMA Archived ==
    ASSUME NEW s, NEW c, NEW v, Safe(s)
    PROVE Preserves(s,Archive(s,c,v))
BY Zenon DEF Safe, Preserves, Archive, Fields

LEMMA Activated ==
    ASSUME NEW s, Safe(s)
    PROVE Preserves(s,Activate(s))
BY Zenon DEF Safe, Preserves, Activate, Fields

\* Finish consults the post-vote dummy set, including a timeout just
\* signed in this transaction, even when a real proposal also wins.
LEMMA Authorize ==
    ASSUME NEW s, NEW n, NEW a, Safe(s),
           a => s.round \notin s.dummy
    PROVE Preserves(s,[s EXCEPT !.round = n,
                      !.auth = IF a THEN @ \cup {s.round} ELSE @])
BY Zenon DEF Safe, Preserves, Fields

LEMMA Finished ==
    ASSUME NEW s, Safe(s)
    PROVE Preserves(s,Finish(s))
BY Zenon, Activated, Authorize, Compose DEF Finish, AuthNotTimedOut, Preserves

LEMMA Collected ==
    ASSUME NEW s, NEW e, NEW c, Safe(s)
    PROVE Preserves(s,[s EXCEPT !.evidence = e, !.certs = c])
BY Zenon DEF Safe, Preserves, Fields

LEMMA Recorded ==
    ASSUME NEW s, NEW r, NEW v, Safe(s)
    PROVE Preserves(s,Evidence(s,r,v))
BY Zenon, Activated, Collected, Compose DEF Evidence, Preserves

Post ==
    /\ Inv'
    /\ released \subseteq released'
    /\ \A p \in Honest : db[p].signed \subseteq db'[p].signed

LEMMA Committed ==
    ASSUME Inv, NEW p \in Honest, NEW s, Preserves(db[p],s), Commit(p,s)
    PROVE Post
BY Zenon DEF Post, Inv, Preserves, Commit

LEMMA Released ==
    ASSUME Inv, NEW p \in Peers, NEW b, Release(p,b)
    PROVE Post
BY Zenon DEF Post, Inv, Release, Honest

WithFinal(s,r) == [s EXCEPT !.signed = @ \cup {Final(r)}]

LEMMA Finalized ==
    ASSUME Identifiers, NEW s, NEW r \in Rounds, r \in s.auth, Safe(s)
    PROVE Preserves(s,[s EXCEPT !.signed = @ \cup {Final(r)}])
<1> DEFINE t == WithFinal(s,r)
<1>1. /\ DOMAIN t = DOMAIN s /\ t.signed = s.signed \cup {Final(r)}
      /\ t.proposals = s.proposals /\ t.auth = s.auth /\ t.dummy = s.dummy
      BY Zenon DEF Safe, Fields, t, WithFinal
<1>2. Preserves(s,t) BY Z3, <1>1 DEF Safe, Preserves, Identifiers
<1> QED BY Zenon, <1>2 DEF t, WithFinal

\* Name Vote's intermediate record for the proof. Accepted unfolds both
\* definitions; this is not an assumed abstract transition.
Voted(s,b,proposal,local,v) ==
    [s EXCEPT !.votes = v,
              !.proposals = IF proposal THEN @ \cup {b} ELSE @,
              !.payloads = IF proposal THEN @ \cup {b} ELSE @,
              !.signed = IF local THEN @ \cup {b} ELSE @,
              !.dummy = IF local /\ ~(b \in Real) THEN @ \cup {s.round} ELSE @]

LEMMA Ballot ==
    ASSUME Identifiers, NEW s, NEW b, NEW proposal, NEW local, NEW v,
           Safe(s), s.round \in Rounds, Round(b) = s.round,
           proposal => b \in Real,
           IF b \in Real
           THEN /\ At(s.proposals,s.round) \subseteq {b}
                /\ local => proposal \/ b \in At(s.proposals,s.round)
           ELSE /\ b = Dummy(s.round)
                /\ local => s.round \notin s.auth
    PROVE Preserves(s,Voted(s,b,proposal,local,v))
<1> DEFINE t == Voted(s,b,proposal,local,v)
<1>1. /\ DOMAIN t = DOMAIN s /\ t.auth = s.auth
      /\ t.signed = IF local THEN s.signed \cup {b} ELSE s.signed
      /\ t.proposals = IF proposal THEN s.proposals \cup {b} ELSE s.proposals
      /\ t.dummy = IF local /\ ~(b \in Real) THEN s.dummy \cup {s.round} ELSE s.dummy
      BY Zenon DEF Safe, Fields, t, Voted
<1>2. Preserves(s,t) BY Z3, <1>1 DEF Safe, Preserves, Identifiers, At
<1> QED BY Zenon, <1>2 DEF t

LEMMA SaveFinished ==
    ASSUME Inv, NEW p \in Honest, NEW t, Preserves(db[p],t), Commit(p,Finish(t))
    PROVE Post
BY Zenon, Committed, Finished, Compose DEF Preserves

LEMMA SaveArchive ==
    ASSUME Inv, NEW p \in Honest, NEW t, NEW c, NEW v, Preserves(db[p],t),
           Commit(p,Finish(Archive(t,c,v)))
    PROVE Post
BY Zenon, SaveFinished, Archived, Compose DEF Preserves

LEMMA Retained ==
    ASSUME Inv, NEW p \in Honest
    PROVE Preserves(db[p],db[p])
BY Zenon DEF Inv, Preserves

LEMMA Imported ==
    ASSUME Inv, NEW p \in Honest, NEW b, NEW signers, ImportQC(p,b,signers)
    PROVE Post
BY Zenon, SaveArchive, Retained DEF ImportQC

LEMMA Installed ==
    ASSUME Inv, NEW p \in Honest, NEW h, NEW v, NEW tentative,
           InstallHistory(p,h,v,tentative)
    PROVE Post
BY Zenon, SaveArchive, Retained DEF InstallHistory

LEMMA WithVotes ==
    ASSUME NEW s, NEW v, Safe(s)
    PROVE Preserves(s,[s EXCEPT !.votes = v])
BY Zenon DEF Safe, Fields, Preserves

LEMMA TimedOut ==
    ASSUME Inv, NEW p \in Honest, NEW r, NEW signers, ImportDummy(p,r,signers)
    PROVE Post
BY Zenon, SaveFinished, WithVotes DEF Inv, ImportDummy

LEMMA Received ==
    ASSUME Inv, NEW p \in Honest, NEW r, NEW signers, ReceiveFinal(p,r,signers)
    PROVE Post
BY Zenon, Committed, Recorded DEF Inv, ReceiveFinal

LEMMA SignedFinal ==
    ASSUME Inv, Identifiers, NEW p \in Honest, NEW r \in Rounds, SignFinal(p,r)
    PROVE Post
<1> DEFINE t == [db[p] EXCEPT !.signed = @ \cup {Final(r)}]
<1>1. Preserves(db[p],t) BY Zenon, Finalized DEF t, Inv, SignFinal
<1>2. Preserves(t,Evidence(t,r,{<<p,Final(r)>>}))
      BY Zenon, Recorded, <1>1 DEF Preserves
<1>3. Preserves(db[p],Evidence(t,r,{<<p,Final(r)>>}))
      BY Zenon, <1>1, <1>2, Compose
<1> QED BY Zenon, <1>3, Committed DEF SignFinal, t

LEMMA Advanced ==
    ASSUME NEW s, NEW n, Safe(s)
    PROVE Preserves(s,[s EXCEPT !.processed = n])
BY Zenon DEF Safe, Fields, Preserves

LEMMA Processed ==
    ASSUME Inv, NEW p \in Honest, Process(p)
    PROVE Post
BY Zenon, Committed, Advanced DEF Inv, Process

LEMMA Reopened ==
    ASSUME Inv, NEW p \in Honest, Reopen(p)
    PROVE Post
BY Zenon, Committed, Retained DEF Reopen

LEMMA Accepted ==
    ASSUME Inv, Identifiers, NEW p \in Honest, NEW i, NEW b, NEW proposal,
           Vote(p,i,b,proposal)
    PROVE Post
<1> DEFINE t == Voted(db[p],b,proposal,i=p,db[p].votes \cup {<<i,b>>})
<1>1. Preserves(db[p],t) BY Zenon, Ballot DEF Inv, Vote, t
<1> QED BY Zenon, <1>1, SaveFinished, SaveArchive DEF Vote, Voted, t

\* All typed core inputs, independent of the finite TLC schedulers.
\* In particular both history modes are enabled; Tiny.Probe is not a
\* core action. Rejection and replay without changes can stutter.
Next ==
    \/ \E p \in Peers, b \in Objects : Release(p,b)
    \/ \E p \in Honest :
         \/ \E i \in Peers, b \in Real \cup Dummies, a \in BOOLEAN : Vote(p,i,b,a)
         \/ \E b \in Real, signers \in SUBSET Peers : ImportQC(p,b,signers)
         \/ \E r \in Rounds, signers \in SUBSET Peers : ImportDummy(p,r,signers)
         \/ \E r \in Rounds : SignFinal(p,r)
         \/ \E r \in Rounds, signers \in SUBSET Peers : ReceiveFinal(p,r,signers)
         \/ \E h \in Seq(Real), v \in SUBSET Facts, a \in BOOLEAN : InstallHistory(p,h,v,a)
         \/ Process(p)
         \/ Reopen(p)

LEMMA Stutter == Inv /\ UNCHANGED core => Post
BY Zenon DEF Post, Inv, core

THEOREM Step == Identifiers /\ Inv /\ [Next]_core => Post
BY Zenon, Stutter, Released, Accepted, Imported, TimedOut, SignedFinal, Received,
   Installed, Processed, Reopened DEF Next, core

LEMMA Owned ==
    ASSUME Inv, NEW p \in Honest, NEW b, <<p,b>> \in Possible
    PROVE b \in db[p].signed
BY Z3 DEF Possible, Inv

THEOREM SigningDiscipline == Inv => LocalSigning
BY Z3, Owned DEF LocalSigning, SingleChoice, Exclusive, Inv, Honest, Safe, At

\* Proposal justification can be retained across steps. Establishing
\* it for a newly accepted proposal requires separate chain invariants.
THEOREM Growth == Post => Possible \subseteq Possible'
BY Z3 DEF Post, Possible

LEMMA Finite == IsFiniteSet(Peers) /\ Cardinality(Peers) = 4
<1>1. 0 \in Int /\ 3 \in Int BY Z3
<1>2. IsFiniteSet(0..3) /\ Cardinality(0..3) = IF 0 > 3 THEN 0 ELSE 3-0+1
      BY Zenon, <1>1, FS_Interval
<1> QED BY Z3, <1>2 DEF Peers

THEOREM MoreFacts ==
    ASSUME NEW u, NEW v, NEW b, u \subseteq v, QC(u,b)
    PROVE QC(v,b)
<1>1. Voters(Peers,u,b) \in SUBSET Voters(Peers,v,b) /\
      Voters(Peers,v,b) \in SUBSET Peers BY Zenon DEF Voters
<1>2. IsFiniteSet(Voters(Peers,v,b)) BY Zenon, <1>1, Finite, FS_Subset
<1>3. Cardinality(Voters(Peers,u,b)) <= Cardinality(Voters(Peers,v,b))
      BY Zenon, <1>1, <1>2, FS_Subset
<1>4. Cardinality(Voters(Peers,u,b)) \in Nat /\ Cardinality(Voters(Peers,v,b)) \in Nat
      BY Zenon, <1>1, <1>2, FS_Subset, FS_CardinalityType
<1> QED BY Z3, <1>3, <1>4, Finite DEF QC, Certified, Threshold

THEOREM StillJustified ==
    ASSUME NEW b, Post, Justified(b)
    PROVE Justified(b)'
BY Zenon, Growth, MoreFacts DEF Justified

THEOREM CommitteeOK == Committee(Peers,Faulty)
<1>1. Cardinality(Faulty) = 1 BY Zenon, FS_Singleton DEF Faulty
<1> QED BY Z3, <1>1, Finite DEF Committee, Faulty, Peers

THEOREM Certificates == Inv => UniqueQC /\ NoDualQC
BY Zenon, CommitteeOK, SigningDiscipline, UniqueFromChoice, NoDualFromExclusion
   DEF LocalSigning, UniqueQC, NoDualQC

=============================================================================
