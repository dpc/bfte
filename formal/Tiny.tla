-------------------------------- MODULE Tiny --------------------------------
EXTENDS ProofDomain

\* Witness the proof premises at both anchor settings.
ASSUME Committee(Peers,Faulty) /\ Model /\ Pinned /\ RootLink

CONSTANT Bootstrap
VARIABLES scenario, pc

TinyAnchor == IF Bootstrap THEN <<>> ELSE <<"G0">>
TinyBlocks == {"G0","X1","Y1","X2","Y2"}
TinyLeader(r) == <<3,1,1>>[r+1]
TinyDummy(r) == <<"D0","D1","D2">>[r+1]
TinyFinal(r) == <<"F0","F1","F2">>[r+1]
TinyRound(b) == CASE b \in {"G0","D0","F0"} -> 0
                  [] b \in {"X1","Y1","D1","F1"} -> 1
                  [] OTHER -> 2
TinyParent(b) == CASE b = "G0" -> "-"
                   [] b \in {"X1","Y1"} -> "G0"
                   [] b = "X2" -> "X1"
                   [] OTHER -> "Y1"

Q == {0,1,2}
Siblings == {"X1","Y1"}
Pass == UNCHANGED core
Optional(action) == action \/ Pass

\* A bounded delivery scheduler, not an unconstrained network. Each peer
\* independently sees X or Y, votes, and may also time out. Deliver a
\* matching third signature if available, or a dummy QC, or neither.
Choice(p) == CHOOSE b \in Siblings : b \in db[p].proposals
Complete(p) ==
    \/ \E i \in Honest \ {p} : Vote(p,i,Choice(p),FALSE)
    \/ ImportDummy(p,1,Signers(released,"D1"))
Split ==
    CASE pc = 1 -> Release(1,"X1")
      [] pc = 2 -> Release(1,"Y1")
      [] pc = 3 -> Release(1,"D1")
      [] pc = 4 -> Release(1,"F1")
      [] pc \in 5..19 ->
         (LET p == <<0,2,3>>[1 + ((pc-5) \div 5)]
         IN CASE pc % 5 = 0 -> \E b \in Siblings : Vote(p,1,b,TRUE)
              [] pc % 5 = 1 -> Vote(p,p,Choice(p),FALSE)
              [] pc % 5 = 2 -> Release(p,Choice(p))
              [] pc % 5 = 3 -> Optional(Vote(p,p,"D1",FALSE))
              [] pc % 5 = 4 -> IF db[p].dummy = {} THEN Pass ELSE Release(p,"D1"))
      [] pc \in 20..22 -> Optional(Complete(<<0,2,3>>[pc-19]))
      [] pc \in 23..28 ->
         (LET actor == <<0,2,3>>[1 + ((pc-23) \div 2)]
         IN IF db[actor].auth = {} THEN Pass
            ELSE IF pc % 2 = 1 THEN SignFinal(actor,1) ELSE Release(actor,"F1"))
      [] pc \in 29..31 ->
         IF QC(released,"F1")
         THEN ReceiveFinal(<<0,2,3>>[pc-28],1,Signers(released,"F1"))
         ELSE Pass

\* Q builds two notarizations while peer 3 receives neither. No finality
\* votes are signed for the parent. Deliver the child certificate first.
Build(b,k) ==
    CASE k = 1 -> Release(1,b)
      [] k = 2 -> Vote(0,1,b,TRUE)
      [] k = 3 -> Vote(2,1,b,TRUE)
      [] k = 4 -> Vote(0,0,b,FALSE)
      [] k = 5 -> Vote(2,2,b,FALSE)
      [] k = 6 -> Release(0,b)
      [] k = 7 -> Release(2,b)
      [] k = 8 -> Vote(0,2,b,FALSE)
      [] k = 9 -> ImportQC(2,b,Q)

\* Model-only robustness probe, not a Rust API transition. Present the
\* activation seam with a staged, notarized child alone. Refusal discards
\* the stage; a broken activation exposes the offending output and proof.
Probe(child) ==
    LET s == db[3]
        v == Q \X {child}
        candidate == Archive(s,Append(s.output,child),v)
        result == Activate(candidate)
    IN /\ Round(child) \in s.certs /\ v \subseteq released /\ QC(v,child)
       /\ IF result.output = s.output THEN Pass ELSE Commit(3,result)

History ==
    LET x == IF scenario = "history-X" THEN "X1" ELSE "Y1"
        y == IF scenario = "history-X" THEN "X2" ELSE "Y2"
    IN CASE pc <= 9 -> Build(x,pc)
         [] pc \in 10..18 -> Build(y,pc-9)
         [] pc = 19 -> SignFinal(0,2)
         [] pc = 20 -> SignFinal(2,2)
         [] pc = 21 -> Release(0,"F2")
         [] pc = 22 -> Release(2,"F2")
         [] pc = 23 -> Release(1,"F2")
         [] pc = 24 -> ReceiveFinal(3,2,Q)
         [] pc = 25 -> Probe(y)
         [] pc = 26 -> \E h \in {<<y>>,<<x,y>>,<<"Y1",y>>,<<"X1",y>>} :
                           Install(3,h,Q \X Items(h))
         [] pc = 27 -> Reopen(3)
         [] pc = 28 -> ReceiveFinal(3,2,Q)
         [] pc = 29 -> Process(3)
         [] pc = 30 -> Process(3)

Genesis ==
    CASE pc = 1 -> Vote(3,3,"G0",TRUE)
      [] pc = 2 -> Release(3,"G0")
      [] pc = 3 -> Vote(0,3,"G0",TRUE)
      [] pc = 4 -> Vote(0,0,"G0",FALSE)
      [] pc = 5 -> Release(0,"G0")
      [] pc = 6 -> Release(1,"G0")
      [] pc = 7 -> Vote(0,1,"G0",FALSE)
      [] pc = 8 -> ImportQC(3,"G0",{0,1,3})
      [] pc = 9 -> SignFinal(0,0)
      [] pc = 10 -> SignFinal(3,0)
      [] pc = 11 -> Release(0,"F0")
      [] pc = 12 -> Release(3,"F0")
      [] pc = 13 -> Release(1,"F0")
      [] pc = 14 -> ReceiveFinal(0,0,{1})
      [] pc = 15 -> ReceiveFinal(0,0,{3})
      [] pc = 16 -> Process(0)

Start == /\ Init /\ pc = 1
         /\ scenario \in IF Bootstrap THEN {"genesis"}
                          ELSE {"split","history-X","history-Y"}
End == CASE scenario = "genesis" -> 16 [] scenario = "split" -> 31 [] OTHER -> 30
Next == IF pc > End THEN UNCHANGED <<core,pc,scenario>>
        ELSE /\ pc' = pc+1 /\ UNCHANGED scenario
             /\ CASE scenario = "genesis" -> Genesis
                  [] scenario = "split" -> Split
                  [] OTHER -> History

\* Negated reachability targets, checked individually.
NoMixed == ~(\E p \in Honest : 1 \in db[p].dummy /\ db[p].signed \cap Siblings # {})
NoSplit == ~(\E p,q \in Honest : "X1" \in db[p].proposals /\ "Y1" \in db[q].proposals)
NoFinal == ~(scenario \in {"split","genesis"} /\ \E p \in Honest : db[p].output # Anchor)
NoInstall == ~(scenario \in {"history-X","history-Y"} /\ pc = 27 /\ Len(db[3].output) = 3)
NoReplay == ~(scenario \in {"history-X","history-Y"} /\ pc = 31 /\ db[3].processed = 3)
=============================================================================
