// SPDX-License-Identifier: Apache-2.0
/**
 * Routes. The dashboard pages sit inside the shell (signed in); the sign-in page, the portal and
 * the hosted pages stand alone (a payee or payer reaches them from an integrator's app).
 */

import { Loading, Toaster } from "@ever-pay/kit";
import { Route, Router, type RouteSectionProps } from "@solidjs/router";
import { type Component, type JSX, lazy, Suspense } from "solid-js";
import { SessionProvider } from "./lib/session";
import { Shell } from "./Shell";

const page = (load: () => Promise<{ default: Component<RouteSectionProps> }>) => {
  const C = lazy(load);
  return (props: RouteSectionProps) => (
    <Suspense fallback={<Loading />}>
      <C {...props} />
    </Suspense>
  );
};

const Overview = page(() => import("./pages/Overview"));
const Payees = page(() => import("./pages/Payees"));
const PayeePage = page(() => import("./pages/Payee"));
const Payers = page(() => import("./pages/Payers"));
const PayerPage = page(() => import("./pages/Payer"));
const Flows = page(() => import("./pages/Flows"));
const FlowPage = page(() => import("./pages/Flow"));
const Pipes = page(() => import("./pages/Pipes"));
const PipeEditor = page(() => import("./pages/PipeEditor"));
const Developers = page(() => import("./pages/developers/Developers"));
const WebhookEndpointPage = page(() => import("./pages/developers/WebhookEndpoint"));
const SignIn = page(() => import("./pages/SignIn"));
const Portal = page(() => import("./pages/Portal"));
const HostedConnect = page(() => import("./pages/hosted/Connect"));
const HostedSaveMethod = page(() => import("./pages/hosted/SaveMethod"));
const HostedAuthenticated = page(() => import("./pages/hosted/Authenticated"));
const NotFound = page(() => import("./pages/NotFound"));

export function AppRoutes(): JSX.Element {
  return (
    <>
      <Route path="/sign-in" component={SignIn} />
      <Route path="/p/portal" component={Portal} />
      <Route path="/p/connect/:session" component={HostedConnect} />
      <Route path="/p/save-method/:session" component={HostedSaveMethod} />
      {/* the rail's return after a card's 3D Secure check; the payer may be signed out */}
      <Route path="/p/authenticated" component={HostedAuthenticated} />
      <Route path="/" component={Shell}>
        <Route path="/" component={Overview} />
        <Route path="/payees" component={Payees} />
        <Route path="/payees/:id" component={PayeePage} />
        <Route path="/payers" component={Payers} />
        <Route path="/payers/:id" component={PayerPage} />
        <Route path="/flows" component={Flows} />
        <Route path="/flows/:id" component={FlowPage} />
        <Route path="/pipes" component={Pipes} />
        <Route path="/pipes/new" component={PipeEditor} />
        <Route path="/pipes/:id" component={PipeEditor} />
        <Route path="/developers/webhooks/:id" component={WebhookEndpointPage} />
        <Route path="/developers/:tab?" component={Developers} />
        <Route path="*404" component={NotFound} />
      </Route>
    </>
  );
}

export function App() {
  return (
    <SessionProvider>
      <Router>{AppRoutes()}</Router>
      <Toaster />
    </SessionProvider>
  );
}
