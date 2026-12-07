import { expect, test } from "bun:test";
import * as core from "../../core/src";

const draft = { id: "job", from: "lead", to: "builder", body: "Build it" };
const legacy = { ...draft, thread: "work", seq: 1 };
const metadata = {
  author: { device: "device-key", agent: draft.from, n: 2 },
  sig: "device-signature",
  term: 3,
};

test("the public storage errors distinguish an unavailable sequencer from a failed condition", () => {
  expect("SequencerUnavailable" in core).toBe(true);
  const error = new core.SequencerUnavailable("Could not reach device");
  expect(error).toBeInstanceOf(Error);
  expect(error).not.toBeInstanceOf(core.PreconditionError);
  expect(error.name).toBe("SequencerUnavailable");
  expect(error.message).toBe("Could not reach device");
});

test("an unavailable sequencer has a default message and preserves its cause", () => {
  expect(new core.SequencerUnavailable().message).toBe("The pod sequencer is unavailable");
  const cause = new Error("Connection closed");
  expect(new core.SequencerUnavailable("Could not reach device", { cause }).cause).toBe(cause);
});

test("legacy messages round-trip without adding pod fields", () => {
  expect(core.messageSchema.parse(JSON.parse(JSON.stringify(legacy)))).toEqual(legacy);
});

test("committed pod metadata round-trips", () => {
  const message = { ...legacy, ...metadata, state: "committed" } satisfies core.CommittedMessage;
  expect(core.messageSchema.parse(message)).toEqual(message);
});

test("each pod metadata field can be supplied independently", () => {
  expect(core.messageSchema.parse({ ...legacy, author: metadata.author })).toEqual({
    ...legacy, author: metadata.author,
  });
  expect(core.messageSchema.parse({ ...legacy, sig: metadata.sig })).toEqual({ ...legacy, sig: metadata.sig });
  expect(core.messageSchema.parse({ ...legacy, term: metadata.term })).toEqual({ ...legacy, term: metadata.term });
  expect(core.messageSchema.parse({ ...legacy, state: "committed" })).toEqual({ ...legacy, state: "committed" });
});

test("a provisional message can carry an author position without a committed sequence", () => {
  const message = { ...legacy, ...metadata, seq: null, state: "provisional" } satisfies core.ProvisionalMessage;
  expect(core.messageSchema.parse(message)).toEqual(message);
});

test.each([
  { ...legacy, author: { ...metadata.author, n: 0 } },
  { ...legacy, author: { device: "device-key", n: 1 } },
  { ...legacy, sig: "" },
  { ...legacy, term: 1.5 },
  { ...legacy, state: "pending" },
  { ...legacy, state: "provisional" },
  { ...legacy, state: "committed", seq: null },
])("malformed pod fields fail validation (%j)", (message) => {
  expect(core.messageSchema.safeParse(message).success).toBe(false);
});

test("storage implementations can selectively expose message capabilities", async () => {
  const storage: core.Storage = {
    async get() { return null; },
    async head() { return null; },
    async put() { return { etag: "etag" }; },
    async list() { return []; },
  };

  const capable: core.Storage = {
    ...storage,
    capabilities: {
      async append(thread, message) {
        return { ...message, thread, seq: 1, state: "committed" };
      },
    },
  };

  expect(storage.capabilities).toBeUndefined();
  expect(capable.capabilities?.sendProvisional).toBeUndefined();
  expect(await capable.capabilities?.append?.("work", draft)).toEqual({ ...legacy, state: "committed" });

  const offline: core.Storage = {
    ...storage,
    capabilities: {
      async sendProvisional(thread, message) {
        return { ...message, thread, seq: null, state: "provisional" };
      },
    },
  };

  expect(offline.capabilities?.append).toBeUndefined();
  expect(await offline.capabilities?.sendProvisional?.("work", draft)).toEqual({
    ...legacy,
    seq: null,
    state: "provisional",
  });
});
