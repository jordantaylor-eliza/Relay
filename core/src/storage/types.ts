export type PutCondition =
  | { ifNoneMatch: "*"; ifMatch?: never }
  | { ifMatch: string; ifNoneMatch?: never };

export interface ObjectHead {
  etag: string;
}

export interface StoredObject extends ObjectHead {
  body: string;
}

export interface Storage {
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
