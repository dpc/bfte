---- MODULE RoundAncestry ----
EXTENDS Intersection, WellFoundedInduction
CONSTANTS Members(_), Faults(_), v, Real, Root, Base, Round(_), Parent(_),
          Dummy(_), Final(_)

\* A single schedule through h, not a claim that peers agree on it.
\* v pairs stable keys with statements, including private votes that may
\* be released, not transient presignatures. Faults(r) must cover all keys
\* able to violate round r's discipline, including by signing after removal.
AtRound(r) == {b \in Real : Round(b) = r}
QC(r,b) == Certified(Members(r),v,b)
Notarized(h,b) == b \in Real /\ Round(b) \in Base..h /\ QC(Round(b),b)
Finalized(h,b) == Notarized(h,b) /\ QC(Round(b),Final(Round(b)))

Justified(h,b) ==
    LET a == Parent(b) IN
    /\ a = Root \/ (Notarized(h,a) /\ Round(a) < Round(b))
    /\ \A r \in Base..h :
          (a = Root \/ Round(a) < r) /\ r < Round(b) => QC(r,Dummy(r))

Discipline(r) ==
    /\ Committee(Members(r),Faults(r))
    /\ SingleChoice(Members(r),Faults(r),v,AtRound(r))
    /\ Exclusive(Members(r),Faults(r),v,Dummy(r),Final(r))

Evidence(h) ==
    /\ Root \notin Real /\ Base \in Nat /\ h \in Int
    /\ \A r \in Base..h :
         /\ Discipline(r)
         /\ \A i \in Members(r) \ Faults(r), b \in AtRound(r) :
              <<i,b>> \in v => Justified(h,b)

LEMMA RoundSafety ==
  ASSUME NEW r, Discipline(r)
  PROVE Unique(Members(r),v,AtRound(r)) /\ NoDual(Members(r),v,Dummy(r),Final(r))
BY Zenon, UniqueFromChoice, NoDualFromExclusion DEF Discipline

LEMMA Support ==
  ASSUME NEW h, Evidence(h), NEW b, Notarized(h,b)
  PROVE Justified(h,b)
<1>1. Committee(Members(Round(b)),Faults(Round(b))) /\ b \in AtRound(Round(b))
       BY Zenon DEF Evidence, Discipline, Notarized, AtRound
<1>2. \E i \in Members(Round(b)) \ Faults(Round(b)) : <<i,b>> \in v
       BY Zenon, <1>1, CommonSigner DEF Notarized, QC
<1> QED BY Zenon, <1>1, <1>2 DEF Evidence, Notarized

\* The conflict checks use only x's committee; b's committee supplies
\* justification. No signer has to serve in both.
THEOREM LocalStep ==
  ASSUME NEW h, Evidence(h), NEW x, NEW b, Finalized(h,x), Notarized(h,b),
         Round(x) <= Round(b)
  PROVE b = x \/ (Notarized(h,Parent(b)) /\ Round(x) <= Round(Parent(b))
                  /\ Round(Parent(b)) < Round(b))
<1>1. Round(x) \in Base..h /\ Round(b) \in Base..h /\ Base \in Nat /\ h \in Int
       BY Zenon DEF Evidence, Finalized, Notarized
<1>2. Unique(Members(Round(x)),v,AtRound(Round(x)))
       /\ NoDual(Members(Round(x)),v,Dummy(Round(x)),Final(Round(x)))
       BY Zenon, <1>1, RoundSafety DEF Evidence
<1>3. Round(x) = Round(b) => b = x
       BY Zenon, <1>2 DEF AtRound, Unique, Notarized, Finalized, QC
<1>4. ~QC(Round(x),Dummy(Round(x))) BY Zenon, <1>2 DEF NoDual, Finalized, QC
<1>5. Justified(h,b) BY Zenon, Support
<1>6. Notarized(h,Parent(b)) => Round(Parent(b)) \in Base..h BY Zenon DEF Notarized
<1> QED BY Z3, <1>1, <1>3, <1>4, <1>5, <1>6 DEF Justified

LEMMA Minimum ==
  ASSUME NEW T, T \subseteq Nat, T # {}
  PROVE \E x \in T : \A y \in T : ~(y < x)
<1>1. PICK x \in T : \A y \in T : ~(<<y,x>> \in OpToRel(<,Nat))
       BY Zenon, WFMin, NatLessThanWellFounded
<1> QED BY Zenon, <1>1 DEF OpToRel

\* As in Ancestry, quantify over all parent-closed sets containing b.
Closed(h,S) == \A b \in S : Notarized(h,b) => Parent(b) \in S

THEOREM AncestryQC ==
  ASSUME NEW h, Evidence(h), NEW x, NEW b, Finalized(h,x), Notarized(h,b),
         Round(x) <= Round(b), NEW S, Closed(h,S), b \in S
  PROVE x \in S
<1> DEFINE Reached == {n \in Base..h : \E y \in S :
                          Notarized(h,y) /\ Round(x) <= Round(y) /\ Round(y) = n}
<1>1. Base..h \subseteq Nat BY Z3 DEF Evidence
<1>2. Reached \subseteq Nat /\ Reached # {}
       BY Zenon, <1>1 DEF Reached, Notarized
<1>3. PICK n \in Reached : \A k \in Reached : ~(k < n)
       BY Zenon, <1>2, Minimum
<1>4. PICK y \in S : Notarized(h,y) /\ Round(x) <= Round(y) /\ Round(y) = n
       BY Zenon, <1>3 DEF Reached
<1>5. y = x \/ (Notarized(h,Parent(y)) /\ Round(x) <= Round(Parent(y))
                /\ Round(Parent(y)) < Round(y))
       BY Zenon, LocalStep, <1>4
<1>6. y # x => Round(Parent(y)) \in Reached
       BY Zenon, <1>4, <1>5 DEF Closed, Reached, Notarized
<1>7. y = x BY Zenon, <1>2, <1>3, <1>4, <1>5, <1>6
<1> QED BY Zenon, <1>4, <1>7

\* c[0] encodes the common anchor, c[1..m] the actual output suffix.
History(h,c,m) ==
    /\ m \in Nat /\ c[0] = Root
    /\ \A i \in 1..m : Notarized(h,c[i]) /\ Parent(c[i]) = c[i-1]
Prefix(c,m,d,n) == m <= n /\ \A k \in 0..m : c[k] = d[k]
Output(h,c,m) == History(h,c,m) /\ (m = 0 \/ Finalized(h,c[m]))

Bad(c,m,d,n) == {i \in 0..m : \E j \in 0..n :
                      c[i] = d[j] /\ ~(i = j /\ Prefix(c,i,d,j))}

LEMMA SameBlock ==
  ASSUME NEW h, Root \notin Real, NEW c, NEW m, History(h,c,m), NEW d, NEW n, History(h,d,n)
  PROVE \A i \in 0..m, j \in 0..n :
          c[i] = d[j] => i = j /\ Prefix(c,i,d,j)
<1>1. Bad(c,m,d,n) \subseteq Nat BY Z3 DEF Bad, History
<1>2. Bad(c,m,d,n) = {}
  <2>1. SUFFICES ASSUME Bad(c,m,d,n) # {} PROVE FALSE BY Zenon
  <2>2. PICK i \in Bad(c,m,d,n) : \A k \in Bad(c,m,d,n) : ~(k < i) BY Zenon, Minimum, <1>1, <2>1
  <2>3. PICK j \in 0..n : c[i] = d[j] /\ ~(i = j /\ Prefix(c,i,d,j))
         BY Zenon, <2>2 DEF Bad
  <2>4. i \in 0..m BY Zenon, <2>2 DEF Bad
  <2>5. i \in 1..m /\ j \in 1..n BY Z3, <2>3, <2>4 DEF History, Notarized, Prefix
  <2>6. c[i-1] = d[j-1] BY Z3, <2>3, <2>5 DEF History
  <2>7. i-1 \in 0..m /\ j-1 \in 0..n /\ i-1 < i BY Z3, <2>5 DEF History
  <2>8. i-1 \notin Bad(c,m,d,n) BY Zenon, <2>2, <2>7
  <2>9. i-1 = j-1 /\ Prefix(c,i-1,d,j-1) BY Zenon, <2>6, <2>7, <2>8 DEF Bad
  <2> QED BY Z3, <2>3, <2>5, <2>9 DEF History, Prefix
<1> QED BY Zenon, <1>2 DEF Bad

LEMMA Ordered ==
  ASSUME NEW h, Evidence(h), NEW c, NEW m, Output(h,c,m), NEW d, NEW n, History(h,d,n),
         m = 0 \/ (n > 0 /\ Round(c[m]) <= Round(d[n]))
  PROVE Prefix(c,m,d,n)
<1> DEFINE S == {d[j] : j \in 0..n}
<1>1. Root \notin Real /\ History(h,c,m) BY Zenon DEF Evidence, Output
<1>2. m \in 0..m /\ n \in 0..n /\ 0 \in 0..n BY Z3, <1>1 DEF History
<1>3. Closed(h,S)
  <2>1. SUFFICES ASSUME NEW b \in S, Notarized(h,b)
                 PROVE Parent(b) \in S BY Zenon DEF Closed
  <2>2. PICK j \in 0..n : d[j] = b BY Zenon DEF S
  <2>3. j \in 1..n /\ j-1 \in 0..n
         BY Z3, <1>1, <2>1, <2>2 DEF History, Notarized
  <2>4. Parent(b) = d[j-1] BY Zenon, <2>2, <2>3 DEF History
  <2> QED BY Zenon, <2>3, <2>4 DEF S
<1>4. c[m] \in S
  <2>1. CASE m = 0
    <3> QED BY Zenon, <2>1, <1>1, <1>2 DEF History, S
  <2>2. CASE m # 0
    <3>1. Finalized(h,c[m]) /\ Notarized(h,d[n]) /\ Round(c[m]) <= Round(d[n])
           BY Z3, <2>2 DEF Output, History
    <3>2. d[n] \in S BY Zenon, <1>2 DEF S
    <3> QED BY Zenon, <3>1, <3>2, <1>3, AncestryQC
  <2> QED BY Zenon, <2>1, <2>2
<1>5. PICK j \in 0..n : c[m] = d[j] BY Zenon, <1>4 DEF S
<1>6. \A i \in 0..m, k \in 0..n : c[i] = d[k] => i = k /\ Prefix(c,i,d,k)
       BY Zenon, <1>1, SameBlock
<1>7. m = j /\ Prefix(c,m,d,j) BY Zenon, <1>1, <1>2, <1>5, <1>6
<1> QED BY Z3, <1>5, <1>7 DEF Prefix, History

THEOREM Agreement ==
  ASSUME NEW h, Evidence(h), NEW c, NEW m, Output(h,c,m), NEW d, NEW n, Output(h,d,n)
  PROVE Prefix(c,m,d,n) \/ Prefix(d,n,c,m)
<1>1. /\ (m # 0 => Round(c[m]) \in Nat)
       /\ (n # 0 => Round(d[n]) \in Nat)
       BY Z3 DEF Evidence, Output, Finalized, Notarized
<1>2. (m = 0 \/ (n > 0 /\ Round(c[m]) <= Round(d[n]))) \/
       (n = 0 \/ (m > 0 /\ Round(d[n]) <= Round(c[m])))
       BY Z3, <1>1 DEF Output, History
<1> QED BY Zenon, <1>2, Ordered DEF Output

====
