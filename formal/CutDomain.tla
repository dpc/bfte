---- MODULE CutDomain ----
EXTENDS CheckDomain

\* A global tick may stutter independently on each stable key.
\* Only externally possible signatures count, not speculative ones.
Forged == UNION {{<<i,b>> : i \in Faults(r), b \in AtRound(r) \cup {Dummy(r),Final(r)}} : r \in Nat}
Available(d,k) ==
    Forged \cup UNION {{<<i,b>> : b \in d.sign[i][k].book.signed} : i \in d.keys}

Budget(d,x) ==
    \A r \in Nat : Base <= r /\ Auth(x,r) =>
        /\ Committee(Group(x,r),Faults(r))
        /\ Group(x,r) \ Faults(r) \subseteq d.keys

Observer(d,i,j) ==
    LET u == d.views[i]
        t == d.sign[i]
        e == d.events[i]
    IN /\ CheckAt(u[j-1],e[j],Available(d,j-1))
       /\ CachedView(u[j-1],u[j],e,j-1)
       /\ CachedSign(i,u[j-1],t[j-1],t[j],e,j-1)

Execution(d,n) ==
    /\ ViewConfig /\ SignConfig /\ n \in Nat
    /\ \A i \in d.keys :
          /\ ViewInit(d.views[i][0]) /\ SignInit(d.sign[i][0])
          /\ \A j \in 0..n : Budget(d,d.views[i][j])
          /\ \A j \in 1..n : Observer(d,i,j)

\* Bind the proof constants anew at each cut, never to future views.
Cut(d,k) ==
    /\ Views = {d.views[i][j] : i \in d.keys, j \in 0..k}
    /\ v = Available(d,k)
    /\ Selector
====
