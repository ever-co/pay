// SPDX-License-Identifier: Apache-2.0
// `new EverPay(key)` — the resources mirror the API's nouns (doc 09 §2, doc 08 §3). Every method
// takes `RequestOptions` last (`idempotencyKey`, `approvalToken`, `signal`).

// Every id put into a path goes through `path`: one that is not an Ever Pay id makes the call
// reject with `InvalidIdError` and nothing is sent.

import {
  type ClientOptions,
  type PagePromise,
  path,
  type RequestOptions,
  Transport,
} from "./http.ts";
import { type LiveHandlers, type LiveOptions, type LiveSubscription, subscribe } from "./live.ts";
import type * as T from "./types.ts";
import { webhooks } from "./webhooks.ts";

const SIMULATED_CHARGE = { succeed: "succeed", fail: "fail", dispute: "dispute" } as const;

abstract class Resource {
  protected readonly t: Transport;
  constructor(t: Transport) {
    this.t = t;
  }
}

export class Pipes extends Resource {
  create(params: T.PipeCreateParams, opts?: RequestOptions) {
    return this.t.post<T.Pipe>("/v1/pipes", params, opts);
  }
  retrieve(id: string, opts?: RequestOptions) {
    return this.t.get<T.Pipe>(path`/v1/pipes/${id}`, undefined, opts);
  }
  list(opts?: RequestOptions): PagePromise<T.Pipe> {
    return this.t.list<T.Pipe>("/v1/pipes", {}, opts);
  }
  update(id: string, params: Partial<T.PipeCreateParams>, opts?: RequestOptions) {
    return this.t.patch<T.Pipe>(path`/v1/pipes/${id}`, params, opts);
  }
  /** One plain-English note per setting, with the flags each needs. */
  complianceNotes(id: string, opts?: RequestOptions) {
    return this.t.get<{ object: string; data?: T.ComplianceNote[]; [k: string]: unknown }>(
      path`/v1/pipes/${id}/compliance_notes`,
      undefined,
      opts,
    );
  }
  /** The notes for settings, without creating a pipe. */
  preview(params: T.PipeCreateParams, opts?: RequestOptions) {
    return this.t.request<Record<string, unknown>>(
      "POST",
      "/v1/pipes/preview",
      params,
      undefined,
      opts,
    );
  }
}

export class Payees extends Resource {
  create(params: T.PayeeCreateParams, opts?: RequestOptions) {
    return this.t.post<T.Payee>("/v1/payees", params, opts);
  }
  retrieve(id: string, opts?: RequestOptions) {
    return this.t.get<T.Payee>(path`/v1/payees/${id}`, undefined, opts);
  }
  list(
    params: T.ListParams & { external_id?: string } = {},
    opts?: RequestOptions,
  ): PagePromise<T.Payee> {
    return this.t.list<T.Payee>("/v1/payees", { ...params }, opts);
  }
  update(id: string, params: Partial<T.PayeeCreateParams>, opts?: RequestOptions) {
    return this.t.patch<T.Payee>(path`/v1/payees/${id}`, params, opts);
  }
  standing(id: string, opts?: RequestOptions) {
    return this.t.get<Record<string, unknown>>(path`/v1/payees/${id}/standing`, undefined, opts);
  }
  /** Earned, charged, and the payee's own provider balance, plus one sync per running flow. */
  balance(id: string, opts?: RequestOptions) {
    return this.t.get<T.PayeeBalance>(path`/v1/payees/${id}/balance`, undefined, opts);
  }
  charges(id: string, params: T.ListParams = {}, opts?: RequestOptions): PagePromise<T.Charge> {
    return this.t.list<T.Charge>(path`/v1/payees/${id}/charges`, { ...params }, opts);
  }
  /** The payee's own payouts at their provider, mirrored read-only. */
  payouts(id: string, opts?: RequestOptions) {
    return this.t.get<T.List<Record<string, unknown>>>(
      path`/v1/payees/${id}/payouts`,
      undefined,
      opts,
    );
  }
  state(id: string, opts?: RequestOptions) {
    return this.t.get<Record<string, unknown>>(path`/v1/payees/${id}/state`, undefined, opts);
  }
  /** Start connecting the payee's own provider account; send the payee to `url`. */
  connectSession(id: string, params: { return_url?: string } = {}, opts?: RequestOptions) {
    return this.t.post<T.ConnectSession>(path`/v1/payees/${id}/connect/sessions`, params, opts);
  }
  disconnect(id: string, opts?: RequestOptions) {
    return this.t.post<T.Payee>(path`/v1/payees/${id}/connect/disconnect`, {}, opts);
  }
  portalSession(id: string, opts?: RequestOptions) {
    return this.t.post<T.PortalSession>(path`/v1/payees/${id}/portal_sessions`, {}, opts);
  }
  offboard(id: string, opts?: RequestOptions) {
    return this.t.post<Record<string, unknown>>(path`/v1/payees/${id}/offboard`, {}, opts);
  }
}

export class Payers extends Resource {
  create(params: T.PayerCreateParams, opts?: RequestOptions) {
    return this.t.post<T.Payer>("/v1/payers", params, opts);
  }
  retrieve(id: string, opts?: RequestOptions) {
    return this.t.get<T.Payer>(path`/v1/payers/${id}`, undefined, opts);
  }
  list(
    params: T.ListParams & { external_id?: string; email?: string } = {},
    opts?: RequestOptions,
  ): PagePromise<T.Payer> {
    return this.t.list<T.Payer>("/v1/payers", { ...params }, opts);
  }
  update(id: string, params: Partial<T.PayerCreateParams>, opts?: RequestOptions) {
    return this.t.patch<T.Payer>(path`/v1/payers/${id}`, params, opts);
  }
  /** A hosted page where the payer saves a card or a US bank account once. */
  setupPaymentMethod(
    id: string,
    params: { kind?: "card" | "us_bank_account"; return_url?: string } = {},
    opts?: RequestOptions,
  ) {
    return this.t.post<T.SetupSession>(
      path`/v1/payers/${id}/payment_methods/setup_session`,
      params,
      opts,
    );
  }
  paymentMethods(id: string, opts?: RequestOptions) {
    return this.t.get<T.List<T.PaymentMethod>>(
      path`/v1/payers/${id}/payment_methods`,
      undefined,
      opts,
    );
  }
  removePaymentMethod(id: string, paymentMethod: string, opts?: RequestOptions) {
    return this.t.delete<T.PaymentMethod>(
      path`/v1/payers/${id}/payment_methods/${paymentMethod}`,
      opts,
    );
  }
  charges(id: string, params: T.ListParams = {}, opts?: RequestOptions): PagePromise<T.Charge> {
    return this.t.list<T.Charge>(path`/v1/payers/${id}/charges`, { ...params }, opts);
  }
  state(id: string, opts?: RequestOptions) {
    return this.t.get<Record<string, unknown>>(path`/v1/payers/${id}/state`, undefined, opts);
  }
  portalSession(id: string, opts?: RequestOptions) {
    return this.t.post<T.PortalSession>(path`/v1/payers/${id}/portal_sessions`, {}, opts);
  }
  offboard(id: string, opts?: RequestOptions) {
    return this.t.post<Record<string, unknown>>(path`/v1/payers/${id}/offboard`, {}, opts);
  }
  /** Adopt an authorization already made on the payee's account (Ever Now's checkout hold). */
  adoptReservation(
    id: string,
    params: { payee: string; rail_ref: string; amount: T.MoneyInput; expires_at?: string },
    opts?: RequestOptions,
  ) {
    return this.t.post<T.Reservation>(path`/v1/payers/${id}/reservations/adopt`, params, opts);
  }
  reservations(id: string, opts?: RequestOptions) {
    return this.t.get<T.List<T.Reservation>>(path`/v1/payers/${id}/reservations`, undefined, opts);
  }
}

/** Hosted sessions are public: the session id is the bearer (the pages behind `url` use these). */
export class Sessions extends Resource {
  retrieve(id: string, opts?: RequestOptions) {
    return this.t.get<T.HostedSession>(path`/v1/sessions/${id}`, undefined, opts);
  }
  /**
   * Finish a session. On the fake rail: `{}` for connect, `{ card: { number, exp_month, exp_year,
   * cvc } }` to save a card. On Stripe: `{ setup_intent: "seti_…" }` after Stripe.js confirms.
   */
  complete(id: string, params: Record<string, unknown> = {}, opts?: RequestOptions) {
    return this.t.post<T.HostedSession>(path`/v1/sessions/${id}/complete`, params, opts);
  }
}

export class Flows extends Resource {
  /** Fees per second and per hour, the first charge and the pipe's notes; nothing opens. */
  quote(params: T.FlowQuoteParams, opts?: RequestOptions) {
    return this.t.post<T.FlowQuote>("/v1/flows/quote", params, opts);
  }
  /** Open a flow. Above a mandate's threshold this throws `ConfirmationRequiredError`. */
  open(params: T.FlowOpenParams, opts?: RequestOptions) {
    return this.t.post<T.Flow>("/v1/flows", params, opts);
  }
  /** Alias of `open`. */
  create(params: T.FlowOpenParams, opts?: RequestOptions) {
    return this.open(params, opts);
  }
  retrieve(id: string, params: { expand?: "segments"[] } = {}, opts?: RequestOptions) {
    const q = params.expand?.length ? { "expand[]": params.expand.join(",") } : undefined;
    return this.t.get<T.Flow>(path`/v1/flows/${id}`, q, opts);
  }
  list(params: T.FlowListParams = {}, opts?: RequestOptions): PagePromise<T.Flow> {
    return this.t.list<T.Flow>("/v1/flows", { ...params }, opts);
  }
  /** Pause (a paused flow accrues nothing). Idempotent by state. */
  pause(id: string, opts?: RequestOptions) {
    return this.t.post<T.Flow>(path`/v1/flows/${id}/pause`, {}, opts);
  }
  resume(id: string, opts?: RequestOptions) {
    return this.t.post<T.Flow>(path`/v1/flows/${id}/resume`, {}, opts);
  }
  setRate(id: string, rate: T.RateInput, opts?: RequestOptions) {
    return this.t.post<T.Flow>(path`/v1/flows/${id}/rate`, { rate }, opts);
  }
  /** Close: the final checkpoint and the last capture for exactly what accrued. */
  close(id: string, opts?: RequestOptions) {
    return this.t.post<T.Flow>(path`/v1/flows/${id}/close`, {}, opts);
  }
  /** Keep a `heartbeat` flow's lease alive. */
  heartbeat(id: string, opts?: RequestOptions) {
    return this.t.post<T.Flow>(path`/v1/flows/${id}/heartbeat`, {}, opts);
  }
  segments(id: string, opts?: RequestOptions) {
    return this.t.get<T.List<T.Segment>>(path`/v1/flows/${id}/segments`, undefined, opts);
  }
  checkpoints(id: string, opts?: RequestOptions) {
    return this.t.get<T.List<T.Checkpoint>>(path`/v1/flows/${id}/checkpoints`, undefined, opts);
  }
  charges(id: string, opts?: RequestOptions) {
    return this.t.get<T.List<T.Charge>>(path`/v1/flows/${id}/charges`, undefined, opts);
  }
}

export class Charges extends Resource {
  retrieve(id: string, opts?: RequestOptions) {
    return this.t.get<T.Charge>(path`/v1/charges/${id}`, undefined, opts);
  }
  list(
    params: T.ListParams & { flow?: string } = {},
    opts?: RequestOptions,
  ): PagePromise<T.Charge> {
    return this.t.list<T.Charge>("/v1/charges", { ...params }, opts);
  }
  /** Refund on the payee's account; Ever's fee is reversed with it. Omit `amount` for all of it. */
  refund(id: string, params: { amount?: string } = {}, opts?: RequestOptions) {
    return this.t.post<T.Refund>(path`/v1/charges/${id}/refund`, params, opts);
  }
}

export class Disputes extends Resource {
  retrieve(id: string, opts?: RequestOptions) {
    return this.t.get<T.Dispute>(path`/v1/disputes/${id}`, undefined, opts);
  }
  list(opts?: RequestOptions): PagePromise<T.Dispute> {
    return this.t.list<T.Dispute>("/v1/disputes", {}, opts);
  }
  /** The evidence pack. */
  evidence(id: string, opts?: RequestOptions) {
    return this.t.get<Record<string, unknown>>(path`/v1/disputes/${id}/evidence`, undefined, opts);
  }
}

export class Reservations extends Resource {
  retrieve(id: string, opts?: RequestOptions) {
    return this.t.get<T.Reservation>(path`/v1/reservations/${id}`, undefined, opts);
  }
  /** Release an unused authorization. */
  release(id: string, opts?: RequestOptions) {
    return this.t.post<T.Reservation>(path`/v1/reservations/${id}/release`, {}, opts);
  }
  list(payer: string, opts?: RequestOptions) {
    return this.t.get<T.List<T.Reservation>>(
      path`/v1/payers/${payer}/reservations`,
      undefined,
      opts,
    );
  }
  adopt(
    payer: string,
    params: { payee: string; rail_ref: string; amount: T.MoneyInput; expires_at?: string },
    opts?: RequestOptions,
  ) {
    return this.t.post<T.Reservation>(path`/v1/payers/${payer}/reservations/adopt`, params, opts);
  }
}

export class Mandates extends Resource {
  create(params: T.MandateCreateParams, opts?: RequestOptions) {
    return this.t.post<T.Mandate>("/v1/mandates", params, opts);
  }
  retrieve(id: string, opts?: RequestOptions) {
    return this.t.get<T.Mandate>(path`/v1/mandates/${id}`, undefined, opts);
  }
  list(params: { payer?: string } = {}, opts?: RequestOptions): PagePromise<T.Mandate> {
    return this.t.list<T.Mandate>("/v1/mandates", { ...params }, opts);
  }
  /** Revoke, effective immediately. */
  revoke(id: string, opts?: RequestOptions) {
    return this.t.post<T.Mandate>(path`/v1/mandates/${id}/revoke`, {}, opts);
  }
}

export class Approvals extends Resource {
  retrieve(id: string, opts?: RequestOptions) {
    return this.t.get<T.Approval>(path`/v1/approvals/${id}`, undefined, opts);
  }
  /** A person signed in to the dashboard approves; the one-time value is returned once. */
  approve(id: string, opts?: RequestOptions) {
    return this.t.post<T.Approval>(path`/v1/approvals/${id}/approve`, {}, opts);
  }
}

export class ApiKeys extends Resource {
  /** The key's `secret` is in this response only. */
  create(params: T.ApiKeyCreateParams, opts?: RequestOptions) {
    return this.t.post<T.ApiKey>("/v1/api_keys", params, opts);
  }
  list(opts?: RequestOptions): PagePromise<T.ApiKey> {
    return this.t.list<T.ApiKey>("/v1/api_keys", {}, opts);
  }
  roll(id: string, opts?: RequestOptions) {
    return this.t.post<T.ApiKey>(path`/v1/api_keys/${id}/roll`, {}, opts);
  }
  revoke(id: string, opts?: RequestOptions) {
    return this.t.delete<T.ApiKey>(path`/v1/api_keys/${id}`, opts);
  }
}

export class Events extends Resource {
  list(params: T.EventListParams = {}, opts?: RequestOptions): PagePromise<T.Event> {
    return this.t.list<T.Event>("/v1/events", { ...params }, opts);
  }
  retrieve(id: string, opts?: RequestOptions) {
    return this.t.get<T.Event>(path`/v1/events/${id}`, undefined, opts);
  }
  redeliver(id: string, opts?: RequestOptions) {
    return this.t.post<Record<string, unknown>>(path`/v1/events/${id}/redeliver`, {}, opts);
  }
}

export class WebhookEndpoints extends Resource {
  /** The endpoint's `secret` is in this response only. */
  create(params: T.WebhookEndpointCreateParams, opts?: RequestOptions) {
    return this.t.post<T.WebhookEndpoint>("/v1/webhook_endpoints", params, opts);
  }
  retrieve(id: string, opts?: RequestOptions) {
    return this.t.get<T.WebhookEndpoint>(path`/v1/webhook_endpoints/${id}`, undefined, opts);
  }
  list(opts?: RequestOptions): PagePromise<T.WebhookEndpoint> {
    return this.t.list<T.WebhookEndpoint>("/v1/webhook_endpoints", {}, opts);
  }
  update(id: string, params: T.WebhookEndpointUpdateParams, opts?: RequestOptions) {
    return this.t.patch<T.WebhookEndpoint>(path`/v1/webhook_endpoints/${id}`, params, opts);
  }
  delete(id: string, opts?: RequestOptions) {
    return this.t.delete<T.WebhookEndpoint>(path`/v1/webhook_endpoints/${id}`, opts);
  }
  /** A new secret; the old one keeps signing for 24 hours. */
  rotateSecret(id: string, opts?: RequestOptions) {
    return this.t.post<T.WebhookEndpoint>(
      path`/v1/webhook_endpoints/${id}/rotate_secret`,
      {},
      opts,
    );
  }
  deliveries(id: string, opts?: RequestOptions) {
    return this.t.get<T.List<Record<string, unknown>>>(
      path`/v1/webhook_endpoints/${id}/deliveries`,
      undefined,
      opts,
    );
  }
}

/** Test mode: time you control. */
export class TestClocks extends Resource {
  create(params: { frozen_time: string; name?: string }, opts?: RequestOptions) {
    return this.t.post<T.TestClock>("/v1/test_clocks", params, opts);
  }
  retrieve(id: string, opts?: RequestOptions) {
    return this.t.get<T.TestClock>(path`/v1/test_clocks/${id}`, undefined, opts);
  }
  /** Runs every clock-bound job up to `to` and fires every webhook that would have fired. */
  advance(id: string, to: string, opts?: RequestOptions) {
    return this.t.post<T.TestClock>(path`/v1/test_clocks/${id}/advance`, { to }, opts);
  }
  delete(id: string, opts?: RequestOptions) {
    return this.t.delete<T.TestClock>(path`/v1/test_clocks/${id}`, opts);
  }
}

/** Test mode: fabricate the outside world. */
export class Simulations extends Resource {
  charge(id: string, action: "succeed" | "fail" | "dispute", opts?: RequestOptions) {
    const p = path`/v1/simulations/charges/${id}`;
    const verb = Object.hasOwn(SIMULATED_CHARGE, action) ? SIMULATED_CHARGE[action] : undefined;
    if (!verb) {
      return Promise.reject(new TypeError("the simulation is succeed, fail or dispute"));
    }
    return this.t.post<Record<string, unknown>>(
      typeof p === "string" ? `${p}/${verb}` : p,
      {},
      opts,
    );
  }
  declineNextCapture(reservation: string, opts?: RequestOptions) {
    return this.t.post<Record<string, unknown>>(
      path`/v1/simulations/reservations/${reservation}/decline_next_capture`,
      {},
      opts,
    );
  }
}

export class MetaResource extends Resource {
  retrieve(opts?: RequestOptions) {
    return this.t.get<T.Meta>("/v1/meta", undefined, opts);
  }
}

export class Live extends Resource {
  /** Subscribe to the live stream; `sub.earnedNano(flow)` ticks locally from the last sync. */
  subscribe(topics: string[], handlers: LiveHandlers = {}, opts?: LiveOptions): LiveSubscription {
    return subscribe(this.t, topics, handlers, opts);
  }
}

/** The Ever Pay client. */
export class EverPay {
  /** Verify webhook deliveries without a client. */
  static readonly webhooks = webhooks;

  readonly webhooks = webhooks;
  readonly pipes: Pipes;
  readonly payees: Payees;
  readonly payers: Payers;
  readonly sessions: Sessions;
  readonly flows: Flows;
  readonly charges: Charges;
  readonly disputes: Disputes;
  readonly reservations: Reservations;
  readonly mandates: Mandates;
  readonly approvals: Approvals;
  readonly apiKeys: ApiKeys;
  readonly events: Events;
  readonly webhookEndpoints: WebhookEndpoints;
  readonly testClocks: TestClocks;
  readonly simulations: Simulations;
  readonly meta: MetaResource;
  readonly live: Live;
  /** The transport, for routes this SDK does not wrap yet: `pay.http.get("/v1/…")`. */
  readonly http: Transport;

  constructor(key: string, opts: ClientOptions = {}) {
    const t = new Transport(key, opts);
    this.http = t;
    this.pipes = new Pipes(t);
    this.payees = new Payees(t);
    this.payers = new Payers(t);
    this.sessions = new Sessions(t);
    this.flows = new Flows(t);
    this.charges = new Charges(t);
    this.disputes = new Disputes(t);
    this.reservations = new Reservations(t);
    this.mandates = new Mandates(t);
    this.approvals = new Approvals(t);
    this.apiKeys = new ApiKeys(t);
    this.events = new Events(t);
    this.webhookEndpoints = new WebhookEndpoints(t);
    this.testClocks = new TestClocks(t);
    this.simulations = new Simulations(t);
    this.meta = new MetaResource(t);
    this.live = new Live(t);
  }
}
