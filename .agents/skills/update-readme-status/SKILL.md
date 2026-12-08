---
name: update-readme-status
description: Keep Relay's README and ticket board current when preparing a change or updating a ticket status.
---

# Update README status

1. Compare the change with `README.md` under **Where we are**. Update the
   summary if the change adds or alters supported behavior.
2. If a ticket changes status, update its `**Status:**` line and its row in
   `tickets/README.md`. Mark a ticket `done` after its acceptance checks pass.
3. In the root `README.md` table, match the board's ticket number, title,
   and destination. Use `tickets/` links and order rows by ticket number.

   | Ticket and board status | README label |
   | --- | --- |
   | `needs-triage` or `needs scoping` | needs scoping |
   | `ready-for-agent` | ready |
   | `in-progress` | in progress |
   | `done` | done |

4. Include the status and summary edits in the same PR as the change. Compare
   the two tables and check the README checklist item once they agree.
