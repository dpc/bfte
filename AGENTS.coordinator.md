---
only-roles: [coordinator]
---

## Prototype compatibility policy

BFTE is a work-in-progress prototype and does not currently support backward
compatibility.

- Do not require preservation of existing APIs, wire formats, database schemas,
  or persisted state when planning prototype changes.
- Do not add migrations, legacy compatibility paths, or compatibility shims
  unless the user explicitly requests them.
- This policy does not authorize deleting user data or activating changes
  without the user's approval.
