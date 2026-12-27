// SPDX-License-Identifier: Apache-2.0
/** A cursor-paged list with "load more", reloading with the session's account and mode. */

import type { List } from "@ever-pay/api-client/types";
import { createSignal } from "solid-js";
import { useLoad } from "./session";

export function usePaged<T>(
  fetchPage: (cursor: string | null) => Promise<List<T>>,
  key?: () => unknown,
) {
  const [extra, setExtra] = createSignal<T[]>([]);
  const [cursor, setCursor] = createSignal<string | null>(null);
  const [hasMore, setHasMore] = createSignal(false);
  const [loading, setLoading] = createSignal(false);
  const [first, { refetch }] = useLoad(
    async () => {
      const page = await fetchPage(null);
      setExtra([]);
      setCursor(page.next_cursor);
      setHasMore(page.has_more && page.next_cursor !== null);
      return page;
    },
    key ? () => ({ k: key() }) : undefined,
  );
  return {
    first,
    items: (): T[] => [...(first.latest?.data ?? []), ...extra()],
    hasMore,
    loading,
    refetch: () => void refetch(),
    more: async () => {
      const c = cursor();
      if (!c || loading()) return;
      setLoading(true);
      try {
        const page = await fetchPage(c);
        setExtra((items) => [...items, ...page.data]);
        setCursor(page.next_cursor);
        setHasMore(page.has_more && page.next_cursor !== null);
      } finally {
        setLoading(false);
      }
    },
  };
}
