// SPDX-License-Identifier: Apache-2.0
import { EmptyState, LinkButton } from "@ever-pay/kit";

export default function NotFound() {
  return (
    <EmptyState
      title="Page not found"
      description="There is no page here."
      action={<LinkButton href="/">Go to the overview</LinkButton>}
    />
  );
}
