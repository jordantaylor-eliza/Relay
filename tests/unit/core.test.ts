import { expect, test } from "bun:test";
import { isCommand } from "../../core/src/commands";
import { keyPart } from "../../core/src/log";
import { claimInput, sendInput, threadInput } from "../../core/src/schema";

const message = { thread: "work", id: "job", from: "lead", to: "builder", body: "Build it" };

test("storage keys encode Unicode identifiers as a single reversible path segment", () => {
  const identifier = "work/🛠?branch=main";
  const encoded = keyPart(identifier);

  expect(encoded).toMatch(/^[\w-]+$/);
  expect(Buffer.from(encoded, "base64url").toString("utf8")).toBe(identifier);
});

test("message identifiers accept up to 128 UTF-8 bytes and reject malformed Unicode", () => {
  const limit = "é".repeat(64);

  expect(sendInput.parse({ ...message, thread: limit }).thread).toBe(limit);
  expect(sendInput.safeParse({ ...message, thread: limit + "a" }).success).toBe(false);
  expect(sendInput.safeParse({ ...message, thread: "\uD800" }).success).toBe(false);
});

test("thread cursors accept zero and reject negative or fractional positions", () => {
  expect(threadInput.parse({ thread: message.thread, after: 0 }).after).toBe(0);
  expect(threadInput.safeParse({ thread: message.thread, after: -1 }).success).toBe(false);
  expect(threadInput.safeParse({ thread: message.thread, after: 0.5 }).success).toBe(false);
});

test("claim leases must be positive and at most one day", () => {
  const target = { thread: message.thread, id: message.id, agent: message.to, holder: "worker" };
  const oneDayMs = 86_400_000;

  expect(claimInput.parse({ ...target, leaseMs: oneDayMs }).leaseMs).toBe(oneDayMs);
  expect(claimInput.safeParse({ ...target, leaseMs: oneDayMs + 1 }).success).toBe(false);
  expect(claimInput.safeParse({ ...target, leaseMs: 0 }).success).toBe(false);
});

test("command lookup accepts registered names and rejects inherited properties", () => {
  expect(isCommand("send")).toBe(true);
  expect(isCommand("missing")).toBe(false);
  expect(isCommand("toString")).toBe(false);
  expect(isCommand("__proto__")).toBe(false);
});
