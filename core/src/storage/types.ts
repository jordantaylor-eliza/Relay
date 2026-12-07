import type { CommittedMessage, ProvisionalMessage, SendInput } from "../schema";

export type PutCondition =
  | { ifNoneMatch: "*"; ifMatch?: never }
  | { ifMatch: string; ifNoneMatch?: never };

export interface ObjectHead {
  etag: string;
}

export interface StoredObject extends ObjectHead {
  body: string;
}

type MessageDraft = Omit<SendInput, "thread">;

export interface StorageCapabilities {
  append?(thread: string, message: MessageDraft): Promise<CommittedMessage>;
  sendProvisional?(thread: string, message: MessageDraft): Promise<ProvisionalMessage>;
}

export interface Storage {
  readonly capabilities?: StorageCapabilities;
  get(key: string): Promise<StoredObject | null>;
  head(key: string): Promise<ObjectHead | null>;
  put(key: string, body: string, condition: PutCondition): Promise<ObjectHead>;
  /** Lists the matching keys in UTF-8 lexicographic order. */
  list(prefix: string): Promise<string[]>;
}

export class PreconditionError extends Error {
  override name = "PreconditionError";

  constructor(key: string) {
    super(`Write condition failed for ${key}`);
  }
}

export class SequencerUnavailable extends Error {
  override name = "SequencerUnavailable";

  constructor(message = "The pod sequencer is unavailable", options?: ErrorOptions) {
    super(message, options);
  }
}
