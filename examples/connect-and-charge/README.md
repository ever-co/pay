# connect-and-charge

The whole money path in one curl script, on the fake rail: a payee connects their own account, a
payer saves a card, a flow runs, pauses, changes rate, resumes and closes; then the charges, the
payee's balance and the events.

```sh
EVER_PAY_URL=http://localhost:8790 EVER_PAY_KEY=sk_test_… ./connect-and-charge.sh 3
```

Needs `curl` and `jq`. On Stripe TEST the two hosted pages are completed by a person in a browser
(the script prints their links); on the fake rail the script completes them itself.
