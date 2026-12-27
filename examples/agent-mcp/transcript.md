# agent-mcp transcript

Recorded against `http://127.0.0.1:8990` (fake rail) and `http://127.0.0.1:8992/mcp` on 2026-11-06.

The integrator's server set the stage with its secret key:

- payee `pye_01M6QTSTSPAB5DZTYV0MZSZTYS` (connected), payer `pyr_01M6QTSTY7WXW03KJBD1J6WFQH` (card saved)
- mandate `mnd_01M6QTSV1Y9P2RA0X5VQ3FQ8S7`: only that payee, at most 200.00 USD per hour, at most 500.00 USD per flow, a person approves anything above 50.00 USD
- agent key `rk_test_…RTx6` (restricted, bound to the mandate). The agent never sees the secret key.

**initialize** → protocol `2026-07-28`, server `ever-pay-mcp`

**tools/list** → 16 tools: `ever_pay_close_flow`, `ever_pay_connect_payee`, `ever_pay_create_payee`, `ever_pay_create_payer`, `ever_pay_get_flow`, `ever_pay_get_next_charge`, `ever_pay_get_pipe_notes`, `ever_pay_get_receipts`, `ever_pay_list_events`, `ever_pay_list_pipes`, `ever_pay_open_flow`, `ever_pay_pause_flow`, `ever_pay_pay_for`, `ever_pay_quote_flow`, `ever_pay_resume_flow`, `ever_pay_save_payment_method`

**→ `ever_pay_quote_flow`** `{"payer":"pyr_01M6QTSTY7WXW03KJBD1J6WFQH","payee":"pye_01M6QTSTSPAB5DZTYV0MZSZTYS","rate":{"amount":"90.00","currency":"USD","per":"hour"}}`

> Quote: Ever's fee is 0.000125 per second (0.45 per hour); the first charge is up to 120.00 USD. Nothing opened.

**→ `ever_pay_pay_for`** `{"payer":"pyr_01M6QTSTY7WXW03KJBD1J6WFQH","payee":"pye_01M6QTSTSPAB5DZTYV0MZSZTYS","rate":{"amount":"90.00","currency":"USD","per":"hour"},"max_amount":{"amount":"45.00","currency":"USD"},"description":"translate the Q3 report","for":"PT30M","idempotency_key":"job-1793948708021"}`

> Paying for "translate the Q3 report": Flow flow_01M6QTSV7DV34MC985QEEE7034 is active at 90.00 USD per hour; accrued 0.00 USD, charged 0.00 USD. Next charge: up to 120.00 USD at 2026-11-06T08:25:08.166305000Z. Ever's fee: 0.000125 per second, 0.45 per hour. Close it with ever_pay_close_flow when the work is done.

**→ `ever_pay_get_next_charge`** `{"flow":"flow_01M6QTSV7DV34MC985QEEE7034"}`

> Next charge on flow_01M6QTSV7DV34MC985QEEE7034: up to 120.00 USD at 2026-11-06T08:25:08.166305000Z (capture).

**→ `ever_pay_pause_flow`** `{"flow":"flow_01M6QTSV7DV34MC985QEEE7034"}`

> Flow flow_01M6QTSV7DV34MC985QEEE7034 is paused (requested) at 90.00 USD per hour; accrued 0.04 USD, charged 0.00 USD. Next charge: up to 119.99 USD at 2026-11-06T08:25:08.166305000Z. Ever's fee: 0.000125 per second, 0.45 per hour.

**→ `ever_pay_resume_flow`** `{"flow":"flow_01M6QTSV7DV34MC985QEEE7034"}`

> Flow flow_01M6QTSV7DV34MC985QEEE7034 is active at 90.00 USD per hour; accrued 0.04 USD, charged 0.00 USD. Next charge: up to 119.99 USD at 2026-11-06T08:25:08.166305000Z. Ever's fee: 0.000125 per second, 0.45 per hour.

**→ `ever_pay_close_flow`** `{"flow":"flow_01M6QTSV7DV34MC985QEEE7034"}`

> Flow flow_01M6QTSV7DV34MC985QEEE7034 is closed at 90.00 USD per hour; accrued 0.04 USD, charged 0.00 USD. Ever's fee: 0.000125 per second, 0.45 per hour.

**→ `ever_pay_get_receipts`** `{"flow":"flow_01M6QTSV7DV34MC985QEEE7034"}`

> flow_01M6QTSV7DV34MC985QEEE7034: 1 charge(s), 1 checkpoint(s).

Above the mandate's threshold, a person must approve:

**→ `ever_pay_open_flow`** `{"payer":"pyr_01M6QTSTY7WXW03KJBD1J6WFQH","payee":"pye_01M6QTSTSPAB5DZTYV0MZSZTYS","rate":{"amount":"90.00","currency":"USD","per":"hour"},"cap":{"amount":"120.00","currency":"USD"},"idempotency_key":"big-1793948710487"}`

> A person must approve this before it runs: this flow is above the mandate's confirmation threshold of 50.00. Open http://127.0.0.1:8990/approvals/apr_01M6QTSXM8ZHBSJN4QFNT870TY to approve. After approval, call again with approval_token.  _(resultType: input_required)_

The client shows the person `http://127.0.0.1:8990/approvals/apr_01M6QTSXM8ZHBSJN4QFNT870TY`. Once they approve in the dashboard, the approval returns a one-time value and the agent calls again with the same arguments plus `approval_token` (or the client sends it in `inputResponses`).

Outside the mandate the API refuses outright, and the tool says why:

**→ `ever_pay_open_flow`** `{"payer":"pyr_01M6QTSTY7WXW03KJBD1J6WFQH","payee":"pye_01M6QTSTSPAB5DZTYV0MZSZTYS","rate":{"amount":"250.00","currency":"USD","per":"hour"},"cap":{"amount":"20.00","currency":"USD"}}`

> Ever Pay refused: forbidden — mandate mnd_01M6QTSV1Y9P2RA0X5VQ3FQ8S7: the rate is above the mandate's max_rate  _(isError)_

