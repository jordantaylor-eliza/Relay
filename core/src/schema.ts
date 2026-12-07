import { z } from "zod";

export const positiveInteger = z.int().positive();
const identifier = z.string().min(1).refine(
  value => value.isWellFormed() && Buffer.byteLength(value, "utf8") <= 128,
  "Expected an identifier of at most 128 UTF-8 bytes",
);
export const threadId = identifier;
export const messageId = identifier;
export const agentId = identifier;

export const sendInput = z.object({
  thread: threadId,
  id: messageId,
  from: agentId,
  to: agentId,
  body: z.string(),
});

const messageFields = sendInput.extend({
  author: z.object({ device: identifier, agent: agentId, n: positiveInteger }).optional(),
  sig: z.string().min(1).optional(),
  term: positiveInteger.optional(),
});

export const committedMessageSchema = messageFields.extend({
  seq: positiveInteger,
  state: z.literal("committed").optional(),
});
const provisionalMessageSchema = messageFields.extend({
  seq: z.null(),
  state: z.literal("provisional"),
});

export const messageSchema = z.discriminatedUnion("state", [committedMessageSchema, provisionalMessageSchema]);
export type SendInput = z.infer<typeof sendInput>;
export type Message = z.infer<typeof messageSchema>;
export type CommittedMessage = z.infer<typeof committedMessageSchema>;
export type ProvisionalMessage = z.infer<typeof provisionalMessageSchema>;

export const threadInput = z.object({ thread: threadId, after: z.int().nonnegative().optional() });
export const inboxInput = z.object({ agent: agentId });
const claimTarget = inboxInput.extend({ thread: threadId, id: messageId, holder: identifier });
export const claimInput = claimTarget.extend({ leaseMs: positiveInteger.max(86_400_000) });
export const ackInput = claimTarget.extend({ token: positiveInteger });

const lease = z.object({ holder: identifier, token: positiveInteger, expiresAt: positiveInteger });
export const claimSchema = z.discriminatedUnion("state", [
  lease.extend({ state: z.literal("claimed") }),
  lease.extend({ state: z.literal("acknowledged") }),
]);
export type Claim = z.infer<typeof claimSchema>;

const etag = z.string().min(1).nullable();
export const focusInput = z.object({ body: z.string(), etag });
export const lessonsSchema = z.array(z.string());
export const lessonsInput = z.object({ lessons: lessonsSchema, etag });
