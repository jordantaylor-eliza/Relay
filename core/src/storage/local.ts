import { Database } from "bun:sqlite";
import { createHash } from "node:crypto";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { PreconditionError, type ObjectHead, type PutCondition, type Storage, type StoredObject } from "./types";

export class LocalDirStorage implements Storage {
  readonly #database: Database;

  constructor(directory: string) {
    mkdirSync(directory, { recursive: true, mode: 0o700 });
    this.#database = new Database(join(directory, "relay.sqlite"));
    this.#database.run("PRAGMA busy_timeout = 5000");
    this.#database.run("CREATE TABLE IF NOT EXISTS objects (key TEXT PRIMARY KEY, body TEXT NOT NULL, etag TEXT NOT NULL)");
  }

  async get(key: string) {
    return this.#database.query<StoredObject, [string]>("SELECT body, etag FROM objects WHERE key = ?").get(key);
  }

  async head(key: string) {
    return this.#database.query<ObjectHead, [string]>("SELECT etag FROM objects WHERE key = ?").get(key);
  }

  async put(key: string, body: string, condition: PutCondition): Promise<ObjectHead> {
    const etag = `"${createHash("sha256").update(body).digest("hex")}"`;
    const result = condition.ifNoneMatch === "*"
      ? this.#database.run("INSERT INTO objects VALUES (?, ?, ?) ON CONFLICT(key) DO NOTHING", [key, body, etag])
      : this.#database.run("UPDATE objects SET body = ?, etag = ? WHERE key = ? AND etag = ?", [body, etag, key, condition.ifMatch]);

    if (result.changes === 0) throw new PreconditionError(key);
    return { etag };
  }

  async list(prefix: string) {
    return this.#database.query<{ key: string }, [string]>(
      "SELECT key FROM objects WHERE substr(key, 1, length(?1)) = ?1 ORDER BY key",
    ).all(prefix).map(({ key }) => key);
  }

  close() {
    this.#database.close();
  }
}
