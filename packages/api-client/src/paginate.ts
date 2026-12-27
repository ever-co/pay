// SPDX-License-Identifier: Apache-2.0
/** Cursor pagination over `{data, has_more, next_cursor}` lists. */

import type { List } from "./types";

export type PageFetcher<T> = (cursor: string | null) => Promise<List<T>>;

/** Yields every item across pages, fetching the next page only when the previous is consumed. */
export async function* paginate<T>(fetchPage: PageFetcher<T>): AsyncGenerator<T, void, undefined> {
  let cursor: string | null = null;
  for (;;) {
    const page: List<T> = await fetchPage(cursor);
    for (const item of page.data) yield item;
    if (!page.has_more || !page.next_cursor || page.next_cursor === cursor) return;
    cursor = page.next_cursor;
  }
}

/** Collects up to `max` items (default 1 000) across pages. */
export async function listAll<T>(fetchPage: PageFetcher<T>, max = 1000): Promise<T[]> {
  const items: T[] = [];
  for await (const item of paginate(fetchPage)) {
    items.push(item);
    if (items.length >= max) break;
  }
  return items;
}

/**
 * A "load more" cursor for a UI list: holds the pages loaded so far and fetches the next one on
 * demand. Framework-free; the dashboard wraps it in signals.
 */
export class Pager<T> {
  items: T[] = [];
  hasMore = true;
  private cursor: string | null = null;
  private loading: Promise<void> | null = null;

  constructor(private readonly fetchPage: PageFetcher<T>) {}

  /** Loads the next page (no-op when a load is running or there are no more). */
  more(): Promise<void> {
    if (this.loading) return this.loading;
    if (!this.hasMore) return Promise.resolve();
    this.loading = this.fetchPage(this.cursor)
      .then((page) => {
        this.items = [...this.items, ...page.data];
        this.hasMore =
          page.has_more && page.next_cursor !== null && page.next_cursor !== this.cursor;
        this.cursor = page.next_cursor;
      })
      .finally(() => {
        this.loading = null;
      });
    return this.loading;
  }

  /** Starts over from the first page. */
  reset(): Promise<void> {
    this.items = [];
    this.hasMore = true;
    this.cursor = null;
    return this.more();
  }
}
