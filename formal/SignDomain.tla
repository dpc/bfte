---- MODULE SignDomain ----
EXTENDS ViewDomain

SignConfig ==
    /\ Base \in Nat /\ Root \notin Real
    /\ \A r \in Nat :
          /\ Dummy(r) \notin Real /\ Final(r) \notin Real /\ Dummy(r) # Final(r)
          /\ Round(Dummy(r)) = r /\ Round(Final(r)) = r

TipEdge(p) == IF p.tip = Root THEN Base ELSE Round(p.tip)+1
SkipStep(x,p,q) ==
    /\ Auth(x,p.clock) /\ Certified(Group(x,p.clock),v,Dummy(p.clock))
    /\ q.tip = p.tip /\ q.clock = p.clock+1

\* Only project the raised tip. Its earlier chain and the reason why
\* installing a lower finalized block cannot lose descendants are separate.
RaiseStep(x,p,q) ==
    /\ q.tip \in Real /\ Verified(x,q.tip) /\ TipEdge(p) <= Round(q.tip)
    /\ q.clock = IF p.clock <= Round(q.tip) THEN Round(q.tip)+1 ELSE p.clock

PaceStep(x,p,q) == q = p \/ SkipStep(x,p,q) \/ RaiseStep(x,p,q)

Accept(x,p,s,t) ==
    \/ t.choices = s.choices
    \/ \E b \in AtRound(p.clock) :
          /\ Auth(x,p.clock) /\ Parent(b) = p.tip
          /\ \A a \in s.choices : Round(a) = p.clock => a = b
          /\ t.choices = s.choices \cup {b}

Eligible(i,x,r) == Auth(x,r) /\ i \in Group(x,r) /\ Edge(x) <= r

\* Stable-key ghosts. Check authorization against the updated dummy
\* set, including a dummy vote committed by this very transaction.
Decide(i,x,p,s,t) ==
    LET r == p.clock IN
    /\ \/ t.dummy = s.dummy
       \/ Eligible(i,x,r) /\ r \notin s.auth /\ t.dummy = s.dummy \cup {r}
    /\ \/ t.auth = s.auth
       \/ /\ Eligible(i,x,r) /\ r \notin t.dummy
          /\ \E b \in AtRound(r) : Verified(x,b)
          /\ t.auth = s.auth \cup {r}

\* Any subset of permitted signatures may enter the durable envelope.
\* Finality may be signed much later than the authorizing step.
Permit(i,x,p,t,b) ==
    \/ /\ Eligible(i,x,p.clock)
       /\ \/ b \in t.choices /\ Round(b) = p.clock
          \/ p.clock \in t.dummy /\ b = Dummy(p.clock)
    \/ \E r \in t.auth : Eligible(i,x,r) /\ b = Final(r)

BookStep(i,x,p,s,t) ==
    /\ Accept(x,p,s,t) /\ Decide(i,x,p,s,t)
    /\ s.signed \subseteq t.signed
    /\ \A b \in t.signed : b \in s.signed \/ Permit(i,x,p,t,b)

SignInit(z) ==
    /\ z.pace.tip = Root /\ z.pace.clock = Base
    /\ z.book.choices = {} /\ z.book.auth = {}
    /\ z.book.dummy = {} /\ z.book.signed = {}

SignStep(i,x,z,w) ==
    /\ PaceStep(x,z.pace,w.pace)
    /\ BookStep(i,x,z.pace,z.book,w.book)

SignTrace(i,u,t,n) ==
    /\ n \in Nat /\ SignInit(t[0])
    /\ \A j \in 0..n : u[j] \in Views
    /\ \A j \in 1..n : SignStep(i,u[j-1],t[j-1],t[j])

\* Every nonfaulty fact for this key comes from the SAME trace across
\* changing committees. No origin constraint on faulty-round signatures.
Covers(i,s) ==
    \A r \in Nat : i \notin Faults(r) =>
        \A b \in AtRound(r) \cup {Dummy(r),Final(r)} :
            <<i,b>> \in v => b \in s.signed
====
