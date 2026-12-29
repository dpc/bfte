---------------------------- MODULE TinyMutants ----------------------------
EXTENDS Tiny

\* Each mutant run overrides one transition guard, not the invariants.
AllowAuthAfterDummy(s,r) == TRUE
AllowMissingParent(s,j) == TRUE
=============================================================================
