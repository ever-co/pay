// SPDX-License-Identifier: Apache-2.0
/**
 * Goes to a URL a session or the server handed back: inside the app when it is on this origin
 * (the fake rail's hosted pages, return URLs to the dashboard), a full navigation otherwise
 * (Stripe's own Connect page). Only a relative or http(s) URL is followed (`safeUrl`); anything
 * else (`javascript:`, `data:`) throws and nothing happens.
 */

import { useNavigate } from "@solidjs/router";
import { safeUrl } from "./safe-url";

export function useGo(): (url: string) => void {
  const navigate = useNavigate();
  return (url: string) => {
    const safe = safeUrl(url);
    if (!safe)
      throw new Error("Ever Pay sent a link that is not a web page, so it was not opened.");
    const target = new URL(safe);
    if (target.origin === window.location.origin) {
      navigate(`${target.pathname}${target.search}${target.hash}`);
    } else {
      window.location.assign(target.toString());
    }
  };
}
