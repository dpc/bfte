# Consensus tests

`cargo test -p bfte-consensus-tests --test adversarial` runs the deterministic
adversarial schedules. Four fixed test keys identify independent disk-backed
peers. The scheduler controls signed message delivery, loss, duplication, timeout
votes, and process restart; protocol transitions do not race against wall-clock
timers. Temporary filenames are random, but keys, blocks, and schedules are not.

The timeout-fork schedules reproduce the original incompatible-output scenario:
one honest peer learns X, another votes X then times out, and two honest peers
subsequently notarize Y without X. The faulty leader selectively reveals its
signatures. Honest votes enter the sender's own consensus state before release,
and honest finality signatures come only from the core's signing callback.
Certificates and history are read back from the peers that actually assembled
them. No test helper synthesizes an honest quorum certificate.

After each successful state transition the harness consumes the activated
finalized prefix, remembers emitted blocks across restart, and checks both local
immutability and pairwise prefix compatibility. It advances the application
frontier only after this consumption. Six fixed schedules vary certificate-first
versus history-first delivery, restart boundaries, and subsequent honest message
order. A duplicate certificate crosses restart; a withheld vote is permanently
lost. Each schedule then requires three more finalized non-dummy blocks once
delivery is reliable.

A seventh schedule keeps one honest peer partitioned while the others finalize
four parent-linked blocks (timing out when the partitioned leader is needed).
It reveals only the latest certificate, demonstrates that importing the tip
alone fails, drops an incomplete ancestry stage across restart, and installs the
complete hash-fetched suffix atomically. It also retrieves the abandoned X QC
and payload by hash after restart and requires three more reliable finalized
blocks. Focused recovery tests exercise a full 32-block authenticated suffix,
oversized/empty/incomplete/corrupt stages, missing proofs, pins and anchor
revalidation. These are core resource/atomicity checks, not RPC load tests.

That progress assertion assumes a fixed committee, available empty-payload
proposals, responsive honest quorum, and the stated reliable delivery phase.
The harness exercises core transitions and actual database close/reopen, not the
node RPC/task scheduler, application modules, power-loss durability, exhaustive
interleavings, or a dynamic-membership proof.

The separate dummy-only bootstrap regression intentionally records a progress
limit: with application frontier and acknowledgement still zero, dummy QCs can
advance rounds 0 through 31, but no finalized non-dummy history advances the
application. At round 32 the existing node acknowledgement guard would wait,
and core committee admission rejects further unauthenticated evidence. The test
checks the core boundary after reopening every honest database; it does not run
or replace that node guard. Changing this behavior requires an explicit pacing
and membership-authentication decision, not a broader liveness assertion.
