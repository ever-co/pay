// SPDX-License-Identifier: Apache-2.0
/** The dashboard's one API client: same origin, the session cookie, every POST idempotent. */

import { createClient } from "@ever-pay/api-client";
import { createSignal } from "solid-js";

const [sessionEnded, setSessionEnded] = createSignal(false);

/** True once any request came back 401 (signed out elsewhere, or the session expired). */
export { sessionEnded, setSessionEnded };

export const api = createClient({ onUnauthenticated: () => setSessionEnded(true) });
