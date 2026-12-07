import { committedMessages, findMessage, keyPart } from "./log";
import { claimSchema, type ackInput, type claimInput, type inboxInput, type CommittedMessage } from "./schema";
import { PreconditionError, type Storage } from "./storage/types";
import type { z } from "zod";

function claimKey({ agent, thread, id }: { agent: string; thread: string; id: string }) {
  return `inboxes/${keyPart(agent)}/${keyPart(thread)}/${keyPart(id)}`;
}

async function readClaim(storage: Storage, key: string) {
  const object = await storage.get(key);
  return object ? { etag: object.etag, claim: claimSchema.parse(JSON.parse(object.body)) } : null;
}

export async function readInbox(storage: Storage, { agent }: z.infer<typeof inboxInput>) {
  const inbox: CommittedMessage[] = [];
  for await (const message of committedMessages(storage)) {
    if (message.to !== agent) continue;
    const lease = await readClaim(storage, claimKey({ agent, ...message }));
    if (lease?.claim.state !== "acknowledged") inbox.push(message);
  }
  return inbox;
}

export async function claimInbox(storage: Storage, target: z.infer<typeof claimInput>) {
  const message = await findMessage(storage, target.thread, target.id);
  if (message?.to !== target.agent) return null;

  const key = claimKey(target);
  const current = await readClaim(storage, key);
  const now = Date.now();
  if (current && (current.claim.state === "acknowledged" || current.claim.expiresAt > now)) return null;

  const claim = {
    state: "claimed" as const,
    holder: target.holder,
    token: (current?.claim.token ?? 0) + 1,
    expiresAt: now + target.leaseMs,
  };

  try {
    await storage.put(key, JSON.stringify(claim), current ? { ifMatch: current.etag } : { ifNoneMatch: "*" });
    return claim;
  } catch (error) {
    if (error instanceof PreconditionError) return null;
    throw error;
  }
}

export async function ackInbox(storage: Storage, target: z.infer<typeof ackInput>) {
  const key = claimKey(target);
  while (true) {
    const current = await readClaim(storage, key);
    if (!current || current.claim.holder !== target.holder || current.claim.token !== target.token) return false;
    if (current.claim.state === "acknowledged") return true;
    if (current.claim.expiresAt <= Date.now()) return false;

    try {
      const ack = { ...current.claim, state: "acknowledged" };
      await storage.put(key, JSON.stringify(ack), { ifMatch: current.etag });
      return true;
    } catch (error) {
      if (!(error instanceof PreconditionError)) throw error;
    }
  }
}
