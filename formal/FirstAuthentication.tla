---- MODULE FirstAuthentication ----
EXTENDS ScheduleStability

\* One observer's finite trace, starting at the anchor (possibly with
\* unprocessed genesis). Even an atomic import plus application must
\* authenticate a new tip against the OLD exclusive horizon.
Horizon(x) == x.frontier + Delay
Advance(x,y) ==
    /\ Extends(x,y) /\ x.frontier <= y.frontier
    /\ x.len < y.len => Auth(x,Source(y,y.len))

Trace(t,n) ==
    /\ n \in Nat /\ t[0].len = 0
    /\ \A i \in 0..n : Applied(t[i])
    /\ \A i \in 1..n : Advance(t[i-1],t[i])

\* Exclude position zero: a trusted anchor is not a live round.
Below(x,r) == \A j \in 1..x.len : Source(x,j) \in Base..(r-1)

LEMMA BeforeAdvance ==
    ASSUME NEW x, NEW y, Applied(x), Applied(y), Advance(x,y), Below(x,Horizon(x))
    PROVE Below(y,Horizon(x))
<1>1. Increasing(x) /\ Increasing(y) /\ x.len <= y.len
       /\ x.frontier \in Nat /\ Delay \in Nat
       BY Zenon DEF Applied, Advance, Extends, Prefix
<1>2. x.len = y.len => Below(y,Horizon(x))
       BY Z3, <1>1 DEF Increasing, Below, Advance, Extends, Prefix, Source
<1>3. x.len < y.len => Source(y,y.len) < Horizon(x)
       BY Zenon DEF Advance, Auth, Horizon
<1> QED BY Z3, <1>1, <1>2, <1>3 DEF Increasing, Below, Horizon

LEMMA Live ==
    ASSUME NEW t, NEW n, Trace(t,n)
    PROVE \A i \in 0..n : Below(t[i],Horizon(t[i]))
<1> DEFINE BadTimes == {i \in 0..n : ~Below(t[i],Horizon(t[i]))}
<1>1. BadTimes \subseteq Nat BY Z3 DEF BadTimes, Trace
<1>2. SUFFICES ASSUME BadTimes # {} PROVE FALSE BY Zenon DEF BadTimes
<1>3. PICK i \in BadTimes : \A j \in BadTimes : ~(j < i) BY Zenon, Minimum, <1>1, <1>2
<1>4. i \in 1..n /\ i-1 \in 0..n /\ i-1 \notin BadTimes
       BY Z3, <1>3 DEF Trace, BadTimes, Below
<1>5. Applied(t[i-1]) /\ Applied(t[i]) /\ Advance(t[i-1],t[i])
       /\ Below(t[i-1],Horizon(t[i-1]))
       BY Zenon, <1>3, <1>4 DEF Trace, BadTimes
<1>6. Below(t[i],Horizon(t[i-1])) BY Zenon, <1>5, BeforeAdvance
<1> QED BY Z3, <1>3, <1>5, <1>6 DEF BadTimes, Below, Horizon, Advance, Applied

First(t,i,r) == Auth(t[i],r) /\ \A j \in 0..(i-1) : ~Auth(t[j],r)

LEMMA Crossing ==
    ASSUME NEW t, NEW n, Trace(t,n), NEW i \in 0..n, NEW r, First(t,i,r)
    PROVE Below(t[i],r)
<1>1. i = 0 => Below(t[i],r) BY Z3 DEF Trace, Below
<1>2. SUFFICES ASSUME i # 0 PROVE Below(t[i],r) BY Zenon, <1>1
<1>3. i \in 1..n /\ i-1 \in 0..n /\ i-1 \in 0..(i-1) BY Z3, <1>2 DEF Trace
<1>4. Below(t[i],Horizon(t[i-1]))
       BY Zenon, <1>3, Live, BeforeAdvance DEF Trace
<1>5. Applied(t[i-1]) /\ ~Auth(t[i-1],r) /\ Auth(t[i],r)
       BY Zenon, <1>3 DEF Trace, First
<1> QED BY Z3, <1>4, <1>5 DEF Below, Horizon, Auth, Applied

LEMMA Persist ==
    ASSUME NEW t, NEW n, Trace(t,n), NEW i \in 0..n, NEW r, Auth(t[i],r)
    PROVE Auth(t[n],r) /\ Lookup(t[i],r) = Lookup(t[n],r)
<1> DEFINE Lost == {j \in i..n : ~(Auth(t[j],r) /\ Lookup(t[i],r) = Lookup(t[j],r))}
<1>1. Lost \subseteq Nat BY Z3 DEF Lost, Trace
<1>2. SUFFICES ASSUME Lost # {} PROVE FALSE BY Z3 DEF Lost, Trace
<1>3. PICK j \in Lost : \A k \in Lost : ~(k < j) BY Zenon, <1>1, <1>2, Minimum
<1>4. j \in 1..n /\ j \in 0..n /\ j-1 \in 0..n /\ j-1 \in i..n /\ j-1 \notin Lost
       BY Z3, <1>3 DEF Trace, Lost
<1>5. Applied(t[j-1]) /\ Applied(t[j]) /\ Advance(t[j-1],t[j])
       /\ Auth(t[j-1],r) /\ Lookup(t[i],r) = Lookup(t[j-1],r)
       BY Zenon, <1>4 DEF Trace, Lost
<1>6. Auth(t[j],r) BY Z3, <1>5 DEF Advance, Auth, Applied
<1> QED BY Zenon, <1>3, <1>5, <1>6, Forward DEF Advance, Lost

\* For round induction: lift only this whole activated output to
\* Output(r-1,...), not the processed prefix or a later observation.
THEOREM Witness ==
    ASSUME NEW t, NEW n, Trace(t,n), NEW r, Auth(t[n],r)
    PROVE \E i \in 0..n : First(t,i,r) /\ Applied(t[i]) /\ Below(t[i],r)
                          /\ Lookup(t[i],r) = Lookup(t[n],r)
<1> DEFINE Seen == {i \in 0..n : Auth(t[i],r)}
<1>1. Seen \subseteq Nat /\ Seen # {} BY Z3 DEF Seen, Trace
<1>2. PICK i \in Seen : \A j \in Seen : ~(j < i) BY Zenon, <1>1, Minimum
<1>3. i \in 0..n /\ First(t,i,r) BY Z3, <1>2 DEF Seen, First, Trace
<1>4. Applied(t[i]) /\ Auth(t[i],r) BY Zenon, <1>3 DEF Trace, First
<1>5. Below(t[i],r) BY Zenon, <1>3, Crossing
<1>6. Lookup(t[i],r) = Lookup(t[n],r) BY Zenon, <1>3, <1>4, Persist
<1> QED BY Zenon, <1>3, <1>4, <1>5, <1>6

====
