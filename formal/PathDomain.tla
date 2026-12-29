---- MODULE PathDomain ----
EXTENDS CutDomain

Tip(a) == a.chain[a.len]
CheckedPath(a,e,k) ==
    /\ Increasing(a) /\ a.chain[0] = Root
    /\ \A j \in 1..a.len :
         /\ a.chain[j] \in Real /\ Parent(a.chain[j]) = a.chain[j-1]
         /\ Held(e,k,a.chain[j])

\* The first old block strictly above the target decides retention.
FirstAbove(a,r,j) ==
    /\ j \in 1..a.len /\ r < Source(a,j)
    /\ \A l \in 1..(j-1) : Source(a,l) <= r
Retain(a,y) ==
    \E j \in 1..a.len :
        FirstAbove(a,Round(Tip(y)),j) /\ Parent(a.chain[j]) = Tip(y)

\* Paths store block identities, not the mutable QC witnesses.
\* Even a clock reset is allowed if the tip actually falls.
ReplacePath(a,y,b,p,q) ==
    /\ b = IF Retain(a,y) THEN a ELSE y
    /\ q.tip = Tip(b)
    /\ Tip(b) = p.tip => q = p
    /\ Edge(a) < Edge(y) => RaiseClock(p,q)

PathStep(x,y,a,b,p,q,e,k) ==
    \/ /\ y = x \/ (Indexed(y) /\ \E j \in 0..x.len : ApplyView(x,y,j))
       /\ \/ b = a /\ (q = p \/ (SkipClock(p,q) /\ p.clock \in Nat /\ Held(e,k,Dummy(p.clock))))
          \/ CheckedPath(b,e,k) /\ Extends(x,b) /\ q.tip = Tip(b) /\ RaiseClock(p,q)
    \/ Indexed(y) /\ CachedInstall(x,y,e,k) /\ ReplacePath(a,y,b,p,q)
       /\ \A j \in (x.len+1)..y.len : Round(y.chain[j]) \in Nat

PathObserver(d,i,j) ==
    LET u == d.views[i]
        t == d.sign[i]
        e == d.events[i]
        a == d.paths[i]
    IN /\ CheckAt(u[j-1],e[j],Available(d,j-1))
       /\ CachedBook(i,u[j-1],t[j-1].pace,t[j-1].book,t[j].book,e,j-1)
       /\ PathStep(u[j-1],u[j],a[j-1],a[j],t[j-1].pace,t[j].pace,e,j-1)

PathExecution(d,n) ==
    /\ ViewConfig /\ SignConfig /\ n \in Nat
    /\ \A i \in d.keys :
          /\ ViewInit(d.views[i][0]) /\ SignInit(d.sign[i][0])
          /\ d.paths[i][0] = d.views[i][0]
          /\ \A j \in 0..n : Budget(d,d.views[i][j])
          /\ \A j \in 1..n : PathObserver(d,i,j)

Aligned(d,i,k) ==
    LET a == d.paths[i][k] IN
    /\ CheckedPath(a,d.events[i],k)
    /\ d.views[i][k].len \in Nat
    /\ Extends(d.views[i][k],a)
    /\ d.sign[i][k].pace.tip = Tip(a)

Fits(d,i,j) ==
    LET x == d.views[i][j-1]
        y == d.views[i][j]
        a == d.paths[i][j-1]
    IN x.len < y.len /\ Edge(y) <= Edge(a) => Extends(y,a)
====
