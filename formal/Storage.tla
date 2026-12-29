---- MODULE Storage ----
EXTENDS Recovery

Stored(s) ==
    /\ {"chain","archive","payloads","proofs"} \subseteq DOMAIN s
    /\ Items(s.chain) \subseteq s.archive
    /\ s.archive \subseteq s.payloads
    /\ \A b \in s.archive : b \in Pins \/ QC(s.proofs,b)

StorageInv == RecoveryInv /\ \A p \in Honest : Stored(db[p])

THEOREM StorageInit == Model /\ Init => StorageInv
<1>1. Stored(Empty) BY Zenon DEF Empty, Stored, Pins
<1> QED BY Zenon, <1>1, RecoverInit DEF StorageInv, Init

LEMMA ExtendItems ==
    ASSUME NEW c \in Seq(Blocks), NEW b \in Blocks
    PROVE Items(Append(c,b)) \subseteq Items(c) \cup {b}
<1>1. Len(c) \in Nat /\ DOMAIN c = 1..Len(c) BY Zenon, LenProperties
<1>2. Append(c,b) \in Seq(Blocks) /\ Len(Append(c,b)) = Len(c)+1
      /\ Append(c,b)[Len(c)+1] = b /\ \A i \in 1..Len(c) : Append(c,b)[i] = c[i]
      BY Z3, <1>1, AppendProperties
<1>3. DOMAIN Append(c,b) = 1..(Len(c)+1) BY Zenon, <1>2, LenProperties
<1>4. \A i \in DOMAIN Append(c,b) : Append(c,b)[i] = b \/ (i \in DOMAIN c /\ Append(c,b)[i] = c[i])
      BY Z3, <1>1, <1>2, <1>3
<1> QED BY Zenon, <1>4 DEF Items

LEMMA JoinItems ==
    ASSUME NEW c \in Seq(Blocks), NEW h \in Seq(Blocks)
    PROVE Items(c \o h) \subseteq Items(c) \cup Items(h)
<1>1. Len(c) \in Nat /\ Len(h) \in Nat /\ DOMAIN c = 1..Len(c) /\ DOMAIN h = 1..Len(h)
      BY Zenon, LenProperties
<1>2. /\ c \o h \in Seq(Blocks) /\ Len(c \o h) = Len(c)+Len(h)
      /\ \A i \in 1..(Len(c)+Len(h)) :
          (c \o h)[i] = IF i <= Len(c) THEN c[i] ELSE h[i-Len(c)]
      BY Zenon, ConcatProperties
<1>3. DOMAIN (c \o h) = 1..(Len(c)+Len(h)) BY Zenon, <1>2, LenProperties
<1>4. \A i \in DOMAIN (c \o h) :
         \/ i \in DOMAIN c /\ (c \o h)[i] = c[i]
         \/ i-Len(c) \in DOMAIN h /\ (c \o h)[i] = h[i-Len(c)]
      BY Z3, <1>1, <1>2, <1>3
<1> QED BY Zenon, <1>4 DEF Items

LEMMA Cache ==
    ASSUME NEW s, Stored(s), NEW c, NEW v,
           \A b \in Items(c) : b \in Items(s.chain) \/ QC(v,b)
    PROVE Stored(Archive(s,c,v))
<1>a. s.proofs \subseteq s.proofs \cup v /\ v \subseteq s.proofs \cup v BY Zenon
<1>1. \A b \in s.archive : b \in Pins \/ QC(s.proofs \cup v,b)
      BY Zenon, <1>a, MoreFacts DEF Stored
<1>2. \A b \in Items(c) : b \in Items(s.chain) \/ QC(s.proofs \cup v,b) BY Zenon, <1>a, MoreFacts
<1>3. \A b \in s.archive \cup Items(c) : b \in Pins \/ QC(s.proofs \cup v,b)
      BY Zenon, <1>1, <1>2 DEF Stored
<1> QED BY Zenon, <1>3 DEF Stored, Archive

LEMMA CacheBlock ==
    ASSUME NEW s, Stored(s), NEW c \in Seq(Blocks), Items(c) \subseteq Items(s.chain),
           NEW b \in Real, NEW v, QC(v,b)
    PROVE Stored(Archive(s,Append(c,b),v))
<1>1. Items(Append(c,b)) \subseteq Items(s.chain) \cup {b} BY Zenon, ExtendItems DEF Real
<1>2. \A x \in Items(Append(c,b)) : x \in Items(s.chain) \/ QC(v,x) BY Zenon, <1>1
<1> QED BY Zenon, Cache, <1>2

LEMMA RestrictQC ==
    ASSUME NEW v, NEW b, QC(v,b)
    PROVE QC(v \cap (Peers \X {b}),b)
<1>1. Voters(Peers,v,b) = Voters(Peers,v \cap (Peers \X {b}),b)
      BY Zenon DEF Voters
<1> QED BY Zenon, <1>1 DEF QC, Certified

LEMMA StoreWrite ==
    ASSUME StorageInv, NEW p \in Honest, NEW s, Stored(s), Commit(p,s)
    PROVE \A q \in Honest : Stored(db'[q])
<1>1. DOMAIN db = Honest BY Zenon DEF StorageInv, RecoveryInv, HistInv, ProgressInv, Inv
<1> QED BY Zenon, <1>1 DEF StorageInv, Commit

LEMMA StoreActivate == \A t : Stored(t) => Stored(Activate(t))
BY Zenon DEF Stored, Activate

LEMMA StoreAdjusted == \A s,n,a : Stored(s) => Stored(Adjusted(s,n,a))
BY Zenon DEF Adjusted, Stored

LEMMA KeptOnRound ==
    ASSUME NEW s, Stored(s)
    PROVE Stored(Finish(s)) /\ \A r,v : Stored(Evidence(s,r,v))
<1>1. \A e,c : Stored([s EXCEPT !.evidence = e, !.certs = c]) BY Zenon DEF Stored
<1> QED BY Zenon, <1>1, StoreActivate, StoreAdjusted DEF Finish, Adjusted, Evidence

LEMMA StoreInstall ==
    ASSUME Model, Pinned, StorageInv, NEW p \in Honest, NEW h \in Seq(Real),
           NEW v, NEW a, InstallHistory(p,h,v,a)
    PROVE \A q \in Honest : Stored(db'[q])
<1> DEFINE s == db[p]
           c == InstallChain(p,h)
<1>1. HistInv /\ ProgressInv /\ Stored(s) BY Zenon DEF StorageInv, RecoveryInv, HistInv, s
<1>2. c \in {s.chain,s.output \o h} BY Zenon, <1>1, InstallResult DEF c, s
<1>3. Items(s.output) \subseteq Items(s.chain) BY Zenon, PrefixItems, <1>1 DEF HistInv, Path, s
<1>4. h \in Seq(Blocks) BY Zenon, SeqMonotonic DEF Real
<1>5. Items(c) \subseteq Items(s.chain) \cup Items(h)
      BY Zenon, <1>1, <1>2, <1>3, <1>4, JoinItems DEF HistInv, s
<1>6. \A b \in Items(h) : QC(v,b) BY Zenon DEF Items, InstallHistory
<1>a. \A x \in Items(c) : x \in Items(s.chain) \/ QC(v,x) BY Zenon, <1>5, <1>6
<1>7. Stored(Archive(s,c,v)) BY Zenon, <1>1, <1>a, Cache
<1>8. Commit(p,Finish(Archive(s,c,v))) BY Zenon DEF s, c, InstallHistory, InstallChain, TailAbove
<1>9. Stored(Finish(Archive(s,c,v))) BY Zenon, <1>7, KeptOnRound
<1> QED BY Zenon, <1>9, <1>8, StoreWrite
StoredNext == \A q \in Honest : Stored(db'[q])

LEMMA SaveStore ==
    ASSUME StorageInv, NEW p \in Honest, NEW s, Stored(s), Commit(p,s)
    PROVE StoredNext
BY Zenon, StoreWrite DEF StoredNext

LEMMA StoreImport ==
    ASSUME StorageInv, NEW p \in Honest, NEW b, NEW signers, ImportQC(p,b,signers)
    PROVE StoredNext
PROOF
<1> DEFINE s == db[p]
           c == s.chain
           d == IF Parent(b) = Tip(c) THEN c ELSE SubSeq(c,1,Len(c)-1)
           v == signers \X {b}
<1>1. Stored(s) /\ c \in Seq(Blocks) /\ s.output \in Seq(Blocks)
      BY Zenon DEF s, c, StorageInv, RecoveryInv, HistInv, Path
<1>2. Len(c) \in Nat /\ Len(s.output) \in Nat BY Zenon, <1>1, LenProperties
<1>3. Parent(b) # Tip(c) => Len(c) > Len(s.output) BY Zenon DEF ImportQC, c, s
<1>4. Parent(b) # Tip(c) => Len(c)-1 \in Nat /\ Len(c)-1 <= Len(c)
      BY Z3, <1>2, <1>3
<1>5. d \in Seq(Blocks) /\ Prefix(d,c) BY Zenon, <1>1, <1>4, Cut, SelfPrefix DEF Prefix, d
<1>6. Items(d) \subseteq Items(s.chain) BY Zenon, <1>1, <1>5, PrefixItems DEF c
<1>7. Stored(Archive(s,Append(d,b),v))
      BY Zenon, <1>1, <1>5, <1>6, CacheBlock DEF ImportQC, v
<1>8. Commit(p,Finish(Archive(s,Append(d,b),v))) BY Zenon DEF ImportQC, s, c, d, v
<1> QED BY Zenon, <1>7, <1>8, KeptOnRound, SaveStore

THEOREM VoteStorage ==
    ASSUME StorageInv, NEW p \in Honest, NEW i, NEW b, NEW a, Vote(p,i,b,a)
    PROVE StoredNext
PROOF
<1> DEFINE s == db[p]
           t == Voted(s,b,a,i=p,s.votes \cup {<<i,b>>})
           win == {x \in At(t.proposals,s.round) : QC(t.votes,x)}
           x == CHOOSE y \in win : TRUE
           v == t.votes \cap (Peers \X {x})
<1>1. Stored(s) /\ Ready(s,Possible) BY Zenon DEF StorageInv, RecoveryInv, HistInv, ProgressInv, s
<1>2. Stored(t) /\ t.chain = s.chain /\ t.votes = s.votes \cup {<<i,b>>}
      BY Zenon, <1>1 DEF Stored, Ready, Data, t, Voted
<1>a. a => b \in Real BY Zenon DEF Vote
<1>3. t.proposals \subseteq Real BY Zenon, <1>1, <1>a DEF Ready, Data, t, Voted
<1>4. win # {} => x \in win BY Zenon DEF x
<1>5. win # {} => x \in Real /\ QC(v,x)
      BY Zenon, <1>3, <1>4, RestrictQC DEF win, At, v
<1>6. IF win = {} THEN Commit(p,Finish(t))
      ELSE Commit(p,Finish(Archive(t,Append(s.chain,x),v)))
      BY Zenon, <1>2 DEF Vote, s, t, Voted, win, x, v
<1>7. s.chain \in Seq(Blocks) /\ Items(s.chain) \subseteq Items(t.chain)
      BY Zenon, <1>1, <1>2 DEF Ready, Trailing
<1>8. win # {} => Stored(Archive(t,Append(s.chain,x),v))
      BY Zenon, <1>2, <1>5, <1>7, CacheBlock
<1> QED BY Zenon, <1>2, <1>6, <1>8, SaveStore, KeptOnRound

THEOREM OtherStorage ==
    ASSUME StorageInv, NEW p \in Honest, NEW r, NEW v,
           SignFinal(p,r) \/ ReceiveFinal(p,r,v) \/ ImportDummy(p,r,v) \/ Process(p) \/ Reopen(p)
    PROVE StoredNext
PROOF
<1> DEFINE s == db[p]
<1>1. Stored(s) BY Zenon DEF StorageInv, s
<1>2. \A w : Stored([s EXCEPT !.votes = w]) /\ Stored([s EXCEPT !.processed = w])
      BY Zenon, <1>1 DEF Stored
<1>3. Stored(WithFinal(s,r)) BY Zenon, <1>1 DEF WithFinal, Stored
<1>4. \A w : Stored(Finish([s EXCEPT !.votes = w])) /\ Stored(Evidence(s,r,w))
              /\ Stored(Evidence(WithFinal(s,r),r,w))
      BY Zenon, <1>1, <1>2, <1>3, KeptOnRound
<1> QED BY Zenon, <1>1, <1>2, <1>4, SaveStore
           DEF SignFinal, ReceiveFinal, ImportDummy, Process, Reopen, WithFinal, s

THEOREM StorageStep ==
    ASSUME Model, Pinned, StorageInv, [Next]_core
    PROVE StorageInv'
<1>1. RecoveryInv' BY Zenon, RecoverStep DEF StorageInv
<1>2. UNCHANGED db => StoredNext BY Zenon DEF StorageInv, StoredNext
<1>3. \A p \in Honest : Process(p) \/ Reopen(p) => StoredNext
      BY Zenon, OtherStorage
<1>4. \A p \in Honest, r \in Rounds : SignFinal(p,r) => StoredNext
      BY Zenon, OtherStorage
<1>5. StoredNext
      BY Zenon, <1>2, <1>3, <1>4, VoteStorage, StoreImport, StoreInstall, OtherStorage
         DEF Next, core, Release, StoredNext
<1> QED BY Zenon, <1>1, <1>5 DEF StorageInv, StoredNext

\* The concrete CertifiedOutput also checks the pin's parent. Neither
\* this nor an upper bound on anchor length is needed for AppendOnly.
RootLink == \A i \in 1..Offset : i = 1 /\ Parent(Anchor[i]) = "-"

LEMMA OutputLinks ==
    ASSUME Model, Pinned, RootLink, ProgressInv, NEW c, Path(c,Possible)
    PROVE \A j \in DOMAIN c :
             IF j = 1 THEN Parent(c[j]) = "-"
             ELSE Parent(c[j]) = c[j-1] /\ Round(c[j-1]) < Round(c[j])
<1>1. Offset \in Nat /\ Len(c) \in Nat /\ DOMAIN c = 1..Len(c)
      BY Zenon, Lengths, LenProperties DEF Path
<1>2. \A i \in 1..Offset : i = 1 /\ Parent(c[i]) = "-"
      BY Zenon DEF RootLink, Path, Matches, Offset
<1>3. \A i \in (Offset+1)..Len(c) : i > 1 => Round(c[i-1]) < Round(c[i])
      BY Zenon, Adjacent
<1> QED BY Z3, <1>1, <1>2, <1>3 DEF Path

THEOREM LocalOutput ==
    ASSUME Model, Pinned, RootLink, StorageInv
    PROVE CertifiedOutput
<1>1. HistInv /\ ProgressInv BY Zenon DEF StorageInv, RecoveryInv, HistInv
<1>2. \A p \in Honest : Path(db[p].output,Possible)
      BY Zenon, <1>1, OutputPath DEF Sealed
<1>3. \A p \in Honest : Prefix(Anchor,db[p].output)
      BY Zenon, <1>2, Concrete DEF Model, Path
<1>4. \A p \in Honest : Items(db[p].output) \subseteq Items(db[p].chain)
      BY Zenon, <1>1, PrefixItems DEF HistInv, Path
<1>5. \A p \in Honest :
         LET s == db[p] IN \A b \in Items(s.output) :
             b \in s.payloads /\ b \in s.archive /\ (b \in Pins \/ QC(s.proofs,b))
      BY Zenon, <1>4 DEF StorageInv, Stored
<1> QED BY Zenon, <1>1, <1>2, <1>3, <1>5, OutputLinks DEF CertifiedOutput, HistInv, Items

=============================================================================
