-------------------------------- MODULE Fork --------------------------------
EXTENDS BfteCore
CONSTANTS Policy, Horizon
VARIABLES pc, event, observations
A == 0
D == 1
B == 2
C == 3
Leaders == <<3,1,1,0,3,2,2,3>>
ForkLeader(r) == Leaders[r+1]
ForkAnchor == <<"G0">>
Chain == <<"X1","Y2","X3","Y4","W5","W6","W7">>
ForkBlocks == {"G0"} \cup Items(Chain)
ForkDummy(r) == <<"D1","D2","D3","D4","D5","D6","D7">>[r]
ForkFinal(r) == <<"F1","F2","F3","F4","F5","F6","F7">>[r]
ForkRound(b) == IF b = "G0" THEN 0 ELSE CHOOSE r \in 1..7 :
                  b \in {Chain[r],ForkDummy(r),ForkFinal(r)}
ForkParent(b) == IF b \notin Items(Chain) THEN "-"
                 ELSE <<"G0","G0","X1","Y2","Y4","W5","W6">>[ForkRound(b)]
ASSUME /\ Horizon >= 8 /\ MaxRound = 7
       /\ Policy \in {"baseline","fixed","certificate"}

\* A trace instruction is an input, never a post-state.
Op(k,i,p,b) == [action |-> k, src |-> i, dst |-> p, block |-> b]
Local(k,p,b) == <<Op(k,p,p,b),Op("release",p,p,b)>>
Byz(b) == <<Op("release",D,D,b)>>
Send(i,p,b) == <<Op("send",i,p,b)>>
Timeout(p,r) == Local("vote",p,Dummy(r))
Sign(p,r) == Local("sign",p,Final(r))
Pull(i,p,b) == <<Op("pull",i,p,b)>>

Alternate(r,w,o) ==
    LET b == Chain[r]
        l == Leader(r)
        d == Dummy(r)
    IN (IF l = D THEN Byz(b) \o Send(D,w,b) ELSE Local("proposal",l,b))
       \o Send(l,B,b)
       \o (IF l = D THEN Local("vote",w,b) ELSE Byz(b))
       \o Local("vote",B,b) \o Send(B,w,b)
       \o (IF l = D THEN <<>> ELSE Send(D,w,b))
       \o Sign(w,r)
       \o (IF r = 4 THEN Send(D,B,b) \o Sign(B,r)
           ELSE Timeout(B,r) \o Byz(d) \o Send(B,o,d) \o Send(D,o,d)
                \o Timeout(o,r) \o Send(o,B,d) \o Send(D,B,d))

PrefixSteps ==
    Alternate(1,A,C) \o Alternate(2,C,A) \o Pull(A,B,"X1")
    \o Alternate(3,A,C) \o Pull(C,B,"Y2") \o Alternate(4,C,A)
    \o (IF Policy = "certificate" THEN Byz("F4") \o Send(D,A,"F4") ELSE <<>>)
    \o <<Op("gst",B,B,"W5")>>

\* B has pending work. D and all undelivered standalone D packets are gone.
\* D's signatures in locally archived proofs remain usable.
Probes == Pull(B,A,"Y4") \o Pull(B,A,"Y2")
          \o <<Op("certified",B,A,"Y4")>> \o Timeout(A,4)
Recovery ==
    IF Policy = "certificate"
    THEN Send(B,A,"F4") \o Send(C,A,"F4") \o <<Op("certified",B,A,"Y4")>>
    ELSE IF Policy = "fixed"
         THEN <<Op("tentative",B,A,"Y4"),Op("tentative",B,A,"Y4"),
                Op("reopen",A,A,"Y4")>>
         ELSE <<>>

\* One reliable continuation. Every signature is committed before delivery.
Success(r,l,x,y) ==
    LET b == Chain[r]
        f == Final(r)
    IN Local("proposal",l,b) \o Send(l,x,b) \o Send(l,y,b)
       \o Local("vote",x,b) \o Local("vote",y,b)
       \o Send(x,l,b) \o Send(y,l,b) \o Send(x,y,b) \o Send(y,x,b)
       \o Sign(l,r) \o Sign(x,r) \o Sign(y,r)
       \o Send(x,l,f) \o Send(y,l,f) \o Send(l,x,f)
       \o Send(y,x,f) \o Send(l,y,f) \o Send(x,y,f)
       \o <<Op("ack",l,l,b),Op("ack",x,x,b),Op("ack",y,y,b)>>
Future == Success(5,B,A,C) \o Success(6,B,A,C) \o Success(7,C,A,B)
Saturate == Local("proposal",B,"W5") \o Send(B,C,"W5") \o Local("vote",C,"W5")
            \o Send(C,B,"W5") \o Timeout(B,5) \o Timeout(C,5)
            \o Send(B,C,"D5") \o Send(C,B,"D5")
Steps == PrefixSteps \o Probes \o Recovery
         \o (IF db[A].round < 5 THEN Saturate ELSE Future)

History == <<"Y2","Y4">>
Proofs(i,h) == db[i].proofs \cap (Peers \X Items(h))
CanExtend(s,b) ==
    LET c == s.chain
    IN Parent(b) = Tip(c) \/
       (Len(c) > Len(s.output) /\ Parent(b) = c[Len(c)-1])
Outcome(e) ==
    LET s == IF e.dst = D THEN Empty ELSE db[e.dst]
        b == e.block
        stale == Round(b) < Boundary(s.chain)
    IN CASE e.action = "pull" ->
               IF stale THEN "stale" ELSE IF CanExtend(s,b) THEN "ok" ELSE "wrong-parent"
         [] e.action = "certified" /\ Round(b) \notin s.certs -> "missing-certificate"
         [] e.action = "tentative" /\ stale -> "stale"
         [] OTHER -> "ok"

Apply(e) ==
    LET p == e.dst
        i == e.src
        b == e.block
        k == e.action
        r == Round(b)
    IN /\ IF p = D THEN TRUE ELSE r < db[p].processed + Horizon
       /\ pc >= Len(PrefixSteps) => i # D
       /\ CASE k = "gst" -> UNCHANGED core
            [] k = "release" -> Release(i,b)
            [] k = "sign" -> SignFinal(p,r)
            [] k = "reopen" -> Reopen(p)
            [] k = "ack" ->
                /\ b = Tip(db[p].output)
                /\ Commit(p,[db[p] EXCEPT !.processed = Boundary(db[p].output)])
            [] k = "pull" ->
                /\ b \in db[i].archive
                /\ IF Outcome(e) # "ok" THEN UNCHANGED core
                   ELSE ImportQC(p,b,Signers(db[i].proofs,b))
            [] k \in {"certified","tentative"} ->
                /\ Items(History) \subseteq db[i].archive
                /\ IF Outcome(e) # "ok" THEN UNCHANGED core
                   ELSE InstallHistory(p,History,Proofs(i,History),k = "tentative")
            [] b \in Finals -> ReceiveFinal(p,r,{i})
            [] OTHER -> Vote(p,i,b,k = "proposal" \/ (k = "send" /\ i = Leader(r) /\ b \in Real))

View(d,f) ==
    [j \in 1..3 |->
        LET p == <<A,B,C>>[j]
            s == d[p]
        IN [peer |-> p, round |-> s.round, chain |-> s.chain, output |-> s.output,
            processed |-> s.processed, released |-> Signed(p,f), certs |-> s.certs,
            updates |-> {r \in Rounds : Final(r) \in s.signed /\ r >= Boundary(s.output)}]]
Describe(e) ==
    LET b == e.block
    IN [step |-> pc+1, action |-> e.action, src |-> e.src, dst |-> e.dst,
        block |-> b, round |-> Round(b), parent |-> Parent(b),
        payload |-> IF b = "W5" THEN "work" ELSE IF b \in Real THEN "empty" ELSE "-",
        signers |-> CASE e.action \in {"pull","tentative","certified"} ->
                             Signers(db[e.src].proofs,b)
                      [] e.action \in {"ack","gst","reopen"} -> {}
                      [] OTHER -> {e.src},
        result |-> Outcome(e)]

Start == /\ Init /\ observations = View(db,released) /\ pc = 0 /\ event = [action |-> "anchor"]
Next ==
    IF pc = Len(Steps) THEN UNCHANGED <<core,pc,event,observations>>
    ELSE LET e == Steps[pc+1]
         IN /\ Apply(e) /\ pc' = pc+1
            /\ event' = Describe(e)
            /\ observations' = View(db',released')

\* Post-GST upper envelope. Give every recipient every old signature,
\* all authorized finality, and all current votes/timeouts irrespective of
\* delivery order. Check every way the projected round/chain/output could
\* first change. D never issues a fresh fact.
Upper == Possible \cup
    UNION {({p} \X ({Final(r) : r \in db[p].auth} \cup {Dummy(db[p].round)}
                    \cup {b \in At(Real,db[p].round) : Parent(b) = Tip(db[p].chain)}))
           : p \in Honest}
\* Also exercise the actual imports against every archived QC, including
\* the two-block staged retry. These checks can catch a disagreement
\* between the abstract envelope above and the core import guards.
Retry(p) ==
    \/ Process(p)
    \/ \E i \in Honest :
        \/ \E b \in db[i].archive \ Pins :
            ImportQC(p,b,Signers(db[i].proofs,b))
        \/ Install(p,History,Proofs(i,History))
    \/ ImportDummy(p,db[p].round,Signers(released,Dummy(db[p].round)))

Closed ==
    Policy = "baseline" /\ pc >= Len(PrefixSteps) =>
      /\ \A r \in Rounds : ~QC(Upper,Final(r))
      /\ \A p \in Honest :
          LET s == db[p]
          IN /\ s.output = Anchor /\ s.processed = Boundary(s.output)
             /\ s.round = IF p = A THEN 4 ELSE 5
             /\ ~ENABLED Retry(p)
             /\ ~QC(Upper,Dummy(s.round))
             /\ \A b \in Real :
                  QC(Upper,b) /\ Round(b) >= Boundary(s.chain) => ~CanExtend(s,b)
NoStall == ~(pc = Len(Steps) /\ Policy = "baseline" /\ Closed)
NoAdvance == ~(pc = Len(Steps) /\ \A p \in Honest :
                db[p].output = <<"G0","Y2","Y4","W5","W6","W7">> /\ db[p].processed = 8)
=============================================================================
