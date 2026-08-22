# Contract stability guarantees

## Anonymous ballot lifecycle

`anonvote` has one normal, forward-only state machine:

```text
Created -> Active -> Expired -> ResultPublished
```

Voting requires `Active` and a ledger timestamp strictly less than the ballot
deadline. Expiry begins at the exact deadline. Results can only be published
from `Expired`; after publication the result cannot be replaced through the
normal API.

Recovery is an exceptional rollback, not a normal transition. It requires
three distinct authenticated members of the immutable five-address committee,
can only move backward, is unavailable once a ballot is 30 days old, and is
limited to ten uses per 30-day epoch. Every recovery is stored in a separate
audit log and emits an event. Recovering to `Active` does not bypass the
original deadline.
