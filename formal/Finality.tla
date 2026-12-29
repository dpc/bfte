---- MODULE Finality ----
EXTENDS Support

\* Unlike a certificate in Possible, a local finality certificate
\* must be backed by evidence already in this peer's database.
Backed(s,w) ==
    /\ {"certs","evidence"} \subseteq DOMAIN s
    /\ s.evidence \subseteq w
    /\ s.certs \subseteq Rounds
    /\ \A r \in s.certs : QC(s.evidence,Final(r))

FinalInv == Inv /\ \A p \in Honest : Backed(db[p],Possible)

THEOREM FinalInit == Init => FinalInv
<1>1. Backed(Empty,Possible) BY Zenon DEF Empty, Backed
<1> QED BY Zenon, <1>1, Initial DEF FinalInv, Init

LEMMA FromDisk ==
    ASSUME FinalInv, Post, NEW p \in Honest
    PROVE Backed(db[p],Possible')
BY Zenon, Growth DEF FinalInv, Backed

LEMMA OnDisk ==
    ASSUME FinalInv, Post, NEW p \in Honest, NEW t, Commit(p,t), Backed(t,Possible')
    PROVE FinalInv'
BY Zenon, FromDisk DEF FinalInv, Inv, Commit, Post

LEMMA SameEvidence ==
    ASSUME NEW s, NEW w, Backed(s,w)
    PROVE Backed(Activate(s),w)
BY Zenon DEF Activate, Backed

LEMMA StoreFinish ==
    ASSUME FinalInv, Post, NEW p \in Honest, NEW t, Commit(p,Finish(t)), Backed(t,Possible')
    PROVE FinalInv'
<1>1. \A n,a : Backed(Adjusted(t,n,a),Possible') BY Zenon DEF Adjusted, Backed
<1> QED BY Zenon, <1>1, SameEvidence, OnDisk DEF Finish, Adjusted

LEMMA StoreArchive ==
    ASSUME FinalInv, Post, NEW p \in Honest, NEW t, NEW c, NEW v,
           Commit(p,Finish(Archive(t,c,v))), Backed(t,Possible')
    PROVE FinalInv'
<1>1. Backed(Archive(t,c,v),Possible') BY Zenon DEF Archive, Backed
<1> QED BY Zenon, <1>1, StoreFinish

LEMMA StoreVote ==
    ASSUME FinalInv, Post, NEW p \in Honest, NEW i, NEW b, NEW a, Vote(p,i,b,a)
    PROVE FinalInv'
<1>1. Backed(db[p],Possible') BY Zenon, FromDisk
<1>2. \A v : Backed(Voted(db[p],b,a,i=p,v),Possible')
      BY Zenon, <1>1 DEF Voted, Backed
<1> QED BY Zenon, <1>2, StoreFinish, StoreArchive DEF Vote, Voted

LEMMA StoreOther ==
    ASSUME FinalInv, Post, NEW p \in Honest, NEW r, NEW signers,
           Process(p) \/ ImportDummy(p,r,signers) \/ Reopen(p)
    PROVE FinalInv'
<1>1. Backed(db[p],Possible') BY Zenon, FromDisk
<1>2. \A v : Backed([db[p] EXCEPT !.votes = v],Possible')
              /\ Backed([db[p] EXCEPT !.processed = v],Possible')
      BY Zenon, <1>1 DEF Backed
<1> QED BY Zenon, <1>1, <1>2, StoreFinish, OnDisk DEF Process, ImportDummy, Reopen

LEMMA Accumulate ==
    ASSUME NEW s, NEW w, Backed(s,w), NEW r \in Rounds, NEW v, v \subseteq w
    PROVE Backed(Evidence(s,r,v),w)
<1> DEFINE e == s.evidence \cup v
           c == IF QC(e,Final(r)) THEN s.certs \cup {r} ELSE s.certs
<1>1. \A k \in c : QC(e,Final(k))
  <2>1. s.evidence \subseteq e BY Zenon DEF e
  <2>2. \A k \in s.certs : QC(e,Final(k)) BY Zenon, <2>1, MoreFacts DEF Backed
  <2> QED BY Zenon, <2>2 DEF c
<1>2. Backed([s EXCEPT !.evidence = e, !.certs = c],w)
      BY Zenon, <1>1 DEF Backed, c, e
<1> QED BY Zenon, <1>2, SameEvidence DEF Evidence, c, e

LEMMA StoreReceived ==
    ASSUME FinalInv, Post, NEW p \in Honest, NEW r \in Rounds,
           NEW signers, ReceiveFinal(p,r,signers)
    PROVE FinalInv'
<1>1. signers \X {Final(r)} \subseteq Possible' BY Zenon DEF Possible, ReceiveFinal, Post
<1> QED BY Zenon, <1>1, Accumulate, FromDisk, OnDisk DEF ReceiveFinal

LEMMA StoreSigned ==
    ASSUME Identifiers, FinalInv, Post, NEW p \in Honest, NEW r \in Rounds, SignFinal(p,r)
    PROVE FinalInv'
<1> DEFINE t == WithFinal(db[p],r)
<1>1. Backed(db[p],Possible') BY Zenon, FromDisk
<1>2. Backed(t,Possible') BY Zenon, <1>1 DEF Backed, t, WithFinal
<1>3. Final(r) \in t.signed /\ Safe(t)
      BY Zenon, Finalized DEF t, WithFinal, FinalInv, Inv, Safe, Fields, SignFinal, Preserves
<1>4. Final(r) \in db'[p].signed
      BY Zenon, <1>3, Recorded DEF FinalInv, Inv, Preserves, Commit, SignFinal, t, WithFinal
<1>5. {<<p,Final(r)>>} \subseteq Possible' BY Z3, <1>4 DEF Possible
<1> QED BY Zenon, <1>2, <1>5, Accumulate, OnDisk DEF SignFinal, t, WithFinal

THEOREM FinalStep ==
    ASSUME Identifiers, FinalInv, [Next]_core
    PROVE FinalInv'
<1>1. Post BY Zenon, Step DEF FinalInv
<1>2. UNCHANGED db => FinalInv' BY Zenon, FromDisk, <1>1 DEF FinalInv, Post
<1>3. \A p \in Honest : Process(p) \/ Reopen(p) => FinalInv'
      BY Zenon, <1>1, StoreOther
<1>4. \A p \in Honest, h \in Seq(Real), v \in SUBSET Facts, a \in BOOLEAN :
          InstallHistory(p,h,v,a) => FinalInv'
      BY Zenon, <1>1, FromDisk, StoreArchive DEF InstallHistory
<1>5. \A p \in Honest, b \in Real, signers \in SUBSET Peers :
          ImportQC(p,b,signers) => FinalInv'
      BY Zenon, <1>1, FromDisk, StoreArchive DEF ImportQC
<1> QED BY Zenon, <1>1, <1>2, <1>3, <1>4, <1>5, StoreVote, StoreReceived,
           StoreSigned, StoreOther DEF Next, core, Release

THEOREM FinalQC ==
    ASSUME FinalInv, NEW p \in Honest, NEW r \in db[p].certs
    PROVE QC(Possible,Final(r))
BY Zenon, MoreFacts DEF FinalInv, Backed

=============================================================================
