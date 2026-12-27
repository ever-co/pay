// SPDX-License-Identifier: Apache-2.0
/**
 * One method per route of the MVP surface (`specs/004-…/contracts/mvp-surface.md`). The nouns
 * mirror the SDK of doc 09 §2 so the dashboard reads like integrator code.
 */

import { type ClientOptions, createTransport, type RequestOptions, type Transport } from "./http";
import type {
  AdminAccount,
  AdminDispute,
  AdminOverview,
  AdminPlugins,
  AdminShapes,
  ApiKey,
  Approval,
  AuditEntry,
  AuthMe,
  Charge,
  ChargeListParams,
  Checkpoint,
  CompleteSessionParams,
  ComplianceNote,
  ConnectSession,
  CreateApiKeyParams,
  CreateMandateParams,
  CreatePayeeParams,
  CreatePayerParams,
  CreatePipeParams,
  CreateTestClockParams,
  CreateWebhookEndpointParams,
  Dispute,
  Event,
  EventListParams,
  Flow,
  FlowQuote,
  HostedSession,
  LedgerVerification,
  List,
  ListParams,
  Mandate,
  Meta,
  MirrorCheck,
  OpenFlowParams,
  Payee,
  PayeeBalance,
  PayeeStandingDoc,
  PayeeState,
  Payer,
  PayerState,
  PaymentMethod,
  Payout,
  Pipe,
  PipePreview,
  PipeSettings,
  PortalSession,
  PortalState,
  ReasonParams,
  ReconciliationCase,
  Reservation,
  Segment,
  SetRateParams,
  SetupSession,
  SetupSessionParams,
  TestClock,
  UpdatePayeeParams,
  UpdatePayerParams,
  UpdatePipeParams,
  UpdateWebhookEndpointParams,
  WebhookDelivery,
  WebhookEndpoint,
} from "./types";

/** Per-call options every method accepts. */
export type CallOptions = Pick<RequestOptions, "idempotencyKey" | "signal">;

const enc = encodeURIComponent;

type Query = RequestOptions["query"];

function q(params: object | undefined): Query {
  return params as Query;
}

export function createClient(options: ClientOptions = {}) {
  const t: Transport = createTransport(options);
  const get = <T>(path: string, query?: object, call?: CallOptions) =>
    t.request<T>("GET", path, { query: q(query), ...call });
  const post = <T>(path: string, body?: unknown, call?: CallOptions) =>
    t.request<T>("POST", path, { body: body ?? {}, ...call });
  const patch = <T>(path: string, body: unknown, call?: CallOptions) =>
    t.request<T>("PATCH", path, { body, ...call });
  const del = <T>(path: string, call?: CallOptions) => t.request<T>("DELETE", path, { ...call });

  return {
    transport: t,

    auth: {
      me: (call?: CallOptions) => get<AuthMe>("/auth/me", undefined, call),
      /**
       * The URL to send the browser to for sign-in: `loginPath` is a provider's `login_url` from
       * `meta.sign_in_providers`; without it, `/auth/login` (the first offered provider).
       */
      loginUrl: (returnTo?: string, loginPath = "/auth/login") =>
        t.url(loginPath, { return_to: returnTo }),
      devLogin: (email: string, call?: CallOptions) =>
        post<AuthMe>("/auth/dev-login", { email }, call),
      logout: (call?: CallOptions) => post<void>("/auth/logout", {}, call),
      switchMode: (mode: "live" | "test", call?: CallOptions) =>
        post<AuthMe>("/auth/switch", { mode }, call),
      /** Exchanges a portal link's credential for the scoped session cookie. */
      portal: (credential: string, call?: CallOptions) =>
        get<unknown>("/p/portal", { token: credential }, call), // vocab-ok: the API's query parameter name
    },

    meta: { retrieve: (call?: CallOptions) => get<Meta>("/v1/meta", undefined, call) },

    pipes: {
      create: (params: CreatePipeParams, call?: CallOptions) =>
        post<Pipe>("/v1/pipes", params, call),
      list: (params?: ListParams, call?: CallOptions) => get<List<Pipe>>("/v1/pipes", params, call),
      retrieve: (id: string, call?: CallOptions) =>
        get<Pipe>(`/v1/pipes/${enc(id)}`, undefined, call),
      update: (id: string, params: UpdatePipeParams, call?: CallOptions) =>
        patch<Pipe>(`/v1/pipes/${enc(id)}`, params, call),
      complianceNotes: (id: string, call?: CallOptions) =>
        get<List<ComplianceNote> & { flags_required?: string[]; flags_off?: string[] }>(
          `/v1/pipes/${enc(id)}/compliance_notes`,
          undefined,
          call,
        ),
      /** The notes and flags for settings without creating a pipe (the live pipe editor). */
      preview: (settings: PipeSettings, call?: CallOptions) =>
        post<PipePreview>("/v1/pipes/preview", settings, call),
    },

    payees: {
      create: (params: CreatePayeeParams, call?: CallOptions) =>
        post<Payee>("/v1/payees", params, call),
      list: (params?: ListParams, call?: CallOptions) =>
        get<List<Payee>>("/v1/payees", params, call),
      retrieve: (id: string, call?: CallOptions) =>
        get<Payee>(`/v1/payees/${enc(id)}`, undefined, call),
      update: (id: string, params: UpdatePayeeParams, call?: CallOptions) =>
        patch<Payee>(`/v1/payees/${enc(id)}`, params, call),
      standing: (id: string, call?: CallOptions) =>
        get<PayeeStandingDoc>(`/v1/payees/${enc(id)}/standing`, undefined, call),
      balance: (id: string, call?: CallOptions) =>
        get<PayeeBalance>(`/v1/payees/${enc(id)}/balance`, undefined, call),
      charges: (id: string, params?: ListParams, call?: CallOptions) =>
        get<List<Charge>>(`/v1/payees/${enc(id)}/charges`, params, call),
      payouts: (id: string, params?: ListParams, call?: CallOptions) =>
        get<List<Payout>>(`/v1/payees/${enc(id)}/payouts`, params, call),
      state: (id: string, call?: CallOptions) =>
        get<PayeeState>(`/v1/payees/${enc(id)}/state`, undefined, call),
      connectSession: (id: string, params: { return_url?: string } = {}, call?: CallOptions) =>
        post<ConnectSession>(`/v1/payees/${enc(id)}/connect/sessions`, params, call),
      disconnect: (id: string, call?: CallOptions) =>
        post<Payee>(`/v1/payees/${enc(id)}/connect/disconnect`, {}, call),
      portalSession: (id: string, call?: CallOptions) =>
        post<PortalSession>(`/v1/payees/${enc(id)}/portal_sessions`, {}, call),
      offboard: (id: string, call?: CallOptions) =>
        post<Payee>(`/v1/payees/${enc(id)}/offboard`, {}, call),
    },

    payers: {
      create: (params: CreatePayerParams, call?: CallOptions) =>
        post<Payer>("/v1/payers", params, call),
      list: (params?: ListParams, call?: CallOptions) =>
        get<List<Payer>>("/v1/payers", params, call),
      retrieve: (id: string, call?: CallOptions) =>
        get<Payer>(`/v1/payers/${enc(id)}`, undefined, call),
      update: (id: string, params: UpdatePayerParams, call?: CallOptions) =>
        patch<Payer>(`/v1/payers/${enc(id)}`, params, call),
      setupSession: (id: string, params: SetupSessionParams = {}, call?: CallOptions) =>
        post<SetupSession>(`/v1/payers/${enc(id)}/payment_methods/setup_session`, params, call),
      paymentMethods: (id: string, params?: ListParams, call?: CallOptions) =>
        get<List<PaymentMethod>>(`/v1/payers/${enc(id)}/payment_methods`, params, call),
      removePaymentMethod: (id: string, pm: string, call?: CallOptions) =>
        del<PaymentMethod>(`/v1/payers/${enc(id)}/payment_methods/${enc(pm)}`, call),
      charges: (id: string, params?: ListParams, call?: CallOptions) =>
        get<List<Charge>>(`/v1/payers/${enc(id)}/charges`, params, call),
      state: (id: string, call?: CallOptions) =>
        get<PayerState>(`/v1/payers/${enc(id)}/state`, undefined, call),
      portalSession: (id: string, call?: CallOptions) =>
        post<PortalSession>(`/v1/payers/${enc(id)}/portal_sessions`, {}, call),
      offboard: (id: string, call?: CallOptions) =>
        post<Payer>(`/v1/payers/${enc(id)}/offboard`, {}, call),
      adoptReservation: (id: string, params: { reference: string }, call?: CallOptions) =>
        post<Reservation>(`/v1/payers/${enc(id)}/reservations/adopt`, params, call),
      reservations: (id: string, params?: ListParams, call?: CallOptions) =>
        get<List<Reservation>>(`/v1/payers/${enc(id)}/reservations`, params, call),
    },

    flows: {
      quote: (params: OpenFlowParams, call?: CallOptions) =>
        post<FlowQuote>("/v1/flows/quote", params, call),
      open: (params: OpenFlowParams, call?: CallOptions) => post<Flow>("/v1/flows", params, call),
      list: (
        params?: ListParams & { payer?: string; payee?: string; status?: string },
        call?: CallOptions,
      ) => get<List<Flow>>("/v1/flows", params, call),
      retrieve: (id: string, call?: CallOptions) =>
        get<Flow>(`/v1/flows/${enc(id)}`, undefined, call),
      pause: (id: string, params: ReasonParams = {}, call?: CallOptions) =>
        post<Flow>(`/v1/flows/${enc(id)}/pause`, params, call),
      resume: (id: string, params: ReasonParams = {}, call?: CallOptions) =>
        post<Flow>(`/v1/flows/${enc(id)}/resume`, params, call),
      setRate: (id: string, params: SetRateParams, call?: CallOptions) =>
        post<Flow>(`/v1/flows/${enc(id)}/rate`, params, call),
      close: (id: string, params: ReasonParams = {}, call?: CallOptions) =>
        post<Flow>(`/v1/flows/${enc(id)}/close`, params, call),
      heartbeat: (id: string, call?: CallOptions) =>
        post<Flow>(`/v1/flows/${enc(id)}/heartbeat`, {}, call),
      segments: (id: string, params?: ListParams, call?: CallOptions) =>
        get<List<Segment>>(`/v1/flows/${enc(id)}/segments`, params, call),
      checkpoints: (id: string, params?: ListParams, call?: CallOptions) =>
        get<List<Checkpoint>>(`/v1/flows/${enc(id)}/checkpoints`, params, call),
      charges: (id: string, params?: ListParams, call?: CallOptions) =>
        get<List<Charge>>(`/v1/flows/${enc(id)}/charges`, params, call),
    },

    charges: {
      list: (params?: ChargeListParams, call?: CallOptions) =>
        get<List<Charge>>("/v1/charges", params, call),
      retrieve: (id: string, call?: CallOptions) =>
        get<Charge>(`/v1/charges/${enc(id)}`, undefined, call),
      refund: (id: string, params: { amount?: string; reason?: string } = {}, call?: CallOptions) =>
        post<Charge>(`/v1/charges/${enc(id)}/refund`, params, call),
    },

    disputes: {
      list: (params?: ListParams, call?: CallOptions) =>
        get<List<Dispute>>("/v1/disputes", params, call),
      retrieve: (id: string, call?: CallOptions) =>
        get<Dispute>(`/v1/disputes/${enc(id)}`, undefined, call),
      /** The evidence pack's download URL (the browser fetches it with the session). */
      evidenceUrl: (id: string) => t.url(`/v1/disputes/${enc(id)}/evidence`),
    },

    reservations: {
      retrieve: (id: string, call?: CallOptions) =>
        get<Reservation>(`/v1/reservations/${enc(id)}`, undefined, call),
      release: (id: string, call?: CallOptions) =>
        post<Reservation>(`/v1/reservations/${enc(id)}/release`, {}, call),
    },

    mandates: {
      create: (params: CreateMandateParams, call?: CallOptions) =>
        post<Mandate>("/v1/mandates", params, call),
      list: (params?: ListParams & { payer?: string; grantee?: string }, call?: CallOptions) =>
        get<List<Mandate>>("/v1/mandates", params, call),
      retrieve: (id: string, call?: CallOptions) =>
        get<Mandate>(`/v1/mandates/${enc(id)}`, undefined, call),
      revoke: (id: string, call?: CallOptions) =>
        post<Mandate>(`/v1/mandates/${enc(id)}/revoke`, {}, call),
    },

    approvals: {
      retrieve: (id: string, call?: CallOptions) =>
        get<Approval>(`/v1/approvals/${enc(id)}`, undefined, call),
      approve: (id: string, call?: CallOptions) =>
        post<Approval>(`/v1/approvals/${enc(id)}/approve`, {}, call),
    },

    apiKeys: {
      create: (params: CreateApiKeyParams, call?: CallOptions) =>
        post<ApiKey>("/v1/api_keys", params, call),
      list: (params?: ListParams, call?: CallOptions) =>
        get<List<ApiKey>>("/v1/api_keys", params, call),
      roll: (id: string, call?: CallOptions) =>
        post<ApiKey>(`/v1/api_keys/${enc(id)}/roll`, {}, call),
      revoke: (id: string, call?: CallOptions) => del<ApiKey>(`/v1/api_keys/${enc(id)}`, call),
    },

    events: {
      list: (params?: EventListParams, call?: CallOptions) =>
        get<List<Event>>("/v1/events", params, call),
      retrieve: (id: string, call?: CallOptions) =>
        get<Event>(`/v1/events/${enc(id)}`, undefined, call),
      redeliver: (id: string, params: { endpoint?: string } = {}, call?: CallOptions) =>
        post<WebhookDelivery>(`/v1/events/${enc(id)}/redeliver`, params, call),
    },

    webhookEndpoints: {
      create: (params: CreateWebhookEndpointParams, call?: CallOptions) =>
        post<WebhookEndpoint>("/v1/webhook_endpoints", params, call),
      list: (params?: ListParams, call?: CallOptions) =>
        get<List<WebhookEndpoint>>("/v1/webhook_endpoints", params, call),
      retrieve: (id: string, call?: CallOptions) =>
        get<WebhookEndpoint>(`/v1/webhook_endpoints/${enc(id)}`, undefined, call),
      update: (id: string, params: UpdateWebhookEndpointParams, call?: CallOptions) =>
        patch<WebhookEndpoint>(`/v1/webhook_endpoints/${enc(id)}`, params, call),
      delete: (id: string, call?: CallOptions) =>
        del<WebhookEndpoint>(`/v1/webhook_endpoints/${enc(id)}`, call),
      rotateSecret: (id: string, call?: CallOptions) =>
        post<WebhookEndpoint>(`/v1/webhook_endpoints/${enc(id)}/rotate_secret`, {}, call),
      deliveries: (id: string, params?: ListParams, call?: CallOptions) =>
        get<List<WebhookDelivery>>(`/v1/webhook_endpoints/${enc(id)}/deliveries`, params, call),
    },

    testClocks: {
      create: (params: CreateTestClockParams, call?: CallOptions) =>
        post<TestClock>("/v1/test_clocks", params, call),
      /** Not in the MVP surface; the dashboard falls back to the clocks it created (runbook). */
      list: (params?: ListParams, call?: CallOptions) =>
        get<List<TestClock>>("/v1/test_clocks", params, call),
      retrieve: (id: string, call?: CallOptions) =>
        get<TestClock>(`/v1/test_clocks/${enc(id)}`, undefined, call),
      advance: (id: string, to: string, call?: CallOptions) =>
        post<TestClock>(`/v1/test_clocks/${enc(id)}/advance`, { to }, call),
      delete: (id: string, call?: CallOptions) =>
        del<TestClock>(`/v1/test_clocks/${enc(id)}`, call),
    },

    simulations: {
      charge: (id: string, outcome: "succeed" | "fail" | "dispute", call?: CallOptions) =>
        post<Charge>(`/v1/simulations/charges/${enc(id)}/${outcome}`, {}, call),
      declineNextCapture: (reservation: string, call?: CallOptions) =>
        post<Reservation>(
          `/v1/simulations/reservations/${enc(reservation)}/decline_next_capture`,
          {},
          call,
        ),
    },

    sessions: {
      retrieve: (id: string, call?: CallOptions) =>
        get<HostedSession>(`/v1/sessions/${enc(id)}`, undefined, call),
      complete: (id: string, params: CompleteSessionParams, call?: CallOptions) =>
        post<HostedSession>(`/v1/sessions/${enc(id)}/complete`, params, call),
    },

    portal: {
      state: (call?: CallOptions) => get<PortalState>("/v1/portal/state", undefined, call),
    },

    live: {
      /** The SSE URL for a set of topics (`flow:flow_…`, `payee:pye_…`, `payer:pyr_…`, `account`). */
      url: (topics: string[]) => t.url("/v1/live", { topics: topics.join(",") }),
    },
  };
}

export type EverPayClient = ReturnType<typeof createClient>;

/** The staff client for `/admin/v1/*` on the admin origin. */
export function createAdminClient(options: ClientOptions = {}) {
  const t = createTransport(options);
  const get = <T>(path: string, query?: object, call?: CallOptions) =>
    t.request<T>("GET", path, { query: q(query), ...call });
  const post = <T>(path: string, call?: CallOptions) =>
    t.request<T>("POST", path, { body: {}, ...call });
  return {
    transport: t,
    overview: (call?: CallOptions) => get<AdminOverview>("/admin/v1/overview", undefined, call),
    accounts: (call?: CallOptions) =>
      get<List<AdminAccount>>("/admin/v1/accounts", undefined, call),
    reconciliationCases: (call?: CallOptions) =>
      get<List<ReconciliationCase>>("/admin/v1/reconciliation_cases", undefined, call),
    disputes: (call?: CallOptions) =>
      get<List<AdminDispute>>("/admin/v1/disputes", undefined, call),
    /** The evidence pack for a dispute (open question: the staff route is not served yet). */
    evidenceUrl: (id: string) => t.url(`/admin/v1/disputes/${enc(id)}/evidence`),
    plugins: (call?: CallOptions) => get<AdminPlugins>("/admin/v1/plugins", undefined, call),
    audit: (call?: CallOptions) => get<List<AuditEntry>>("/admin/v1/audit", undefined, call),
    pipeNotes: (call?: CallOptions) => get<AdminShapes>("/admin/v1/pipes/notes", undefined, call),
    verifyLedger: (call?: CallOptions) => post<LedgerVerification>("/admin/v1/verify-ledger", call),
    mirrorCheck: (call?: CallOptions) => post<MirrorCheck>("/admin/v1/mirror-check", call),
  };
}

export type EverPayAdminClient = ReturnType<typeof createAdminClient>;
