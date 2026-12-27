// SPDX-License-Identifier: Apache-2.0
/**
 * Screen states for data pages. Every load ends in exactly one of: the data, the page's empty
 * state, or a problem state. A refusal (a 4xx the API explains) never reads as "can't connect".
 */

import { classifyProblem, problemMessage } from "@ever-pay/api-client";
import { type Accessor, type JSX, type Resource, Show } from "solid-js";
import { cn } from "./cn";
import {
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Spinner,
} from "./primitives";

export function EmptyState(props: {
  title: string;
  description?: JSX.Element;
  action?: JSX.Element;
  icon?: JSX.Element;
  class?: string;
}) {
  return (
    <div
      class={cn(
        "flex flex-col items-center justify-center gap-2 px-6 py-12 text-center",
        props.class,
      )}
    >
      <Show when={props.icon}>
        <div class="mb-1 text-muted-foreground" aria-hidden="true">
          {props.icon}
        </div>
      </Show>
      <p class="text-sm font-medium">{props.title}</p>
      <Show when={props.description}>
        <p class="max-w-md text-sm text-muted-foreground">{props.description}</p>
      </Show>
      <Show when={props.action}>
        <div class="mt-3">{props.action}</div>
      </Show>
    </div>
  );
}

export function ProblemState(props: {
  error: unknown;
  subject: string;
  onRetry?: () => void;
  class?: string;
}) {
  const kind = () => classifyProblem(props.error);
  const view = () => {
    switch (kind()) {
      case "unauthenticated":
        return { title: "Sign in to continue", description: "Your session ended. Sign in again." };
      case "forbidden":
        return {
          title: "You don't have access",
          description: `This account can't view ${props.subject}.`,
        };
      case "not-found":
        return { title: "Not found", description: problemMessage(props.error) };
      case "unavailable":
        return {
          title: "Can't reach Ever Pay right now",
          description: `${problemMessage(props.error)} Try again in a moment.`,
        };
      case "refused":
        return { title: "The request was refused", description: problemMessage(props.error) };
      default:
        return { title: "Something went wrong", description: problemMessage(props.error) };
    }
  };
  return (
    <EmptyState
      class={props.class}
      title={view().title}
      description={view().description}
      action={
        <Show when={(kind() === "unavailable" || kind() === "failed") && props.onRetry}>
          <Button variant="secondary" onClick={() => props.onRetry?.()}>
            Try again
          </Button>
        </Show>
      }
    />
  );
}

export function Loading(props: { label?: string }) {
  return (
    <div class="flex justify-center py-12 text-muted-foreground">
      <Spinner class="h-5 w-5" label={props.label ?? "Loading"} />
    </div>
  );
}

/** Renders a resource: spinner, then the data, or the problem state. Keeps old data on refetch. */
export function Loaded<T>(props: {
  resource: Resource<T>;
  subject: string;
  onRetry?: () => void;
  children: (value: Accessor<NonNullable<T>>) => JSX.Element;
}) {
  return (
    <Show
      when={!props.resource.error || props.resource.latest}
      fallback={
        <ProblemState
          error={props.resource.error}
          subject={props.subject}
          onRetry={props.onRetry}
        />
      }
    >
      <Show when={props.resource.latest} fallback={<Loading />}>
        {(value) => props.children(value)}
      </Show>
    </Show>
  );
}

/** A titled card for one part of a page, with actions on the right. */
export function Section(props: {
  title: string;
  description?: JSX.Element;
  actions?: JSX.Element;
  children: JSX.Element;
  class?: string;
  level?: 2 | 3;
}) {
  return (
    <Card class={props.class ?? "mb-6"}>
      <CardHeader>
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div>
            <CardTitle level={props.level}>{props.title}</CardTitle>
            <Show when={props.description}>
              <CardDescription>{props.description}</CardDescription>
            </Show>
          </div>
          {props.actions}
        </div>
      </CardHeader>
      <CardContent>{props.children}</CardContent>
    </Card>
  );
}

/** "Load more" under a cursor-paged list. */
export function LoadMore(props: { hasMore: boolean; loading: boolean; onMore: () => void }) {
  return (
    <Show when={props.hasMore}>
      <div class="mt-4 flex justify-center">
        <Button variant="secondary" loading={props.loading} onClick={() => props.onMore()}>
          Load more
        </Button>
      </div>
    </Show>
  );
}

/** A page heading with an optional line of context and actions. */
export function PageHeader(props: {
  title: string;
  description?: JSX.Element;
  actions?: JSX.Element;
  eyebrow?: JSX.Element;
}) {
  return (
    <header class="mb-6 flex flex-wrap items-end justify-between gap-4">
      <div class="min-w-0">
        <Show when={props.eyebrow}>
          <div class="mb-1 text-xs text-muted-foreground">{props.eyebrow}</div>
        </Show>
        <h1 class="truncate text-2xl font-semibold tracking-tight">{props.title}</h1>
        <Show when={props.description}>
          <p class="mt-1 text-sm text-muted-foreground">{props.description}</p>
        </Show>
      </div>
      <Show when={props.actions}>
        <div class="flex flex-wrap gap-2">{props.actions}</div>
      </Show>
    </header>
  );
}
