# Internal message to a frozen account

A reproduction for the local stand of SDK 0.6.6 (`avm-dev-73418ea9bfba-sdk-21509f7d32ce`).

One contract is sender and target at once. The sender P is deployed externally and creates four targets in its own
DApp, with 10,000,000 SHELL each. The clock then jumps 1,000,000 seconds, so each target's rent (about 236,000,000
SHELL) exceeds its balance. `probe.poke` (owner key) sends `probe.touch` to a target with a callback; every touch
proposes a FUEL reserve of 1000 SHELL. `probe.result` records the callback's status and the SHELL it returned.

Each scenario pokes its own target four times:

| Scenario | Route | Value | Pokes 1–2 | Poke 3 | Poke 4 (target already frozen) |
|---|---|---|---|---|---|
| P → T1 | same DApp (local-free) | none | callback 56 | callback 12, target frozen | sender's call rejected: `InvalidFuelFee` |
| P → T2 | same DApp (local-free) | 3 SHELL | callback 56 | callback 12, target frozen | sender's call rejected: `InvalidFuelFee` |
| P → T4 | same DApp (local-free) | 1,000,000 SHELL | callback 56 | callback 12, target frozen | sender's call rejected: `InvalidFuelFee` |
| Q → T3 | cross-DApp (paid, reserve 1000 SHELL) | none | callback 56 | callback 12, target frozen | sender's call rejected: `InvalidFuelFee` |

Expected for poke 4, from [storage rent](../../docs/runtime-limits.md#storage-rent), the
[release notes](../../docs/release-notes.md) and status 12 in [statuses and errors](../../docs/statuses-and-errors.md):
the touch fails before WASM with status 12, pays the 3,000,000 FUEL rejection fee from its value or reserve, the
rest of its value returns, and the sender's call commits with a callback, as in poke 3.

Observed: the sender's whole external call is refused, whatever the value (none, 3 SHELL or 1,000,000 SHELL) and
whatever the route (a local-free message, or a cross-DApp message with a 1000 SHELL reserve). The sender's own state
change (`pokes`) is rolled back with it.

```bash
./repro.sh --out /tmp/frozen-local
```

The script needs `avm-contract-build`, `avm-local-stand` and `jq` from one distribution. It exits 0 when every poke
commits the sender's call and 1 when a poke rejects the sender's whole call.

Output on SDK 0.6.6 (DApp and account ids shortened):

```text
== local, no value (P -> T1)
   poke 1: call={"status":"ok","error":null,"status_code":null}
           sender: pokes=1 callbacks=5 last_status=56 shell_back=0; target unpaid=1 due=236000010
   poke 2: call={"status":"ok","error":null,"status_code":null}
           sender: pokes=2 callbacks=6 last_status=56 shell_back=0; target unpaid=2 due=236000010
   poke 3: call={"status":"ok","error":null,"status_code":null}
           sender: pokes=3 callbacks=7 last_status=12 shell_back=0; target unpaid=3 due=236000010
   poke 4: call={"status":"error","error":"call rejected canonical operation: local call charge failed: InvalidFuelFee","status_code":null}
           sender: pokes=3 callbacks=7 last_status=12 shell_back=0; target unpaid=3 due=236000010
== local, 3 SHELL (P -> T2)
   poke 1: call={"status":"ok","error":null,"status_code":null}
           sender: pokes=4 callbacks=8 last_status=56 shell_back=0; target unpaid=1 due=236000007
   poke 2: call={"status":"ok","error":null,"status_code":null}
           sender: pokes=5 callbacks=9 last_status=56 shell_back=0; target unpaid=2 due=236000004
   poke 3: call={"status":"ok","error":null,"status_code":null}
           sender: pokes=6 callbacks=10 last_status=12 shell_back=0; target unpaid=3 due=236000001
   poke 4: call={"status":"error","error":"call rejected canonical operation: local call charge failed: InvalidFuelFee","status_code":null}
           sender: pokes=6 callbacks=10 last_status=12 shell_back=0; target unpaid=3 due=236000001
== local, 1,000,000 SHELL (P -> T4)
   poke 1: call={"status":"ok","error":null,"status_code":null}
           sender: pokes=7 callbacks=11 last_status=56 shell_back=0; target unpaid=1 due=235000010
   poke 2: call={"status":"ok","error":null,"status_code":null}
           sender: pokes=8 callbacks=12 last_status=56 shell_back=0; target unpaid=2 due=234000010
   poke 3: call={"status":"ok","error":null,"status_code":null}
           sender: pokes=9 callbacks=13 last_status=12 shell_back=0; target unpaid=3 due=233000010
   poke 4: call={"status":"error","error":"call rejected canonical operation: local call charge failed: InvalidFuelFee","status_code":null}
           sender: pokes=9 callbacks=13 last_status=12 shell_back=0; target unpaid=3 due=233000010
== cross-DApp, no value (Q -> T3)
   poke 1: call={"status":"ok","error":null,"status_code":null}
           sender: pokes=1 callbacks=1 last_status=56 shell_back=1000; target unpaid=1 due=236000010
   poke 2: call={"status":"ok","error":null,"status_code":null}
           sender: pokes=2 callbacks=2 last_status=56 shell_back=1000; target unpaid=2 due=236000010
   poke 3: call={"status":"ok","error":null,"status_code":null}
           sender: pokes=3 callbacks=3 last_status=12 shell_back=1000; target unpaid=3 due=236000010
   poke 4: call={"status":"error","error":"call rejected canonical operation: local call charge failed: InvalidFuelFee","status_code":null}
           sender: pokes=3 callbacks=3 last_status=12 shell_back=1000; target unpaid=3 due=236000010
RESULT: a poke rejected the sender's whole call
```

`callbacks` also counts the four deploy callbacks of the targets.
