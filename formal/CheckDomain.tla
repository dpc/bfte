---- MODULE CheckDomain ----
EXTENDS SignDomain

\* The caller must supply only facts available before step j.
\* The witness set of voters remains recoverable from this event.
CheckAt(x,a,pool) ==
    /\ a.facts \subseteq pool
    /\ \A b \in a.checks :
          LET r == Round(b) IN
          /\ b \in Real \/ b = Dummy(r) \/ b = Final(r)
          /\ Auth(x,r) /\ IsFiniteSet(Group(x,r))
          /\ Certified(Group(x,r),a.facts,b)

Check(x,a) == CheckAt(x,a,v)

\* Monotone ghost cache after j steps, independent of volatile storage.
Held(e,j,b) == \E k \in 1..j : b \in e[k].checks

CachedInstall(x,y,e,j) ==
    /\ InstallShape(x,y)
    /\ \A i \in (x.len+1)..y.len : Held(e,j,y.chain[i])
    /\ Round(y.chain[y.len]) \in Nat
    /\ Held(e,j,Final(Round(y.chain[y.len])))

CachedView(x,y,e,j) ==
    \/ y = x
    \/ Indexed(y) /\ (CachedInstall(x,y,e,j) \/ \E i \in 0..x.len : ApplyView(x,y,i))

CachedPace(p,q,e,j) ==
    \/ q = p
    \/ SkipClock(p,q) /\ p.clock \in Nat /\ Held(e,j,Dummy(p.clock))
    \/ RaiseClock(p,q) /\ Held(e,j,q.tip)

CachedBook(i,x,p,s,t,e,j) ==
    /\ Accept(x,p,s,t) /\ Decisions(i,x,p,s,t)
    /\ t.auth # s.auth => \E b \in AtRound(p.clock) : Held(e,j,b)
    /\ s.signed \subseteq t.signed
    /\ \A b \in t.signed : b \in s.signed \/ Permit(i,x,p,t,b)

CachedSign(i,x,z,w,e,j) ==
    /\ CachedPace(z.pace,w.pace,e,j)
    /\ CachedBook(i,x,z.pace,z.book,w.book,e,j)

\* Consumers read the previous cache. Split check-and-use into two
\* steps (a verification-only step can stutter on view and signer).
CheckedTrace(i,u,t,e,n) ==
    /\ n \in Nat /\ ViewInit(u[0]) /\ SignInit(t[0])
    /\ \A j \in 1..n :
          /\ Check(u[j-1],e[j])
          /\ CachedView(u[j-1],u[j],e,j-1)
          /\ CachedSign(i,u[j-1],t[j-1],t[j],e,j-1)
====
