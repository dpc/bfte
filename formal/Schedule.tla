---------------------------- MODULE Schedule ----------------------------
EXTENDS BfteCore
A == 0
D == 1
B == 2
C == 3
Leaders == <<3,1,1,0,3,2,2,3>>
ForkLeader(r) == Leaders[r+1]
\* A trace instruction is an input, never a post-state.
Op(k,i,p,b) == [action |-> k, src |-> i, dst |-> p, block |-> b]
Local(k,p,b) == <<Op(k,p,p,b),Op("release",p,p,b)>>
Byz(b) == <<Op("release",D,D,b)>>
Send(i,p,b) == <<Op("send",i,p,b)>>
Timeout(p,r) == Local("vote",p,Dummy(r))
Sign(p,r) == Local("sign",p,Final(r))
Pull(i,p,b) == <<Op("pull",i,p,b)>>

==========================================================================
