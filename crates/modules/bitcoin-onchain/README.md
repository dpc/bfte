# Bitcoin onchain backend trust

The module observes an operator-selected Bitcoin backend's current tip. Before
each Mainnet, Testnet4, or Regtest observation it queries height zero and compares
the returned hash with that network's genesis block from the pinned `bitcoin`
dependency. A mismatch or identity RPC failure rejects the new observation and
reports an error in the last-fetch diagnostic. This check runs again on every
poll, including after backend replacement, restart, and changes behind an
unchanged endpoint.

**Signet4 and Mutinynet identities are unchecked and remain the operator's
responsibility.** This module has no pinned discriminator for these networks and
does not assume that either is the dependency's default Signet.

This is a local configuration sanity check, not trustless chain validation.
The same backend supplies identity and tip responses; a dishonest backend can
lie, and a changing backend can switch between RPCs. No headers, proof of work,
or chain membership are independently verified. Operators must select and
maintain trustworthy backends.

Failed observations leave the last successful observation, pending proposal,
and agreed state intact; they do not publish a new unchecked tip. Current tips
may still skip heights, change at the same height, or decrease. Consensus vote
interpretation and quorum rules are unchanged, and perform no backend I/O.
