---- MODULE RoundDomain ----
EXTENDS Quorums, Integers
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

Prefix(c,m,d,n) == m <= n /\ \A k \in 0..m : c[k] = d[k]

====
