--------------------------- MODULE Adversarial ---------------------------
EXTENDS BfteCore, Json, TLC
CONSTANT TraceFile
VARIABLES pc, phase

Trace == JsonDeserialize(TraceFile)
Events == Trace.events
Names == Trace.header.parents
Bootstrap == <<>>
Adversary == {3}
DomainBlocks == {x[1] : x \in Items(Names)}
Prev(b) == (CHOOSE x \in Items(Names) : x[1] = b)[2]
Lead(r) == Trace.header.leaders[r+1]
DummyBlock(r) == "D" \o ToString(r)
Fin(r) == "F" \o ToString(r)
Heights == [b \in DomainBlocks \cup {DummyBlock(r) : r \in Rounds} \cup {Fin(r) : r \in Rounds}
            |-> CHOOSE r \in Rounds : b \in {"X" \o ToString(r), DummyBlock(r), Fin(r)}]
Height(b) == Heights[b]

View(s) == [round |-> s.round, chain |-> s.chain, output |-> s.output,
            processed |-> s.processed,
            updates |-> {r \in Rounds : Final(r) \in s.signed /\ r >= Boundary(s.output)
                                          /\ r \notin s.certs},
            certs |-> {<<r,Signers(s.evidence,Final(r))>> : r \in s.certs}]
Pending(p) == {r \in db[p].auth : ENABLED SignFinal(p,r)}
Proof(i,b,v) == b \in db[i].archive /\ v = Signers(db[i].proofs,b)
History(i,p,e) ==
    LET path == e.path
        h == [j \in DOMAIN path |-> path[j].block]
        v == UNION {Items(x.signers) \X {x.block} : x \in Items(path)}
    IN /\ e.block = Tip(h)
       /\ \A x \in Items(path) : Proof(i,x.block,Items(x.signers))
       /\ Install(p,h,v)

Apply(e) ==
    LET k == e.action
        p == e.dst
        i == e.src
        b == e.block
        v == Items(e.signers)
        r == IF k \in {"reopen","empty"} THEN 0 ELSE Round(b)
    IN /\ e.step = pc+1
       /\ e.result = CASE k = "probe" -> "UnauthenticatedRound"
                       [] k = "pull" /\ ~ENABLED ImportQC(p,b,v) -> "WrongParent"
                       [] OTHER -> "ok"
       /\ k \in {"proposal","vote","final"} => e.signers = <<i>>
       /\ k = "proposal" => i = Leader(r) /\ b \in Real
       /\ CASE p \in Faulty -> i = p /\ k \in {"proposal","vote"} /\ Release(i,b)
            [] k = "reopen" -> i = p /\ Reopen(p)
            [] k = "empty" ->
                  /\ i = p /\ Pending(p) = {}
                  /\ UNCHANGED core
            [] k = "probe" -> /\ r = db[p].round /\ b = Dummy(r)
                              /\ r >= db[p].processed + 32 /\ UNCHANGED core
            [] OTHER ->
               /\ r < db[p].processed + 32
               /\ CASE k = "pull" ->
                           /\ Proof(i,b,v)
                           /\ IF e.result = "ok" THEN ImportQC(p,b,v)
                              ELSE /\ Parent(b) \notin Items(db[p].chain) \cup {"-"}
                                   /\ UNCHANGED core
                    [] k = "install" -> History(i,p,e)
                    [] k = "certificate" ->
                           /\ b = Final(r) /\ r \in db[i].certs
                           /\ v = Signers(db[i].evidence,b)
                           /\ ReceiveFinal(p,r,v)
                    [] k = "final" -> /\ b = Final(r)
                                       /\ IF p = i THEN Pending(p) = {r} /\ SignFinal(p,r)
                                          ELSE ReceiveFinal(p,r,v)
                    [] k \in {"proposal","vote"} -> Vote(p,i,b,k = "proposal")

\* Separate the local commit from release. D's fabricated finality messages
\* are first visible on delivery. Drain automatic acknowledgements only
\* after activation, using the same Process action as the safety model.
Start == Init /\ pc = 0 /\ phase = "api"
Next ==
    IF pc = Len(Events) THEN UNCHANGED <<core,pc,phase>>
    ELSE LET e == Events[pc+1].event
             p == e.dst
             b == e.block
             i == e.src
         IN CASE phase = "api" ->
                  IF i \in Faulty /\ e.action = "final" /\ <<i,b>> \notin released
                  THEN Release(i,b) /\ UNCHANGED <<pc,phase>>
                  ELSE /\ Apply(e) /\ UNCHANGED pc
                       /\ phase' = IF p = i /\ p \in Honest /\ e.action \in {"proposal","vote","final"}
                                   THEN "release" ELSE "observe"
              [] phase = "release" ->
                  Release(i,b) /\ phase' = "observe" /\ UNCHANGED pc
              [] phase = "observe" /\ p \in Honest /\ db[p].processed < Boundary(db[p].output) ->
                  Process(p) /\ UNCHANGED <<pc,phase>>
              [] OTHER -> pc' = pc+1 /\ phase' = "api" /\ UNCHANGED core

Matches ==
    IF phase # "api" \/ pc = 0 THEN TRUE
    ELSE LET row == Events[pc]
             p == row.event.dst
         IN IF p \in Faulty THEN TRUE
            ELSE [row.observations EXCEPT !.updates = Items(@),
                                           !.certs = {<<x[1],Items(x[2])>> : x \in Items(@)}] = View(db[p])
NoComplete == ~(pc = Len(Events) /\ Matches)
=============================================================================
