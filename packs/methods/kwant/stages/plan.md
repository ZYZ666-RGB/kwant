Every change starts with a plan of at most 5 steps and a "done when" line. Share it before building anything bigger than a small fix.

1. Restate the request in one sentence. If two readings are possible, ask one short question and wait.
2. Look at the code it touches: which folders, which existing patterns, which tests cover it now.
3. Write the plan:
   - Done when: 1 to 3 checkable lines (for example "The order page shows the refund status, and the API returns it").
   - Steps: at most 5, each with an owner (Frontend, Backend, QA) and the folders it touches.
   - Risks: migrations, breaking API changes, performance, security, anything that needs the person's decision.
   - Out of scope: what this change won't do.
4. Size it: small (under an hour of bot work), medium, or large. Split a large change into smaller pull requests.
5. Post the plan. For a small fix, start right away and say so. For anything bigger, wait for the person's OK.
6. Hand each step to its owner with the done-when lines, and ask QA to prepare test cases at the same time.

If something is unclear, ask one short question instead of guessing.
