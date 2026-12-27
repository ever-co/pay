// SPDX-License-Identifier: Apache-2.0
/**
 * Who is signed in, on which account and mode, and what this deployment offers (`/v1/meta`).
 * A session is bound to one account and one mode; switching moves it to the twin account, and
 * every page's data reloads (the `epoch` changes) so test and live never mix on screen.
 */

import type { AuthMe, Meta } from "@ever-pay/api-client/types";
import {
  type Accessor,
  createContext,
  createResource,
  createSignal,
  type JSX,
  type Resource,
  useContext,
} from "solid-js";
import { api, setSessionEnded } from "./api";
import { hub } from "./live";

interface Session {
  me: Resource<AuthMe>;
  meta: Resource<Meta>;
  /** Changes whenever the account or mode changes; every page's loads depend on it. */
  epoch: Accessor<number>;
  livemode: () => boolean;
  switchMode: (mode: "live" | "test") => Promise<void>;
  signOut: () => Promise<void>;
  refresh: () => void;
  /** Deployment flag state (`BALANCE_PIPES`, …), all off unless the server says on. */
  flag: (name: string) => boolean;
}

const SessionContext = createContext<Session>();

export function SessionProvider(props: { children: JSX.Element }) {
  const [epoch, setEpoch] = createSignal(0);
  const [me, { refetch: refetchMe, mutate }] = createResource(epoch, () => api.auth.me());
  const [meta] = createResource(epoch, () => api.meta.retrieve());

  const session: Session = {
    me,
    meta,
    epoch,
    livemode: () => me.latest?.account.livemode ?? false,
    async switchMode(mode) {
      const next = await api.auth.switchMode(mode);
      mutate(next);
      setEpoch((e) => e + 1);
      hub.reconnect();
    },
    async signOut() {
      await api.auth.logout().catch(() => undefined);
      setSessionEnded(true);
      mutate(undefined);
      hub.close();
    },
    refresh() {
      setSessionEnded(false);
      setEpoch((e) => e + 1);
      void refetchMe();
    },
    flag: (name) => meta.latest?.flags?.[name] === true,
  };
  return <SessionContext.Provider value={session}>{props.children}</SessionContext.Provider>;
}

export function useSession(): Session {
  const s = useContext(SessionContext);
  if (!s) throw new Error("useSession outside SessionProvider");
  return s;
}

/**
 * A resource that reloads when the session's account or mode changes, and when `key` changes.
 * `key` returning `false`/`null`/`undefined` holds the load (a route param not yet known).
 */
export function useLoad<T, K = true>(
  fetcher: (key: K) => Promise<T>,
  key?: () => K | false | null | undefined,
) {
  const session = useSession();
  return createResource(
    () => {
      const k = key ? key() : (true as K);
      if (k === false || k === null || k === undefined) return null;
      return { epoch: session.epoch(), k };
    },
    (source) => fetcher(source.k as K),
  );
}
