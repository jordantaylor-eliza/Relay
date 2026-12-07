import { afterEach, beforeEach, describe, expect, setSystemTime, test } from "bun:test";
import {
  ackInbox,
  claimInbox,
  PreconditionError,
  readFocus,
  readInbox,
  readLessons,
  readThread,
  sendMessage,
  writeFocus,
  writeLessons,
  type Storage,
} from "../../core/src";
import { backends, type Fixture } from "./fixture";

const requestedBackend = process.env.RELAY_TEST_BACKEND;
if (requestedBackend && !backends.some(backend => backend.name === requestedBackend)) {
  throw new Error(`Unknown conformance backend: ${requestedBackend}`);
}

for (const { name, open } of backends) {
  if (requestedBackend && requestedBackend !== name) continue;

  describe(name, () => {
    const create = { ifNoneMatch: "*" } as const;
    const message = { thread: "work", id: "job", from: "lead", to: "builder", body: "Build it" };
    const claim = { thread: message.thread, id: message.id, agent: message.to, holder: "worker-1", leaseMs: 1000 };
    let fixture: Fixture;
    let storage: Storage;

    beforeEach(async () => {
      fixture = await open();
      storage = fixture.storage;
    });

    afterEach(async () => {
      setSystemTime();
      await fixture.close();
    });

    test("get missing object returns null", async () => {
      expect(await storage.get("missing")).toBeNull();
    });

    test("head missing object returns null", async () => {
      expect(await storage.head("missing")).toBeNull();
    });

    test("put returns the etag used by head and get", async () => {
      const result = await storage.put("key", "hello", create);
      expect(result.etag).not.toBeEmpty();
      expect(await storage.head("key")).toEqual(result);
      expect(await storage.get("key")).toEqual({ ...result, body: "hello" });
    });

    test("empty bodies round-trip", async () => {
      await storage.put("empty", "", create);
      expect(await storage.get("empty")).toMatchObject({ body: "" });
    });

    test("conditional create leaves an existing value intact", async () => {
      await storage.put("key", "original", create);
      await expect(storage.put("key", "replacement", create)).rejects.toBeInstanceOf(PreconditionError);
      expect(await storage.get("key")).toMatchObject({ body: "original" });
    });

    test("conditional replace requires an existing object", async () => {
      await expect(storage.put("key", "replacement", { ifMatch: '"absent"' })).rejects.toBeInstanceOf(PreconditionError);
      expect(await storage.get("key")).toBeNull();
    });

    test("matching etag replaces the object and changes the etag", async () => {
      const first = await storage.put("key", "first", create);
      const second = await storage.put("key", "second", { ifMatch: first.etag });
      expect(second.etag).not.toBe(first.etag);
      expect(await storage.get("key")).toEqual({ ...second, body: "second" });
    });

    test("stale etag cannot overwrite a replacement", async () => {
      const first = await storage.put("key", "first", create);
      await storage.put("key", "second", { ifMatch: first.etag });
      await expect(storage.put("key", "third", { ifMatch: first.etag })).rejects.toBeInstanceOf(PreconditionError);
      expect(await storage.get("key")).toMatchObject({ body: "second" });
    });

    test("concurrent clients have one create winner", async () => {
      const results = await Promise.allSettled([
        storage.put("key", "one", create),
        fixture.peer.put("key", "two", create),
      ]);
      expect(results.map(result => result.status).sort()).toEqual(["fulfilled", "rejected"]);
      for (const result of results) {
        if (result.status === "rejected") expect(result.reason).toBeInstanceOf(PreconditionError);
      }
    });

    test("concurrent replacements have one winner", async () => {
      const { etag } = await storage.put("key", "first", create);
      const results = await Promise.allSettled([
        storage.put("key", "one", { ifMatch: etag }),
        fixture.peer.put("key", "two", { ifMatch: etag }),
      ]);
      expect(results.map(result => result.status).sort()).toEqual(["fulfilled", "rejected"]);
      for (const result of results) {
        if (result.status === "rejected") expect(result.reason).toBeInstanceOf(PreconditionError);
      }
    });

    test("list filters by literal prefix and returns every page in key order", async () => {
      const keys = ["root_%/c", "root_%/b", "root_%/a&b", "rootx%/a", "unrelated"];
      for (const key of keys) await storage.put(key, key, create);
      expect(await storage.list("root_%/")).toEqual(["root_%/a&b", "root_%/b", "root_%/c"]);
    });

    test("a second client sees committed values", async () => {
      await storage.put("shared", "visible", create);
      expect(await fixture.peer.get("shared")).toMatchObject({ body: "visible" });
    });

    test("thread sequences start at one and are independent", async () => {
      const first = await sendMessage(storage, message);
      const second = await sendMessage(storage, { ...message, thread: "other" });
      expect([first.seq, second.seq]).toEqual([1, 1]);
    });

    test("concurrent sends produce a gap-free thread", async () => {
      const inputs = Array.from({ length: 12 }, (_, i) => ({ ...message, id: `job-${i}` }));
      await Promise.all(inputs.map((input, i) => sendMessage(i % 2 ? storage : fixture.peer, input)));
      const entries = await readThread(storage, { thread: message.thread });
      expect(entries.map(entry => entry.seq)).toEqual(inputs.map((_, i) => i + 1));
      expect(new Set(entries.map(entry => entry.id))).toEqual(new Set(inputs.map(input => input.id)));
    });

    test("retrying a message id returns the original committed message", async () => {
      const original = await sendMessage(storage, message);
      expect(await sendMessage(fixture.peer, { ...message, body: "retry" })).toEqual(original);
      expect(await readThread(storage, { thread: message.thread })).toEqual([original]);
    });

    test("concurrent retries with the same id share one sequence", async () => {
      const entries = await Promise.all([
        sendMessage(storage, message),
        sendMessage(fixture.peer, { ...message, body: "replay" }),
      ]);
      expect(entries[1]).toEqual(entries[0]);
      expect(await readThread(storage, { thread: message.thread })).toEqual(entries.slice(0, 1));
    });

    test("a stream resumes strictly after its cursor", async () => {
      const first = await sendMessage(storage, message);
      const next = await sendMessage(storage, { ...message, id: "later" });
      expect(await readThread(storage, { thread: message.thread, after: first.seq })).toEqual([next]);
    });

    test("an inbox contains only messages addressed to that agent", async () => {
      const entry = await sendMessage(storage, message);
      await sendMessage(storage, { ...message, id: "private", to: "other" });
      expect(await readInbox(storage, { agent: message.to })).toEqual([entry]);
    });

    test("another agent cannot claim an inbox message", async () => {
      await sendMessage(storage, message);
      expect(await claimInbox(storage, { ...claim, agent: "other" })).toBeNull();
    });

    test("concurrent inbox claims have one winner", async () => {
      await sendMessage(storage, message);
      const claims = await Promise.all([
        claimInbox(storage, claim),
        claimInbox(fixture.peer, { ...claim, holder: "worker-2" }),
      ]);
      expect(claims.filter(Boolean)).toHaveLength(1);
    });

    test("an expired claim can be retaken with a higher fencing token", async () => {
      await sendMessage(storage, message);
      const first = await claimInbox(storage, claim);
      if (!first) throw new Error("Expected a claim");
      setSystemTime(first.expiresAt + 1);
      expect(await claimInbox(fixture.peer, claim)).toMatchObject({ token: first.token + 1 });
    });

    test("acknowledging with a stale token cannot remove a message", async () => {
      const entry = await sendMessage(storage, message);
      const first = await claimInbox(storage, claim);
      if (!first) throw new Error("Expected a claim");
      setSystemTime(first.expiresAt + 1);
      expect(await claimInbox(fixture.peer, claim)).toMatchObject({ token: first.token + 1 });
      expect(await ackInbox(storage, { ...claim, token: first.token })).toBe(false);
      expect(await readInbox(storage, { agent: message.to })).toEqual([entry]);
    });

    test("an acknowledged message leaves the inbox and success can be retried", async () => {
      await sendMessage(storage, message);
      const lease = await claimInbox(storage, claim);
      if (!lease) throw new Error("Expected a claim");
      const acknowledgement = { ...claim, token: lease.token };
      expect(await ackInbox(storage, acknowledgement)).toBe(true);
      expect(await ackInbox(fixture.peer, acknowledgement)).toBe(true);
      expect(await readInbox(storage, { agent: message.to })).toEqual([]);
      expect(await claimInbox(fixture.peer, claim)).toBeNull();
    });

    test("focus updates reject stale etags", async () => {
      expect(await readFocus(storage)).toBeNull();
      const { etag } = await writeFocus(storage, { body: "# First", etag: null });
      await writeFocus(storage, { body: "# Second", etag });
      await expect(writeFocus(storage, { body: "# Stale", etag })).rejects.toBeInstanceOf(PreconditionError);
      expect(await readFocus(storage)).toMatchObject({ body: "# Second" });
    });

    test("lesson index updates reject stale etags", async () => {
      expect(await readLessons(storage)).toBeNull();
      const { etag } = await writeLessons(storage, { lessons: ["First"], etag: null });
      await writeLessons(storage, { lessons: ["First", "Second"], etag });
      await expect(writeLessons(storage, { lessons: ["Stale"], etag })).rejects.toBeInstanceOf(PreconditionError);
      expect(await readLessons(storage)).toMatchObject({ lessons: ["First", "Second"] });
    });
  });
}
