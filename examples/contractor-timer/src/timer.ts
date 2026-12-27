// SPDX-License-Identifier: Apache-2.0
// contractor-timer — what a desktop timer does with Ever Pay (doc 09 §7):
//   1. open a flow with a heartbeat time source when the timer starts,
//   2. send a heartbeat while it runs (a flow whose heartbeats stop pauses by itself: nobody pays
//      for a laptop that went to sleep),
//   3. tick the earnings locally from the live stream's sync (no polling),
//   4. close the flow when the timer stops: the payer is charged for exactly the time accrued.
//
//   EVER_PAY_URL=http://localhost:8790 EVER_PAY_KEY=sk_test_… node src/timer.ts [--minutes 1]
//
// With no --payer/--payee it sets up a demo payee and payer on the fake rail first.

import EverPay, { earnedAmount, type Flow, type RateInput } from "@ever-pay/sdk";

export interface TimerOptions {
  pay: EverPay;
  payer: string;
  payee: string;
  rate: RateInput;
  /** How long the "work" lasts. */
  workMs: number;
  /** How often to send a heartbeat (well inside the lease). */
  heartbeatMs: number;
  /** Called on every tick with the earned amount (rounded down to the cent). */
  onTick?: (earned: string) => void;
  tickMs?: number;
  reference?: string;
}

/** Run one timer session and return the closed flow. */
export async function runTimer(o: TimerOptions): Promise<Flow> {
  const flow = await o.pay.flows.open(
    {
      payer: o.payer,
      payee: o.payee,
      rate: o.rate,
      time_source: { kind: "heartbeat", lease: "PT60S" },
      reference: o.reference ?? "contractor-timer",
    },
    { idempotencyKey: `timer-${o.payer}-${o.payee}-${Date.now()}` },
  );
  let latest = flow.sync;
  const live = o.pay.live.subscribe([`flow:${flow.id}`], {
    onSync: (s) => {
      latest = s;
    },
  });
  const beat = setInterval(() => {
    o.pay.flows.heartbeat(flow.id).catch(() => undefined);
  }, o.heartbeatMs);
  const tick = setInterval(() => o.onTick?.(earnedAmount(latest, Date.now())), o.tickMs ?? 1_000);
  try {
    await new Promise((r) => setTimeout(r, o.workMs));
  } finally {
    clearInterval(beat);
    clearInterval(tick);
    live.close();
  }
  return o.pay.flows.close(flow.id, { idempotencyKey: `timer-close-${flow.id}` });
}

/** A payee who connected and a payer with a saved card, on the fake rail (test mode only). */
export async function demoParties(pay: EverPay): Promise<{ payer: string; payee: string }> {
  const payee = await pay.payees.create({
    name: "Contractor",
    email: "contractor@example.com",
    country: "US",
  });
  const connect = await pay.payees.connectSession(payee.id);
  await pay.sessions.complete(connect.id, {});
  const payer = await pay.payers.create({ name: "Client Co", email: "ap@client.example" });
  const setup = await pay.payers.setupPaymentMethod(payer.id, { kind: "card" });
  await pay.sessions.complete(setup.id, {
    card: { number: "4242424242424242", exp_month: 12, exp_year: 2030, cvc: "123" },
  });
  return { payer: payer.id, payee: payee.id };
}

function arg(name: string): string | undefined {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : undefined;
}

async function main() {
  const key = process.env.EVER_PAY_KEY;
  if (!key) throw new Error("set EVER_PAY_KEY (a test key) and EVER_PAY_URL");
  const pay = new EverPay(key, { baseUrl: process.env.EVER_PAY_URL ?? "http://localhost:8790" });
  const parties =
    arg("payer") && arg("payee")
      ? { payer: arg("payer") as string, payee: arg("payee") as string }
      : await demoParties(pay);
  const minutes = Number(arg("minutes") ?? "0.25");
  const rate: RateInput = { amount: arg("rate") ?? "90.00", currency: "USD", per: "hour" };
  process.stdout.write(`Timer running at ${rate.amount} ${rate.currency} per hour…\n`);
  const closed = await runTimer({
    pay,
    ...parties,
    rate,
    workMs: minutes * 60_000,
    heartbeatMs: 20_000,
    onTick: (earned) => process.stdout.write(`\r  earned ${earned} ${rate.currency}   `),
  });
  process.stdout.write(
    `\nStopped. Flow ${closed.id} closed: accrued ${closed.accrued.amount}, charged ${closed.charged.amount} ${closed.charged.currency}.\n`,
  );
}

if (import.meta.url === `file://${process.argv[1]}` || process.argv[1]?.endsWith("timer.ts")) {
  main().catch((e: unknown) => {
    process.stderr.write(`${e instanceof Error ? e.message : String(e)}\n`);
    process.exit(1);
  });
}
