------------------------------ MODULE BfteCore ------------------------------
EXTENDS Quorums, Sequences

\* Immutable object IDs determine committee, payload, round and parent.
CONSTANTS Blocks, MaxRound, Anchor, Round(_), Parent(_), Leader(_),
          Dummy(_), Final(_)
VARIABLES db, released, previous
core == <<db, released, previous>>

Peers == 0..3
Faulty == {1}
Honest == Peers \ Faulty
N == Cardinality(Peers)
Quorum == Threshold(Peers)
Base == IF Anchor = <<>> THEN 0 ELSE 1
Rounds == Base..MaxRound
Real == Blocks \ {Anchor[i] : i \in DOMAIN Anchor}
Dummies == {Dummy(r) : r \in Rounds}
Finals == {Final(r) : r \in Rounds}
Objects == Real \cup Dummies \cup Finals
Facts == Peers \X Objects
ASSUME /\ Anchor = <<>> \/ Anchor = <<"G0">>
       /\ \A b \in Real : Round(b) \in Rounds
       /\ \A r \in Rounds : /\ Leader(r) \in Peers
                             /\ Round(Dummy(r)) = r /\ Round(Final(r)) = r
       /\ Cardinality(Objects) = Cardinality(Real) + 2 * Cardinality(Rounds)

Items(c) == {c[i] : i \in DOMAIN c}
Tip(c) == IF c = <<>> THEN "-" ELSE c[Len(c)]
Boundary(c) == IF c = <<>> THEN 0 ELSE Round(Tip(c)) + 1
Prefix(c,d) == Len(c) <= Len(d) /\ c = SubSeq(d,1,Len(c))
Signers(v,b) == Voters(Peers,v,b)
QC(v,b) == Certified(Peers,v,b)
Signed(i,v) == {b \in Objects : <<i,b>> \in v}
At(bs,r) == {b \in bs : Round(b) = r}
Pins == Items(Anchor)

Empty == [round |-> Base, proposals |-> {}, votes |-> {},
          chain |-> Anchor, archive |-> Pins, payloads |-> Pins,
          proofs |-> {}, dummy |-> {}, auth |-> {}, signed |-> {},
          evidence |-> {}, certs |-> {}, output |-> Anchor, processed |-> Base]
Init == /\ db = [p \in Honest |-> Empty]
        /\ previous = [p \in Honest |-> Anchor]
        /\ released = {}

\* Only successful transactions change durable state. Keep a one-step
\* snapshot even for restart/replay; rejection is a stutter at this seam.
Commit(p,s) ==
    /\ previous' = [i \in Honest |-> db[i].output]
    /\ db' = [db EXCEPT ![p] = s]
    /\ UNCHANGED released

Release(p,b) ==
    /\ b \in Objects
    /\ IF p \in Faulty THEN TRUE ELSE b \in db[p].signed
    /\ released' = released \cup {<<p,b>>}
    /\ previous' = [i \in Honest |-> db[i].output]
    /\ UNCHANGED db

\* handle_finality_vote: highest locally available certified prefix.
Available(s,j) ==
    /\ Prefix(s.output,s.chain)
    /\ \A k \in (Len(s.output)+1)..j :
         LET b == s.chain[k]
             prior == SubSeq(s.chain,1,k-1)
         IN /\ b \in s.payloads
            /\ Parent(b) = Tip(prior) /\ Round(b) >= Boundary(prior)

Activate(s) ==
    LET candidates == {j \in DOMAIN s.chain :
                          /\ j > Len(s.output) /\ Round(s.chain[j]) \in s.certs
                          /\ Available(s,j)}
    IN IF candidates = {} THEN s
       ELSE LET j == CHOOSE k \in candidates : \A n \in candidates : n <= k
            IN [s EXCEPT !.output = SubSeq(s.chain,1,j)]

Archive(s,c,v) ==
    [s EXCEPT !.chain = c, !.archive = @ \cup Items(c),
              !.payloads = @ \cup Items(c), !.proofs = @ \cup v]

AuthNotTimedOut(s,r) == r \notin s.dummy

\* finish_round: future votes aren't accepted, so a multi-round finish
\* jumps directly past the imported tip. Authorize only the start round.
Finish(s) ==
    LET r == s.round
        done == Boundary(s.chain)
        eligible == /\ done > r /\ At(Items(s.chain),r) # {}
                    /\ AuthNotTimedOut(s,r)
                    /\ r >= Boundary(s.output)
        next == IF done > r THEN done
                ELSE IF r \in Rounds /\ QC(s.votes,Dummy(r)) THEN r+1 ELSE r
    IN Activate([s EXCEPT !.round = next,
                          !.auth = IF eligible THEN @ \cup {r} ELSE @])

\* handle_vote: a proposal is also the leader's ordinary vote. The local
\* driver signs only its accepted proposal (or proposes as leader).
Vote(p,i,b,proposal) ==
    LET s == db[p]
        r == s.round
        ordinary == b \in Real
        props == At(s.proposals,r)
        local == i = p
        v == s.votes \cup {<<i,b>>}
        t == [s EXCEPT !.votes = v,
                       !.proposals = IF proposal THEN @ \cup {b} ELSE @,
                       !.payloads = IF proposal THEN @ \cup {b} ELSE @,
                       !.signed = IF local THEN @ \cup {b} ELSE @,
                       !.dummy = IF local /\ ~ordinary THEN @ \cup {r} ELSE @]
        win == {x \in At(t.proposals,r) : QC(v,x)}
    IN /\ r \in Rounds /\ Round(b) = r
       /\ local \/ <<i,b>> \in released
       /\ proposal => ordinary /\ i = Leader(r) /\ Parent(b) = Tip(s.chain)
       /\ IF ordinary
          THEN /\ props \subseteq {b}
               /\ local => proposal \/ b \in props
               /\ At(Signed(i,s.votes) \cap Real,r) \subseteq {b}
          ELSE /\ b = Dummy(r)
               /\ local => r \notin s.auth /\ r >= Boundary(s.output)
       /\ IF win = {} THEN Commit(p,Finish(t))
          ELSE LET x == CHOOSE y \in win : TRUE
               IN /\ Parent(x) = Tip(s.chain)
                  /\ Commit(p,Finish(Archive(t,Append(s.chain,x),
                                        v \cap (Peers \X {x}))))

\* handle_notarized_block: direct extension or replacement of one tip.
ImportQC(p,b,signers) ==
    LET s == db[p]
        c == s.chain
        v == signers \X {b}
        keep == Parent(b) = Tip(c)
        base == IF keep THEN c ELSE SubSeq(c,1,Len(c)-1)
    IN /\ b \in Real /\ v \subseteq released /\ QC(v,b)
       /\ Round(b) >= Boundary(c)
       /\ keep \/ Len(c) > Len(s.output)
       /\ Parent(b) = Tip(base)
       /\ Commit(p,Finish(Archive(s,Append(base,b),v)))

ImportDummy(p,r,signers) ==
    LET s == db[p]
        v == signers \X {Dummy(r)}
    IN /\ r = s.round /\ r \in Rounds
       /\ v \subseteq released /\ QC(v,Dummy(r))
       /\ Commit(p,Finish([s EXCEPT !.votes = @ \cup v]))

Evidence(s,r,v) ==
    LET e == s.evidence \cup v
    IN Activate([s EXCEPT !.evidence = e,
                          !.certs = IF QC(e,Final(r)) THEN @ \cup {r} ELSE @])

SignFinal(p,r) ==
    LET s == db[p]
    IN /\ r \in s.auth
       /\ r >= Boundary(s.output) /\ r \notin s.certs
       /\ <<p,Final(r)>> \notin s.evidence
       /\ Commit(p,Evidence([s EXCEPT !.signed = @ \cup {Final(r)}],
                            r,{<<p,Final(r)>>}))

ReceiveFinal(p,r,signers) ==
    LET v == signers \X {Final(r)}
    IN /\ r \in Rounds /\ v \subseteq released
       /\ Cardinality(signers) = 1 \/ QC(v,Final(r))
       /\ Commit(p,Evidence(db[p],r,v))

\* Inline Sequences!SelectSeq's prefix table (TLC 1.8.0). TLAPM
\* treats the built-in as opaque; the recurrence is needed for Retention.
Higher(c,r) ==
    LET F[i \in 0..Len(c)] ==
            IF i = 0 THEN <<>>
            ELSE IF Round(c[i]) > r THEN Append(F[i-1],c[i]) ELSE F[i-1]
    IN F

\* Supplied suffixes are sequences, not paths by construction. Each
\* carries symbolic notarizations with opaque, ID-matched payloads.
InstallHistory(p,h,v,tentative) ==
    LET s == db[p]
        c == s.output \o h
        target == Round(Tip(h))
        tail == Higher(s.chain,target)[Len(s.chain)]
        keep == tail # <<>> /\ Parent(tail[1]) = Tip(h)
        next == IF keep THEN c \o tail ELSE c
    IN /\ h # <<>> /\ Items(h) \subseteq Real
       /\ IF tentative THEN target >= Boundary(s.chain) ELSE target \in s.certs
       /\ v \subseteq released \cap (Peers \X Items(h))
       /\ \A j \in DOMAIN h :
             LET b == h[j]
                 before == s.output \o SubSeq(h,1,j-1)
             IN /\ QC(v,b) /\ Round(b) >= Boundary(before)
                /\ Parent(b) = Tip(before)
       /\ Commit(p,Finish(Archive(s,next,v)))

Install(p,h,v) == InstallHistory(p,h,v,FALSE)

Process(p) ==
    LET s == db[p]
        pending == {b \in Items(s.output) : Round(b) >= s.processed}
    IN /\ pending # {}
       /\ \E b \in pending :
            /\ \A x \in pending : Round(b) <= Round(x)
            /\ Commit(p,[s EXCEPT !.processed = Round(b)+1])

Reopen(p) == Commit(p,db[p])

TypeOK ==
    /\ released \subseteq Facts /\ DOMAIN db = Honest
    /\ \A p \in Honest :
         LET s == db[p]
         IN /\ s.round \in Base..(MaxRound+1)
            /\ s.proposals \subseteq Real /\ s.votes \subseteq Peers \X (Real \cup Dummies)
            /\ s.chain \in Seq(Blocks) /\ s.output \in Seq(Blocks)
            /\ s.archive \subseteq Blocks /\ s.payloads \subseteq Blocks
            /\ s.proofs \subseteq Peers \X Real
            /\ s.dummy \subseteq Rounds /\ s.auth \subseteq Rounds
            /\ s.signed \subseteq Objects /\ s.evidence \subseteq Peers \X Finals
            /\ s.certs \subseteq Rounds /\ s.processed \in Base..(MaxRound+1)

OneChoice == \A p \in Honest, r \in Rounds :
                /\ Cardinality(At(db[p].signed \cap Real,r)) <= 1
                /\ Cardinality(At(db[p].proposals,r)) <= 1

DummyExclusion == \A p \in Honest, r \in Rounds :
    LET s == db[p]
        facts == s.signed \cup Signed(p,released)
    IN (r \in s.dummy \/ Dummy(r) \in facts) =>
           r \notin s.auth /\ Final(r) \notin facts

Provenance == \A p \in Honest :
    LET s == db[p]
    IN /\ Signed(p,released) \subseteq s.signed
       /\ (s.votes \cup s.proofs \cup s.evidence)
            \subseteq released \cup ({p} \X s.signed)
       /\ s.signed \cap Real \subseteq s.proposals
       /\ \A r \in Rounds :
            /\ Final(r) \in s.signed => r \in s.auth
            /\ Dummy(r) \in s.signed => r \in s.dummy
            /\ r \in s.auth => r < s.round /\ At(s.archive,r) # {}
            /\ r \in s.certs => QC(s.evidence,Final(r))
       /\ \A b \in s.archive \ Pins : QC(s.proofs,b)

\* Include even locally signed but not yet released facts.
Possible == released \cup UNION {{p} \X db[p].signed : p \in Honest}
LocalSigning == \A r \in Rounds :
    /\ SingleChoice(Peers,Faulty,Possible,At(Real,r))
    /\ Exclusive(Peers,Faulty,Possible,Dummy(r),Final(r))
UniqueQC == \A r \in Rounds : Unique(Peers,Possible,At(Real,r))
NoDualQC == \A r \in Rounds : NoDual(Peers,Possible,Dummy(r),Final(r))

\* A later vote may use a proposal accepted before a tip change.
\* Check its original parent and skipped rounds, not today's tip.
Justified(b) ==
    LET a == Parent(b)
        start == IF a = Tip(Anchor) THEN Base ELSE Round(a)+1
    IN /\ a = Tip(Anchor) \/ (a \in Real /\ QC(Possible,a))
       /\ start <= Round(b)
       /\ \A r \in Rounds : start <= r /\ r < Round(b) => QC(Possible,Dummy(r))

GapEvidence == \A p \in Honest :
    LET s == db[p]
    IN /\ Boundary(s.chain) <= s.round
       /\ \A r \in Rounds :
            r < s.round /\ At(Items(s.chain),r) = {} => QC(Possible,Dummy(r))
       /\ \A b \in s.proposals : Justified(b)

CertifiedOutput == \A p \in Honest :
    LET s == db[p]
        c == s.output
    IN /\ Prefix(Anchor,c)
       /\ c = Anchor \/ Round(Tip(c)) \in s.certs
       /\ \A j \in DOMAIN c :
            LET b == c[j]
            IN /\ b \in s.payloads /\ b \in s.archive
               /\ b \in Pins \/ QC(s.proofs,b)
               /\ IF j = 1 THEN Parent(b) = "-"
                  ELSE Parent(b) = c[j-1] /\ Round(c[j-1]) < Round(b)

Agreement == \A p,q \in Honest :
    Prefix(db[p].output,db[q].output) \/ Prefix(db[q].output,db[p].output)
AppendOnly == \A p \in Honest :
    /\ Prefix(previous[p],db[p].output)
    /\ Prefix(db[p].output,db[p].chain)
    /\ db[p].processed <= Boundary(db[p].output)
=============================================================================
