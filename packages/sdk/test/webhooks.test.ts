// SPDX-License-Identifier: Apache-2.0
import { createHmac } from "node:crypto";
import { describe, expect, it } from "vitest";
import EverPay from "../src/index.ts";
import { sign, verify, WebhookVerificationError } from "../src/webhooks.ts";

const secret = "whsec_7SxeLj0fVISUF5z2J6zcHEqdm6FgwCve0b0PLuoBtig=";
const body = JSON.stringify({ id: "evt_01J", object: "event", type: "flow.paused" });
const now = 1_793_944_000;

// The server's two schemes, computed independently with node:crypto (crates/auth/src/lib.rs).
function serverHeaders(id: string, ts: number, b: string, s = secret) {
  const key = Buffer.from(s.slice("whsec_".length), "base64");
  const std = createHmac("sha256", key).update(`${id}.${ts}.${b}`).digest("base64");
  const mirror = createHmac("sha256", s).update(`${ts}.${b}`).digest("hex");
  return {
    "webhook-id": id,
    "webhook-timestamp": String(ts),
    "webhook-signature": `v1,${std}`,
    "Ever-Pay-Signature": `t=${ts},v1=${mirror}`,
  };
}

describe("webhooks.verify", () => {
  it("accepts both schemes as the server signs them", async () => {
    const ev = await verify(body, serverHeaders("msg_1", now, body), secret, {
      nowSeconds: now + 10,
    });
    expect(ev.type).toBe("flow.paused");
  });

  it("accepts each scheme alone", async () => {
    const h = serverHeaders("msg_1", now, body);
    const { "Ever-Pay-Signature": mirror, ...std } = h;
    await expect(verify(body, std, secret, { nowSeconds: now })).resolves.toBeTruthy();
    await expect(
      verify(body, { "ever-pay-signature": mirror }, secret, { nowSeconds: now }),
    ).resolves.toBeTruthy();
  });

  it("works with a Headers object, bytes and the static helper", async () => {
    const h = new Headers(serverHeaders("msg_2", now, body));
    const ev = await EverPay.webhooks.verify(new TextEncoder().encode(body), h, secret, {
      nowSeconds: now,
    });
    expect(ev.id).toBe("evt_01J");
  });

  it("refuses a tampered body, a wrong secret and a stale timestamp", async () => {
    const h = serverHeaders("msg_1", now, body);
    await expect(verify(`${body} `, h, secret, { nowSeconds: now })).rejects.toBeInstanceOf(
      WebhookVerificationError,
    );
    await expect(
      verify(body, h, "whsec_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=", { nowSeconds: now }),
    ).rejects.toThrow(/does not match/);
    await expect(verify(body, h, secret, { nowSeconds: now + 301 })).rejects.toThrow(/tolerance/);
    await expect(verify(body, h, secret, { nowSeconds: now - 301 })).rejects.toThrow(/tolerance/);
    await expect(verify(body, {}, secret, { nowSeconds: now })).rejects.toThrow(
      /no Ever Pay signature/,
    );
  });

  it("refuses when one present scheme is wrong", async () => {
    const h = serverHeaders("msg_1", now, body);
    const bad = { ...h, "Ever-Pay-Signature": `t=${now},v1=${"0".repeat(64)}` };
    await expect(verify(body, bad, secret, { nowSeconds: now })).rejects.toThrow(/does not match/);
  });

  it("accepts the old secret during a rotation", async () => {
    const old = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
    const h = serverHeaders("msg_3", now, body, old);
    await expect(verify(body, h, [secret, old], { nowSeconds: now })).resolves.toBeTruthy();
  });

  it("refuses an empty or short secret, signing or verifying", async () => {
    // a bare "whsec_" decodes to no key at all: anyone could compute the Standard signature
    for (const short of ["whsec_", "whsec_AAAAAAAAAAAAAAAAAAAA"]) {
      const forged = {
        "Ever-Pay-Signature": `t=${now},v1=${createHmac("sha256", short).update(`${now}.${body}`).digest("hex")}`,
      };
      await expect(verify(body, forged, short, { nowSeconds: now })).rejects.toThrow(/too short/);
      await expect(verify(body, forged, [secret, short], { nowSeconds: now })).rejects.toThrow(
        /too short/,
      );
      await expect(sign(body, short, { id: "msg_1" })).rejects.toThrow(/too short/);
    }
    // 16 bytes is enough; an unset old secret during a rotation is skipped
    const sixteen = "whsec_AAAAAAAAAAAAAAAAAAAAAA==";
    const h = await sign(body, sixteen, { id: "msg_1", timestampSeconds: now });
    await expect(verify(body, h, [sixteen, ""], { nowSeconds: now })).resolves.toBeTruthy();
  });

  it("sign() produces what the server produces", async () => {
    const mine = await sign(body, secret, { id: "msg_9", timestampSeconds: now });
    const theirs = serverHeaders("msg_9", now, body);
    expect(mine["webhook-signature"]).toBe(theirs["webhook-signature"]);
    expect(mine["ever-pay-signature"]).toBe(theirs["Ever-Pay-Signature"]);
  });
});
