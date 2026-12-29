---------------------------- MODULE Membership ----------------------------
EXTENDS Naturals, FiniteSets

\* python3 -B formal/membership.py
\* Two applications of the same activated history, arbitrary relative lag.
\* Assume finality supplies one block per round; no bridge or voting model.
\* Only four successful membership effects; other blocks have none.
\* One full committee per size n (members 1..n). Structural snapshot values
\* double as collision-free hash IDs; other header fields are fixed by source.
CONSTANTS Base, Smaller, Reserve, StoreReplacement
Delay == Base + 5
Pending == 2 * Delay - 1
End == Pending + 2
Peers == {1,2}
Source == <<0, Delay-1, Delay, Delay>>
Sizes == <<Smaller,6,7,8>>
Snap(r,a,n) == [source |-> r, activation |-> a, members |-> 1..n]
Initial == Snap(0,0,5)
Empty == [index |-> {Initial}, store |-> {Initial}, done |-> 0, frontier |-> 0]

\* done counts durably committed items. cursor is the volatile next item,
\* zero while down. Permit one process reopen between effects 3 and 4.
VARIABLES db, cursor, restarted
vars == <<db,cursor,restarted>>
Init ==
    /\ db = [p \in Peers |-> Empty]
    /\ cursor = [p \in Peers |-> 1]
    /\ restarted = FALSE

\* ctx.rs: lookup by the greatest activation not exceeding r.
Lookup(index,r) ==
    CHOOSE x \in index :
        /\ x.activation <= r
        /\ \A y \in index : y.activation <= r => y.activation <= x.activation

\* getters.rs: consensus_params_change_tx; ctx.rs: insert_consensus_params.
Apply(p) ==
    LET s == db[p]
        i == cursor[p]
        r == s.frontier
    IN  /\ i \in 1..4
        /\ Source[i] = r
        /\ LET last == Lookup(s.index,End)
               raw == r + Cardinality(Lookup(s.index,r).members) + Base
               a == IF ~Reserve \/ last.activation <= r THEN raw
                    ELSE IF last.source = r THEN last.activation
                    ELSE IF raw <= last.activation THEN last.activation+1 ELSE raw
               x == Snap(r,a,Sizes[i])
               keep == {y \in s.index : y.activation # a}
               stored == IF StoreReplacement \/ keep = s.index
                         THEN s.store \cup {x} ELSE s.store
           IN db' = [db EXCEPT ![p].store = stored,
                               ![p].index = keep \cup {x}, ![p].done = i]
        /\ cursor' = [cursor EXCEPT ![p] = i+1]
        /\ UNCHANGED restarted

FinishBlock(p) ==
    /\ db[p].frontier < End
    /\ \A i \in 1..4 : Source[i] <= db[p].frontier => i <= db[p].done
    /\ db' = [db EXCEPT ![p].frontier = @+1]
    /\ UNCHANGED <<cursor,restarted>>

Restart ==
    /\ db[1].done = 3
    /\ UNCHANGED db
    /\ IF cursor[1] = 0
       THEN /\ cursor' = [cursor EXCEPT ![1] = db[1].done+1]
            /\ restarted' = TRUE
       ELSE /\ ~restarted
            /\ cursor' = [cursor EXCEPT ![1] = 0]
            /\ UNCHANGED restarted

Complete == \A p \in Peers : db[p].frontier = End
Next ==
    \/ \E p \in Peers : cursor[p] # 0 /\ (Apply(p) \/ FinishBlock(p))
    \/ Restart
    \/ Complete /\ UNCHANGED vars

\* The initial record also has source 0; only positive activations are changes.
Changes(s) == {x \in s.index : x.activation > 0}
References == \A p \in Peers : db[p].index \subseteq db[p].store
AllSources ==
    \A p \in Peers : {x.source : x \in Changes(db[p])} =
                      {Source[i] : i \in 1..db[p].done}
Ordered ==
    \A p \in Peers : \A x,y \in Changes(db[p]) :
        x.source < y.source => x.activation < y.activation

\* Independent fixture oracle: first two effects see five peers, the next
\* two see Smaller. Their raw activation collides with or precedes Pending.
Expected(i) == Snap(Source[i], <<Delay,Pending,Pending+1,Pending+1>>[i], Sizes[i])
LastWins ==
    \A p \in Peers :
        LET s == db[p]
            committed == 1..s.done
            winners == IF s.done = 4 THEN committed \ {3} ELSE committed
        IN  /\ s.index = {Initial} \cup {Expected(i) : i \in winners}
            /\ s.store = {Initial} \cup {Expected(i) : i \in committed}
            /\ cursor[p] \in {0,s.done+1}

\* application_frontier.rs: exclusive bound. Compare every authenticated
\* lookup against both the completed schedule and the other replica wherever
\* both can authenticate. Even partially applied blocks must not change it.
Limit(p) == db[p].frontier + Base
At(p,r) == Lookup(db[p].index,r)
Stable ==
    \A p \in Peers : \A r \in 0..(Limit(p)-1) :
        At(p,r) = IF r < Delay THEN Initial ELSE IF r < Pending THEN Expected(1)
                  ELSE IF r = Pending THEN Expected(2) ELSE Expected(4)
Agreement ==
    \A r \in 0..(Limit(1)-1) : r < Limit(2) => At(1,r) = At(2,r)
NoRecovery == ~(restarted /\ Complete)
=============================================================================
