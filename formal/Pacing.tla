------------------------------- MODULE Pacing -------------------------------
EXTENDS Schedule
CONSTANTS Scenario, Horizon
VARIABLES pc, event, armed, elapsed, ack, silent
vars == <<core,pc,event,armed,elapsed,ack,silent>>

Locked == Scenario = "locked"
CatchUp == Scenario = "catch-up"
Full == Locked \/ CatchUp
DummyOnly == Scenario = "dummy"
Rotate == Scenario \in {"include","rotate","params","leader-dummy"}
ASSUME /\ Horizon = 4 /\ MaxRound = 6
       /\ Full \/ DummyOnly \/ Rotate \/
          Scenario \in {"module","idle","transaction"}

Genesis == <<"G0">>
\* One opaque payload per round in each run. Only the include run
\* puts A's module item in round 3. W5 and W6 are available successors.
Chain == <<"X1","X2",IF Scenario = "include" THEN "Item3" ELSE "X3","X4","W5","W6">>
DomainBlocks == Items(Chain) \cup Items(Genesis)
DummyBlock(r) == <<"D1","D2","D3","D4","D5","D6">>[r]
Fin(r) == <<"F1","F2","F3","F4","F5","F6">>[r]
Height(b) == IF b = "G0" THEN 0 ELSE CHOOSE r \in 1..6 :
                  b \in {Chain[r],DummyBlock(r),Fin(r)}
Prev(b) == IF b = "G0" THEN "-"
           ELSE IF Height(b) = 1 \/ (~Full /\ Height(b) <= 5) THEN "G0"
           ELSE Chain[Height(b)-1]

\* ctx::is_round_authenticated vs run_consensus_round_inner's ack watch.
Authenticated(p,r) == r < db[p].processed + Horizon
Running(p) == db[p].round < ack[p] + Horizon
Fresh(p) == ack[p] = Boundary(db[p].output)
Modules(p) ==
    /\ Fresh(p)
    /\ CASE Scenario = "module" -> p = A
         [] DummyOnly \/ Scenario = "include" -> p \in {A,B}
         [] Scenario = "rotate" -> p \in {B,C}
         [] OTHER -> FALSE
Transaction(p) == (Full /\ p = B /\ db[p].round = 5)
                  \/ (p = A /\ (Full \/ Scenario = "transaction"))
\* Common pending parameter update (unchanged committee). A ready
\* transaction wins before wait_for_round_demand checks the schedule.
Params(p) == (Full \/ Scenario = "params") /\ db[p].round < Round("G0") + N + Horizon
Mismatch(p) == db[p].round > Boundary(db[p].chain)
Reasons(p) ==
    UNION {IF yes THEN {name} ELSE {} :
        <<name,yes>> \in {<<"module",Modules(p)>>,<<"transaction",Transaction(p)>>,
                          <<"params",~Transaction(p) /\ Params(p)>>,
                          <<"mismatch",Mismatch(p)>>}}
Demand(p) == Reasons(p) # {}

\* finish_round::check_round_end and run_consensus_round_spawn_timeout_vote_tasks.
\* No BFTE_FORCE_TIMEOUT. A presigned packet isn't released until expiry.
Triggers(p) ==
    LET s == db[p]
        r == s.round
        voters == Signers(s.votes,Dummy(r))
    IN Reasons(p) \cup UNION {IF yes THEN {name} ELSE {} :
        <<name,yes>> \in {<<"proposal",At(s.proposals,r) # {}>>,
                          <<"leader",Leader(r) \in voters>>,
                          <<"many",Cardinality(voters) > N - Quorum>>}}
CanArm(p) == Running(p) /\ db[p].round \notin db[p].dummy /\ Triggers(p) # {}
\* Local virtual time in base timeouts (get_current_round_timeout).
Delay(p) ==
    LET r == db[p].round
        base == Boundary(db[p].output) + N
    IN IF r <= base THEN 1 ELSE 2^(r-base)

Mark(k,p,r) == <<Op(k,p,p,Chain[r])>>
Expire(p,r) == Mark("arm",p,r) \o Mark("expire",p,r) \o Timeout(p,r)
GST == Mark("gst",A,1)
Probe == Mark("probe",B,5)
\* Delay ordinary proposal packets past rotation; leaders can still
\* propose in 3 and 4. The third peer wakes on two nonleader dummies
\* in round 1. After that, mismatch also wakes idle peers.
Skip(r,x,y,z) ==
    LET d == Dummy(r)
        l == Leader(r)
    IN (IF l = D THEN <<>> ELSE Local("proposal",l,Chain[r]))
       \o Expire(x,r) \o Expire(y,r)
       \o Send(x,z,d) \o Send(y,z,d) \o Expire(z,r)
       \o Send(y,x,d) \o Send(z,x,d) \o Send(x,y,d) \o Send(z,y,d)
Pair == IF Scenario = "rotate" THEN Skip(1,B,C,A) \o Skip(2,B,C,A)
        ELSE Skip(1,A,B,C) \o Skip(2,A,B,C)

\* D helps only with ordinary votes. A and C retain the complete archive.
\* B is either already locked by a dummy when importing each QC, or
\* partitioned until GST, with no local votes at all.
Notarize(r) ==
    LET b == Chain[r]
        start == CASE r <= 2 -> Byz(b) \o Send(D,A,b) \o Send(D,C,b)
                                  \o Local("vote",A,b) \o Local("vote",C,b)
                   [] r = 3 -> Local("proposal",A,b) \o Send(A,C,b)
                               \o Local("vote",C,b) \o Byz(b)
                   [] OTHER -> Local("proposal",C,b) \o Send(C,A,b)
                               \o Local("vote",A,b) \o Byz(b)
        finish == IF r <= 2 THEN Send(A,C,b) \o Send(C,A,b)
                  ELSE Send(D,A,b) \o Send(D,C,b)
                       \o (IF r = 3 THEN Send(C,A,b) ELSE Send(A,C,b))
    IN start
       \o (IF Locked THEN Send(Leader(r),B,b) \o Local("vote",B,b)
                          \o Expire(B,r) ELSE <<>>)
       \o finish \o Sign(A,r) \o Sign(C,r)
       \o (IF Locked THEN Pull(A,B,b) ELSE <<>>)

Finalize(r) ==
    LET f == Final(r)
    IN Send(B,A,f) \o Send(C,A,f) \o Send(A,B,f)
       \o Send(C,B,f) \o Send(A,C,f) \o Send(B,C,f)
       \o Mark("process",A,r) \o Mark("process",B,r) \o Mark("process",C,r)
       \o Mark("ack",A,r) \o Mark("ack",B,r) \o Mark("ack",C,r)
Recover(r) == Pull(A,B,Chain[r]) \o Sign(B,r) \o Finalize(r)
Success(r,l,x,y) ==
    LET b == Chain[r]
    IN Local("proposal",l,b) \o Send(l,x,b) \o Send(l,y,b)
       \o Local("vote",x,b) \o Local("vote",y,b)
       \o Send(x,l,b) \o Send(y,l,b) \o Send(x,y,b) \o Send(y,x,b)
       \o Sign(l,r) \o Sign(x,r) \o Sign(y,r) \o Finalize(r)
Steps ==
    CASE Full -> Notarize(1) \o Notarize(2) \o Notarize(3) \o Notarize(4) \o GST
                 \o (IF Locked THEN Probe ELSE Recover(1) \o Recover(2)
                       \o Recover(3) \o Recover(4) \o Success(5,B,A,C))
      [] DummyOnly -> Pair \o Skip(3,A,B,C) \o Skip(4,A,B,C) \o GST \o Probe
      [] Scenario \in {"module","transaction"} -> GST \o Expire(A,1) \o Send(A,B,"D1") \o Send(A,C,"D1")
      [] Scenario = "leader-dummy" ->
            Byz("D1") \o Send(D,A,"D1") \o Send(D,B,"D1") \o Send(D,C,"D1")
            \o GST \o Expire(A,1)
            \o Send(A,B,"D1") \o Send(A,C,"D1") \o Expire(B,1) \o Expire(C,1)
            \o Send(B,A,"D1") \o Skip(2,A,B,C) \o Success(3,A,B,C)
      [] Rotate -> GST \o Pair \o Success(3,A,B,C)
      [] OTHER -> GST

Action(e) ==
    LET k == e.action
        p == e.dst
        i == e.src
        b == e.block
        r == Round(b)
    IN /\ silent => i # D
       /\ CASE k = "gst" -> UNCHANGED core
            [] k = "probe" ->
                /\ r = db[p].round /\ ~Authenticated(p,r)
                /\ UNCHANGED core
            [] k = "process" -> Process(p)
            [] k = "ack" -> UNCHANGED core
            [] k = "release" -> Release(i,b)
            [] k = "sign" -> SignFinal(p,r)
            [] k = "pull" -> /\ Authenticated(p,r) /\ b \in db[i].archive
                             /\ ImportQC(p,b,Signers(db[i].proofs,b))
            [] b \in Finals -> Authenticated(p,r) /\ ReceiveFinal(p,r,{i})
            [] OTHER ->
                /\ Running(p) /\ Authenticated(p,r) /\ r = db[p].round
                /\ CASE k = "arm" -> CanArm(p) /\ armed[p] = 0 /\ UNCHANGED core
                     [] k = "expire" -> armed[p] > 0 /\ UNCHANGED core
                     [] OTHER ->
                        /\ k = "proposal" => Demand(p) /\ r \notin db[p].dummy
                        /\ k = "vote" /\ b = Dummy(r) => armed[p] = 0 /\ event.action = "expire" /\ event.peer = p
                        /\ Vote(p,i,b,i = Leader(r) /\ b \in Real)

Start == /\ Init /\ pc = 0 /\ silent = FALSE /\ event = [action |-> "anchor"]
         /\ armed = [p \in Honest |-> 0] /\ elapsed = armed
         /\ ack = [p \in Honest |-> Base]
Next ==
    IF pc = Len(Steps) THEN UNCHANGED vars
    ELSE LET e == Steps[pc+1]
             p == e.dst
             k == e.action
         IN /\ Action(e) /\ pc' = pc+1 /\ silent' = (silent \/ k = "gst")
            /\ event' = [action |-> k, peer |-> p, block |-> e.block,
                         demand |-> [i \in Honest |-> Reasons(i)],
                         triggers |-> IF k = "arm" THEN Triggers(p) ELSE {},
                         result |-> IF k = "probe" THEN "UnauthenticatedRound" ELSE "ok"]
            /\ armed' = CASE k = "arm" -> [armed EXCEPT ![p] = Delay(p)]
                          [] k = "expire" -> [armed EXCEPT ![p] = 0]
                          [] OTHER -> armed
            /\ elapsed' = IF k = "expire" THEN [elapsed EXCEPT ![p] = @ + armed[p]]
                          ELSE elapsed
            /\ ack' = IF k = "ack" THEN [ack EXCEPT ![p] = db[p].processed] ELSE ack

\* At saturation, upper-bound all retryable evidence, including every
\* signature already committed or still authorized. No D response needed
\* for the bound. No peer can start a new proposal or release a new timeout.
Upper == Possible \cup UNION {{p} \X {Final(r) : r \in db[p].auth} : p \in Honest}
Retry(p) ==
    \/ Process(p)
    \/ ImportDummy(p,db[p].round,Signers(Upper,Dummy(db[p].round)))
    \/ \E i \in Honest, b \in Real :
        /\ b \in db[i].archive
        /\ ImportQC(p,b,Signers(db[i].proofs,b))
Closed ==
    /\ silent /\ \A r \in Rounds : ~QC(Upper,Final(r))
    /\ \A p \in Honest :
         LET s == db[p]
             r == s.round
         IN /\ ~ENABLED Retry(p)
            /\ s.output = Anchor /\ ack[p] = s.processed /\ Fresh(p)
            /\ armed[p] = 0 /\ ~CanArm(p)
            /\ Running(p) => Leader(r) = D
            /\ ~Running(p) => ~Authenticated(p,r)
            /\ At(s.proposals,r) = {}
            /\ ~QC(Upper,Dummy(r))
            /\ \A b \in Real :
                /\ QC(Upper,b) => Round(b) < Boundary(s.chain)
                /\ Round(b) = r => Signers(Upper,b) = {}
Done == pc = Len(Steps)
NoHorizon == ~(Done /\ (Locked \/ DummyOnly) /\ Closed /\ \A p \in Honest :
    db[p].round = Base + Horizon /\ Demand(B) /\ Leader(db[p].round) = B)
NoSilence == ~(Done /\ ~Full /\ ~DummyOnly /\ ~Rotate /\ Closed)
NoRecovery == ~(Done /\ (CatchUp \/ Rotate) /\ \A p \in Honest :
    LET r == IF CatchUp THEN 5 ELSE 3
    IN db[p].round = r+1 /\ Tip(db[p].output) = Chain[r] /\ ack[p] = r+1)
=============================================================================
