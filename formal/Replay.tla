------------------------------- MODULE Replay -------------------------------
EXTENDS Fork, Json
CONSTANT TraceFile
Trace == JsonDeserialize(TraceFile).events

\* TLC serializes sets as JSON arrays; order is not evidence.
PeerView(v) == [v EXCEPT !.released = Items(@), !.updates = Items(@), !.certs = Items(@)]
Matches ==
    IF pc = 0 THEN TRUE
    ELSE LET row == Trace[pc]
         IN /\ [row.event EXCEPT !.signers = Items(@)] = event
            /\ DOMAIN row.observations = DOMAIN observations
            /\ \A j \in DOMAIN observations :
                 PeerView(row.observations[j]) = observations[j]

ReplayNext ==
    IF Matches THEN Next ELSE UNCHANGED <<core,pc,event,observations>>
NoMismatch == Matches
NoComplete == ~(pc = Len(Trace) /\ pc = Len(Steps) /\ Matches)
=============================================================================
