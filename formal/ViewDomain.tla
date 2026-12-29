---- MODULE ViewDomain ----
EXTENDS DynamicDomain

ViewConfig ==
    /\ Base \in Nat /\ Delay \in Nat /\ Delay > 0 /\ InitialSnapshot # Absent

ViewInit(x) ==
    /\ x.len = 0 /\ x.chain[0] = Root /\ x.frontier = 0
    /\ DOMAIN x.writes[0] = {}
    /\ Base = 0 => x.writes[0] = Effects(Root)
    /\ Indexed(x)

Verified(x,b) ==
    Auth(x,Round(b)) /\ Certified(Group(x,Round(b)),v,b)
VerifiedFinal(x,b) ==
    Auth(x,Round(b)) /\ Certified(Group(x,Round(b)),v,Final(Round(b)))

InstallShape(x,y) ==
    /\ y.len \in Nat /\ x.len < y.len
    /\ y.frontier = x.frontier
    /\ \A i \in 0..x.len : y.chain[i] = x.chain[i] /\ y.writes[i] = x.writes[i]
    /\ \A i \in (x.len+1)..y.len :
         LET b == y.chain[i] IN
         /\ b \in Real /\ Parent(b) = y.chain[i-1]
         /\ Base <= Round(b)
         /\ \A j \in 1..(i-1) : Round(y.chain[j]) < Round(b)
         /\ DOMAIN y.writes[i] = {}

\* Test every imported certificate against the pre-install view.
InstallView(x,y) ==
    /\ InstallShape(x,y)
    /\ \A i \in (x.len+1)..y.len : Verified(x,y.chain[i])
    /\ VerifiedFinal(x,y.chain[y.len])

\* Base = 0 denotes a virtual root; otherwise process genesis too.
\* The cursor may precede the actual source by many skipped rounds.
Pending(x,i) ==
    /\ (i # 0 \/ Base > 0) /\ x.frontier <= Source(x,i)
    /\ \A j \in 0..(i-1) : (j = 0 /\ Base = 0) \/ Source(x,j) < x.frontier

\* Replace the current block's net map, including any earlier partial
\* writes. Only the deterministic completed map can move the frontier.
ApplyView(x,y,i) ==
    /\ Pending(x,i)
    /\ y.len = x.len /\ y.chain = x.chain
    /\ \A j \in 0..x.len : j # i => y.writes[j] = x.writes[j]
    /\ \A k \in DOMAIN y.writes[i] : k \in Nat /\ Source(x,i) + Delay <= k
    /\ \/ y.frontier = x.frontier
       \/ /\ x.writes[i] = Effects(x.chain[i]) /\ y.writes[i] = x.writes[i]
          /\ y.frontier = Source(x,i) + 1

\* Reopen preserves all durable data. The index is a derived ghost.
ViewStep(x,y) ==
    \/ y = x
    \/ Indexed(y) /\ (InstallView(x,y) \/ \E i \in 0..x.len : ApplyView(x,y,i))

ViewTrace(t,n) ==
    /\ n \in Nat /\ ViewInit(t[0])
    /\ \A i \in 1..n : ViewStep(t[i-1],t[i])

====
