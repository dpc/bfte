---- MODULE ActivationPaths ----
EXTENDS Retention

LEMMA MaximumIndex ==
    ASSUME NEW n \in Nat, NEW S, S \subseteq 1..n, S # {}
    PROVE \E k \in S : \A j \in S : j <= k
<1> DEFINE gaps == {n-i : i \in S}
<1>a. \A i \in S : n-i \in Nat BY Z3
<1>1. gaps \subseteq Nat /\ gaps # {} BY Zenon, <1>a DEF gaps
<1>2. PICK d \in gaps : \A x \in gaps : ~(x < d) BY Zenon, <1>1, FirstIndex
<1>3. PICK k \in S : d = n-k BY Zenon, <1>2 DEF gaps
<1>b. \A j \in S : ~(n-j < d) BY Zenon, <1>2 DEF gaps
<1>4. \A j \in S : j <= k BY Z3, <1>b, <1>3
<1> QED BY Zenon, <1>3, <1>4

LEMMA Nested ==
    ASSUME NEW c \in Seq(Blocks), NEW d \in Seq(Blocks), Prefix(d,c),
           NEW n \in Nat, Len(d) <= n, n <= Len(c)
    PROVE Prefix(d,SubSeq(c,1,n))
<1>1. Len(d) \in Nat BY Zenon, LenProperties
<1>2. /\ SubSeq(c,1,n) \in Seq(Blocks) /\ Len(SubSeq(c,1,n)) = n
      /\ \A i \in 1..n : SubSeq(c,1,n)[i] = c[i] BY Zenon, Cut
<1>3. \A i \in 1..Len(d) : d[i] = c[i] BY Zenon, <1>1, Cut DEF Prefix
<1>4. Matches(d,SubSeq(c,1,n)) BY Z3, <1>1, <1>2, <1>3 DEF Matches
<1> QED BY Zenon, <1>2, <1>4, Concrete

LocalPath(s,w) ==
    /\ {"output","chain","certs"} \subseteq DOMAIN s
    /\ Path(s.chain,w) /\ Prefix(s.output,s.chain)
    /\ s.output \in Seq(Blocks) /\ Offset <= Len(s.output)
    /\ s.output = Anchor \/ Round(Tip(s.output)) \in s.certs

LEMMA ActivateAt ==
    ASSUME Model, NEW s, NEW w, LocalPath(s,w), NEW j \in DOMAIN s.chain,
           j > Len(s.output), Round(s.chain[j]) \in s.certs
    PROVE LET t == [s EXCEPT !.output = SubSeq(s.chain,1,j)]
          IN LocalPath(t,w) /\ Prefix(s.output,t.output)
<1> DEFINE d == SubSeq(s.chain,1,j)
<1>1. Len(s.output) \in Nat /\ DOMAIN s.chain = 1..Len(s.chain) /\ Len(s.chain) \in Nat
      BY Zenon, LenProperties DEF LocalPath, Path
<1>2. j \in Nat /\ j <= Len(s.chain) /\ j \in 1..j /\ Len(s.output) <= j
      BY Z3, <1>1
<1>3. d \in Seq(Blocks) /\ Len(d) = j /\ d[j] = s.chain[j]
      BY Zenon, <1>2, Cut DEF LocalPath, Path, d
<1>a. Offset \in Nat BY Zenon, Lengths DEF LocalPath
<1>b. Len(<<>>) = 0 BY Zenon, EmptySeq
<1>4. d # <<>> /\ Offset <= Len(d) BY Z3, <1>1, <1>2, <1>3, <1>a, <1>b DEF LocalPath
<1>5. Prefix(s.output,d) BY Zenon, <1>2, Nested DEF d, LocalPath, Path
<1>6. Prefix(d,s.chain) /\ Round(Tip(d)) \in s.certs
      BY Zenon, <1>2, <1>3, <1>4 DEF d, Prefix, Tip
<1> QED BY Zenon, <1>3, <1>4, <1>5, <1>6 DEF LocalPath, d

LEMMA SelfPrefix ==
    ASSUME NEW c \in Seq(Blocks)
    PROVE Prefix(c,c)
<1>1. Len(c) \in Nat BY Zenon, LenProperties
<1>2. Len(c) <= Len(c) BY Z3, <1>1
<1> QED BY Zenon, <1>2, SubSeqFull DEF Prefix

LEMMA Activation ==
    ASSUME Model, NEW s, NEW w, LocalPath(s,w)
    PROVE LocalPath(Activate(s),w) /\ Prefix(s.output,Activate(s).output)
<1> DEFINE choices == {j \in DOMAIN s.chain :
                          /\ j > Len(s.output) /\ Round(s.chain[j]) \in s.certs
                          /\ Available(s,j)}
           k == CHOOSE i \in choices : \A n \in choices : n <= i
<1>1. Len(s.chain) \in Nat /\ choices \subseteq 1..Len(s.chain)
      BY Zenon, LenProperties DEF choices, LocalPath, Path
<1>2. choices # {} => \E i \in choices : \A n \in choices : n <= i
      BY Zenon, <1>1, MaximumIndex
<1>3. choices # {} => k \in choices BY Zenon, <1>2 DEF k
<1>4. choices # {} =>
         LET t == [s EXCEPT !.output = SubSeq(s.chain,1,k)]
         IN LocalPath(t,w) /\ Prefix(s.output,t.output)
      BY Zenon, <1>3, ActivateAt DEF choices
<1>5. Prefix(s.output,s.output) BY Zenon, SelfPrefix DEF LocalPath
<1> QED BY Zenon, <1>4, <1>5 DEF Activate, choices, k

=============================================================================
