---
name: multipart-review-ui
description: Must apply when reviewing BFTE web UI changes to controls, forms, layout, or user-facing interactions, whether in direct general review or delegated UI review.
only-roles: [reviewer]
---

# BFTE UI Review

Before starting, read `multipart-review-common` and follow its common contract. This is
a project-specific focused review extension, not a separate review workflow.

## Scope

Review the changed UI and its ordinary HTTP and enhanced interaction paths,
including module-provided UI rendered through `crates/node-ui-axum`.
Use the [UI conventions](../../../crates/node-ui-axum/CONVENTIONS.md) as context
for the current visual language and maintenance guidance, not as a new source of
stakeholder mandates. Read comparable existing screens, shared helpers in
`crates/node-ui-axum/src/fragments.rs`, the page shell in
`crates/node-ui-axum/src/page.rs`, and relevant styles in
`crates/node-ui-axum/assets/` before judging consistency.

Trace the scripts actually loaded and the changed route's markup. The current
page shell loads Alpine.js and Alpine AJAX. Overview uses an Alpine component
to receive server-rendered status fragments over SSE. Do not assume a
framework is active from documentation or attribute names alone, or demand a
framework migration as part of a UI fix.

Do not assume browser access or permission to submit forms, especially actions
that unlock a node, initialize or join a federation, or propose consensus
changes. If authorized browser inspection would resolve a concrete uncertainty,
use the project's available setup instructions; otherwise report the uncertainty
when it blocks a verdict. Do not require a preview skill or browser access.

## Review priorities

- **Existing patterns:** Check all changed elements against comparable BFTE
  UI: shared components, styles, spacing, action placement, and interaction
  conventions. For new or materially changed controls, compare the actual
  equivalent controls, shared helper implementations, and relevant styles,
  rather than assuming that global styles make an ad hoc control equivalent.
  Check both native buttons and submit inputs against the applicable PicoCSS
  and local CSS rules; they need not have identical styling. Use existing
  helpers where applicable, but do not invent a button-helper or icon
  requirement. Respect legitimate existing exceptions rather than making
  incidental markup a mandate. Establish an exception with a comparable
  control or documented rationale that fits the changed control's role;
  an assumed exception cannot justify PASS. Report unresolved evidence that
  blocks a verdict through the common contract.
- **Text and layout:** Check that labels explain actions, primary and secondary
  actions are distinguishable, and content remains usable on narrow screens.
  Look for misleading wording, crowded controls, or layouts that obscure the
  next action.
- **Accessible interaction:** Check semantic links and buttons, accessible
  names (especially icon-only controls), associated form labels, keyboard
  operation, visible focus, focus recovery after fragment updates or dialogs,
  and usable touch targets. Check that keyboard shortcuts do not cause
  repeat-triggered or duplicate submissions.
- **Form errors and response targets:** Check validation and submission failures
  through the affected ordinary HTTP and enhanced paths. Trace route responses,
  redirects, `src/error.rs`, and Alpine AJAX targets such as `x-target.error`
  and `x-sync` where used. Errors must reach the intended target and leave the
  form usable with actionable feedback and a retry path. Preserve appropriate
  user inputs without exposing passwords, secret mnemonics, or other private
  data. Flag silently lost errors or inputs and full-page responses accidentally
  inserted into fragments. Check affected ordinary HTTP behavior without
  assuming every browser convenience must work without JavaScript or inventing
  a project-wide no-JavaScript mandate.
- **Interaction states:** Check loading, disabled, empty, success, and failure
  states where affected. Look for duplicate submissions, stale controls, or
  updates that leave users unable to continue. Do not reject first-party browser
  conveniences merely for using JavaScript.
- **Claimed UX outcome:** Verify the intended user-visible improvement, not
  merely that the interaction functions. Choose concrete boundary examples
  proportionate to the changed workflow: a resized control should fit beside
  its peer actions on narrow screens; a long invite or peer key should not
  push an administration form outside its available workspace. Use relevant
  source, styles, or authorized inspection as evidence, without imposing an
  unrelated test matrix or requiring browser access.

## Findings

Use the multipart review reporting contract. For each finding, identify the
changed element or response path, the user-visible failure, and the requested
outcome. For consistency findings, cite a comparable existing component or
pattern so the fix is concrete rather than a personal redesign preference.
