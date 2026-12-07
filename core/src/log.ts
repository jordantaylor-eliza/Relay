import { committedMessageSchema, positiveInteger, type CommittedMessage, type SendInput, type threadInput } from "./schema";
import { PreconditionError, type Storage } from "./storage/types";
import type { z } from "zod";

export function keyPart(value: string) {
  return Buffer.from(value, "utf8").toString("base64url");
}

const create = { ifNoneMatch: "*" } as const;
const threadRoot = "threads/";

function sequences(thread: string) {
  return `${threadRoot}${keyPart(thread)}/seq/`;
}

function sequenceKey(prefix: string, seq: number) {
  return `${prefix}${String(seq).padStart(16, "0")}`;
}

function idKey(thread: string, id: string) {
  return `${threadRoot}${keyPart(thread)}/ids/${keyPart(id)}`;
}

async function readMessage(storage: Storage, key: string) {
  const object = await storage.get(key);
  return object ? committedMessageSchema.parse(JSON.parse(object.body)) : null;
}

async function nextSeq(storage: Storage, prefix: string, occupied: number) {
  if (occupied === Number.MAX_SAFE_INTEGER) throw new Error("Thread sequence exhausted");
  let low = occupied;
  let high = low + 1;
  while (await storage.head(sequenceKey(prefix, high))) {
    low = high;
    high = Math.min(Number.MAX_SAFE_INTEGER, occupied + 2 * (high - occupied));
    if (high === low) throw new Error("Thread sequence exhausted");
  }

  while (high - low > 1) {
    const middle = low + Math.floor((high - low) / 2);
    if (await storage.head(sequenceKey(prefix, middle))) low = middle;
    else high = middle;
  }
  return high;
}

export async function sendMessage(storage: Storage, input: SendInput): Promise<CommittedMessage> {
  const prefix = sequences(input.thread);
  const indexKey = idKey(input.thread, input.id);

  // The index can move only once another message has permanently occupied its slot.
  let index = await storage.get(indexKey);
  while (true) {
    if (!index) {
      const body = String(await nextSeq(storage, prefix, 0));
      try {
        index = { body, ...await storage.put(indexKey, body, create) };
      } catch (error) {
        if (!(error instanceof PreconditionError)) throw error;
        index = await storage.get(indexKey);
      }
      continue;
    }

    const seq = positiveInteger.parse(Number(index.body));
    const key = sequenceKey(prefix, seq);
    const message = { ...input, seq };

    try {
      await storage.put(key, JSON.stringify(message), create);
      return message;
    } catch (error) {
      if (!(error instanceof PreconditionError)) throw error;
    }

    const existing = await readMessage(storage, key);
    if (!existing) continue;
    if (existing.id === input.id) return existing;

    const body = String(await nextSeq(storage, prefix, seq));
    try {
      index = { body, ...await storage.put(indexKey, body, { ifMatch: index.etag }) };
    } catch (error) {
      if (!(error instanceof PreconditionError)) throw error;
      index = await storage.get(indexKey);
    }
  }
}

export async function findMessage(storage: Storage, thread: string, id: string) {
  const index = await storage.get(idKey(thread, id));
  if (!index) return null;
  const seq = positiveInteger.parse(Number(index.body));
  const message = await readMessage(storage, sequenceKey(sequences(thread), seq));
  return message?.id === id ? message : null;
}

export async function readThread(storage: Storage, { thread, after = 0 }: z.infer<typeof threadInput>) {
  const prefix = sequences(thread);
  const cursor = sequenceKey(prefix, after);
  const entries: CommittedMessage[] = [];

  for (const key of await storage.list(prefix)) {
    if (key <= cursor) continue;
    const message = await readMessage(storage, key);
    if (message) entries.push(message);
  }
  return entries;
}

export async function* committedMessages(storage: Storage) {
  for (const key of await storage.list(threadRoot)) {
    if (key.split("/")[2] !== "seq") continue;
    const message = await readMessage(storage, key);
    if (message) yield message;
  }
}
