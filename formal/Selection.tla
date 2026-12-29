---- MODULE Selection ----
EXTENDS BfteCore, SequenceTheorems, WellFoundedInduction, TLAPS

LEMMA FirstIndex ==
  ASSUME NEW T, T \subseteq Nat, T # {}
  PROVE \E x \in T : \A y \in T : ~(y < x)
<1>1. PICK x \in T : \A y \in T : ~(<<y,x>> \in OpToRel(<,Nat))
       BY Zenon, WFMin, NatLessThanWellFounded
<1> QED BY Zenon, <1>1 DEF OpToRel

\* Justify the recursive table before reasoning about individual entries.
LEMMA Rec ==
    ASSUME NEW c \in Seq(Blocks), NEW r
    PROVE Higher(c,r)[0] = <<>> /\ \A i \in 1..Len(c) :
          Higher(c,r)[i] = IF Round(c[i]) > r THEN Append(Higher(c,r)[i-1],c[i]) ELSE Higher(c,r)[i-1]
<1>1. Len(c) \in Nat BY Zenon, LenProperties
<1> DEFINE Add(t,i) == IF Round(c[i]) > r THEN Append(t,c[i]) ELSE t
<1>2. FiniteNatInductiveDefHypothesis(Higher(c,r),<<>>,Add,0,Len(c))
      BY Zenon DEF FiniteNatInductiveDefHypothesis, Higher, Add
<1>3. FiniteNatInductiveDefConclusion(Higher(c,r),<<>>,Add,0,Len(c))
      BY Zenon, <1>1, <1>2, FiniteNatInductiveDef
<1>4. Higher(c,r) = [i \in 0..Len(c) |-> IF i = 0 THEN <<>> ELSE Add(Higher(c,r)[i-1],i)]
      BY Zenon, <1>3 DEF FiniteNatInductiveDefConclusion
<1>5. \A j \in 0..Len(c) : Higher(c,r)[j] = IF j = 0 THEN <<>> ELSE Add(Higher(c,r)[j-1],j)
      BY Zenon, <1>4
<1> QED BY Z3, <1>1, <1>5 DEF Add

\* If the test first succeeds just past m and stays true, the
\* table at every index is exactly the suffix starting there.
LEMMA Filter ==
    ASSUME NEW c \in Seq(Blocks), NEW r, NEW m \in 0..Len(c),
           \A i \in 1..Len(c) : (Round(c[i]) > r) = (i > m)
    PROVE Higher(c,r)[Len(c)] = SubSeq(c,m+1,Len(c))
<1> DEFINE bad == {i \in 0..Len(c) : Higher(c,r)[i] # SubSeq(c,m+1,i)}
<1>1. Len(c) \in Nat BY Zenon, LenProperties
<1>2. bad \subseteq Nat /\ Len(c) \in 0..Len(c) BY Z3, <1>1 DEF bad
<1>3. bad = {}
  <2>1. SUFFICES ASSUME bad # {} PROVE FALSE BY Zenon
  <2>2. PICK i \in bad : \A j \in bad : ~(j < i) BY Zenon, <1>2, <2>1, FirstIndex
  <2>3. i \in 0..Len(c) /\ Higher(c,r)[i] # SubSeq(c,m+1,i) BY Zenon, <2>2 DEF bad
  <2>4. i <= m => SubSeq(c,m+1,i) = <<>> BY Z3, <1>1, <2>3, SubSeqEmpty
  <2>5. Higher(c,r)[0] = <<>> BY Zenon, Rec
  <2>a. i = 0 => i <= m BY Z3, <1>1
  <2>b. i # 0 BY Zenon, <2>a, <2>3, <2>4, <2>5
  <2>6. i \in 1..Len(c) /\ i-1 \in 0..Len(c) /\ i-1 < i
        BY Z3, <1>1, <2>3, <2>b
  <2>7. Higher(c,r)[i-1] = SubSeq(c,m+1,i-1) BY Zenon, <2>2, <2>6 DEF bad
  <2>8. Higher(c,r)[i] = IF i > m THEN Append(SubSeq(c,m+1,i-1),c[i])
                         ELSE SubSeq(c,m+1,i-1)
        BY Zenon, <2>6, <2>7, Rec
  <2>9. i <= m => SubSeq(c,m+1,i-1) = <<>> BY Z3, <1>1, <2>6, SubSeqEmpty
  <2>10. i > m BY Z3, <1>1, <2>3, <2>4, <2>8, <2>9
  <2>11. m+1 \in 1..Len(c) /\ i \in (m+1)..Len(c) /\
         m+1 \in Int /\ i-1 \in Int /\ \A j \in (m+1)..(i-1) : j \in 1..Len(c)
         BY Z3, <1>1, <2>6, <2>10
  <2>12. \A j \in (m+1)..(i-1) : c[j] \in Blocks BY Zenon, <2>11, ElementOfSeq
  <2>13. SubSeq(c,m+1,i-1) \in Seq(Blocks) /\ c[i] \in Blocks
         BY Zenon, <2>6, <2>11, <2>12, SubSeqProperties, ElementOfSeq
  <2>14. SubSeq(c,m+1,i) = SubSeq(c,m+1,i-1) \o <<c[i]>>
         BY Zenon, <2>11, SubSeqRecursiveSecond
  <2>15. Append(SubSeq(c,m+1,i-1),c[i]) = SubSeq(c,m+1,i-1) \o <<c[i]>>
         BY Zenon, <2>13, AppendIsConcat
  <2> QED BY Z3, <2>3, <2>8, <2>10, <2>14, <2>15
<1> QED BY Zenon, <1>2, <1>3 DEF bad

LEMMA FirstSuffix ==
    ASSUME NEW d \in Seq(Blocks), NEW m \in Nat, NEW n \in Nat, n = Len(d), m < n
    PROVE SubSeq(d,m+1,n) # <<>> /\ SubSeq(d,m+1,n)[1] = d[m+1]
<1>1. m+1 \in Int /\ n \in Int /\ \A i \in (m+1)..n : i \in 1..Len(d) BY Z3
<1>2. \A i \in (m+1)..n : d[i] \in Blocks BY Zenon, <1>1, ElementOfSeq
<1>3. /\ SubSeq(d,m+1,n) \in Seq(Blocks)
      /\ Len(SubSeq(d,m+1,n)) = IF m+1 <= n THEN n-(m+1)+1 ELSE 0
      /\ \A i \in 1..(n-(m+1)+1) : SubSeq(d,m+1,n)[i] = d[m+1+i-1]
      BY Z3, <1>1, <1>2, SubSeqProperties
<1>4. 1 \in 1..(n-(m+1)+1) /\ m+1+1-1 = m+1 BY Z3
<1>5. SubSeq(d,m+1,n)[1] = d[m+1] BY Zenon, <1>3, <1>4
<1>6. Len(<<>>) = 0 BY Zenon, EmptySeq
<1> QED BY Z3, <1>3, <1>5, <1>6

=============================================================================
